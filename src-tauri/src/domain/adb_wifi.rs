//! Parsers for the Wi-Fi related adb commands (`pair`, `connect`,
//! `disconnect`, `mdns services`). adb often exits with 0 even on failure,
//! so the outcome is derived from the (untrusted) text.

use crate::domain::validate::HostPort;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairOutcome {
    /// `Successfully paired to … [guid=adb-SERIAL-xxxx]`
    Success {
        guid: Option<String>,
    },
    WrongCode,
    Unreachable,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectFailure {
    /// Port closed: wireless debugging off or the port changed.
    Refused,
    /// Host not reachable / timeout: different network or phone asleep.
    Unreachable,
    /// TLS authentication failed: the laptop is not paired (anymore).
    NotPaired,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectOutcome {
    Connected,
    AlreadyConnected,
    Failed(ConnectFailure),
}

pub fn parse_pair(output: &str) -> PairOutcome {
    let lower = output.to_ascii_lowercase();
    if let Some(line) = output
        .lines()
        .find(|l| l.contains("Successfully paired to"))
    {
        let guid = line
            .split_once("[guid=")
            .and_then(|(_, rest)| rest.split_once(']'))
            .map(|(g, _)| g.to_owned())
            .filter(|g| is_valid_guid(g));
        return PairOutcome::Success { guid };
    }
    if lower.contains("wrong password") {
        PairOutcome::WrongCode
    } else if lower.contains("unable to start pairing client")
        || lower.contains("connection refused")
        || lower.contains("no route to host")
        || lower.contains("timed out")
        || lower.contains("protocol fault")
        || lower.contains("cannot connect")
    {
        PairOutcome::Unreachable
    } else {
        PairOutcome::Failed
    }
}

/// mDNS instance names look like `adb-<serial>-<suffix>`.
pub fn is_valid_guid(g: &str) -> bool {
    g.starts_with("adb-")
        && g.len() <= 96
        && g.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn parse_connect(output: &str) -> ConnectOutcome {
    let lower = output.to_ascii_lowercase();
    if lower.contains("already connected to") {
        ConnectOutcome::AlreadyConnected
    } else if lower
        .lines()
        .any(|l| l.trim_start().starts_with("connected to"))
    {
        ConnectOutcome::Connected
    } else if lower.contains("failed to authenticate") || lower.contains("unauthorized") {
        ConnectOutcome::Failed(ConnectFailure::NotPaired)
    } else if lower.contains("connection refused") {
        ConnectOutcome::Failed(ConnectFailure::Refused)
    } else if lower.contains("timed out")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
        || lower.contains("host is down")
    {
        ConnectOutcome::Failed(ConnectFailure::Unreachable)
    } else {
        ConnectOutcome::Failed(ConnectFailure::Unknown)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MdnsKind {
    Pairing,
    Connect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnsService {
    pub instance: String,
    pub kind: MdnsKind,
    pub target: HostPort,
}

/// Parses `adb mdns services`:
///
/// ```text
/// List of discovered mdns services
/// adb-0123ABCD-xYz12  _adb-tls-connect._tcp   192.168.1.20:41234
/// adb-0123ABCD-xYz12  _adb-tls-pairing._tcp.  192.168.1.20:37123
/// ```
///
/// Only services on local-network addresses are returned.
pub fn parse_mdns_services(output: &str) -> Vec<MdnsService> {
    let mut out = Vec::new();
    for line in output.lines() {
        let mut cols = line.split_whitespace();
        let (Some(instance), Some(kind), Some(addr)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        let kind = match kind.trim_end_matches('.') {
            "_adb-tls-connect._tcp" => MdnsKind::Connect,
            "_adb-tls-pairing._tcp" => MdnsKind::Pairing,
            _ => continue,
        };
        if !is_valid_guid(instance) {
            continue;
        }
        let Ok(target) = HostPort::parse_adb(addr) else {
            continue;
        };
        let svc = MdnsService {
            instance: instance.to_owned(),
            kind,
            target,
        };
        if !out.contains(&svc) {
            out.push(svc);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_success_with_guid() {
        let out = "Enter pairing code: Successfully paired to 192.168.1.20:37123 [guid=adb-0123ABCD-xYz12]\n";
        assert_eq!(
            parse_pair(out),
            PairOutcome::Success {
                guid: Some("adb-0123ABCD-xYz12".into())
            }
        );
    }

    #[test]
    fn pair_success_with_garbage_guid_drops_it() {
        let out = "Successfully paired to 10.0.0.2:4000 [guid=adb-x; rm -rf]";
        assert_eq!(parse_pair(out), PairOutcome::Success { guid: None });
    }

    #[test]
    fn pair_failures() {
        assert_eq!(
            parse_pair("Enter pairing code: Failed: Wrong password or connection was dropped."),
            PairOutcome::WrongCode
        );
        assert_eq!(
            parse_pair(
                "Enter pairing code: error: protocol fault (couldn't read status message): Success"
            ),
            PairOutcome::Unreachable
        );
        assert_eq!(
            parse_pair("Failed: Unable to start pairing client."),
            PairOutcome::Unreachable
        );
        assert_eq!(
            parse_pair("adb: No pairing code provided"),
            PairOutcome::Failed
        );
    }

    #[test]
    fn connect_outcomes() {
        assert_eq!(
            parse_connect("connected to 192.168.1.20:41234\n"),
            ConnectOutcome::Connected
        );
        assert_eq!(
            parse_connect("already connected to 192.168.1.20:41234\n"),
            ConnectOutcome::AlreadyConnected
        );
        assert_eq!(
            parse_connect("failed to connect to '192.168.77.77:41234': Connection refused\n"),
            ConnectOutcome::Failed(ConnectFailure::Refused)
        );
        assert_eq!(
            parse_connect("failed to connect to '10.0.0.9:5555': Connection timed out"),
            ConnectOutcome::Failed(ConnectFailure::Unreachable)
        );
        assert_eq!(
            parse_connect("failed to authenticate to 192.168.1.20:41234"),
            ConnectOutcome::Failed(ConnectFailure::NotPaired)
        );
        assert_eq!(
            parse_connect("something odd"),
            ConnectOutcome::Failed(ConnectFailure::Unknown)
        );
        // "failed to connect to" must not count as "connected to".
        assert_ne!(
            parse_connect("failed to connect to 'x': refused"),
            ConnectOutcome::Connected
        );
    }

    #[test]
    fn mdns_services() {
        let out = "List of discovered mdns services\n\
            adb-0123ABCD-xYz12\t_adb-tls-connect._tcp\t192.168.1.20:41234\n\
            adb-0123ABCD-xYz12\t_adb-tls-pairing._tcp.\t192.168.1.20:37123\n\
            adb-0123ABCD-xYz12\t_adb-tls-connect._tcp\t192.168.1.20:41234\n\
            evil;name\t_adb-tls-connect._tcp\t192.168.1.21:41234\n\
            adb-PUBLIC-1\t_adb-tls-connect._tcp\t8.8.8.8:41234\n\
            adb-OTHER-1\t_adb._tcp\t192.168.1.22:5555\n\
            garbage\n";
        let s = parse_mdns_services(out);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].kind, MdnsKind::Connect);
        assert_eq!(s[0].target.to_adb(), "192.168.1.20:41234");
        assert_eq!(s[1].kind, MdnsKind::Pairing);
        assert!(parse_mdns_services("List of discovered mdns services\n\n").is_empty());
    }
}
