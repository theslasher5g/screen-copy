//! adb/scrcpy from `PATH` (variant b): only used when no bundled binaries
//! exist, and only after the user explicitly confirmed exactly these files.
//!
//! - Only absolute `PATH` entries are searched (no `.` or relative dirs).
//! - Files are canonicalized and hashed; the confirmation stores path and
//!   SHA-256. A changed file needs a new confirmation.
//! - On Unix, files or directories writable by other users are rejected.
//! - Unconfirmed binaries are never executed: the version check runs after
//!   the confirmation, with the hash verified again right before.

use crate::domain::adb_parser::{parse_triple, AdbVersion};
use crate::domain::settings::{PathTrust, TrustedFile};
use crate::infra::binaries::{sha256_path, BinarySet};
use crate::platform;
use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Wireless pairing (`adb pair`) and the built-in mDNS client need
/// platform-tools 31 or newer.
pub const MIN_ADB: (u32, u32, u32) = (31, 0, 0);
/// `--keyboard=uhid`/`--mouse=uhid` need scrcpy 2.4.
pub const MIN_SCRCPY: (u32, u32, u32) = (2, 4, 0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathCandidate {
    pub adb: PathBuf,
    pub adb_sha256: String,
    pub scrcpy: PathBuf,
    pub scrcpy_sha256: String,
}

impl PathCandidate {
    pub fn trust(&self) -> PathTrust {
        PathTrust {
            adb: TrustedFile {
                path: self.adb.to_string_lossy().into_owned(),
                sha256: self.adb_sha256.clone(),
            },
            scrcpy: TrustedFile {
                path: self.scrcpy.to_string_lossy().into_owned(),
                sha256: self.scrcpy_sha256.clone(),
            },
        }
    }

    pub fn matches(&self, t: &PathTrust) -> bool {
        self.trust() == *t
    }

    pub fn binary_set(&self, scrcpy_version: String) -> BinarySet {
        let dir = self
            .scrcpy
            .parent()
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
        BinarySet {
            dir,
            adb: self.adb.clone(),
            scrcpy: self.scrcpy.clone(),
            scrcpy_version,
        }
    }
}

/// Searches `path_var` (the value of `PATH`) for `name`.
pub fn find_in_path(name: &str, path_var: &OsStr) -> Option<PathBuf> {
    let exe = platform::exe_name(name);
    std::env::split_paths(path_var)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(&exe))
        .find_map(|p| usable_file(&p))
}

fn usable_file(p: &Path) -> Option<PathBuf> {
    let canon = p.canonicalize().ok()?;
    let meta = canon.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        if mode & 0o111 == 0 || mode & 0o002 != 0 {
            return None;
        }
        let dir_mode = canon.parent()?.metadata().ok()?.permissions().mode();
        // World-writable without sticky bit: anyone could swap the file.
        if dir_mode & 0o002 != 0 && dir_mode & 0o1000 == 0 {
            return None;
        }
    }
    Some(platform::simplify_path(&canon))
}

/// Finds both programs and hashes them. `None` unless both exist.
pub fn discover(path_var: &OsStr) -> Option<PathCandidate> {
    let adb = find_in_path("adb", path_var)?;
    let scrcpy = find_in_path("scrcpy", path_var)?;
    Some(PathCandidate {
        adb_sha256: sha256_path(&adb).ok()?,
        scrcpy_sha256: sha256_path(&scrcpy).ok()?,
        adb,
        scrcpy,
    })
}

/// Re-hashes the files and checks they are still the confirmed ones.
pub fn still_matches(t: &PathTrust) -> bool {
    let ok = |f: &TrustedFile| {
        usable_file(Path::new(&f.path)).is_some_and(|p| {
            p.to_string_lossy() == f.path.as_str()
                && sha256_path(&p).is_ok_and(|h| h.eq_ignore_ascii_case(&f.sha256))
        })
    };
    ok(&t.adb) && ok(&t.scrcpy)
}

/// Parses `scrcpy --version`: `scrcpy 3.3.1 <https://github.com/Genymobile/scrcpy>`.
pub fn parse_scrcpy_version(output: &str) -> Option<(u32, u32, u32)> {
    let first = output.lines().next()?.trim();
    let v = first.strip_prefix("scrcpy ")?.split_whitespace().next()?;
    parse_triple(v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionProblem {
    Adb { found: Option<(u32, u32, u32)> },
    Scrcpy { found: Option<(u32, u32, u32)> },
}

pub fn check_versions(
    adb: Option<&AdbVersion>,
    scrcpy: Option<(u32, u32, u32)>,
) -> Result<(), VersionProblem> {
    let pt = adb.and_then(|a| a.platform_tools);
    if pt.is_none_or(|v| v < MIN_ADB) {
        return Err(VersionProblem::Adb { found: pt });
    }
    if scrcpy.is_none_or(|v| v < MIN_SCRCPY) {
        return Err(VersionProblem::Scrcpy { found: scrcpy });
    }
    Ok(())
}

pub fn fmt_version(v: Option<(u32, u32, u32)>) -> String {
    v.map_or_else(|| "?".into(), |(a, b, c)| format!("{a}.{b}.{c}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::ffi::OsString;
    use std::fs;

    fn make_exe(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
        let p = dir.join(platform::exe_name(name));
        let _ = fs::write(&p, content);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
        }
        p
    }

    fn path_of(dirs: &[&Path]) -> OsString {
        std::env::join_paths(dirs).unwrap_or_default()
    }

    #[test]
    fn finds_both_and_hashes() {
        let t = TempDir::new("pathbin");
        make_exe(&t.0, "adb", b"adb");
        make_exe(&t.0, "scrcpy", b"scrcpy");
        let c = discover(&path_of(&[&t.0]));
        let c = c.unwrap_or_else(|| panic!("not found"));
        assert_eq!(c.adb_sha256.len(), 64);
        assert!(c.matches(&c.trust()));
        assert!(still_matches(&c.trust()));
        // Changing a file invalidates the confirmation.
        let _ = fs::write(&c.adb, b"evil");
        assert!(!still_matches(&c.trust()));
    }

    #[test]
    fn needs_both_programs() {
        let t = TempDir::new("pathbin1");
        make_exe(&t.0, "adb", b"adb");
        assert_eq!(discover(&path_of(&[&t.0])), None);
    }

    #[test]
    fn ignores_relative_path_entries() {
        let t = TempDir::new("pathrel");
        make_exe(&t.0, "adb", b"adb");
        assert_eq!(find_in_path("adb", OsStr::new("relative/dir")), None);
        assert!(find_in_path("adb", &path_of(&[&t.0])).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_world_writable_and_non_executable() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new("pathperm");
        let p = make_exe(&t.0, "adb", b"adb");
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o777));
        assert_eq!(find_in_path("adb", &path_of(&[&t.0])), None);
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o644));
        assert_eq!(find_in_path("adb", &path_of(&[&t.0])), None);
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
        let _ = fs::set_permissions(&t.0, fs::Permissions::from_mode(0o777));
        assert_eq!(find_in_path("adb", &path_of(&[&t.0])), None);
        let _ = fs::set_permissions(&t.0, fs::Permissions::from_mode(0o700));
        assert!(find_in_path("adb", &path_of(&[&t.0])).is_some());
    }

    #[test]
    fn scrcpy_version_parsing() {
        assert_eq!(
            parse_scrcpy_version("scrcpy 3.3.1 <https://github.com/Genymobile/scrcpy>\n"),
            Some((3, 3, 1))
        );
        assert_eq!(parse_scrcpy_version("scrcpy 2.4\n"), Some((2, 4, 0)));
        assert_eq!(parse_scrcpy_version("something else"), None);
    }

    #[test]
    fn minimum_versions() {
        let adb = |pt| AdbVersion {
            protocol: (1, 0, 41),
            platform_tools: pt,
        };
        assert_eq!(
            check_versions(Some(&adb(Some((34, 0, 4)))), Some((3, 1, 0))),
            Ok(())
        );
        assert_eq!(
            check_versions(Some(&adb(Some((30, 0, 5)))), Some((3, 1, 0))),
            Err(VersionProblem::Adb {
                found: Some((30, 0, 5))
            })
        );
        assert!(check_versions(Some(&adb(None)), Some((3, 1, 0))).is_err());
        assert!(check_versions(None, Some((3, 1, 0))).is_err());
        assert_eq!(
            check_versions(Some(&adb(Some((35, 0, 0)))), Some((1, 25, 0))),
            Err(VersionProblem::Scrcpy {
                found: Some((1, 25, 0))
            })
        );
        assert_eq!(fmt_version(Some((2, 4, 0))), "2.4.0");
    }
}
