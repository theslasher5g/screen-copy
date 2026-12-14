//! Background startup, device polling, scrcpy supervision and reconnects.
//!
//! 1. Verify the bundled binaries (SHA-256) – on every start. Without
//!    bundled binaries, adb/scrcpy from `PATH` are offered for explicit
//!    confirmation (never executed before that).
//! 2. Start the adb server on localhost.
//! 3. Supervisor: every 250 ms check scrcpy processes; every 2 s poll
//!    `adb devices -l`.
//! 4. Reconnector: performs due Wi-Fi reconnect attempts (backoff 1–16 s,
//!    max. 5) on its own thread so a slow `adb connect` never blocks
//!    process supervision.

use super::actions;
use super::state::{AppState, Backend, BinarySource, KeystoreStatus, Services};
use super::tray;
use crate::domain::adb_parser::{parse_adb_version, ConnectionKind};
use crate::domain::connection_fsm::ConnState;
use crate::domain::errors::AppError;
use crate::domain::scrcpy_output::MirrorEnd;
use crate::exec::real::RealRunner;
use crate::exec::{args, ProcessRunner, Program};
use crate::infra::audit::Event;
use crate::infra::binaries::{self, BinaryError, BinarySet};
use crate::infra::keystore::{self, AUDIT_KEY};
use crate::infra::path_binaries::{self, PathCandidate, VersionProblem};
use crate::service::connection::{ConnectionService, MirrorEvent, ReconnectNotice};
use crate::service::devices::{DeviceService, DeviceView};
use crate::service::recent::RecentDevices;
use crate::service::wifi::WifiService;
use serde::Serialize;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const TICK: Duration = Duration::from_millis(250);
const DEVICE_POLL_EVERY_TICKS: u32 = 8;
const GUARD_EVERY_TICKS: u32 = 4;
const RECONNECT_TICK: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DevicesEvent {
    pub devices: Vec<DeviceView>,
    pub error: Option<AppError>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub device_id: String,
    pub state: ConnState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorEndedEvent {
    pub device_id: String,
    pub end: MirrorEnd,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ReconnectEvent {
    Retrying { device_id: String, next_attempt: u8 },
    Reconnected { device_id: String },
    Exhausted { device_id: String },
}

pub fn session_views(devices: &DeviceService, conn: &ConnectionService) -> Vec<SessionView> {
    let mut v: Vec<SessionView> = conn
        .states()
        .into_iter()
        .map(|(serial, state)| SessionView {
            device_id: devices.id_for(&serial),
            state,
        })
        .collect();
    v.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    v
}

pub fn emit_sessions(app: &AppHandle, devices: &DeviceService, conn: &ConnectionService) {
    let _ = app.emit("sessions-changed", session_views(devices, conn));
}

pub fn emit_mirror_event(app: &AppHandle, devices: &DeviceService, ev: &MirrorEvent) {
    let _ = app.emit(
        "mirror-ended",
        MirrorEndedEvent {
            device_id: devices.id_for(&ev.serial),
            end: ev.end.clone(),
        },
    );
}

pub fn start(app: AppHandle, state: Arc<AppState>) {
    {
        let (app, state) = (app.clone(), state.clone());
        let spawned = thread::Builder::new()
            .name("keystore".into())
            .spawn(move || open_keystore(&app, &state));
        if spawned.is_err() {
            eprintln!("error: could not start keystore thread");
        }
    }
    let spawned = thread::Builder::new()
        .name("supervisor".into())
        .spawn(move || {
            if let Some((set, source)) = resolve_binaries(&app, &state) {
                run(&app, &state, set, source);
            } else {
                let _ = app.emit("backend-status", state.status());
            }
        });
    if spawned.is_err() {
        eprintln!("error: could not start supervisor thread");
    }
}

/// Starts the services with binaries the user just confirmed.
pub fn start_with(app: AppHandle, state: Arc<AppState>, set: BinarySet, source: BinarySource) {
    let spawned = thread::Builder::new()
        .name("supervisor".into())
        .spawn(move || run(&app, &state, set, source));
    if spawned.is_err() {
        eprintln!("error: could not start supervisor thread");
    }
}

/// Connects the OS keystore (may block on a desktop unlock prompt, so it
/// runs on its own thread) and loads or creates the audit-log key.
fn open_keystore(app: &AppHandle, state: &AppState) {
    let opened = keystore::open_os().and_then(|store| {
        let key = keystore::load_or_create_key(store.as_ref(), AUDIT_KEY).ok()?;
        Some((store, key))
    });
    let status = if let Ok(mut k) = state.keystore.write() {
        match opened {
            Some((store, key)) => {
                state.audit.set_key(&key);
                k.store = Some(store);
                k.audit_key = Some(key);
                k.status = KeystoreStatus::Available;
            }
            None => {
                k.status = KeystoreStatus::Unavailable;
                state.audit.record(Event::KeystoreUnavailable, None);
            }
        }
        k.status
    } else {
        KeystoreStatus::Unavailable
    };
    attach_keystore(state);
    let _ = app.emit("keystore-status", status);
}

/// Hands the keystore to the services that persist data. Called from both
/// sides (keystore ready / services ready); attaching twice is harmless.
fn attach_keystore(state: &AppState) {
    if let (Some(store), Some(s)) = (state.keystore_store(), state.services()) {
        let _ = s.recent.attach(store);
    }
}

fn random_key() -> Option<[u8; 32]> {
    let mut k = [0u8; 32];
    getrandom::fill(&mut k).ok()?;
    Some(k)
}

/// Bundled binaries first; `PATH` only with a matching confirmation.
fn resolve_binaries(app: &AppHandle, state: &AppState) -> Option<(BinarySet, BinarySource)> {
    let resource_dir = app.path().resource_dir().ok();
    let err = match binaries::locate_and_verify(resource_dir.as_deref()) {
        Ok(set) => return Some((set, BinarySource::Bundled)),
        Err(e) => e,
    };
    // Tampered or incomplete bundled files are never replaced by PATH
    // binaries silently: the user has to reinstall.
    if !matches!(err, BinaryError::NotFound | BinaryError::NoLock) {
        set_backend(state, Backend::Unavailable(err));
        return None;
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let Some(candidate) = path_binaries::discover(&path_var) else {
        set_backend(state, Backend::Unavailable(err));
        return None;
    };
    let trust = state.settings.get().path_binaries;
    if trust.as_ref().is_some_and(|t| candidate.matches(t)) {
        match check_path_binaries(&candidate) {
            Ok(set) => return Some((set, BinarySource::Path)),
            Err(e) => {
                set_backend(state, Backend::Unavailable(e));
                return None;
            }
        }
    }
    set_backend(
        state,
        Backend::NeedsPathConfirmation {
            candidate,
            changed: trust.is_some(),
        },
    );
    None
}

/// Runs the version checks of confirmed `PATH` binaries.
pub fn check_path_binaries(c: &PathCandidate) -> Result<BinarySet, BinaryError> {
    let runner = RealRunner::new(c.binary_set(String::new()));
    let timeout = Duration::from_secs(10);
    let adb = runner
        .run(Program::Adb, &args(["version"]), timeout)
        .ok()
        .and_then(|o| parse_adb_version(&o.stdout));
    let scrcpy = runner
        .run(Program::Scrcpy, &args(["--version"]), timeout)
        .ok()
        .and_then(|o| path_binaries::parse_scrcpy_version(&o.stdout));
    path_binaries::check_versions(adb.as_ref(), scrcpy).map_err(|p| match p {
        VersionProblem::Adb { found } => BinaryError::PathTooOld {
            program: "adb".into(),
            found: path_binaries::fmt_version(found),
            required: path_binaries::fmt_version(Some(path_binaries::MIN_ADB)),
        },
        VersionProblem::Scrcpy { found } => BinaryError::PathTooOld {
            program: "scrcpy".into(),
            found: path_binaries::fmt_version(found),
            required: path_binaries::fmt_version(Some(path_binaries::MIN_SCRCPY)),
        },
    })?;
    Ok(c.binary_set(path_binaries::fmt_version(scrcpy)))
}

/// How long "mirror on start" waits for a phone to become ready.
const AUTO_START_GRACE: Duration = Duration::from_secs(15);

fn init(state: &AppState, set: BinarySet, source: BinarySource) -> Option<Services> {
    let runner = Arc::new(RealRunner::new(set.clone()));
    let services = Services {
        devices: Arc::new(DeviceService::new(runner.clone()).ok()?),
        conn: Arc::new(ConnectionService::new(runner.clone())),
        wifi: Arc::new(WifiService::new(runner, random_key()?)),
        recent: Arc::new(RecentDevices::new(random_key()?)),
    };
    let adb_version = services.devices.adb_version().ok();
    set_backend(
        state,
        Backend::Ready {
            binaries: set,
            source,
            adb_version,
            services: services.clone(),
        },
    );
    attach_keystore(state);
    Some(services)
}

fn run(app: &AppHandle, state: &Arc<AppState>, set: BinarySet, source: BinarySource) {
    let services = init(state, set, source);
    let _ = app.emit("backend-status", state.status());
    let Some(s) = services else {
        return;
    };

    {
        let (app, state, s) = (app.clone(), state.clone(), s.clone());
        let spawned = thread::Builder::new()
            .name("reconnector".into())
            .spawn(move || reconnect_loop(&app, &state, &s));
        if spawned.is_err() {
            eprintln!("error: could not start reconnect thread");
        }
    }

    let mut last: Option<DevicesEvent> = None;
    let mut last_sessions: Vec<SessionView> = Vec::new();
    if let Err(err) = s.devices.start_server() {
        let ev = DevicesEvent {
            devices: Vec::new(),
            error: Some(err),
        };
        let _ = app.emit("devices-changed", &ev);
        last = Some(ev);
    }

    let mut tick: u32 = 0;
    // "Mirror on start" waits for the phone to show up, but only this long.
    let mut startup_done = !state.settings.get().mirror_on_start;
    let startup_deadline = Instant::now() + AUTO_START_GRACE;
    while !state.is_stopping() {
        for ev in s.conn.poll() {
            actions::finish_mirror_event(app, state, &s, &ev, None);
        }
        if tick.is_multiple_of(GUARD_EVERY_TICKS) {
            actions::run_guard(app, state, &s);
        }

        if tick.is_multiple_of(DEVICE_POLL_EVERY_TICKS) {
            let ev = match s.devices.refresh() {
                Ok(list) => DevicesEvent {
                    devices: list,
                    error: None,
                },
                Err(error) => DevicesEvent {
                    devices: s.devices.snapshot(),
                    error: Some(error),
                },
            };
            if ev.error.is_none() {
                let current = s.devices.current();
                s.conn.on_devices(&current);
                // Give remembered Wi-Fi devices a readable name.
                for d in current
                    .iter()
                    .filter(|d| d.connection == ConnectionKind::Wifi)
                {
                    if let (Some(model), Some(t)) = (&d.model, s.conn.target_of(&d.serial)) {
                        s.recent.set_name(&t, &model.replace('_', " "));
                    }
                }
            }
            // One-shot "mirror on start" for exactly one ready device (no
            // wireless connecting, no window). Retried until the phone shows
            // up (right after start-server the list is often still empty).
            if !startup_done && ev.error.is_none() {
                startup_done =
                    actions::mirror_on_start(app, state, &s) || Instant::now() >= startup_deadline;
            }
            if last.as_ref() != Some(&ev) {
                let _ = app.emit("devices-changed", &ev);
                last = Some(ev);
            }
        }

        let sessions = session_views(&s.devices, &s.conn);
        if sessions != last_sessions {
            let _ = app.emit("sessions-changed", &sessions);
            last_sessions = sessions;
        }
        // Cheap when nothing changed.
        tray::refresh(app, state);

        tick = tick.wrapping_add(1);
        thread::sleep(TICK);
    }
}

fn reconnect_loop(app: &AppHandle, state: &AppState, s: &Services) {
    while !state.is_stopping() {
        for due in s.conn.due_reconnects(Instant::now()) {
            let result = s.wifi.reconnect(&due.target);
            let notice = s.conn.reconnect_result(&due, result);
            let event = match notice {
                Some(ReconnectNotice::Retrying {
                    serial,
                    next_attempt,
                }) => ReconnectEvent::Retrying {
                    device_id: s.devices.id_for(&serial),
                    next_attempt,
                },
                Some(ReconnectNotice::Reconnected { serial }) => {
                    s.recent.remember(due.target.clone(), None);
                    actions::audit_device(state, s, Event::ReconnectOk, &serial);
                    ReconnectEvent::Reconnected {
                        device_id: s.devices.id_for(&serial),
                    }
                }
                Some(ReconnectNotice::Exhausted { serial }) => {
                    actions::audit_device(state, s, Event::ReconnectGaveUp, &serial);
                    ReconnectEvent::Exhausted {
                        device_id: s.devices.id_for(&serial),
                    }
                }
                None => continue,
            };
            let _ = app.emit("reconnect", event);
        }
        thread::sleep(RECONNECT_TICK);
    }
}

fn set_backend(state: &AppState, backend: Backend) {
    if let Ok(mut b) = state.backend.write() {
        *b = backend;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Uses the fetched release binaries as if they were found in `PATH`.
    #[test]
    fn path_binaries_pass_the_version_check() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("binaries")
            .join(binaries::PLATFORM);
        if !dir.is_dir() {
            eprintln!("skipped: run `npm run binaries:fetch` first");
            return;
        }
        let candidate = path_binaries::discover(dir.as_os_str());
        let candidate = candidate.unwrap_or_else(|| panic!("not discovered"));
        let set = check_path_binaries(&candidate).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(set.scrcpy_version, binaries::SCRCPY_VERSION);
        assert_eq!(set.adb, candidate.adb);
    }
}
