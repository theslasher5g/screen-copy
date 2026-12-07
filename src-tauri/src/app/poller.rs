//! Background startup, device polling and scrcpy supervision.
//!
//! 1. Verify the bundled binaries (SHA-256) – on every start.
//! 2. Start the adb server on localhost.
//! 3. Every 250 ms check scrcpy processes; every 2 s poll `adb devices -l`.

use super::state::{AppState, Backend};
use crate::domain::connection_fsm::ConnState;
use crate::domain::errors::AppError;
use crate::domain::scrcpy_output::MirrorEnd;
use crate::exec::real::RealRunner;
use crate::infra::binaries;
use crate::service::devices::{DeviceService, DeviceView};
use crate::service::mirror::{MirrorEvent, MirrorService};
use serde::Serialize;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const TICK: Duration = Duration::from_millis(250);
const DEVICE_POLL_EVERY_TICKS: u32 = 8;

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

pub fn session_views(devices: &DeviceService, mirror: &MirrorService) -> Vec<SessionView> {
    let mut v: Vec<SessionView> = mirror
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

pub fn emit_sessions(app: &AppHandle, devices: &DeviceService, mirror: &MirrorService) {
    let _ = app.emit("sessions-changed", session_views(devices, mirror));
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

fn init(app: &AppHandle, state: &AppState) -> Option<(Arc<DeviceService>, Arc<MirrorService>)> {
    let resource_dir = app.path().resource_dir().ok();
    let set = match binaries::locate_and_verify(resource_dir.as_deref()) {
        Ok(set) => set,
        Err(err) => {
            set_backend(state, Backend::Unavailable(err));
            return None;
        }
    };
    let runner = Arc::new(RealRunner::new(set.clone()));
    let devices = Arc::new(DeviceService::new(runner.clone()).ok()?);
    let mirror = Arc::new(MirrorService::new(runner));
    let adb_version = devices.adb_version().ok();
    set_backend(
        state,
        Backend::Ready {
            binaries: set,
            adb_version,
            devices: devices.clone(),
            mirror: mirror.clone(),
        },
    );
    Some((devices, mirror))
}

fn run(app: &AppHandle, state: &AppState) {
    let services = init(app, state);
    let _ = app.emit("backend-status", state.status());
    let Some((devices, mirror)) = services else {
        return;
    };

    let mut last: Option<DevicesEvent> = None;
    let mut last_sessions: Vec<SessionView> = Vec::new();
    if let Err(err) = devices.start_server() {
        let ev = DevicesEvent {
            devices: Vec::new(),
            error: Some(err),
        };
        let _ = app.emit("devices-changed", &ev);
        last = Some(ev);
    }

    let mut tick: u32 = 0;
    while !state.is_stopping() {
        for ev in mirror.poll() {
            emit_mirror_event(app, &devices, &ev);
        }

        if tick.is_multiple_of(DEVICE_POLL_EVERY_TICKS) {
            let ev = match devices.refresh() {
                Ok(list) => DevicesEvent {
                    devices: list,
                    error: None,
                },
                Err(error) => DevicesEvent {
                    devices: devices.snapshot(),
                    error: Some(error),
                },
            };
            if ev.error.is_none() {
                mirror.on_devices(&devices.current());
            }
            if last.as_ref() != Some(&ev) {
                let _ = app.emit("devices-changed", &ev);
                last = Some(ev);
            }
        }

        let sessions = session_views(&devices, &mirror);
        if sessions != last_sessions {
            let _ = app.emit("sessions-changed", &sessions);
            last_sessions = sessions;
        }

        tick = tick.wrapping_add(1);
        thread::sleep(TICK);
    }
}

fn set_backend(state: &AppState, backend: Backend) {
    if let Ok(mut b) = state.backend.write() {
        *b = backend;
    }
}
