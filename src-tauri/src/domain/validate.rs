//! Strict input validation via newtypes. A value of these types can only be
//! constructed through the validating constructor, so every function taking a
//! `Serial` can rely on it being safe to pass to adb as a single argument.

use serde::Serialize;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use zeroize::Zeroizing;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("invalid device serial")]
    Serial,
    #[error("invalid IP address")]
    Ip,
    #[error("IP address is not in a private/local network")]
    IpNotPrivate,
    #[error("invalid port")]
    Port,
    #[error("invalid pairing code")]
    PairingCode,
}

impl ValidationError {
    /// Field name for UI error mapping.
    pub fn field(&self) -> &'static str {
        match self {
            Self::Serial => "serial",
            Self::Ip | Self::IpNotPrivate => "ip",
            Self::Port => "port",
            Self::PairingCode => "pairingCode",
        }
    }
}

/// IP address of a phone on the local network.
///
/// Only private / link-local ranges are accepted (RFC 1918, RFC 6598 CGNAT as
/// used by some hotspots, IPv4 link-local, IPv6 ULA `fc00::/7` and link-local
/// `fe80::/10`). Wireless debugging is meant for the local network; refusing
/// public, loopback, multicast and unspecified addresses means the app can
/// never be used to open an adb connection across the internet.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct HostIp(IpAddr);

impl HostIp {
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        let raw = raw.trim();
        if raw.is_empty() || raw.len() > 45 {
            return Err(ValidationError::Ip);
        }
        // Accept "[v6]" as typed from an "IP address & Port" screen.
        let inner = raw
            .strip_prefix('[')
            .and_then(|r| r.strip_suffix(']'))
            .unwrap_or(raw);
        // Zone ids (fe80::1%wlan0) are not accepted: they are host-specific.
        let ip: IpAddr = inner.parse().map_err(|_| ValidationError::Ip)?;
        if is_local_network(&ip) {
            Ok(Self(ip))
        } else {
            Err(ValidationError::IpNotPrivate)
        }
    }
}

fn is_local_network(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_local_v4(*v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local_v4(v4),
            None => is_local_v6(v6),
        },
    }
}

fn is_local_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    let cgnat = o[0] == 100 && (64..=127).contains(&o[1]);
    (ip.is_private() || ip.is_link_local() || cgnat) && !ip.is_broadcast()
}

fn is_local_v6(ip: &Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    let ula = (first & 0xfe00) == 0xfc00;
    let link_local = (first & 0xffc0) == 0xfe80;
    ula || link_local
}

impl fmt::Debug for HostIp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostIp(•••)")
    }
}

/// TCP port of wireless debugging (unprivileged range).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Port(u16);

impl Port {
    pub fn new(p: u16) -> Result<Self, ValidationError> {
        if p >= 1024 {
            Ok(Self(p))
        } else {
            Err(ValidationError::Port)
        }
    }
}

/// `ip:port` target for `adb pair` / `adb connect`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct HostPort {
    pub ip: HostIp,
    pub port: Port,
}

impl HostPort {
    /// The adb notation: `1.2.3.4:5555` or `[fe80::1]:5555`.
    pub fn to_adb(self) -> String {
        match self.ip.0 {
            IpAddr::V4(v4) => format!("{v4}:{}", self.port.0),
            IpAddr::V6(v6) => format!("[{v6}]:{}", self.port.0),
        }
    }

    /// Parses `ip:port` as printed by adb (e.g. in `adb mdns services`).
    pub fn parse_adb(raw: &str) -> Result<Self, ValidationError> {
        let (host, port) = raw.rsplit_once(':').ok_or(ValidationError::Port)?;
        let port: u16 = port.parse().map_err(|_| ValidationError::Port)?;
        Ok(Self {
            ip: HostIp::parse(host)?,
            port: Port::new(port)?,
        })
    }

    /// The serial adb will use for this target.
    pub fn serial(self) -> Serial {
        Serial(self.to_adb())
    }
}

impl fmt::Debug for HostPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostPort(•••)")
    }
}

/// The 6-digit one-time code shown under "Pair device with pairing code".
/// Never stored, never logged; the buffer is wiped on drop. It is handed to
/// adb on stdin, so it does not appear in the process list.
pub struct PairingCode(Zeroizing<String>);

impl PairingCode {
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        let trimmed = raw.trim();
        if trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
            Ok(Self(Zeroizing::new(trimmed.to_owned())))
        } else {
            Err(ValidationError::PairingCode)
        }
    }

    /// Bytes written to adb's stdin (code + newline), wiped on drop.
    pub fn stdin_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut v = Zeroizing::new(Vec::with_capacity(7));
        v.extend_from_slice(self.0.as_bytes());
        v.push(b'\n');
        v
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingCode(••••••)")
    }
}

/// An adb device serial.
///
/// Allowed forms (examples):
/// - USB: `A1B2C3D4E5`, `emulator-5554`
/// - Wi-Fi (direct): `192.168.1.20:37123`, `[fe80::1]:37123`
/// - Wi-Fi (mDNS): `adb-A1B2C3-xYz12._adb-tls-connect._tcp`
///
/// Rules: 1..=128 chars from `[A-Za-z0-9._:-[]]`, must not start with `-`
/// (so it can never be mistaken for a command-line option).
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Serial(String);

impl Serial {
    pub const MAX_LEN: usize = 128;

    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        let ok_len = !raw.is_empty() && raw.len() <= Self::MAX_LEN;
        let ok_chars = raw.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-' | b'[' | b']')
        });
        if ok_len && ok_chars && !raw.starts_with('-') {
            Ok(Self(raw.to_owned()))
        } else {
            Err(ValidationError::Serial)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Debug output is redacted so serials never end up in logs by accident.
impl fmt::Debug for Serial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Serial({})", crate::domain::redact::mask_serial(&self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_typical_serials() {
        for s in [
            "A1B2C3D4E5",
            "emulator-5554",
            "192.168.1.20:37123",
            "[fe80::1]:37123",
            "adb-A1B2C3-xYz12._adb-tls-connect._tcp",
        ] {
            assert!(Serial::parse(s).is_ok(), "{s}");
        }
    }

    #[test]
    fn rejects_dangerous_or_malformed_serials() {
        for s in [
            "",
            "-s",
            "--help",
            "abc def",
            "abc;rm -rf /",
            "a|b",
            "a$(id)",
            "a`id`",
            "a\nb",
            "a\0b",
            "ä",
            "a/b",
            "a\\b",
            "\"quoted\"",
        ] {
            assert!(Serial::parse(s).is_err(), "{s:?}");
        }
        assert!(Serial::parse(&"a".repeat(Serial::MAX_LEN + 1)).is_err());
        assert!(Serial::parse(&"a".repeat(Serial::MAX_LEN)).is_ok());
    }

    #[test]
    fn accepts_local_network_ips() {
        for ip in [
            "192.168.1.20",
            "10.0.0.5",
            "172.16.4.2",
            "172.31.255.254",
            "169.254.10.10",
            "100.64.1.2",
            "fe80::1c2d:3e4f",
            "[fe80::1]",
            "fd12:3456::1",
            " 192.168.0.2 ",
        ] {
            assert!(HostIp::parse(ip).is_ok(), "{ip}");
        }
    }

    #[test]
    fn rejects_public_special_and_malformed_ips() {
        for ip in [
            "8.8.8.8",
            "1.1.1.1",
            "172.32.0.1",
            "2001:db8::1",
            "2a00:1450::1",
        ] {
            assert_eq!(
                HostIp::parse(ip),
                Err(ValidationError::IpNotPrivate),
                "{ip}"
            );
        }
        for ip in [
            "127.0.0.1",
            "::1",
            "0.0.0.0",
            "::",
            "224.0.0.251",
            "255.255.255.255",
        ] {
            assert!(HostIp::parse(ip).is_err(), "{ip}");
        }
        for ip in [
            "",
            "192.168.1",
            "192.168.1.256",
            "192.168.1.20:5555",
            "phone.local",
            "192.168.1.20; rm -rf /",
            "-1.2.3.4",
            "fe80::1%wlan0",
            "0x7f.1",
            "192.168.001.020",
        ] {
            assert_eq!(HostIp::parse(ip), Err(ValidationError::Ip), "{ip}");
        }
    }

    #[test]
    fn ports() {
        assert!(Port::new(37123).is_ok());
        assert!(Port::new(1024).is_ok());
        assert!(Port::new(65535).is_ok());
        assert_eq!(Port::new(0), Err(ValidationError::Port));
        assert_eq!(Port::new(22), Err(ValidationError::Port));
    }

    #[test]
    fn host_port_formatting_and_parsing() {
        let hp = HostPort {
            ip: HostIp::parse("192.168.1.20").unwrap_or_else(|_| unreachable!()),
            port: Port::new(37123).unwrap_or_else(|_| unreachable!()),
        };
        assert_eq!(hp.to_adb(), "192.168.1.20:37123");
        assert_eq!(hp.serial().as_str(), "192.168.1.20:37123");
        let v6 = HostPort::parse_adb("[fe80::1]:40000").map(HostPort::to_adb);
        assert_eq!(v6, Ok("[fe80::1]:40000".to_owned()));
        assert!(HostPort::parse_adb("8.8.8.8:5555").is_err());
        assert!(HostPort::parse_adb("192.168.1.2").is_err());
        assert!(HostPort::parse_adb("192.168.1.2:80").is_err());
        assert_eq!(format!("{hp:?}"), "HostPort(•••)");
    }

    #[test]
    fn pairing_codes() {
        assert!(PairingCode::parse("123456").is_ok());
        assert!(PairingCode::parse(" 012345 ").is_ok());
        for c in [
            "",
            "12345",
            "1234567",
            "12a456",
            "12 456",
            "١٢٣٤٥٦",
            "123456\n7",
        ] {
            assert!(PairingCode::parse(c).is_err(), "{c:?}");
        }
        let c = PairingCode::parse("123456").unwrap_or_else(|_| unreachable!());
        assert_eq!(&**c.stdin_bytes(), b"123456\n");
        assert!(!format!("{c:?}").contains("123456"));
    }

    #[test]
    fn debug_is_redacted() {
        let s = Serial::parse("192.168.1.20:37123").unwrap_or_else(|_| unreachable!());
        let dbg = format!("{s:?}");
        assert!(!dbg.contains("192.168"));
    }
}
