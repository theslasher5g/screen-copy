//! Recently used wireless devices for one-click reconnect.
//!
//! In this step the list lives in memory only. Step e persists it in the OS
//! keystore (never in plain text on disk).

use crate::domain::redact::mask_serial;
use crate::infra::binaries::hex;
use crate::service::wifi::WifiTarget;
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_RECENT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentEntry {
    pub name: Option<String>,
    pub target: WifiTarget,
    pub last_used: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentView {
    pub id: String,
    pub name: Option<String>,
    pub hint: String,
    pub last_used: u64,
}

pub struct RecentDevices {
    key: [u8; 32],
    entries: Mutex<Vec<RecentEntry>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn same_device(a: &WifiTarget, b: &WifiTarget) -> bool {
    match (&a.guid, &b.guid) {
        (Some(x), Some(y)) => guid_serial(x) == guid_serial(y),
        _ => a.target == b.target,
    }
}

/// "adb-SERIAL-suffix" -> "adb-SERIAL"
fn guid_serial(g: &str) -> &str {
    g.rfind('-').filter(|&i| i > 4).map_or(g, |i| &g[..i])
}

impl RecentDevices {
    pub fn new(key: [u8; 32]) -> Self {
        Self {
            key,
            entries: Mutex::new(Vec::new()),
        }
    }

    /// Adds or refreshes an entry and moves it to the front.
    pub fn remember(&self, target: WifiTarget, name: Option<String>) {
        let Ok(mut e) = self.entries.lock() else {
            return;
        };
        let previous = e
            .iter()
            .position(|x| same_device(&x.target, &target))
            .map(|i| e.remove(i));
        let name = name.or_else(|| previous.as_ref().and_then(|p| p.name.clone()));
        let guid = target
            .guid
            .clone()
            .or_else(|| previous.and_then(|p| p.target.guid));
        e.insert(
            0,
            RecentEntry {
                name,
                target: WifiTarget {
                    target: target.target,
                    guid,
                },
                last_used: now(),
            },
        );
        e.truncate(MAX_RECENT);
    }

    /// Fills in a display name once the device shows up in `adb devices`.
    pub fn set_name(&self, target: &WifiTarget, name: &str) {
        if let Ok(mut e) = self.entries.lock() {
            if let Some(x) = e.iter_mut().find(|x| same_device(&x.target, target)) {
                if x.name.as_deref() != Some(name) {
                    x.name = Some(name.to_owned());
                }
            }
        }
    }

    pub fn views(&self) -> Vec<RecentView> {
        self.entries
            .lock()
            .map(|e| {
                e.iter()
                    .map(|x| RecentView {
                        id: self.id_for(&x.target),
                        name: x.name.clone(),
                        hint: mask_serial(x.target.target.serial().as_str()),
                        last_used: x.last_used,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<WifiTarget> {
        self.entries.lock().ok().and_then(|e| {
            e.iter()
                .find(|x| self.id_for(&x.target) == id)
                .map(|x| x.target.clone())
        })
    }

    pub fn forget(&self, id: &str) -> bool {
        let Ok(mut e) = self.entries.lock() else {
            return false;
        };
        let before = e.len();
        e.retain(|x| self.id_for(&x.target) != id);
        e.len() != before
    }

    fn id_for(&self, t: &WifiTarget) -> String {
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.key) else {
            return String::new();
        };
        mac.update(b"recent:");
        mac.update(t.guid.as_deref().map_or("", guid_serial).as_bytes());
        mac.update(b"|");
        mac.update(t.target.serial().as_str().as_bytes());
        hex(&mac.finalize().into_bytes()[..12])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::validate::HostPort;
    use crate::service::wifi::ConnectTarget;

    fn t(addr: &str, guid: Option<&str>) -> WifiTarget {
        WifiTarget {
            target: ConnectTarget::Addr(
                HostPort::parse_adb(addr).unwrap_or_else(|_| unreachable!()),
            ),
            guid: guid.map(Into::into),
        }
    }

    #[test]
    fn remembers_newest_first_and_dedupes() {
        let r = RecentDevices::new([3; 32]);
        r.remember(
            t("192.168.1.20:41000", Some("adb-AAA-1")),
            Some("A065".into()),
        );
        r.remember(t("192.168.1.30:41000", None), None);
        // Same phone with a new port and new mDNS suffix: replaces the entry.
        r.remember(t("192.168.1.20:45000", Some("adb-AAA-2")), None);
        let v = r.views();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name.as_deref(), Some("A065"), "name is kept");
        assert_eq!(v[0].hint, "•••(ip)");
        let target = r
            .get(&v[0].id)
            .map(|x| x.target.serial().as_str().to_owned());
        assert_eq!(target.as_deref(), Some("192.168.1.20:45000"));
    }

    #[test]
    fn caps_size_and_forgets() {
        let r = RecentDevices::new([3; 32]);
        for i in 0..15 {
            r.remember(t(&format!("192.168.1.{}:41000", i + 1), None), None);
        }
        let v = r.views();
        assert_eq!(v.len(), MAX_RECENT);
        assert!(r.forget(&v[0].id));
        assert!(!r.forget(&v[0].id));
        assert_eq!(r.views().len(), MAX_RECENT - 1);
        assert_eq!(r.get("nope"), None);
    }

    #[test]
    fn views_do_not_leak_addresses() {
        let r = RecentDevices::new([3; 32]);
        r.remember(t("192.168.1.20:41000", Some("adb-SECRETSERIAL-1")), None);
        let json = serde_json::to_string(&r.views()).unwrap_or_default();
        assert!(!json.contains("192.168"));
        assert!(!json.contains("SECRETSERIAL"));
    }
}
