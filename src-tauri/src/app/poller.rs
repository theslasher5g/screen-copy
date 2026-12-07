//! Background startup, device polling, scrcpy supervision and reconnects.
//!
//! 1. Verify the bundled binaries (SHA-256) – on every start.
//! 2. Start the adb server on localhost.
//! 3. Supervisor: every 250 ms check scrcpy processes; every 2 s poll
//!    `adb devices -l`.
//! 4. Reconnector: performs due Wi-Fi reconnect attempts (backoff 1–16 s,
//!    max. 5) on its own thread so a slow `adb connect` never blocks
//!    process supervision.

use super::state::{AppState, Backend, Services};
use crate::domain::adb_parser::ConnectionKind;
use crate::domain::connection_fsm::ConnState;
use crate::domain::errors::AppError;
use crate::domain::scrcpy_output::MirrorEnd;
use crate::exec::real::RealRunner;
use crate::infra::binaries;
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
    let spawned = thread::Builder::new()
        .name("supervisor".into())
        .spawn(move || run(&app, &state));
    if spawned.is_err() {
        eprintln!("error: could not start supervisor thread");
    }
}

fn random_key() -> Option<[u8; 32]> {
    let mut k = [0u8; 32];
    getrandom::fill(&mut k).ok()?;
    Some(k)
}

fn init(app: &AppHandle, state: &AppState) -> Option<Services> {
    let resource_dir = app.path().resource_dir().ok();
    let set = match binaries::locate_and_verify(resource_dir.as_deref()) {
        Ok(set) => set,
        Err(err) => {
            set_backend(state, Backend::Unavailable(err));
            return None;
        }
    };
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
            adb_version,
            services: services.clone(),
        },
    );
    Some(services)
}

fn run(app: &AppHandle, state: &Arc<AppState>) {
    let services = init(app, state);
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
    while !state.is_stopping() {
        for ev in s.conn.poll() {
            emit_mirror_event(app, &s.devices, &ev);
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
                    ReconnectEvent::Reconnected {
                        device_id: s.devices.id_for(&serial),
                    }
                }
                Some(ReconnectNotice::Exhausted { serial }) => ReconnectEvent::Exhausted {
                    device_id: s.devices.id_for(&serial),
                },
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
