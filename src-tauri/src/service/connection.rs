//! Connection sessions per device: the connection state machine, scrcpy
//! processes (start/stop/supervision) and automatic Wi-Fi reconnects with
//! exponential backoff (max. 5 attempts).

use crate::domain::adb_parser::{AdbDevice, ConnectionKind, DeviceState};
use crate::domain::backoff::reconnect_delay;
use crate::domain::connection_fsm::{transition, ConnEvent, ConnState};
use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::{build_args, window_title, MirrorOptions};
use crate::domain::scrcpy_output::{classify_exit, MirrorEnd};
use crate::domain::validate::Serial;
use crate::exec::{ChildProcess, ProcessRunner, Program};
use crate::service::wifi::{ConnectTarget, WifiTarget};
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
    /// Wireless devices connected through this app (for reconnect and for
    /// disconnecting them on exit).
    targets: HashMap<Serial, WifiTarget>,
    /// Next reconnect attempt per device in `Reconnecting`.
    due: HashMap<Serial, Instant>,
}

/// A reconnect attempt that is due now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReconnect {
    pub serial: Serial,
    pub target: WifiTarget,
    pub attempt: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconnectNotice {
    Reconnected {
        serial: Serial,
    },
    /// Gave up after the maximum number of attempts.
    Exhausted {
        serial: Serial,
    },
    Retrying {
        serial: Serial,
        next_attempt: u8,
    },
}

pub struct ConnectionService {
    runner: Arc<dyn ProcessRunner>,
    inner: Mutex<Inner>,
}

impl ConnectionService {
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
            let wireless = matches!(classify_kind(&d.serial), ConnectionKind::Wifi);
            let event = match d.state {
                DeviceState::Connected => ConnEvent::DeviceReady,
                DeviceState::Unauthorized => ConnEvent::DeviceUnauthorized,
                // A Wi-Fi device that went offline is treated as lost.
                DeviceState::Offline if wireless && inner.states.contains_key(&d.serial) => {
                    ConnEvent::DeviceLost { wireless }
                }
                _ => continue,
            };
            Self::apply_locked(&mut inner, &d.serial, event);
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
            // Devices that are gone and not being reconnected are forgotten.
            if matches!(
                inner.states.get(&serial),
                Some(ConnState::Disconnected | ConnState::Error { .. } | ConnState::Searching)
            ) {
                inner.states.remove(&serial);
                inner.targets.remove(&serial);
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

    fn apply_locked(inner: &mut Inner, serial: &Serial, event: ConnEvent) -> Option<ConnState> {
        let current = inner
            .states
            .get(serial)
            .copied()
            .unwrap_or(ConnState::Disconnected);
        // Invalid transitions are ignored here: the device list and process
        // events can race, and the state machine is the single source of truth.
        let next = transition(current, event).ok()?;
        inner.states.insert(serial.clone(), next);
        match next {
            ConnState::Reconnecting { attempt } => {
                if current != next {
                    inner
                        .due
                        .insert(serial.clone(), Instant::now() + reconnect_delay(attempt));
                }
            }
            _ => {
                inner.due.remove(serial);
            }
        }
        Some(next)
    }

    // ----- Wi-Fi connect / disconnect / reconnect -------------------------

    /// Marks the start of a manual connect (`Searching`).
    pub fn begin_connect(&self, serial: &Serial) {
        if let Ok(mut inner) = self.inner.lock() {
            if matches!(
                inner.states.get(serial),
                None | Some(ConnState::Disconnected | ConnState::Error { .. })
            ) {
                Self::apply_locked(&mut inner, serial, ConnEvent::StartSearch);
            }
        }
    }

    /// Result of a manual connect.
    pub fn finish_connect(&self, target: &WifiTarget, ok: bool) {
        let serial = target.target.serial();
        if let Ok(mut inner) = self.inner.lock() {
            if ok {
                Self::apply_locked(&mut inner, &serial, ConnEvent::DeviceReady);
                inner.targets.insert(serial, target.clone());
            } else {
                Self::apply_locked(&mut inner, &serial, ConnEvent::SearchTimeout);
            }
        }
    }

    /// Pairing runs through the `Pairing` state under a temporary key; the
    /// connect that follows uses the real serial.
    pub fn begin_pairing(&self, key: &Serial) {
        if let Ok(mut inner) = self.inner.lock() {
            Self::apply_locked(&mut inner, key, ConnEvent::PairStart);
        }
    }

    pub fn finish_pairing(&self, key: &Serial, ok: bool) -> Option<ConnState> {
        let mut inner = self.inner.lock().ok()?;
        let event = if ok {
            ConnEvent::PairOk
        } else {
            ConnEvent::PairFailed
        };
        let result = Self::apply_locked(&mut inner, key, event);
        inner.states.remove(key);
        result
    }

    /// User-initiated disconnect: stops mirroring, no automatic reconnect.
    pub fn disconnect(&self, serial: &Serial) {
        // Not mirroring is fine: nothing to stop.
        let _ = self.stop(serial);
        if let Ok(mut inner) = self.inner.lock() {
            Self::apply_locked(&mut inner, serial, ConnEvent::Disconnect);
            inner.targets.remove(serial);
            inner.due.remove(serial);
            inner.states.remove(serial);
        }
    }

    /// Wireless devices this app connected (to disconnect them on exit).
    pub fn wifi_serials(&self) -> Vec<Serial> {
        self.inner
            .lock()
            .map(|i| i.targets.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn target_of(&self, serial: &Serial) -> Option<WifiTarget> {
        self.inner.lock().ok()?.targets.get(serial).cloned()
    }

    /// Reconnect attempts whose backoff delay has elapsed.
    pub fn due_reconnects(&self, now: Instant) -> Vec<DueReconnect> {
        let Ok(mut inner) = self.inner.lock() else {
            return Vec::new();
        };
        let due: Vec<Serial> = inner
            .due
            .iter()
            .filter(|(_, t)| **t <= now)
            .map(|(s, _)| s.clone())
            .collect();
        let mut out = Vec::new();
        for serial in due {
            // Taken out so it is not attempted twice concurrently.
            inner.due.remove(&serial);
            let Some(ConnState::Reconnecting { attempt }) = inner.states.get(&serial).copied()
            else {
                continue;
            };
            let target = inner.targets.get(&serial).cloned().or_else(|| {
                ConnectTarget::from_serial(&serial).map(|target| WifiTarget { target, guid: None })
            });
            if let Some(target) = target {
                out.push(DueReconnect {
                    serial,
                    target,
                    attempt,
                });
            }
        }
        out
    }

    /// Applies the result of a reconnect attempt.
    pub fn reconnect_result(
        &self,
        due: &DueReconnect,
        result: Result<Serial, AppError>,
    ) -> Option<ReconnectNotice> {
        let mut inner = self.inner.lock().ok()?;
        // The user may have disconnected meanwhile.
        if !matches!(
            inner.states.get(&due.serial),
            Some(ConnState::Reconnecting { .. })
        ) {
            return None;
        }
        match result {
            Ok(new_serial) => {
                let mut target = due.target.clone();
                inner.due.remove(&due.serial);
                if new_serial != due.serial {
                    // Port changed: continue under the new serial.
                    inner.states.remove(&due.serial);
                    inner.targets.remove(&due.serial);
                    if let Some(t) = ConnectTarget::from_serial(&new_serial) {
                        target.target = t;
                    }
                }
                inner
                    .states
                    .insert(new_serial.clone(), ConnState::Connected);
                inner.targets.insert(new_serial.clone(), target);
                Some(ReconnectNotice::Reconnected { serial: new_serial })
            }
            Err(_) => {
                match Self::apply_locked(&mut inner, &due.serial, ConnEvent::ReconnectFailed)? {
                    ConnState::Error { .. } => {
                        inner.targets.remove(&due.serial);
                        Some(ReconnectNotice::Exhausted {
                            serial: due.serial.clone(),
                        })
                    }
                    ConnState::Reconnecting { attempt } => Some(ReconnectNotice::Retrying {
                        serial: due.serial.clone(),
                        next_attempt: attempt,
                    }),
                    _ => None,
                }
            }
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

    fn state_of(svc: &ConnectionService, serial: &str) -> Option<ConnState> {
        svc.states()
            .into_iter()
            .find(|(s, _)| s.as_str() == serial)
            .map(|(_, st)| st)
    }

    #[test]
    fn start_spawns_scrcpy_with_built_args() {
        let fake = Arc::new(FakeRunner::new());
        let _ctl = fake.push_child();
        let svc = ConnectionService::new(fake.clone());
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
        let svc = ConnectionService::new(fake.clone());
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
        let svc = ConnectionService::new(fake.clone());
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
        let svc = ConnectionService::new(fake);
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
        let svc = ConnectionService::new(fake);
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
        let svc = ConnectionService::new(fake);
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
        let svc = ConnectionService::new(fake);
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
        let svc = ConnectionService::new(fake);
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

    fn wifi_target(addr: &str) -> WifiTarget {
        WifiTarget {
            target: ConnectTarget::Addr(
                crate::domain::validate::HostPort::parse_adb(addr)
                    .unwrap_or_else(|_| unreachable!()),
            ),
            guid: None,
        }
    }

    fn lose_wifi(svc: &ConnectionService, addr: &str) -> WifiTarget {
        let t = wifi_target(addr);
        svc.begin_connect(&t.target.serial());
        svc.finish_connect(&t, true);
        svc.on_devices(&[]);
        t
    }

    #[test]
    fn manual_connect_runs_through_searching() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        let t = wifi_target("192.168.1.20:41000");
        svc.begin_connect(&t.target.serial());
        assert_eq!(
            state_of(&svc, "192.168.1.20:41000"),
            Some(ConnState::Searching)
        );
        svc.finish_connect(&t, false);
        assert!(matches!(
            state_of(&svc, "192.168.1.20:41000"),
            Some(ConnState::Error { .. })
        ));
        svc.begin_connect(&t.target.serial());
        svc.finish_connect(&t, true);
        assert_eq!(
            state_of(&svc, "192.168.1.20:41000"),
            Some(ConnState::Connected)
        );
        assert_eq!(svc.wifi_serials().len(), 1);
    }

    #[test]
    fn pairing_states() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        let key = Serial::parse("192.168.1.20:37000").unwrap_or_else(|_| unreachable!());
        svc.begin_pairing(&key);
        assert_eq!(
            state_of(&svc, "192.168.1.20:37000"),
            Some(ConnState::Pairing)
        );
        assert_eq!(svc.finish_pairing(&key, true), Some(ConnState::Searching));
        assert_eq!(
            state_of(&svc, "192.168.1.20:37000"),
            None,
            "temporary key removed"
        );
        svc.begin_pairing(&key);
        assert!(matches!(
            svc.finish_pairing(&key, false),
            Some(ConnState::Error { .. })
        ));
    }

    #[test]
    fn lost_wifi_device_is_reconnected_with_backoff() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        lose_wifi(&svc, "192.168.1.20:41000");
        assert_eq!(
            state_of(&svc, "192.168.1.20:41000"),
            Some(ConnState::Reconnecting { attempt: 1 })
        );
        // Not due before the 1 s backoff…
        assert!(svc.due_reconnects(Instant::now()).is_empty());
        // …but due afterwards, exactly once.
        let later = Instant::now() + Duration::from_millis(1100);
        let due = svc.due_reconnects(later);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].attempt, 1);
        assert!(svc.due_reconnects(later).is_empty());
    }

    #[test]
    fn reconnect_gives_up_after_five_attempts() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        lose_wifi(&svc, "192.168.1.20:41000");
        let far = Instant::now() + Duration::from_secs(60);
        let mut notices = Vec::new();
        for _ in 0..5 {
            let due = svc.due_reconnects(far);
            assert_eq!(due.len(), 1);
            notices.push(svc.reconnect_result(&due[0], Err(AppError::AdbTimeout)));
        }
        assert_eq!(
            notices[0],
            Some(ReconnectNotice::Retrying {
                serial: Serial::parse("192.168.1.20:41000").unwrap_or_else(|_| unreachable!()),
                next_attempt: 2
            })
        );
        assert!(matches!(
            notices[4],
            Some(ReconnectNotice::Exhausted { .. })
        ));
        assert!(
            svc.due_reconnects(far).is_empty(),
            "no attempt after giving up"
        );
        assert!(svc.wifi_serials().is_empty());
    }

    #[test]
    fn reconnect_success_with_new_port_moves_state() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        lose_wifi(&svc, "192.168.1.20:41000");
        let due = svc.due_reconnects(Instant::now() + Duration::from_secs(2));
        let new = Serial::parse("192.168.1.20:45000").unwrap_or_else(|_| unreachable!());
        let n = svc.reconnect_result(&due[0], Ok(new.clone()));
        assert_eq!(n, Some(ReconnectNotice::Reconnected { serial: new }));
        assert_eq!(state_of(&svc, "192.168.1.20:41000"), None);
        assert_eq!(
            state_of(&svc, "192.168.1.20:45000"),
            Some(ConnState::Connected)
        );
    }

    #[test]
    fn user_disconnect_prevents_reconnect() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        let t = lose_wifi(&svc, "192.168.1.20:41000");
        svc.disconnect(&t.target.serial());
        assert!(svc
            .due_reconnects(Instant::now() + Duration::from_secs(60))
            .is_empty());
        assert_eq!(state_of(&svc, "192.168.1.20:41000"), None);
    }

    #[test]
    fn offline_wifi_device_counts_as_lost() {
        let svc = ConnectionService::new(Arc::new(FakeRunner::new()));
        let t = wifi_target("192.168.1.20:41000");
        svc.begin_connect(&t.target.serial());
        svc.finish_connect(&t, true);
        svc.on_devices(&[dev("192.168.1.20:41000", DeviceState::Offline)]);
        assert_eq!(
            state_of(&svc, "192.168.1.20:41000"),
            Some(ConnState::Reconnecting { attempt: 1 })
        );
    }
}
