//! Background startup and device polling.
//!
//! 1. Verify the bundled binaries (SHA-256) – on every start.
//! 2. Start the adb server on localhost.
//! 3. Poll `adb devices -l` every 2 s and emit `devices-changed` on change.

use super::state::{AppState, Backend};
use crate::domain::errors::AppError;
use crate::exec::real::RealRunner;
use crate::infra::binaries;
use crate::service::devices::{DeviceService, DeviceView};
use serde::Serialize;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DevicesEvent {
    pub devices: Vec<DeviceView>,
    pub error: Option<AppError>,
}

pub fn start(app: AppHandle, state: Arc<AppState>) {
    let spawned = thread::Builder::new()
        .name("device-poller".into())
        .spawn(move || run(&app, &state));
    if spawned.is_err() {
        eprintln!("error: could not start device poller thread");
    }
}

fn run(app: &AppHandle, state: &AppState) {
    let resource_dir = app.path().resource_dir().ok();
    let service = match binaries::locate_and_verify(resource_dir.as_deref()) {
        Ok(set) => {
            let runner = Arc::new(RealRunner::new(set.clone()));
            match DeviceService::new(runner) {
                Ok(svc) => {
                    let svc = Arc::new(svc);
                    let adb_version = svc.adb_version().ok();
                    set_backend(
                        state,
                        Backend::Ready {
                            binaries: set,
                            adb_version,
                            devices: svc.clone(),
                        },
                    );
                    svc
                }
                Err(_) => return,
            }
        }
        Err(err) => {
            set_backend(state, Backend::Unavailable(err));
            let _ = app.emit("backend-status", state.status());
            return;
        }
    };
    let _ = app.emit("backend-status", state.status());

    let mut last: Option<DevicesEvent> = None;
    if let Err(err) = service.start_server() {
        let ev = DevicesEvent {
            devices: Vec::new(),
            error: Some(err),
        };
        let _ = app.emit("devices-changed", &ev);
        last = Some(ev);
    }

    while !state.is_stopping() {
        let ev = match service.refresh() {
            Ok(devices) => DevicesEvent {
                devices,
                error: None,
            },
            Err(error) => DevicesEvent {
                devices: service.snapshot(),
                error: Some(error),
            },
        };
        if last.as_ref() != Some(&ev) {
            let _ = app.emit("devices-changed", &ev);
            last = Some(ev);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn set_backend(state: &AppState, backend: Backend) {
    if let Ok(mut b) = state.backend.write() {
        *b = backend;
    }
}
