//! Tauri commands callable from the UI. Inputs are untrusted: devices are
//! referenced by opaque ids only, network inputs and options are validated
//! with fixed rules, and secrets (pairing code) are wiped after use.

use super::poller::{emit_mirror_event, emit_sessions, session_views, SessionView};
use super::state::{AppState, Backend, BackendStatus, BinarySource, KeystoreStatus, Services};
use crate::domain::adb_wifi::MdnsKind;
use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::MirrorOptions;
use crate::domain::settings::{
    is_valid_profile_id, BuiltinProfile, CustomProfile, Language, Settings,
};
use crate::domain::validate::{HostIp, HostPort, PairingCode, Port, ValidationError};
use crate::infra::path_binaries;
use crate::service::devices::DeviceView;
use crate::service::recent::RecentView;
use crate::service::settings::SettingsNotice;
use crate::service::wifi::{ConnectTarget, DiscoveredView, WifiTarget};
use serde::Serialize;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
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
    let conn = s.conn.clone();
    let opts = options.clone();
    blocking(move || conn.start(&device, &opts)).await?;
    emit_sessions(&app, &s.devices, &s.conn);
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
    let conn = s.conn.clone();
    let event = blocking(move || conn.stop(&device.serial)).await?;
    emit_mirror_event(&app, &s.devices, &event);
    emit_sessions(&app, &s.devices, &s.conn);
    Ok(())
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
    s: &Services,
    target: HostPort,
    code: &PairingCode,
) -> Result<PairResult, AppError> {
    let key = target.serial();
    s.conn.begin_pairing(&key);
    let res = s.wifi.pair(target, code);
    s.conn.finish_pairing(&key, res.is_ok());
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
            connect_target(s, &wt)?;
            return Ok(PairResult { connected: true });
        }
        thread::sleep(Duration::from_secs(1));
    }
    Ok(PairResult { connected: false })
}

fn connect_target(s: &Services, wt: &WifiTarget) -> Result<(), AppError> {
    let serial = wt.target.serial();
    s.conn.begin_connect(&serial);
    let res = s.wifi.connect(&wt.target);
    s.conn.finish_connect(wt, res.is_ok());
    res?;
    s.recent.remember(wt.clone(), None);
    // Let the device list pick it up immediately.
    let _ = s.devices.refresh();
    s.conn.on_devices(&s.devices.current());
    Ok(())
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
    blocking(move || pair_and_connect(&s, target, &code)).await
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
    blocking(move || pair_and_connect(&s, svc.target, &code)).await
}

#[tauri::command]
pub async fn connect_device(
    state: State<'_, Arc<AppState>>,
    host: String,
    port: u32,
) -> Result<(), AppError> {
    let target = host_port(&host, port)?;
    let s = services(&state)?;
    blocking(move || {
        connect_target(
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
    blocking(move || {
        connect_target(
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
    let s2 = s.clone();
    blocking(move || {
        s2.wifi.disconnect(&device.serial)?;
        s2.conn.disconnect(&device.serial);
        let _ = s2.devices.refresh();
        Ok(())
    })
    .await?;
    emit_sessions(&app, &s.devices, &s.conn);
    Ok(())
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
    let known = s.recent.get(&recent_id).ok_or(AppError::UnknownDevice)?;
    blocking(move || {
        // Prefer the current address from mDNS (the port changes whenever
        // wireless debugging is toggled), fall back to the last one.
        let target = s
            .wifi
            .find_connect_service(&known)
            .map_or_else(|| known.target.clone(), ConnectTarget::Addr);
        connect_target(
            &s,
            &WifiTarget {
                target,
                guid: known.guid.clone(),
            },
        )
    })
    .await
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
    Ok(settings_view(&state, s))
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
