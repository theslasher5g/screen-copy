//! Mirroring sessions: starting/stopping scrcpy per device, supervising the
//! processes and driving the connection state machine.

use crate::domain::adb_parser::{AdbDevice, ConnectionKind, DeviceState};
use crate::domain::connection_fsm::{transition, ConnEvent, ConnState};
use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::{build_args, window_title, MirrorOptions};
use crate::domain::scrcpy_output::{classify_exit, MirrorEnd};
use crate::domain::validate::Serial;
use crate::exec::{ChildProcess, ProcessRunner, Program};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Grace period for scrcpy to shut down cleanly (restores the phone's screen).
pub const STOP_GRACE: Duration = Duration::from_secs(3);

struct Session {
    child: Box<dyn ChildProcess>,
    #[allow(dead_code)] // used for the session time limit (step f)
    started: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorEvent {
    pub serial: Serial,
    pub end: MirrorEnd,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<Serial, Session>,
    states: HashMap<Serial, ConnState>,
}

pub struct MirrorService {
    runner: Arc<dyn ProcessRunner>,
    inner: Mutex<Inner>,
}

impl MirrorService {
    pub fn new(runner: Arc<dyn ProcessRunner>) -> Self {
        Self {
            runner,
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Inner>, AppError> {
        self.inner.lock().map_err(|_| AppError::Internal)
    }

    /// Starts scrcpy for a device that adb reports as connected.
    pub fn start(&self, device: &AdbDevice, opts: &MirrorOptions) -> Result<(), AppError> {
        opts.validate().map_err(|e| AppError::InvalidInput {
            field: e.field.to_owned(),
        })?;
        if device.state != DeviceState::Connected {
            return Err(AppError::DeviceNotReady);
        }
        let mut inner = self.lock()?;
        if inner.sessions.contains_key(&device.serial) {
            return Err(AppError::MirrorAlreadyRunning);
        }
        let current = inner
            .states
            .get(&device.serial)
            .copied()
            .unwrap_or(ConnState::Connected);
        let next =
            transition(current, ConnEvent::MirrorStart).map_err(|_| AppError::DeviceNotReady)?;

        let title = window_title(device.model.as_deref());
        let args = build_args(&device.serial, opts, &title);
        let child = self
            .runner
            .spawn(Program::Scrcpy, &args)
            .map_err(|_| AppError::ScrcpyNotStartable)?;

        inner.states.insert(device.serial.clone(), next);
        inner.sessions.insert(
            device.serial.clone(),
            Session {
                child,
                started: Instant::now(),
            },
        );
        Ok(())
    }

    /// Stops the session for a device (clean shutdown, then kill).
    pub fn stop(&self, serial: &Serial) -> Result<MirrorEvent, AppError> {
        // Take the session out first so the lock is not held while waiting.
        let mut session = {
            let mut inner = self.lock()?;
            inner
                .sessions
                .remove(serial)
                .ok_or(AppError::MirrorNotRunning)?
        };
        session.child.terminate(STOP_GRACE);
        self.apply(serial, ConnEvent::MirrorEnded);
        Ok(MirrorEvent {
            serial: serial.clone(),
            end: MirrorEnd::Stopped,
        })
    }

    /// Stops all sessions (app exit).
    pub fn stop_all(&self) {
        let sessions: Vec<(Serial, Session)> = match self.inner.lock() {
            Ok(mut inner) => inner.sessions.drain().collect(),
            Err(_) => return,
        };
        for (serial, mut s) in sessions {
            s.child.terminate(STOP_GRACE);
            self.apply(&serial, ConnEvent::MirrorEnded);
        }
    }

    /// Checks all running sessions; returns one event per process that ended.
    pub fn poll(&self) -> Vec<MirrorEvent> {
        let mut ended = Vec::new();
        let Ok(mut inner) = self.inner.lock() else {
            return ended;
        };
        let mut finished: Vec<(Serial, MirrorEnd)> = Vec::new();
        for (serial, session) in &mut inner.sessions {
            match session.child.try_wait() {
                Ok(Some(info)) => {
                    let end = classify_exit(info.code, &session.child.output_tail());
                    finished.push((serial.clone(), end));
                }
                Ok(None) => {}
                Err(_) => finished.push((
                    serial.clone(),
                    classify_exit(None, &session.child.output_tail()),
                )),
            }
        }
        for (serial, end) in finished {
            inner.sessions.remove(&serial);
            let event = match end {
                MirrorEnd::Failed { .. } => ConnEvent::MirrorFailed,
                _ => ConnEvent::MirrorEnded,
            };
            Self::apply_locked(&mut inner, &serial, event);
            ended.push(MirrorEvent { serial, end });
        }
        ended
    }

    /// Feeds the latest adb device list into the state machines.
    pub fn on_devices(&self, devices: &[AdbDevice]) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        for d in devices {
            let event = match d.state {
                DeviceState::Connected => ConnEvent::DeviceReady,
                DeviceState::Unauthorized => ConnEvent::DeviceUnauthorized,
                _ => continue,
            };
            let current = inner
                .states
                .get(&d.serial)
                .copied()
                .unwrap_or(ConnState::Disconnected);
            if let Ok(next) = transition(current, event) {
                inner.states.insert(d.serial.clone(), next);
            }
        }
        let gone: Vec<Serial> = inner
            .states
            .keys()
            .filter(|s| !devices.iter().any(|d| &d.serial == *s))
            .cloned()
            .collect();
        for serial in gone {
            let wireless = matches!(classify_kind(&serial), ConnectionKind::Wifi);
            Self::apply_locked(&mut inner, &serial, ConnEvent::DeviceLost { wireless });
            // Plain USB devices that disappeared are forgotten entirely.
            if inner.states.get(&serial) == Some(&ConnState::Disconnected) {
                inner.states.remove(&serial);
            }
        }
    }

    /// Current state per device known to the service.
    pub fn states(&self) -> Vec<(Serial, ConnState)> {
        self.inner
            .lock()
            .map(|i| i.states.iter().map(|(s, st)| (s.clone(), *st)).collect())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn is_running(&self, serial: &Serial) -> bool {
        self.inner
            .lock()
            .map(|i| i.sessions.contains_key(serial))
            .unwrap_or(false)
    }

    fn apply(&self, serial: &Serial, event: ConnEvent) {
        if let Ok(mut inner) = self.inner.lock() {
            Self::apply_locked(&mut inner, serial, event);
        }
    }

    fn apply_locked(inner: &mut Inner, serial: &Serial, event: ConnEvent) {
        let current = inner
            .states
            .get(serial)
            .copied()
            .unwrap_or(ConnState::Disconnected);
        // Invalid transitions are ignored here: the device list and process
        // events can race, and the state machine is the single source of truth.
        if let Ok(next) = transition(current, event) {
            inner.states.insert(serial.clone(), next);
        }
    }
}

fn classify_kind(serial: &Serial) -> ConnectionKind {
    let s = serial.as_str();
    if s.contains("._adb-tls-connect.")
        || s.rsplit_once(':')
            .is_some_and(|(_, p)| p.bytes().all(|b| b.is_ascii_digit()))
    {
        ConnectionKind::Wifi
    } else {
        ConnectionKind::Usb
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::scrcpy_output::FailureKind;
    use crate::exec::fake::FakeRunner;
    use crate::exec::ExecError;

    fn dev(serial: &str, state: DeviceState) -> AdbDevice {
        AdbDevice {
            serial: Serial::parse(serial).unwrap_or_else(|_| unreachable!()),
            state,
            connection: ConnectionKind::Usb,
            model: Some("A065".into()),
            product: None,
            device: None,
            transport_id: None,
        }
    }

    fn state_of(svc: &MirrorService, serial: &str) -> Option<ConnState> {
        svc.states()
            .into_iter()
            .find(|(s, _)| s.as_str() == serial)
            .map(|(_, st)| st)
    }

    #[test]
    fn start_spawns_scrcpy_with_built_args() {
        let fake = Arc::new(FakeRunner::new());
        let _ctl = fake.push_child();
        let svc = MirrorService::new(fake.clone());
        let d = dev("ABC", DeviceState::Connected);
        assert_eq!(svc.start(&d, &MirrorOptions::default()), Ok(()));
        let calls = fake.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, Program::Scrcpy);
        assert_eq!(calls[0].1[0], "--serial=ABC");
        assert!(calls[0]
            .1
            .contains(&"--window-title=Screen Copy · A065".to_owned()));
        assert_eq!(state_of(&svc, "ABC"), Some(ConnState::Mirroring));
        assert!(svc.is_running(&d.serial));
    }

    #[test]
    fn rejects_double_start_and_unready_devices() {
        let fake = Arc::new(FakeRunner::new());
        let _ctl = fake.push_child();
        let svc = MirrorService::new(fake.clone());
        let d = dev("ABC", DeviceState::Connected);
        let _ = svc.start(&d, &MirrorOptions::default());
        assert_eq!(
            svc.start(&d, &MirrorOptions::default()),
            Err(AppError::MirrorAlreadyRunning)
        );
        let u = dev("XYZ", DeviceState::Unauthorized);
        assert_eq!(
            svc.start(&u, &MirrorOptions::default()),
            Err(AppError::DeviceNotReady)
        );
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn rejects_invalid_options_before_spawning() {
        let fake = Arc::new(FakeRunner::new());
        let svc = MirrorService::new(fake.clone());
        let opts = MirrorOptions {
            video_bit_rate_kbps: 1,
            ..MirrorOptions::default()
        };
        assert_eq!(
            svc.start(&dev("ABC", DeviceState::Connected), &opts),
            Err(AppError::InvalidInput {
                field: "videoBitRateKbps".into()
            })
        );
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn spawn_failure_keeps_state() {
        let fake = Arc::new(FakeRunner::new());
        fake.push_spawn_error(ExecError::Spawn(std::io::ErrorKind::NotFound));
        let svc = MirrorService::new(fake);
        let d = dev("ABC", DeviceState::Connected);
        assert_eq!(
            svc.start(&d, &MirrorOptions::default()),
            Err(AppError::ScrcpyNotStartable)
        );
        assert!(!svc.is_running(&d.serial));
        assert_ne!(state_of(&svc, "ABC"), Some(ConnState::Mirroring));
    }

    #[test]
    fn stop_terminates_child_and_returns_to_connected() {
        let fake = Arc::new(FakeRunner::new());
        let ctl = fake.push_child();
        let svc = MirrorService::new(fake);
        let d = dev("ABC", DeviceState::Connected);
        let _ = svc.start(&d, &MirrorOptions::default());
        let ev = svc.stop(&d.serial);
        assert_eq!(ev.map(|e| e.end), Ok(MirrorEnd::Stopped));
        assert!(ctl.was_terminated());
        assert!(ctl.was_dropped(), "child handle must be released");
        assert_eq!(state_of(&svc, "ABC"), Some(ConnState::Connected));
        assert_eq!(svc.stop(&d.serial), Err(AppError::MirrorNotRunning));
    }

    #[test]
    fn poll_reports_window_closed_and_failures() {
        let fake = Arc::new(FakeRunner::new());
        let a = fake.push_child();
        let b = fake.push_child();
        let svc = MirrorService::new(fake);
        let da = dev("AAA", DeviceState::Connected);
        let db = dev("BBB", DeviceState::Connected);
        let _ = svc.start(&da, &MirrorOptions::default());
        let _ = svc.start(&db, &MirrorOptions::default());
        assert!(svc.poll().is_empty());

        a.exit(0, "INFO: bye");
        b.exit(1, "ERROR: Could not create UHID keyboard");
        let mut events = svc.poll();
        events.sort_by(|x, y| x.serial.as_str().cmp(y.serial.as_str()));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].end, MirrorEnd::WindowClosed);
        assert!(matches!(
            events[1].end,
            MirrorEnd::Failed {
                kind: FailureKind::UhidUnsupported,
                ..
            }
        ));
        assert_eq!(state_of(&svc, "AAA"), Some(ConnState::Connected));
        assert!(matches!(
            state_of(&svc, "BBB"),
            Some(ConnState::Error { .. })
        ));
        assert!(svc.poll().is_empty(), "events are reported once");
    }

    #[test]
    fn stop_all_terminates_everything() {
        let fake = Arc::new(FakeRunner::new());
        let a = fake.push_child();
        let b = fake.push_child();
        let svc = MirrorService::new(fake);
        let _ = svc.start(
            &dev("AAA", DeviceState::Connected),
            &MirrorOptions::default(),
        );
        let _ = svc.start(
            &dev("BBB", DeviceState::Connected),
            &MirrorOptions::default(),
        );
        svc.stop_all();
        assert!(a.was_terminated() && b.was_terminated());
        assert!(svc.poll().is_empty());
    }

    #[test]
    fn device_list_drives_state_machine() {
        let fake = Arc::new(FakeRunner::new());
        let svc = MirrorService::new(fake);
        svc.on_devices(&[dev("USB1", DeviceState::Connected)]);
        assert_eq!(state_of(&svc, "USB1"), Some(ConnState::Connected));

        // USB device unplugged: forgotten.
        svc.on_devices(&[]);
        assert_eq!(state_of(&svc, "USB1"), None);

        // Wi-Fi device lost: reconnecting.
        svc.on_devices(&[dev("192.168.1.20:37000", DeviceState::Connected)]);
        svc.on_devices(&[]);
        assert_eq!(
            state_of(&svc, "192.168.1.20:37000"),
            Some(ConnState::Reconnecting { attempt: 1 })
        );
        svc.on_devices(&[dev("192.168.1.20:37000", DeviceState::Connected)]);
        assert_eq!(
            state_of(&svc, "192.168.1.20:37000"),
            Some(ConnState::Connected)
        );
    }
}
