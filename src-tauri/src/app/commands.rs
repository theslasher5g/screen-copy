//! Tauri commands callable from the UI. Inputs are untrusted: devices are
//! referenced by opaque ids only, network inputs and options are validated
//! with fixed rules, and secrets (pairing code) are wiped after use.

use super::actions;
use super::poller::{session_views, SessionView};
use super::state::{
    AppState, Backend, BackendStatus, BinarySource, HotkeyStatus, KeystoreStatus, Services, UiLang,
};
use crate::domain::adb_wifi::MdnsKind;
use crate::domain::diagnostics::{self, BinariesFact, Check, Facts, KeystoreFact, Platform};
use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::MirrorOptions;
use crate::domain::session_guard::{IDLE_MINUTES, SESSION_MINUTES};
use crate::domain::settings::{
    is_valid_profile_id, BuiltinProfile, CustomProfile, Language, Settings,
};
use crate::domain::validate::{HostIp, HostPort, PairingCode, Port, ValidationError};
use crate::infra::audit::{Entry as AuditEntry, Event};
use crate::infra::path_binaries;
use crate::service::devices::DeviceView;
use crate::service::recent::RecentView;
use crate::service::settings::SettingsNotice;
use crate::service::wifi::{ConnectTarget, DiscoveredView, WifiTarget};
use serde::Serialize;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use zeroize::Zeroizing;

#[derive(Debug, Serialize)]
pub struct AppInfo {
    version: &'static str,
    /// `linux` or `windows`, used for platform-specific help texts.
    os: &'static str,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
    }
}

#[tauri::command]
pub fn backend_status(state: State<'_, Arc<AppState>>) -> BackendStatus {
    state.status()
}

#[tauri::command]
pub fn list_devices(state: State<'_, Arc<AppState>>) -> Vec<DeviceView> {
    state
        .services()
        .map(|s| s.devices.snapshot())
        .unwrap_or_default()
}

#[tauri::command]
pub fn default_mirror_options() -> MirrorOptions {
    MirrorOptions::default()
}

fn services(state: &AppState) -> Result<Services, AppError> {
    state
        .services()
        .ok_or_else(|| AppError::BinariesUnavailable {
            reason: "not_ready".into(),
        })
}

/// Rejects ids that cannot possibly be ours before any lookup.
fn check_id(id: &str, field: &str) -> Result<(), AppError> {
    if id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(AppError::InvalidInput {
            field: field.into(),
        })
    }
}

fn invalid(e: &ValidationError) -> AppError {
    AppError::InvalidInput {
        field: e.field().into(),
    }
}

fn host_port(host: &str, port: u32) -> Result<HostPort, AppError> {
    let ip = HostIp::parse(host).map_err(|e| invalid(&e))?;
    let port = u16::try_from(port)
        .map_err(|_| ValidationError::Port)
        .and_then(Port::new)
        .map_err(|e| invalid(&e))?;
    Ok(HostPort { ip, port })
}

async fn blocking<T, F>(f: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, AppError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| AppError::Internal)?
}

#[tauri::command]
pub async fn refresh_devices(state: State<'_, Arc<AppState>>) -> Result<Vec<DeviceView>, AppError> {
    let s = services(&state)?;
    blocking(move || s.devices.refresh()).await
}

// ----- Mirroring ----------------------------------------------------------

#[tauri::command]
pub async fn start_mirror(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
    options: MirrorOptions,
    profile: Option<String>,
) -> Result<(), AppError> {
    check_id(&device_id, "deviceId")?;
    let s = services(&state)?;
    let device = s.devices.resolve(&device_id)?;
    let st = state.inner().clone();
    let opts = options.clone();
    blocking(move || actions::start_mirror(&app, &st, &s, &device, &opts)).await?;
    // Remember what was used. Mirroring already runs, so a failure to save
    // is not an error for this call.
    let settings = state.settings.clone();
    let profile = profile.filter(|p| settings.get().profile_exists(p));
    let _ = blocking(move || settings.set_mirror_selection(profile, &options)).await;
    Ok(())
}

#[tauri::command]
pub async fn stop_mirror(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), AppError> {
    check_id(&device_id, "deviceId")?;
    let s = services(&state)?;
    let device = s.devices.resolve(&device_id)?;
    let st = state.inner().clone();
    blocking(move || actions::stop_mirror(&app, &st, &s, &device.serial)).await
}

#[tauri::command]
pub fn sessions(state: State<'_, Arc<AppState>>) -> Vec<SessionView> {
    state
        .services()
        .map(|s| session_views(&s.devices, &s.conn))
        .unwrap_or_default()
}

// ----- Wireless debugging -------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResult {
    /// True if the phone's connect port was found via mDNS and the
    /// connection was established right away.
    pub connected: bool,
}

/// Pairs, then tries to find the connect service via mDNS (up to ~6 s) and
/// connects to it.
fn pair_and_connect(
    state: &AppState,
    s: &Services,
    target: HostPort,
    code: &PairingCode,
) -> Result<PairResult, AppError> {
    let key = target.serial();
    s.conn.begin_pairing(&key);
    let res = s.wifi.pair(target, code);
    s.conn.finish_pairing(&key, res.is_ok());
    state.audit.record(
        if res.is_ok() {
            Event::PairOk
        } else {
            Event::PairFailed
        },
        None,
    );
    let guid = res?;

    let known = WifiTarget {
        target: ConnectTarget::Addr(target),
        guid,
    };
    for _ in 0..6 {
        if let Some(hp) = s.wifi.find_connect_service(&known) {
            let wt = WifiTarget {
                target: ConnectTarget::Addr(hp),
                guid: known.guid.clone(),
            };
            connect_target(state, s, &wt)?;
            return Ok(PairResult { connected: true });
        }
        thread::sleep(Duration::from_secs(1));
    }
    Ok(PairResult { connected: false })
}

fn connect_target(state: &AppState, s: &Services, wt: &WifiTarget) -> Result<(), AppError> {
    let serial = wt.target.serial();
    s.conn.begin_connect(&serial);
    let res = s.wifi.connect(&wt.target);
    s.conn.finish_connect(wt, res.is_ok());
    if res.is_err() {
        state.audit.record(Event::ConnectFailed, None);
    }
    res?;
    s.recent.remember(wt.clone(), None);
    // Let the device list pick it up immediately.
    let _ = s.devices.refresh();
    s.conn.on_devices(&s.devices.current());
    actions::audit_device(state, s, Event::Connected, &serial);
    Ok(())
}

/// Reconnects a remembered device: prefers the current mDNS address (the
/// port changes whenever wireless debugging is toggled), falls back to the
/// last known one.
pub(super) fn connect_recent_blocking(
    state: &AppState,
    s: &Services,
    recent_id: &str,
) -> Result<(), AppError> {
    let known = s.recent.get(recent_id).ok_or(AppError::UnknownDevice)?;
    let target = s
        .wifi
        .find_connect_service(&known)
        .map_or_else(|| known.target.clone(), ConnectTarget::Addr);
    connect_target(
        state,
        s,
        &WifiTarget {
            target,
            guid: known.guid.clone(),
        },
    )
}

#[tauri::command]
pub async fn pair_device(
    state: State<'_, Arc<AppState>>,
    host: String,
    port: u32,
    code: String,
) -> Result<PairResult, AppError> {
    // Wrap immediately so the code is wiped from memory when dropped.
    let code = Zeroizing::new(code);
    let code = PairingCode::parse(&code).map_err(|e| invalid(&e))?;
    let target = host_port(&host, port)?;
    let s = services(&state)?;
    let st = state.inner().clone();
    blocking(move || pair_and_connect(&st, &s, target, &code)).await
}

#[tauri::command]
pub async fn pair_discovered(
    state: State<'_, Arc<AppState>>,
    service_id: String,
    code: String,
) -> Result<PairResult, AppError> {
    let code = Zeroizing::new(code);
    let code = PairingCode::parse(&code).map_err(|e| invalid(&e))?;
    check_id(&service_id, "serviceId")?;
    let s = services(&state)?;
    let svc = s
        .wifi
        .discovered(&service_id)
        .filter(|x| x.kind == MdnsKind::Pairing)
        .ok_or(AppError::UnknownDevice)?;
    let st = state.inner().clone();
    blocking(move || pair_and_connect(&st, &s, svc.target, &code)).await
}

#[tauri::command]
pub async fn connect_device(
    state: State<'_, Arc<AppState>>,
    host: String,
    port: u32,
) -> Result<(), AppError> {
    let target = host_port(&host, port)?;
    let s = services(&state)?;
    let st = state.inner().clone();
    blocking(move || {
        connect_target(
            &st,
            &s,
            &WifiTarget {
                target: ConnectTarget::Addr(target),
                guid: None,
            },
        )
    })
    .await
}

#[tauri::command]
pub async fn connect_discovered(
    state: State<'_, Arc<AppState>>,
    service_id: String,
) -> Result<(), AppError> {
    check_id(&service_id, "serviceId")?;
    let s = services(&state)?;
    let svc = s
        .wifi
        .discovered(&service_id)
        .filter(|x| x.kind == MdnsKind::Connect)
        .ok_or(AppError::UnknownDevice)?;
    let st = state.inner().clone();
    blocking(move || {
        connect_target(
            &st,
            &s,
            &WifiTarget {
                target: ConnectTarget::Addr(svc.target),
                guid: Some(svc.instance),
            },
        )
    })
    .await
}

#[tauri::command]
pub async fn discover_devices(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<DiscoveredView>, AppError> {
    let s = services(&state)?;
    blocking(move || Ok(s.wifi.discover())).await
}

#[tauri::command]
pub async fn disconnect_device(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), AppError> {
    check_id(&device_id, "deviceId")?;
    let s = services(&state)?;
    let device = s.devices.resolve(&device_id)?;
    let st = state.inner().clone();
    blocking(move || actions::disconnect_wifi(&app, &st, &s, &device.serial, Event::Disconnected))
        .await
}

#[tauri::command]
pub fn recent_devices(state: State<'_, Arc<AppState>>) -> Vec<RecentView> {
    state
        .services()
        .map(|s| s.recent.views())
        .unwrap_or_default()
}

#[tauri::command]
pub async fn connect_recent(
    state: State<'_, Arc<AppState>>,
    recent_id: String,
) -> Result<(), AppError> {
    check_id(&recent_id, "recentId")?;
    let s = services(&state)?;
    let st = state.inner().clone();
    blocking(move || connect_recent_blocking(&st, &s, &recent_id)).await
}

#[tauri::command]
pub async fn forget_recent(
    state: State<'_, Arc<AppState>>,
    recent_id: String,
) -> Result<(), AppError> {
    check_id(&recent_id, "recentId")?;
    let s = services(&state)?;
    // Blocking: writes to the keystore.
    blocking(move || {
        if s.recent.forget(&recent_id) {
            Ok(())
        } else {
            Err(AppError::UnknownDevice)
        }
    })
    .await
}

// ----- Settings -----------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinView {
    id: &'static str,
    options: MirrorOptions,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    settings: Settings,
    builtins: Vec<BuiltinView>,
    /// False if changes cannot be saved (no config dir, newer file).
    persistent: bool,
    notice: Option<SettingsNotice>,
}

fn settings_view(state: &AppState, settings: Settings) -> SettingsView {
    SettingsView {
        settings,
        builtins: BuiltinProfile::ALL
            .iter()
            .map(|b| BuiltinView {
                id: b.id(),
                options: b.options(),
            })
            .collect(),
        persistent: state.settings.is_persistent(),
        notice: state.settings.notice(),
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, Arc<AppState>>) -> SettingsView {
    settings_view(&state, state.settings.get())
}

#[tauri::command]
pub async fn set_language(
    state: State<'_, Arc<AppState>>,
    language: Option<Language>,
) -> Result<SettingsView, AppError> {
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_language(language)).await?;
    Ok(settings_view(&state, s))
}

fn check_profile_id(id: &str) -> Result<(), AppError> {
    if BuiltinProfile::ALL.iter().any(|b| b.id() == id) || is_valid_profile_id(id) {
        Ok(())
    } else {
        Err(AppError::InvalidInput {
            field: "profileId".into(),
        })
    }
}

#[tauri::command]
pub async fn set_mirror_selection(
    state: State<'_, Arc<AppState>>,
    profile: Option<String>,
    options: MirrorOptions,
) -> Result<SettingsView, AppError> {
    if let Some(p) = &profile {
        check_profile_id(p)?;
    }
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_mirror_selection(profile, &options)).await?;
    Ok(settings_view(&state, s))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProfile {
    view: SettingsView,
    profile: CustomProfile,
}

#[tauri::command]
pub async fn save_profile(
    state: State<'_, Arc<AppState>>,
    name: String,
    options: MirrorOptions,
) -> Result<SavedProfile, AppError> {
    let svc = state.settings.clone();
    let (s, profile) = blocking(move || svc.save_profile(&name, &options)).await?;
    Ok(SavedProfile {
        view: settings_view(&state, s),
        profile,
    })
}

#[tauri::command]
pub async fn delete_profile(
    state: State<'_, Arc<AppState>>,
    profile_id: String,
) -> Result<SettingsView, AppError> {
    if !is_valid_profile_id(&profile_id) {
        return Err(AppError::InvalidInput {
            field: "profileId".into(),
        });
    }
    let svc = state.settings.clone();
    let s = blocking(move || svc.delete_profile(&profile_id)).await?;
    Ok(settings_view(&state, s))
}

#[tauri::command]
pub fn keystore_status(state: State<'_, Arc<AppState>>) -> KeystoreStatus {
    state.keystore_status()
}

// ----- Binaries from PATH (variant b) -------------------------------------

/// Confirms the `PATH` binaries shown to the user. The hashes the UI showed
/// are sent back and compared, then the files are hashed again: what gets
/// trusted is exactly what the user saw. Only then are they executed (for
/// the version check).
#[tauri::command]
pub async fn confirm_path_binaries(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    adb_sha256: String,
    scrcpy_sha256: String,
) -> Result<(), AppError> {
    // Take the candidate out so a second click cannot start twice.
    let (candidate, changed) = {
        let mut b = state.backend.write().map_err(|_| AppError::Internal)?;
        match std::mem::replace(&mut *b, Backend::Initializing) {
            Backend::NeedsPathConfirmation { candidate, changed } => (candidate, changed),
            other => {
                *b = other;
                return Err(AppError::NothingToConfirm);
            }
        }
    };
    let st = state.inner().clone();
    let c = candidate.clone();
    let result = blocking(move || {
        if c.adb_sha256 != adb_sha256
            || c.scrcpy_sha256 != scrcpy_sha256
            || !path_binaries::still_matches(&c.trust())
        {
            return Err(AppError::PathBinaryChanged);
        }
        let set = super::poller::check_path_binaries(&c).map_err(|e| match e {
            crate::infra::binaries::BinaryError::PathTooOld {
                program,
                found,
                required,
            } => AppError::PathBinaryTooOld {
                program,
                found,
                required,
            },
            _ => AppError::Internal,
        })?;
        // Saving may fail (read-only config): then the trust holds for
        // this session only.
        let _ = st.settings.set_path_trust(Some(c.trust()));
        st.audit.record(Event::PathBinariesTrusted, None);
        Ok(set)
    })
    .await;
    match result {
        Ok(set) => {
            super::poller::start_with(app, state.inner().clone(), set, BinarySource::Path);
            Ok(())
        }
        Err(e) => {
            if let Ok(mut b) = state.backend.write() {
                *b = Backend::NeedsPathConfirmation { candidate, changed };
            }
            Err(e)
        }
    }
}

/// Removes the stored confirmation; effective at the next start.
#[tauri::command]
pub async fn revoke_path_binaries(
    state: State<'_, Arc<AppState>>,
) -> Result<SettingsView, AppError> {
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_path_trust(None)).await?;
    state.audit.record(Event::PathBinariesRevoked, None);
    Ok(settings_view(&state, s))
}

// ----- Sessions, hotkey, tray, audit log ---------------------------------

/// The app window was used (pointer, keyboard, focus). Postpones the idle
/// disconnect. The window throttles these calls.
#[tauri::command]
pub fn touch_activity(state: State<'_, Arc<AppState>>) {
    if let Ok(mut g) = state.guard.lock() {
        g.activity(Instant::now());
    }
}

/// Extends a running session by one full session period.
#[tauri::command]
pub async fn extend_session(
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), AppError> {
    check_id(&device_id, "deviceId")?;
    let s = services(&state)?;
    let device = s.devices.resolve(&device_id)?;
    let st = state.inner().clone();
    blocking(move || {
        let extended = st.guard.lock().map_err(|_| AppError::Internal)?.extend(
            &device.serial,
            Instant::now(),
            &st.limits(),
        );
        if !extended {
            return Err(AppError::MirrorNotRunning);
        }
        actions::audit_device(&st, &s, Event::SessionExtended, &device.serial);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn set_limits(
    state: State<'_, Arc<AppState>>,
    session_minutes: u32,
    idle_minutes: u32,
) -> Result<SettingsView, AppError> {
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_limits(session_minutes, idle_minutes)).await?;
    Ok(settings_view(&state, s))
}

#[tauri::command]
pub async fn set_close_to_tray(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<SettingsView, AppError> {
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_close_to_tray(enabled)).await?;
    Ok(settings_view(&state, s))
}

#[tauri::command]
pub async fn set_startup(
    state: State<'_, Arc<AppState>>,
    start_in_tray: bool,
    mirror_on_start: bool,
) -> Result<SettingsView, AppError> {
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_startup(start_in_tray, mirror_on_start)).await?;
    Ok(settings_view(&state, s))
}

/// Sets or clears the global hotkey. The setting is saved even if the
/// shortcut cannot be registered right now (the status tells the UI).
#[tauri::command]
pub async fn set_hotkey(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    hotkey: Option<String>,
) -> Result<HotkeyResult, AppError> {
    let svc = state.settings.clone();
    let s = blocking(move || svc.set_hotkey(hotkey.as_deref())).await?;
    let status = super::hotkey::apply(&app, state.inner(), s.hotkey.as_deref());
    Ok(HotkeyResult {
        view: settings_view(&state, s),
        status,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyResult {
    view: SettingsView,
    status: HotkeyStatus,
}

#[tauri::command]
pub fn hotkey_status(state: State<'_, Arc<AppState>>) -> HotkeyStatus {
    state.hotkey_status()
}

/// Language of the UI, for the tray menu. Not persisted (the settings hold
/// the user's choice).
#[tauri::command]
pub fn set_ui_language(app: AppHandle, state: State<'_, Arc<AppState>>, language: UiLang) {
    if let Ok(mut l) = state.ui_lang.write() {
        *l = language;
    }
    super::tray::refresh(&app, state.inner());
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditView {
    entries: Vec<AuditEntry>,
    /// False if the log cannot be written (no log folder).
    enabled: bool,
    /// Folder containing `audit.log`, shown so the user can find it.
    dir: Option<String>,
    /// Pseudonyms are only comparable between runs with a keystore.
    stable_ids: bool,
    session_limits: SessionLimits,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLimits {
    session_minutes: (u32, u32),
    idle_minutes: (u32, u32),
}

#[tauri::command]
pub async fn audit_recent(
    state: State<'_, Arc<AppState>>,
    limit: Option<u32>,
) -> Result<AuditView, AppError> {
    let limit = limit.unwrap_or(30).min(200) as usize;
    let st = state.inner().clone();
    blocking(move || {
        Ok(AuditView {
            entries: st.audit.recent(limit),
            enabled: st.audit.dir().is_some(),
            dir: st.audit.dir().map(|d| d.to_string_lossy().into_owned()),
            stable_ids: st.keystore_status() == KeystoreStatus::Available,
            session_limits: SessionLimits {
                session_minutes: SESSION_MINUTES,
                idle_minutes: IDLE_MINUTES,
            },
        })
    })
    .await
}

#[derive(Debug, Serialize)]
pub struct DiagnosticsReport {
    checks: Vec<Check>,
}

/// Collects the facts (refreshing the device list first) and evaluates them.
/// Nothing is changed on the system; the result carries no IPs or serials.
#[tauri::command]
pub async fn run_diagnostics(
    state: State<'_, Arc<AppState>>,
) -> Result<DiagnosticsReport, AppError> {
    let st = state.inner().clone();
    blocking(move || {
        if let Some(s) = st.services() {
            // A failing refresh is itself visible: the device list is empty.
            let _ = s.devices.refresh();
        }
        let (binaries, adb_version, device_states) = {
            let backend = st.backend.read().map_err(|_| AppError::Internal)?;
            match &*backend {
                Backend::Initializing => (BinariesFact::Initializing, None, Vec::new()),
                Backend::Unavailable(_) => (BinariesFact::Unavailable, None, Vec::new()),
                Backend::NeedsPathConfirmation { .. } => {
                    (BinariesFact::NeedsConfirmation, None, Vec::new())
                }
                Backend::Ready {
                    source,
                    adb_version,
                    services,
                    ..
                } => (
                    match source {
                        BinarySource::Bundled => BinariesFact::Bundled,
                        BinarySource::Path => BinariesFact::Path,
                    },
                    adb_version.clone(),
                    services
                        .devices
                        .current()
                        .into_iter()
                        .map(|d| d.state)
                        .collect(),
                ),
            }
        };
        let facts = Facts {
            platform: Platform::current(),
            binaries,
            adb_version,
            min_adb: path_binaries::MIN_ADB,
            device_states,
            udev_rules_found: crate::platform::udev_rules_found(),
            keystore: match st.keystore_status() {
                KeystoreStatus::Checking => KeystoreFact::Checking,
                KeystoreStatus::Available => KeystoreFact::Available,
                KeystoreStatus::Unavailable => KeystoreFact::Unavailable,
            },
            hotkey_failed: st.hotkey_status() == HotkeyStatus::Failed,
        };
        Ok(DiagnosticsReport {
            checks: diagnostics::run(&facts),
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_reports_crate_version() {
        assert_eq!(app_info().version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn id_format_is_checked() {
        assert!(check_id("0123456789abcdef01234567", "x").is_ok());
        for bad in [
            "",
            "abc",
            "192.168.1.20:37000",
            "0123456789abcdef0123456g",
            "--serial=x",
        ] {
            assert!(check_id(bad, "x").is_err(), "{bad}");
        }
    }

    #[test]
    fn profile_id_format_is_checked() {
        for ok in ["fast", "best", "battery", "c-0123abcd"] {
            assert!(check_profile_id(ok).is_ok(), "{ok}");
        }
        for bad in ["", "FAST", "c-xyz", "../x", "c-0123abcd0"] {
            assert!(check_profile_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn host_port_validation() {
        assert!(host_port("192.168.1.20", 37123).is_ok());
        let field = |r: Result<HostPort, AppError>| match r {
            Err(AppError::InvalidInput { field }) => field,
            _ => String::new(),
        };
        assert_eq!(field(host_port("8.8.8.8", 37123)), "ip");
        assert_eq!(field(host_port("192.168.1.20", 70000)), "port");
        assert_eq!(field(host_port("192.168.1.20", 80)), "port");
        assert_eq!(field(host_port("x; rm", 5555)), "ip");
    }
}
