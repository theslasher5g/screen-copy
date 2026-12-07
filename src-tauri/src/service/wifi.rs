//! Wireless debugging: pairing (TLS, SPAKE2 with the one-time code), connect,
//! disconnect and mDNS discovery. Never uses `adb tcpip`.

use crate::domain::adb_wifi::{
    parse_connect, parse_mdns_services, parse_pair, ConnectFailure, ConnectOutcome, MdnsKind,
    MdnsService, PairOutcome,
};
use crate::domain::errors::{AppError, PairFailure};
use crate::domain::redact::mask_serial;
use crate::domain::validate::{HostPort, PairingCode, Serial};
use crate::exec::{args, ProcessRunner, Program};
use crate::infra::binaries::hex;
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PAIR_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const SHORT_TIMEOUT: Duration = Duration::from_secs(5);

/// Where to (re)connect a wireless device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectTarget {
    Addr(HostPort),
    /// mDNS service name as used by adb (`adb-XXX._adb-tls-connect._tcp`).
    Mdns(Serial),
}

impl ConnectTarget {
    fn arg(&self) -> String {
        match self {
            Self::Addr(hp) => hp.to_adb(),
            Self::Mdns(s) => s.as_str().to_owned(),
        }
    }

    /// Classifies a wireless serial as reported by `adb devices`.
    pub fn from_serial(serial: &Serial) -> Option<Self> {
        let s = serial.as_str();
        if s.ends_with("._adb-tls-connect._tcp") {
            Some(Self::Mdns(serial.clone()))
        } else {
            HostPort::parse_adb(s).ok().map(Self::Addr)
        }
    }

    pub fn serial(&self) -> Serial {
        match self {
            Self::Addr(hp) => hp.serial(),
            Self::Mdns(s) => s.clone(),
        }
    }
}

/// What the app remembers about a wireless device to reconnect it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiTarget {
    pub target: ConnectTarget,
    /// mDNS instance name from pairing (`adb-<serial>-<suffix>`), if known.
    pub guid: Option<String>,
}

pub struct WifiService {
    runner: Arc<dyn ProcessRunner>,
    id_key: [u8; 32],
    discovered: Mutex<Vec<MdnsService>>,
}

/// A phone announcing wireless debugging, as shown in the UI (no address).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredView {
    pub id: String,
    pub kind: MdnsKind,
    /// Masked device serial from the mDNS name, e.g. `•••CDEF`.
    pub hint: String,
}

impl WifiService {
    pub fn new(runner: Arc<dyn ProcessRunner>, id_key: [u8; 32]) -> Self {
        Self {
            runner,
            id_key,
            discovered: Mutex::new(Vec::new()),
        }
    }

    /// Runs mDNS discovery and returns the services with opaque ids.
    pub fn discover(&self) -> Vec<DiscoveredView> {
        let services = self.mdns_services();
        let views = services
            .iter()
            .map(|s| DiscoveredView {
                id: self.discovered_id(s),
                kind: s.kind,
                hint: mask_serial(guid_device(&s.instance)),
            })
            .collect();
        if let Ok(mut d) = self.discovered.lock() {
            *d = services;
        }
        views
    }

    /// Looks up a service from the last discovery by its opaque id.
    pub fn discovered(&self, id: &str) -> Option<MdnsService> {
        self.discovered
            .lock()
            .ok()?
            .iter()
            .find(|s| self.discovered_id(s) == id)
            .cloned()
    }

    fn discovered_id(&self, s: &MdnsService) -> String {
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.id_key) else {
            return String::new();
        };
        mac.update(s.instance.as_bytes());
        mac.update(if s.kind == MdnsKind::Pairing {
            b"|p|"
        } else {
            b"|c|"
        });
        mac.update(s.target.to_adb().as_bytes());
        hex(&mac.finalize().into_bytes()[..12])
    }

    /// `adb pair HOST:PORT` with the code on stdin. Returns the mDNS guid.
    pub fn pair(&self, target: HostPort, code: &PairingCode) -> Result<Option<String>, AppError> {
        let input = code.stdin_bytes();
        let out = self.runner.run_with_stdin(
            Program::Adb,
            &args(["pair".to_owned(), target.to_adb()]),
            &input,
            PAIR_TIMEOUT,
        )?;
        match parse_pair(&format!("{}\n{}", out.stdout, out.stderr)) {
            PairOutcome::Success { guid } => Ok(guid),
            PairOutcome::WrongCode => Err(AppError::PairingFailed {
                kind: PairFailure::WrongCode,
            }),
            PairOutcome::Unreachable => Err(AppError::PairingFailed {
                kind: PairFailure::Unreachable,
            }),
            PairOutcome::Failed => Err(AppError::PairingFailed {
                kind: PairFailure::Unknown,
            }),
        }
    }

    pub fn connect(&self, target: &ConnectTarget) -> Result<(), AppError> {
        let out = self
            .runner
            .run(
                Program::Adb,
                &args(["connect".to_owned(), target.arg()]),
                CONNECT_TIMEOUT,
            )
            .map_err(|e| match e {
                crate::exec::ExecError::Timeout => AppError::ConnectFailed {
                    kind: ConnectFailure::Unreachable,
                },
                other => other.into(),
            })?;
        match parse_connect(&format!("{}\n{}", out.stdout, out.stderr)) {
            ConnectOutcome::Connected | ConnectOutcome::AlreadyConnected => Ok(()),
            ConnectOutcome::Failed(kind) => Err(AppError::ConnectFailed { kind }),
        }
    }

    /// `adb disconnect SERIAL` (wireless serials only).
    pub fn disconnect(&self, serial: &Serial) -> Result<(), AppError> {
        if ConnectTarget::from_serial(serial).is_none() {
            return Err(AppError::NotWireless);
        }
        // "no such device" is fine: the goal state is reached either way.
        let _ = self.runner.run(
            Program::Adb,
            &args(["disconnect".to_owned(), serial.as_str().to_owned()]),
            SHORT_TIMEOUT,
        )?;
        Ok(())
    }

    /// Phones currently announcing wireless debugging via mDNS.
    pub fn mdns_services(&self) -> Vec<MdnsService> {
        match self
            .runner
            .run(Program::Adb, &args(["mdns", "services"]), SHORT_TIMEOUT)
        {
            Ok(out) if out.success => parse_mdns_services(&out.stdout),
            _ => Vec::new(),
        }
    }

    /// Finds the current connect address of a paired phone via mDNS. The
    /// instance name keeps the `adb-<serial>-` prefix, while the port changes
    /// whenever wireless debugging is toggled.
    pub fn find_connect_service(&self, known: &WifiTarget) -> Option<HostPort> {
        let services = self.mdns_services();
        find_connect_in(&services, known)
    }

    /// One reconnect attempt: prefer the address announced via mDNS, fall
    /// back to the last known one. Returns the serial adb will now use.
    pub fn reconnect(&self, known: &WifiTarget) -> Result<Serial, AppError> {
        let target = match self.find_connect_service(known) {
            Some(hp) => ConnectTarget::Addr(hp),
            None => known.target.clone(),
        };
        self.connect(&target)?;
        Ok(target.serial())
    }
}

/// "adb-SERIAL-suffix" -> "SERIAL"
/// Hardware serial part of an mDNS instance name (`adb-SERIAL-suffix`).
pub fn guid_device(guid: &str) -> &str {
    let rest = guid.strip_prefix("adb-").unwrap_or(guid);
    rest.rfind('-').map_or(rest, |i| &rest[..i])
}

fn guid_prefix(guid: &str) -> &str {
    // "adb-SERIAL-suffix" -> "adb-SERIAL-"
    match guid.rfind('-') {
        Some(i) if i > 4 => &guid[..=i],
        _ => guid,
    }
}

pub fn find_connect_in(services: &[MdnsService], known: &WifiTarget) -> Option<HostPort> {
    let connect = services.iter().filter(|s| s.kind == MdnsKind::Connect);
    if let Some(guid) = &known.guid {
        let prefix = guid_prefix(guid);
        if let Some(s) = connect.clone().find(|s| s.instance.starts_with(prefix)) {
            return Some(s.target);
        }
    }
    if let ConnectTarget::Addr(hp) = &known.target {
        if let Some(s) = connect.clone().find(|s| s.target.ip == hp.ip) {
            return Some(s.target);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::fake::FakeRunner;

    fn hp(s: &str) -> HostPort {
        HostPort::parse_adb(s).unwrap_or_else(|_| unreachable!())
    }

    fn code() -> PairingCode {
        PairingCode::parse("123456").unwrap_or_else(|_| unreachable!())
    }

    #[test]
    fn pair_sends_code_on_stdin_not_in_args() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(
            "Enter pairing code: Successfully paired to 192.168.1.20:37123 [guid=adb-ABC123-xyz]\n",
        ));
        let wifi = WifiService::new(fake.clone(), [9; 32]);
        let guid = wifi.pair(hp("192.168.1.20:37123"), &code());
        assert_eq!(guid, Ok(Some("adb-ABC123-xyz".into())));
        let calls = fake.calls();
        assert_eq!(calls[0].1, vec!["pair", "192.168.1.20:37123"]);
        assert!(calls
            .iter()
            .all(|(_, a)| a.iter().all(|x| !x.contains("123456"))));
        assert_eq!(fake.stdin_inputs(), vec![b"123456\n".to_vec()]);
    }

    #[test]
    fn pair_failures_map_to_kinds() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(
            "Failed: Wrong password or connection was dropped.",
        ));
        fake.push(FakeRunner::fail(
            1,
            "error: protocol fault (couldn't read status message)",
        ));
        let wifi = WifiService::new(fake, [9; 32]);
        assert_eq!(
            wifi.pair(hp("192.168.1.20:37123"), &code()),
            Err(AppError::PairingFailed {
                kind: PairFailure::WrongCode
            })
        );
        assert_eq!(
            wifi.pair(hp("192.168.1.20:37123"), &code()),
            Err(AppError::PairingFailed {
                kind: PairFailure::Unreachable
            })
        );
    }

    #[test]
    fn connect_parses_text_not_exit_code() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(
            "failed to connect to '192.168.1.20:41234': Connection refused",
        ));
        fake.push(FakeRunner::ok("connected to 192.168.1.20:41234"));
        let wifi = WifiService::new(fake.clone(), [9; 32]);
        let t = ConnectTarget::Addr(hp("192.168.1.20:41234"));
        assert_eq!(
            wifi.connect(&t),
            Err(AppError::ConnectFailed {
                kind: ConnectFailure::Refused
            })
        );
        assert_eq!(wifi.connect(&t), Ok(()));
        assert_eq!(fake.calls()[1].1, vec!["connect", "192.168.1.20:41234"]);
    }

    #[test]
    fn connect_timeout_is_unreachable() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(Err(crate::exec::ExecError::Timeout));
        let wifi = WifiService::new(fake, [9; 32]);
        assert_eq!(
            wifi.connect(&ConnectTarget::Addr(hp("192.168.1.20:41234"))),
            Err(AppError::ConnectFailed {
                kind: ConnectFailure::Unreachable
            })
        );
    }

    #[test]
    fn disconnect_only_for_wireless() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok("disconnected 192.168.1.20:41234"));
        let wifi = WifiService::new(fake.clone(), [9; 32]);
        let usb = Serial::parse("ABC123").unwrap_or_else(|_| unreachable!());
        assert_eq!(wifi.disconnect(&usb), Err(AppError::NotWireless));
        assert_eq!(wifi.disconnect(&hp("192.168.1.20:41234").serial()), Ok(()));
        assert_eq!(fake.calls().len(), 1);
    }

    const MDNS: &str = "List of discovered mdns services\n\
        adb-ABC123-newsuffix\t_adb-tls-connect._tcp\t192.168.1.20:45555\n\
        adb-OTHER-zzz\t_adb-tls-connect._tcp\t192.168.1.30:40000\n";

    #[test]
    fn reconnect_follows_changed_port_via_guid() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(MDNS));
        fake.push(FakeRunner::ok("connected to 192.168.1.20:45555"));
        let wifi = WifiService::new(fake.clone(), [9; 32]);
        let known = WifiTarget {
            target: ConnectTarget::Addr(hp("192.168.1.20:41234")),
            guid: Some("adb-ABC123-oldsuffix".into()),
        };
        let serial = wifi.reconnect(&known);
        assert_eq!(
            serial.map(|s| s.as_str().to_owned()),
            Ok("192.168.1.20:45555".into())
        );
        assert_eq!(fake.calls()[1].1, vec!["connect", "192.168.1.20:45555"]);
    }

    #[test]
    fn reconnect_falls_back_to_same_ip_then_last_address() {
        let known = WifiTarget {
            target: ConnectTarget::Addr(hp("192.168.1.30:41000")),
            guid: None,
        };
        let services = parse_mdns_services(MDNS);
        assert_eq!(
            find_connect_in(&services, &known),
            Some(hp("192.168.1.30:40000"))
        );

        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok("List of discovered mdns services\n"));
        fake.push(FakeRunner::ok("connected to 192.168.1.30:41000"));
        let wifi = WifiService::new(fake.clone(), [9; 32]);
        assert!(wifi.reconnect(&known).is_ok());
        assert_eq!(fake.calls()[1].1, vec!["connect", "192.168.1.30:41000"]);
    }

    #[test]
    fn classifies_wireless_serials() {
        let mdns =
            Serial::parse("adb-ABC-x._adb-tls-connect._tcp").unwrap_or_else(|_| unreachable!());
        assert!(matches!(
            ConnectTarget::from_serial(&mdns),
            Some(ConnectTarget::Mdns(_))
        ));
        let usb = Serial::parse("ABC123").unwrap_or_else(|_| unreachable!());
        assert_eq!(ConnectTarget::from_serial(&usb), None);
    }

    #[test]
    fn discovery_hides_addresses_and_resolves_ids() {
        let fake = Arc::new(FakeRunner::new());
        fake.push(FakeRunner::ok(MDNS));
        let wifi = WifiService::new(fake, [9; 32]);
        let views = wifi.discover();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].hint, "•••C123");
        let json = serde_json::to_string(&views).unwrap_or_default();
        assert!(!json.contains("192.168") && !json.contains("ABC123"));
        let svc = wifi.discovered(&views[0].id).map(|s| s.target.to_adb());
        assert_eq!(svc.as_deref(), Some("192.168.1.20:45555"));
        assert_eq!(wifi.discovered("0123"), None);
    }
}
