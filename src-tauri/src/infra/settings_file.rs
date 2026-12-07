//! Reading and writing `settings.json` in the app config directory.
//!
//! Writes are atomic (temp file + rename) so a crash never leaves a
//! half-written file. On Unix the directory is created with mode 0700 and the
//! file with 0600. The file contains no secrets, the restrictive modes are
//! defence in depth.

use crate::domain::settings::MAX_SETTINGS_BYTES;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, PartialEq, Eq)]
pub enum FileRead {
    Missing,
    Text(String),
    /// Exists but cannot be used (too large, not UTF-8, unreadable).
    Unusable,
}

pub struct SettingsFile {
    dir: PathBuf,
}

impl SettingsFile {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    pub fn read(&self) -> FileRead {
        let mut f = match File::open(self.path()) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return FileRead::Missing,
            Err(_) => return FileRead::Unusable,
        };
        let mut buf = Vec::new();
        // Read at most one byte more than allowed to detect oversized files.
        let limit = u64::try_from(MAX_SETTINGS_BYTES).unwrap_or(u64::MAX) + 1;
        if Read::by_ref(&mut f)
            .take(limit)
            .read_to_end(&mut buf)
            .is_err()
            || buf.len() > MAX_SETTINGS_BYTES
        {
            return FileRead::Unusable;
        }
        String::from_utf8(buf).map_or(FileRead::Unusable, FileRead::Text)
    }

    pub fn write(&self, text: &str) -> io::Result<()> {
        create_private_dir(&self.dir)?;
        let tmp = self.dir.join(format!("{FILE_NAME}.tmp"));
        {
            let mut f = private_file(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&tmp, self.path())
    }

    /// Moves an unusable file aside (kept for inspection, never parsed
    /// again) so that defaults can be written.
    pub fn quarantine(&self) -> bool {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        fs::rename(
            self.path(),
            self.dir.join(format!("settings.corrupt-{ts}.json")),
        )
        .is_ok()
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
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

fn private_file(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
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

    #[test]
    fn write_then_read() {
        let t = TempDir::new("settings");
        let f = SettingsFile::new(&t.0.join("sub"));
        assert_eq!(f.read(), FileRead::Missing);
        assert!(f.write("{\"version\":1}").is_ok());
        assert_eq!(f.read(), FileRead::Text("{\"version\":1}".into()));
        assert!(!t.0.join("sub").join("settings.json.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new("perm");
        let dir = t.0.join("cfg");
        let f = SettingsFile::new(&dir);
        assert!(f.write("{}").is_ok());
        let mode = |p: &Path| fs::metadata(p).map(|m| m.permissions().mode() & 0o777);
        assert_eq!(mode(&f.path()).ok(), Some(0o600));
        assert_eq!(mode(&dir).ok(), Some(0o700));
    }

    #[test]
    fn oversized_and_binary_files_are_unusable() {
        let t = TempDir::new("big");
        let f = SettingsFile::new(&t.0);
        let _ = fs::write(f.path(), vec![b'a'; MAX_SETTINGS_BYTES + 1]);
        assert_eq!(f.read(), FileRead::Unusable);
        let _ = fs::write(f.path(), [0xff, 0xfe, 0x00]);
        assert_eq!(f.read(), FileRead::Unusable);
        assert!(f.quarantine());
        assert_eq!(f.read(), FileRead::Missing);
    }
}
