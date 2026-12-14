//! Actions shared by the UI commands, the tray menu, the global hotkey and
//! the session timers: each one keeps the session guard, the audit log and
//! the UI events consistent.

use super::poller::{emit_mirror_event, emit_sessions};
use super::state::{AppState, Services};
use crate::domain::adb_parser::{AdbDevice, DeviceState};
use crate::domain::connection_fsm::ConnState;
use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::MirrorOptions;
use crate::domain::scrcpy_output::MirrorEnd;
use crate::domain::session_guard::GuardAction;
use crate::domain::validate::Serial;
use crate::infra::audit::Event;
use crate::service::connection::MirrorEvent;
use crate::service::wifi::guid_device;
use serde::Serialize;
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager};

/// Shown to the user (toast) when a session limit is about to hit or hit.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SessionNotice {
    /// The session ends in `seconds_left` unless extended.
    Warning {
        device_id: String,
        seconds_left: u64,
    },
    /// Session limit reached: mirroring stopped, device disconnected.
    LimitReached { device_id: String },
    /// Idle limit reached: wireless devices were disconnected.
    IdleDisconnected,
}

/// Stable identity for the audit pseudonym: the hardware serial for USB
/// devices and for wireless devices paired through this app, otherwise the
/// adb serial (for plain `IP:port` that changes with the address, which is
/// the price of never logging the address).
pub fn audit_identity(s: &Services, serial: &Serial) -> String {
    match s.conn.target_of(serial).and_then(|t| t.guid) {
        Some(g) => guid_device(&g).to_owned(),
        None => serial.as_str().to_owned(),
    }
}

pub fn audit_device(state: &AppState, s: &Services, event: Event, serial: &Serial) {
    let model = s
        .devices
        .current()
        .into_iter()
        .find(|d| &d.serial == serial)
        .and_then(|d| d.model);
    let identity = audit_identity(s, serial);
    state
        .audit
        .record(event, Some((identity.as_str(), model.as_deref())));
}

/// Finishes a mirroring session: guard, audit log and UI event. `audit`
/// overrides the event derived from how scrcpy ended (e.g. a session limit).
pub fn finish_mirror_event(
    app: &AppHandle,
    state: &AppState,
    s: &Services,
    ev: &MirrorEvent,
    audit: Option<Event>,
) {
    if let Ok(mut g) = state.guard.lock() {
        g.mirror_ended(&ev.serial, Instant::now());
    }
    let event = audit.unwrap_or(match ev.end {
        MirrorEnd::Stopped => Event::MirrorStop,
        MirrorEnd::WindowClosed => Event::MirrorWindowClosed,
        MirrorEnd::DeviceDisconnected => Event::DeviceLost,
        MirrorEnd::Failed { .. } => Event::MirrorFailed,
    });
    audit_device(state, s, event, &ev.serial);
    emit_mirror_event(app, &s.devices, ev);
}

pub fn start_mirror(
    app: &AppHandle,
    state: &AppState,
    s: &Services,
    device: &AdbDevice,
    options: &MirrorOptions,
) -> Result<(), AppError> {
    s.conn.start(device, options)?;
    if let Ok(mut g) = state.guard.lock() {
        g.mirror_started(&device.serial, Instant::now(), &state.limits());
    }
    audit_device(state, s, Event::MirrorStart, &device.serial);
    emit_sessions(app, &s.devices, &s.conn);
    Ok(())
}

pub fn stop_mirror(
    app: &AppHandle,
    state: &AppState,
    s: &Services,
    serial: &Serial,
) -> Result<(), AppError> {
    let ev = s.conn.stop(serial)?;
    finish_mirror_event(app, state, s, &ev, None);
    emit_sessions(app, &s.devices, &s.conn);
    Ok(())
}

/// Disconnects a wireless device (adb disconnect) and forgets its session.
pub fn disconnect_wifi(
    app: &AppHandle,
    state: &AppState,
    s: &Services,
    serial: &Serial,
    audit: Event,
) -> Result<(), AppError> {
    // Audit first: afterwards the device and its identity are gone.
    audit_device(state, s, audit, serial);
    s.wifi.disconnect(serial)?;
    s.conn.disconnect(serial);
    let _ = s.devices.refresh();
    emit_sessions(app, &s.devices, &s.conn);
    Ok(())
}

fn mirroring_serials(s: &Services) -> Vec<Serial> {
    s.conn
        .states()
        .into_iter()
        .filter(|(_, st)| *st == ConnState::Mirroring)
        .map(|(serial, _)| serial)
        .collect()
}

/// Tray "Disconnect": stop all mirroring and disconnect all wireless devices.
pub fn disconnect_all(app: &AppHandle, state: &AppState, s: &Services) {
    for serial in mirroring_serials(s) {
        let _ = stop_mirror(app, state, s, &serial);
    }
    for serial in s.conn.wifi_serials() {
        let _ = disconnect_wifi(app, state, s, &serial, Event::Disconnected);
    }
}

pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn ready_devices(s: &Services) -> Vec<AdbDevice> {
    let busy = mirroring_serials(s);
    s.devices
        .current()
        .into_iter()
        .filter(|d| d.state == DeviceState::Connected && !busy.contains(&d.serial))
        .collect()
}

/// Tray "Connect" and hotkey (when nothing is mirrored): connects the most
/// recent wireless device if no device is ready, then mirrors the single
/// ready device with the last used options. With several ready devices the
/// window opens so the user can choose.
pub fn connect_and_mirror(app: &AppHandle, state: &AppState) {
    let Some(s) = state.services() else {
        show_window(app);
        return;
    };
    let mut devices = ready_devices(&s);
    if devices.is_empty() {
        if let Some(first) = s.recent.views().first() {
            let _ = super::commands::connect_recent_blocking(state, &s, &first.id);
            let _ = s.devices.refresh();
            devices = ready_devices(&s);
        }
    }
    let options = state.settings.get().last_options;
    match devices.as_slice() {
        [one] => {
            if start_mirror(app, state, &s, one, &options).is_err() {
                show_window(app);
            }
        }
        _ => show_window(app),
    }
}

/// "Mirror on start": mirrors a device that is already connected, but only
/// if exactly one is ready. It never opens a wireless connection and never
/// shows the window (the user may have chosen to start hidden in the tray).
/// Returns true once the decision is final; false means "no device yet,
/// ask again" (right after `adb start-server` the list is often still empty).
pub fn mirror_on_start(app: &AppHandle, state: &AppState, s: &Services) -> bool {
    match ready_devices(s).as_slice() {
        [one] => {
            let options = state.settings.get().last_options;
            // A failure is visible in the audit log; no window pops up.
            let _ = start_mirror(app, state, s, one, &options);
            true
        }
        [] => false,
        // Several phones: never guess which one.
        _ => true,
    }
}

/// Tray left click (Windows; Linux AppIndicator has no click events): like
/// the iPhone-Mirroring icon, one click gets the phone on screen. Nothing
/// mirrored yet: connect and mirror. Already mirroring: just show the window.
pub fn tray_click(app: &AppHandle, state: &AppState) {
    match state.services() {
        Some(s) if mirroring_serials(&s).is_empty() => connect_and_mirror(app, state),
        _ => show_window(app),
    }
}

/// Hotkey: stop if something is mirrored, otherwise connect and start.
pub fn toggle(app: &AppHandle, state: &AppState) {
    let Some(s) = state.services() else {
        show_window(app);
        return;
    };
    let running = mirroring_serials(&s);
    if running.is_empty() {
        connect_and_mirror(app, state);
    } else {
        for serial in running {
            let _ = stop_mirror(app, state, &s, &serial);
        }
    }
}

/// Executes what the session guard decided.
pub fn run_guard(app: &AppHandle, state: &AppState, s: &Services) {
    let has_wifi = !s.conn.wifi_serials().is_empty();
    let limits = state.limits();
    let actions = match state.guard.lock() {
        Ok(mut g) => g.tick(Instant::now(), &limits, has_wifi),
        Err(_) => return,
    };
    for action in actions {
        match action {
            GuardAction::Warn { serial, remaining } => {
                let _ = app.emit(
                    "session-notice",
                    SessionNotice::Warning {
                        device_id: s.devices.id_for(&serial),
                        seconds_left: remaining.as_secs(),
                    },
                );
            }
            GuardAction::EndSession { serial } => {
                if let Ok(ev) = s.conn.stop(&serial) {
                    finish_mirror_event(app, state, s, &ev, Some(Event::SessionLimit));
                }
                if s.conn.target_of(&serial).is_some() {
                    let _ = s.wifi.disconnect(&serial);
                    s.conn.disconnect(&serial);
                }
                let _ = s.devices.refresh();
                emit_sessions(app, &s.devices, &s.conn);
                let _ = app.emit(
                    "session-notice",
                    SessionNotice::LimitReached {
                        device_id: s.devices.id_for(&serial),
                    },
                );
            }
            GuardAction::IdleDisconnect => {
                for serial in s.conn.wifi_serials() {
                    let _ = disconnect_wifi(app, state, s, &serial, Event::IdleDisconnect);
                }
                let _ = app.emit("session-notice", SessionNotice::IdleDisconnected);
            }
        }
    }
}
