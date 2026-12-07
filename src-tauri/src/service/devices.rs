//! Device discovery via `adb devices -l`.
//!
//! The UI never sees or sends raw serials: each device gets an opaque id
//! (HMAC-SHA-256 of the serial with a per-process random key). Commands from
//! the UI reference that id, and the backend resolves it against the list it
//! parsed itself. This keeps arbitrary strings from the webview away from adb.

use crate::domain::adb_parser::{
    parse_adb_version, parse_devices, AdbDevice, AdbVersion, ConnectionKind, DeviceState,
};
use crate::domain::errors::AppError;
use crate::domain::redact::mask_serial;
use crate::domain::validate::Serial;
use crate::exec::{args, ProcessRunner, Program};
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const START_SERVER_TIMEOUT: Duration = Duration::from_secs(20);

/// What the UI gets to see about a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    /// Opaque, per-session identifier used in all UI → backend calls.
    pub id: String,
    /// Human-readable name (model with underscores replaced), if known.
    pub name: Option<String>,
    pub model: Option<String>,
    /// Masked serial for recognisability (e.g. `•••D4E5`, `•••(ip)`).
    pub serial_hint: String,
    pub connection: ConnectionKind,
    pub state: DeviceState,
}

pub struct DeviceService {
    runner: Arc<dyn ProcessRunner>,
    id_key: [u8; 32],
    current: Mutex<Vec<AdbDevice>>,
}

impl DeviceService {
    pub fn new(runner: Arc<dyn ProcessRunner>) -> Result<Self, AppError> {
        let mut id_key = [0u8; 32];
        getrandom::fill(&mut id_key).map_err(|_| AppError::Internal)?;
        Ok(Self::with_key(runner, id_key))
    }

    pub fn with_key(runner: Arc<dyn ProcessRunner>, id_key: [u8; 32]) -> Self {
        Self {
            runner,
            id_key,
            current: Mutex::new(Vec::new()),
        }
    }

    /// Starts the local adb server (bound to localhost via `ADB_SERVER_SOCKET`).
    pub fn start_server(&self) -> Result<(), AppError> {
        let out = self
            .runner
            .run(Program::Adb, &args(["start-server"]), START_SERVER_TIMEOUT)?;
        if out.success {
            Ok(())
        } else {
            Err(AppError::adb_failed(&out.stderr))
        }
    }

    /// Runs `adb version` and parses it.
    pub fn adb_version(&self) -> Result<AdbVersion, AppError> {
        let out = self
            .runner
            .run(Program::Adb, &args(["version"]), LIST_TIMEOUT)?;
        if !out.success {
            return Err(AppError::adb_failed(&out.stderr));
        }
        parse_adb_version(&out.stdout)
            .ok_or_else(|| AppError::adb_failed("unparseable adb version"))
    }

    /// Lists devices, updates the internal table and returns the UI view.
    pub fn refresh(&self) -> Result<Vec<DeviceView>, AppError> {
        let out = self
            .runner
            .run(Program::Adb, &args(["devices", "-l"]), LIST_TIMEOUT)?;
        if !out.success {
            return Err(AppError::adb_failed(&out.stderr));
        }
        let devices = parse_devices(&out.stdout);
        let views = devices.iter().map(|d| self.view(d)).collect();
        let mut cur = self.current.lock().map_err(|_| AppError::Internal)?;
        *cur = devices;
        Ok(views)
    }

    /// Raw device table as last parsed (backend-internal use only).
    pub fn current(&self) -> Vec<AdbDevice> {
        self.current.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Current view without running adb.
    pub fn snapshot(&self) -> Vec<DeviceView> {
        self.current
            .lock()
            .map(|c| c.iter().map(|d| self.view(d)).collect())
            .unwrap_or_default()
    }

    /// Resolves an opaque id from the UI to the device last seen by adb.
    pub fn resolve(&self, id: &str) -> Result<AdbDevice, AppError> {
        let cur = self.current.lock().map_err(|_| AppError::Internal)?;
        cur.iter()
            .find(|d| self.id_for(&d.serial) == id)
            .cloned()
            .ok_or(AppError::UnknownDevice)
    }

    fn view(&self, d: &AdbDevice) -> DeviceView {
        DeviceView {
            id: self.id_for(&d.serial),
            name: d.model.as_ref().map(|m| m.replace('_', " ")),
            model: d.model.clone(),
            serial_hint: mask_serial(d.serial.as_str()),
            connection: d.connection,
            state: d.state,
        }
    }

    /// Opaque id for a serial (stable for the lifetime of this service).
    pub fn id_for(&self, serial: &Serial) -> String {
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.id_key) else {
            return String::new();
        };
        mac.update(serial.as_str().as_bytes());
        let tag = mac.finalize().into_bytes();
        crate::infra::binaries::hex(&tag[..12])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::fake::FakeRunner;
    use crate::exec::ExecError;

    const OUT: &str = "List of devices attached\n\
        0123456789ABCDEF device usb:1-4 product:Pong model:Phone_3 device:Pong transport_id:3\n\
        192.168.1.20:37123 unauthorized transport_id:4\n";

    fn service(fake: &Arc<FakeRunner>) -> DeviceService {
        DeviceService::with_key(fake.clone(), [7u8; 32])
    }

    #[test]
    fn refresh_lists_devices_with_opaque_ids() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(OUT));
        let svc = service(&fake);
        let views = svc.refresh().unwrap_or_default();

        assert_eq!(views.len(), 2);
        assert_eq!(views[0].name.as_deref(), Some("Phone 3"));
        assert_eq!(views[0].connection, ConnectionKind::Usb);
        assert_eq!(views[0].serial_hint, "•••CDEF");
        assert_eq!(views[1].state, DeviceState::Unauthorized);
        assert_eq!(views[1].serial_hint, "•••(ip)");

        // Ids are opaque: no serial or IP inside.
        for v in &views {
            assert_eq!(v.id.len(), 24);
            assert!(!v.id.contains("0123456789ABCDEF"));
            assert!(!v.id.contains("192.168"));
        }
        assert_eq!(
            fake.calls(),
            vec![(Program::Adb, vec!["devices".to_owned(), "-l".to_owned()])]
        );
    }

    #[test]
    fn resolve_maps_id_back_to_device() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(OUT));
        let svc = service(&fake);
        let views = svc.refresh().unwrap_or_default();
        let dev = svc.resolve(&views[1].id);
        assert_eq!(
            dev.map(|d| d.serial.as_str().to_owned()),
            Ok("192.168.1.20:37123".to_owned())
        );
        assert_eq!(svc.resolve("deadbeef"), Err(AppError::UnknownDevice));
        assert_eq!(
            svc.resolve("192.168.1.20:37123"),
            Err(AppError::UnknownDevice)
        );
    }

    #[test]
    fn ids_differ_per_key() {
        let a = Arc::new(FakeRunner::new());
        a.push(FakeRunner::ok(OUT));
        let b = Arc::new(FakeRunner::new());
        b.push(FakeRunner::ok(OUT));
        let ida = DeviceService::with_key(a, [1u8; 32])
            .refresh()
            .unwrap_or_default();
        let idb = DeviceService::with_key(b, [2u8; 32])
            .refresh()
            .unwrap_or_default();
        assert_ne!(ida[0].id, idb[0].id);
    }

    #[test]
    fn adb_error_is_scrubbed() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::fail(
            1,
            "error: cannot connect to daemon at tcp:10.1.2.3:5037",
        ));
        let err = service(&fake).refresh();
        match err {
            Err(AppError::AdbFailed { detail }) => {
                assert!(!detail.contains("10.1.2.3"), "{detail}")
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn timeout_and_spawn_errors_map_to_codes() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(Err(ExecError::Timeout));
        fake.push(Err(ExecError::Spawn(std::io::ErrorKind::NotFound)));
        let svc = service(&fake);
        assert_eq!(svc.refresh(), Err(AppError::AdbTimeout));
        assert_eq!(svc.refresh(), Err(AppError::AdbNotStartable));
    }

    #[test]
    fn failed_refresh_keeps_previous_list() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(OUT));
        fake.push(Err(ExecError::Timeout));
        let svc = service(&fake);
        let _ = svc.refresh();
        let _ = svc.refresh();
        assert_eq!(svc.snapshot().len(), 2);
    }

    #[test]
    fn adb_version_is_parsed() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(
            "Android Debug Bridge version 1.0.41\nVersion 37.0.1-15733141\n",
        ));
        let v = service(&fake).adb_version();
        assert_eq!(v.map(|v| v.platform_tools), Ok(Some((37, 0, 1))));
    }

    #[test]
    fn start_server_uses_fixed_arguments() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(""));
        assert_eq!(service(&fake).start_server(), Ok(()));
        assert_eq!(fake.calls()[0].1, vec!["start-server".to_owned()]);
    }
}
