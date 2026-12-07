//! Recently used wireless devices for one-click reconnect.
//!
//! The list is stored in the OS keystore (never in a plain file). Without a
//! keystore it lives in memory only and is gone after a restart. Stored per
//! device: display name, last address (IP:port or mDNS name), mDNS instance
//! name and last use. Pairing codes are never stored.

use crate::domain::adb_wifi::is_valid_guid;
use crate::domain::redact::mask_serial;
use crate::domain::validate::Serial;
use crate::infra::binaries::hex;
use crate::infra::keystore::{KeystoreError, SecretStore, MAX_SECRET_BYTES, RECENT_DEVICES};
use crate::service::wifi::{ConnectTarget, WifiTarget};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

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
    store: Mutex<Option<Arc<dyn SecretStore>>>,
}

pub const MAX_NAME: usize = 40;

/// Compact on-keystore format (short keys: the Windows limit is 2560 bytes).
#[derive(Serialize, Deserialize)]
struct Stored {
    v: u8,
    d: Vec<StoredEntry>,
}

#[derive(Serialize, Deserialize)]
struct StoredEntry {
    /// Display name.
    n: Option<String>,
    /// adb serial of the last address.
    a: String,
    /// mDNS instance name.
    g: Option<String>,
    /// Last use (unix seconds).
    t: u64,
}

fn clean_name(n: &str) -> Option<String> {
    let n: String = n
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let n = n.trim();
    (!n.is_empty()).then(|| n.to_owned())
}

fn decode(bytes: &[u8]) -> Vec<RecentEntry> {
    let Ok(stored) = serde_json::from_slice::<Stored>(bytes) else {
        return Vec::new();
    };
    if stored.v != 1 {
        return Vec::new();
    }
    stored
        .d
        .into_iter()
        .filter_map(|e| {
            // Every stored value is validated again: the keystore content is
            // treated as untrusted input like everything else.
            let serial = Serial::parse(&e.a).ok()?;
            let target = ConnectTarget::from_serial(&serial)?;
            let guid = match e.g {
                Some(g) if is_valid_guid(&g) => Some(g),
                Some(_) => return None,
                None => None,
            };
            Some(RecentEntry {
                name: e.n.as_deref().and_then(clean_name),
                target: WifiTarget { target, guid },
                last_used: e.t,
            })
        })
        .take(MAX_RECENT)
        .collect()
}

/// Encodes the newest entries that fit into the keystore size limit.
/// `None` if there is nothing to store.
fn encode(entries: &[RecentEntry]) -> Option<Zeroizing<Vec<u8>>> {
    #[derive(Serialize)]
    struct Out<'a> {
        v: u8,
        d: &'a [StoredEntry],
    }
    let mut d: Vec<StoredEntry> = entries
        .iter()
        .map(|e| StoredEntry {
            n: e.name.clone(),
            a: e.target.target.serial().as_str().to_owned(),
            g: e.target.guid.clone(),
            t: e.last_used,
        })
        .collect();
    while !d.is_empty() {
        let bytes = Zeroizing::new(serde_json::to_vec(&Out { v: 1, d: &d }).ok()?);
        if bytes.len() <= MAX_SECRET_BYTES {
            return Some(bytes);
        }
        d.pop();
    }
    None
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
            store: Mutex::new(None),
        }
    }

    /// Connects the keystore: loads stored entries, merges entries added in
    /// this session before the keystore was ready, and writes back.
    pub fn attach(&self, store: Arc<dyn SecretStore>) -> Result<(), KeystoreError> {
        let loaded = store
            .get(RECENT_DEVICES)?
            .map(|b| decode(&b))
            .unwrap_or_default();
        if let Ok(mut e) = self.entries.lock() {
            for old in loaded {
                if !e.iter().any(|x| same_device(&x.target, &old.target)) {
                    e.push(old);
                }
            }
            e.sort_by_key(|x| std::cmp::Reverse(x.last_used));
            e.truncate(MAX_RECENT);
        }
        if let Ok(mut s) = self.store.lock() {
            *s = Some(store);
        }
        self.persist()
    }

    #[cfg(test)]
    pub fn is_persistent(&self) -> bool {
        self.store.lock().is_ok_and(|s| s.is_some())
    }

    fn persist(&self) -> Result<(), KeystoreError> {
        let Some(store) = self.store.lock().ok().and_then(|s| s.clone()) else {
            return Ok(());
        };
        let bytes = {
            let e = self.entries.lock().map_err(|_| KeystoreError::Failed)?;
            encode(&e)
        };
        match bytes {
            Some(b) => store.set(RECENT_DEVICES, &b),
            None => store.delete(RECENT_DEVICES),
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
        drop(e);
        let _ = self.persist();
    }

    /// Fills in a display name once the device shows up in `adb devices`.
    pub fn set_name(&self, target: &WifiTarget, name: &str) {
        let Some(name) = clean_name(name) else {
            return;
        };
        let changed = self.entries.lock().is_ok_and(|mut e| {
            match e.iter_mut().find(|x| same_device(&x.target, target)) {
                Some(x) if x.name.as_deref() != Some(name.as_str()) => {
                    x.name = Some(name);
                    true
                }
                _ => false,
            }
        });
        if changed {
            let _ = self.persist();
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
        let removed = e.len() != before;
        drop(e);
        if removed {
            let _ = self.persist();
        }
        removed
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
    fn persists_in_keystore_and_reloads() {
        use crate::infra::keystore::MemoryStore;
        let store = Arc::new(MemoryStore::default());
        let r = RecentDevices::new([3; 32]);
        // Added before the keystore was ready: merged on attach.
        r.remember(
            t("192.168.1.20:41000", Some("adb-AAA-1")),
            Some("A065".into()),
        );
        assert!(!r.is_persistent());
        assert!(r.attach(store.clone()).is_ok());
        assert!(r.is_persistent());
        r.remember(t("10.0.0.5:42000", None), None);

        let r2 = RecentDevices::new([9; 32]);
        assert!(r2.attach(store.clone()).is_ok());
        let v = r2.views();
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].name.as_deref(), Some("A065"));

        // Forgetting everything removes the keystore entry.
        for x in r2.views() {
            r2.forget(&x.id);
        }
        assert_eq!(store.raw(RECENT_DEVICES), None);
    }

    #[test]
    fn invalid_stored_entries_are_dropped() {
        use crate::infra::keystore::MemoryStore;
        let store = Arc::new(MemoryStore::default());
        let _ = store.set(
            RECENT_DEVICES,
            br#"{"v":1,"d":[
                {"n":"ok","a":"192.168.1.20:41000","g":null,"t":5},
                {"n":"public","a":"8.8.8.8:5555","g":null,"t":4},
                {"n":"inject","a":"--tcpip","g":null,"t":3},
                {"n":"badguid","a":"192.168.1.21:41000","g":"x; rm -rf","t":2},
                {"n":"\u0007bell","a":"192.168.1.22:41000","g":"adb-X-1","t":1}
            ]}"#,
        );
        let r = RecentDevices::new([1; 32]);
        assert!(r.attach(store).is_ok());
        let names: Vec<_> = r.views().into_iter().map(|v| v.name).collect();
        assert_eq!(names, vec![Some("ok".into()), Some("bell".into())]);
    }

    #[test]
    fn garbage_in_keystore_is_ignored() {
        use crate::infra::keystore::MemoryStore;
        let store = Arc::new(MemoryStore::default());
        let _ = store.set(RECENT_DEVICES, b"\xff not json");
        let r = RecentDevices::new([1; 32]);
        assert!(r.attach(store).is_ok());
        assert!(r.views().is_empty());
    }

    #[test]
    fn stays_below_keystore_limit() {
        let long_guid = format!("adb-{}-x", "A".repeat(88));
        let entries: Vec<RecentEntry> = (0..MAX_RECENT)
            .map(|i| RecentEntry {
                name: Some("N".repeat(MAX_NAME)),
                target: WifiTarget {
                    target: ConnectTarget::Addr(
                        HostPort::parse_adb(&format!("[fe80::aaaa:bbbb:cccc:{i:x}]:41000"))
                            .unwrap_or_else(|_| unreachable!()),
                    ),
                    guid: Some(long_guid.clone()),
                },
                last_used: u64::MAX,
            })
            .collect();
        let bytes = encode(&entries).unwrap_or_default();
        assert!(!bytes.is_empty());
        assert!(bytes.len() <= MAX_SECRET_BYTES);
        assert_eq!(encode(&[]), None);
    }

    #[test]
    fn keystore_failure_keeps_memory_list() {
        use crate::infra::keystore::MemoryStore;
        let store = Arc::new(MemoryStore::default());
        let r = RecentDevices::new([1; 32]);
        assert!(r.attach(store.clone()).is_ok());
        if let Ok(mut f) = store.fail.lock() {
            *f = Some(KeystoreError::Failed);
        }
        r.remember(t("192.168.1.20:41000", None), None);
        assert_eq!(r.views().len(), 1);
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
