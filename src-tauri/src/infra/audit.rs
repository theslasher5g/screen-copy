//! Local audit log: who connected when, without content.
//!
//! One JSON object per line: UTC time, event name, pseudonymous device id and
//! model. Never IPs, serial numbers, pairing codes or any screen/phone data.
//! The device id is a truncated HMAC-SHA-256 of a stable device identity with
//! a random key kept in the OS keystore, so entries of the same phone can be
//! correlated without revealing the serial number.
//!
//! Rotation: `audit.log` is moved to `audit.log.1` (…`.4`) when it reaches
//! 1 MiB; at most 5 files exist. Nothing is ever sent anywhere.

use crate::infra::binaries::hex;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

pub const FILE_NAME: &str = "audit.log";
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub const MAX_FILES: usize = 5;
/// Longest line that is accepted when reading back (defence against a
/// manipulated file).
const MAX_LINE: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    AppStart,
    AppExit,
    /// Wireless pairing succeeded / failed (no device id: the code is
    /// single-use and the phone is not yet known).
    PairOk,
    PairFailed,
    Connected,
    ConnectFailed,
    /// User disconnected a wireless device.
    Disconnected,
    MirrorStart,
    /// User stopped mirroring.
    MirrorStop,
    /// scrcpy window closed by the user.
    MirrorWindowClosed,
    /// Device disappeared (cable pulled, Wi-Fi lost).
    DeviceLost,
    MirrorFailed,
    ReconnectOk,
    ReconnectGaveUp,
    /// Maximum session length reached.
    SessionLimit,
    SessionExtended,
    /// Idle limit reached, wireless devices disconnected.
    IdleDisconnect,
    /// No keystore: pseudonyms are only valid for this run.
    KeystoreUnavailable,
    /// PATH binaries confirmed / revoked by the user.
    PathBinariesTrusted,
    PathBinariesRevoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub ts: String,
    pub event: Event,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

pub struct AuditLog {
    dir: Option<PathBuf>,
    key: Mutex<Zeroizing<[u8; 32]>>,
    write_lock: Mutex<()>,
}

impl AuditLog {
    /// `dir = None`: no log directory available, nothing is written.
    pub fn new(dir: Option<PathBuf>) -> Self {
        let mut key = Zeroizing::new([0u8; 32]);
        // Until the keystore key is available a random per-run key is used.
        let _ = getrandom::fill(key.as_mut());
        Self {
            dir,
            key: Mutex::new(key),
            write_lock: Mutex::new(()),
        }
    }

    /// Switches to the persistent key from the keystore.
    pub fn set_key(&self, key: &[u8; 32]) {
        if let Ok(mut k) = self.key.lock() {
            k.copy_from_slice(key);
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Pseudonym for a stable device identity (24 hex characters).
    pub fn pseudonym(&self, identity: &str) -> String {
        let Ok(key) = self.key.lock() else {
            return String::new();
        };
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_ref()) else {
            return String::new();
        };
        mac.update(b"audit:");
        mac.update(identity.as_bytes());
        hex(&mac.finalize().into_bytes()[..12])
    }

    /// Records an event. `device` is `(identity, model)`; the identity is
    /// hashed here and never stored.
    pub fn record(&self, event: Event, device: Option<(&str, Option<&str>)>) {
        let (device, model) = match device {
            Some((identity, model)) => (
                Some(self.pseudonym(identity)),
                model.filter(|m| safe_model(m)).map(str::to_owned),
            ),
            None => (None, None),
        };
        let entry = Entry {
            ts: format_utc(unix_now()),
            event,
            device,
            model,
        };
        let Ok(line) = serde_json::to_string(&entry) else {
            return;
        };
        self.append(&line);
    }

    fn append(&self, line: &str) {
        let Some(dir) = &self.dir else {
            return;
        };
        let Ok(_guard) = self.write_lock.lock() else {
            return;
        };
        if create_private_dir(dir).is_err() {
            return;
        }
        let path = dir.join(FILE_NAME);
        let size = fs::metadata(&path).map_or(0, |m| m.len());
        if size + line.len() as u64 + 1 > MAX_FILE_BYTES {
            rotate(dir);
        }
        if let Ok(mut f) = open_append(&path) {
            let _ = writeln!(f, "{line}");
        }
    }

    /// Newest entries first (at most `limit`), across all rotated files.
    pub fn recent(&self, limit: usize) -> Vec<Entry> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for i in 0..MAX_FILES {
            let path = file_path(dir, i);
            let Ok(f) = File::open(&path) else {
                continue;
            };
            let mut entries: Vec<Entry> = BufReader::new(f)
                .lines()
                .map_while(Result::ok)
                .filter(|l| l.len() <= MAX_LINE)
                .filter_map(|l| serde_json::from_str::<Entry>(&l).ok())
                .collect();
            entries.reverse();
            out.extend(entries);
            if out.len() >= limit {
                break;
            }
        }
        out.truncate(limit);
        out
    }
}

fn file_path(dir: &Path, index: usize) -> PathBuf {
    if index == 0 {
        dir.join(FILE_NAME)
    } else {
        dir.join(format!("{FILE_NAME}.{index}"))
    }
}

fn rotate(dir: &Path) {
    let _ = fs::remove_file(file_path(dir, MAX_FILES - 1));
    for i in (0..MAX_FILES - 1).rev() {
        let from = file_path(dir, i);
        if from.exists() {
            let _ = fs::rename(&from, file_path(dir, i + 1));
        }
    }
}

fn safe_model(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 64
        && m.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `YYYY-MM-DDTHH:MM:SSZ` (civil-from-days, no time-zone database needed).
pub fn format_utc(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)
    }
}

fn open_append(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn log(t: &TempDir) -> AuditLog {
        AuditLog::new(Some(t.0.join("logs")))
    }

    #[test]
    fn utc_formatting() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_utc(4_102_444_799), "2099-12-31T23:59:59Z");
    }

    #[test]
    fn records_events_without_identity() {
        let t = TempDir::new("audit");
        let a = log(&t);
        a.record(Event::AppStart, None);
        a.record(
            Event::MirrorStart,
            Some(("SERIAL-1234-SECRET", Some("A065"))),
        );
        a.record(
            Event::Connected,
            Some(("192.168.1.20:41000", Some("a b; c"))),
        );
        let text = fs::read_to_string(t.0.join("logs").join(FILE_NAME)).unwrap_or_default();
        assert_eq!(text.lines().count(), 3);
        for secret in ["SERIAL", "SECRET", "192.168", "41000", "a b; c"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        assert!(text.contains(r#""event":"mirror_start""#));
        assert!(text.contains(r#""model":"A065""#));

        let r = a.recent(10);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].event, Event::Connected, "newest first");
        assert_eq!(r[0].model, None, "unsafe model names are dropped");
        assert_eq!(r[2].event, Event::AppStart);
        assert_eq!(r[2].device, None);
    }

    #[test]
    fn pseudonyms_are_stable_per_key() {
        let t = TempDir::new("audit-key");
        let a = log(&t);
        let p1 = a.pseudonym("SERIAL");
        assert_eq!(p1, a.pseudonym("SERIAL"));
        assert_ne!(p1, a.pseudonym("OTHER"));
        assert_eq!(p1.len(), 24);
        a.set_key(&[7; 32]);
        let p2 = a.pseudonym("SERIAL");
        assert_ne!(p1, p2, "a different key gives different pseudonyms");
        let b = log(&t);
        b.set_key(&[7; 32]);
        assert_eq!(p2, b.pseudonym("SERIAL"), "same key, same pseudonym");
    }

    #[test]
    fn rotation_keeps_at_most_five_files() {
        let t = TempDir::new("audit-rot");
        let a = log(&t);
        let dir = t.0.join("logs");
        let big = "x".repeat(MAX_FILE_BYTES as usize - 100);
        for round in 0..8 {
            a.append(&big);
            a.record(Event::AppStart, None);
            let names: usize = fs::read_dir(&dir)
                .map(|d| d.filter_map(|e| e.ok()).count())
                .unwrap_or(0);
            assert!(names <= MAX_FILES, "round {round}: {names} files");
        }
        let count = (0..MAX_FILES + 2)
            .filter(|i| file_path(&dir, *i).exists())
            .count();
        assert_eq!(count, MAX_FILES);
        for i in 0..MAX_FILES {
            let len = fs::metadata(file_path(&dir, i))
                .map(|m| m.len())
                .unwrap_or(0);
            assert!(len <= MAX_FILE_BYTES, "file {i}: {len}");
        }
    }

    #[test]
    fn recent_spans_rotated_files_and_ignores_garbage() {
        let t = TempDir::new("audit-read");
        let a = log(&t);
        let dir = t.0.join("logs");
        a.record(Event::AppStart, None);
        rotate(&dir);
        a.record(Event::AppExit, None);
        a.append("not json");
        a.append(&format!("{{\"ts\":\"{}\"}}", "x".repeat(MAX_LINE)));
        let r = a.recent(10);
        assert_eq!(
            r.iter().map(|e| e.event).collect::<Vec<_>>(),
            vec![Event::AppExit, Event::AppStart]
        );
        assert_eq!(a.recent(1).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new("audit-perm");
        let a = log(&t);
        a.record(Event::AppStart, None);
        let mode = |p: PathBuf| fs::metadata(p).map(|m| m.permissions().mode() & 0o777).ok();
        assert_eq!(mode(t.0.join("logs").join(FILE_NAME)), Some(0o600));
        assert_eq!(mode(t.0.join("logs")), Some(0o700));
    }

    #[test]
    fn no_directory_means_no_output() {
        let a = AuditLog::new(None);
        a.record(Event::AppStart, None);
        assert!(a.recent(5).is_empty());
    }
}
