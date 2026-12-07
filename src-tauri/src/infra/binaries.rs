//! Locating and verifying the bundled scrcpy/adb binaries.
//!
//! Every file of the pinned release is hashed with SHA-256 and compared with the
//! values embedded at compile time from `binaries.lock.json`. Paths are
//! canonicalized and must stay inside the binaries directory (no symlink or
//! `..` escapes). Verification runs on every app start.

use crate::platform;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

mod lock {
    include!(concat!(env!("OUT_DIR"), "/binaries_lock.rs"));
}

pub use lock::{PLATFORM, SCRCPY_VERSION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinarySet {
    /// Canonical directory containing the verified files.
    pub dir: PathBuf,
    pub adb: PathBuf,
    pub scrcpy: PathBuf,
    pub scrcpy_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BinaryError {
    #[error("binaries directory not found")]
    NotFound,
    #[error("no expected hashes embedded for this platform")]
    NoLock,
    #[error("file missing: {file}")]
    Missing { file: String },
    #[error("hash mismatch: {file}")]
    HashMismatch { file: String },
    #[error("path escapes binaries directory: {file}")]
    PathEscape { file: String },
    #[error("i/o error reading {file}")]
    Io { file: String },
}

/// Expected files from the embedded lock.
pub fn expected_files() -> Vec<(&'static str, &'static str)> {
    lock::EXPECTED_FILES.to_vec()
}

/// Candidate directories, in order: the installed resource dir, then (debug
/// builds only) the fetched binaries inside the source tree.
pub fn candidate_dirs(resource_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(r) = resource_dir {
        v.push(r.join("binaries"));
    }
    if cfg!(debug_assertions) {
        v.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("resources")
                .join("binaries")
                .join(PLATFORM),
        );
    }
    v
}

/// Finds the first existing candidate directory and verifies it.
pub fn locate_and_verify(resource_dir: Option<&Path>) -> Result<BinarySet, BinaryError> {
    let expected = expected_files();
    let dir = candidate_dirs(resource_dir)
        .into_iter()
        .find(|d| d.is_dir())
        .ok_or(BinaryError::NotFound)?;
    verify_dir(&dir, &expected, SCRCPY_VERSION)
}

/// Verifies all `expected` files in `dir` and returns the resolved paths.
pub fn verify_dir(
    dir: &Path,
    expected: &[(&str, &str)],
    scrcpy_version: &str,
) -> Result<BinarySet, BinaryError> {
    if expected.is_empty() {
        return Err(BinaryError::NoLock);
    }
    let root = dir.canonicalize().map_err(|_| BinaryError::NotFound)?;
    for (rel, want) in expected {
        let path = safe_join(&root, rel)?;
        let got = sha256_file(&path, rel)?;
        if !got.eq_ignore_ascii_case(want) {
            return Err(BinaryError::HashMismatch {
                file: (*rel).to_owned(),
            });
        }
    }
    let adb_name = platform::exe_name("adb");
    let scrcpy_name = platform::exe_name("scrcpy");
    for required in [&adb_name, &scrcpy_name] {
        if !expected.iter().any(|(rel, _)| rel == required) {
            return Err(BinaryError::Missing {
                file: required.clone(),
            });
        }
    }
    let root = platform::simplify_path(&root);
    Ok(BinarySet {
        adb: root.join(&adb_name),
        scrcpy: root.join(&scrcpy_name),
        dir: root,
        scrcpy_version: scrcpy_version.to_owned(),
    })
}

/// Joins a relative path from the lock file to the root, rejecting absolute
/// paths, `..` and anything (e.g. a symlink) that resolves outside the root.
fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, BinaryError> {
    let escape = || BinaryError::PathEscape {
        file: rel.to_owned(),
    };
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || !rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(escape());
    }
    let joined = root.join(rel_path);
    let canon = joined.canonicalize().map_err(|_| BinaryError::Missing {
        file: rel.to_owned(),
    })?;
    if !canon.starts_with(root) || canon != joined {
        return Err(escape());
    }
    if !canon.is_file() {
        return Err(BinaryError::Missing {
            file: rel.to_owned(),
        });
    }
    Ok(canon)
}

fn sha256_file(path: &Path, rel: &str) -> Result<String, BinaryError> {
    let io = || BinaryError::Io {
        file: rel.to_owned(),
    };
    let mut f = File::open(path).map_err(|_| io())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|_| io())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let mut rnd = [0u8; 8];
            let _ = getrandom::fill(&mut rnd);
            let p = std::env::temp_dir().join(format!("sc-test-{name}-{}", hex(&rnd)));
            let _ = fs::create_dir_all(&p);
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    fn setup(dir: &Path) -> Vec<(String, String)> {
        let adb = platform::exe_name("adb");
        let scrcpy = platform::exe_name("scrcpy");
        let _ = fs::write(dir.join(&adb), b"adb-binary");
        let _ = fs::write(dir.join(&scrcpy), b"scrcpy-binary");
        vec![(adb, sha(b"adb-binary")), (scrcpy, sha(b"scrcpy-binary"))]
    }

    fn as_refs(v: &[(String, String)]) -> Vec<(&str, &str)> {
        v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
    }

    #[test]
    fn verifies_matching_files() {
        let t = TempDir::new("ok");
        let exp = setup(&t.0);
        let set = verify_dir(&t.0, &as_refs(&exp), "5.0.1");
        let set = set.unwrap_or_else(|e| panic!("{e}"));
        assert!(set.adb.ends_with(platform::exe_name("adb")));
        assert_eq!(set.scrcpy_version, "5.0.1");
    }

    #[test]
    fn detects_tampered_file() {
        let t = TempDir::new("tamper");
        let exp = setup(&t.0);
        let _ = fs::write(t.0.join(platform::exe_name("adb")), b"evil");
        assert_eq!(
            verify_dir(&t.0, &as_refs(&exp), "x"),
            Err(BinaryError::HashMismatch {
                file: platform::exe_name("adb")
            })
        );
    }

    #[test]
    fn detects_missing_file() {
        let t = TempDir::new("missing");
        let exp = setup(&t.0);
        let _ = fs::remove_file(t.0.join(platform::exe_name("scrcpy")));
        assert!(matches!(
            verify_dir(&t.0, &as_refs(&exp), "x"),
            Err(BinaryError::Missing { .. })
        ));
    }

    #[test]
    fn rejects_path_traversal_entries() {
        let t = TempDir::new("trav");
        let mut exp = setup(&t.0);
        exp.push(("../outside".into(), sha(b"x")));
        assert!(matches!(
            verify_dir(&t.0, &as_refs(&exp), "x"),
            Err(BinaryError::PathEscape { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks() {
        let t = TempDir::new("link");
        let outside = TempDir::new("outside");
        let _ = fs::write(outside.0.join("real"), b"adb-binary");
        let exp = setup(&t.0);
        let _ = fs::remove_file(t.0.join("adb"));
        let _ = std::os::unix::fs::symlink(outside.0.join("real"), t.0.join("adb"));
        assert!(matches!(
            verify_dir(&t.0, &as_refs(&exp), "x"),
            Err(BinaryError::PathEscape { .. })
        ));
    }

    #[test]
    fn requires_lock_entries() {
        let t = TempDir::new("nolock");
        assert_eq!(verify_dir(&t.0, &[], "x"), Err(BinaryError::NoLock));
    }

    #[test]
    fn embedded_lock_has_adb_and_scrcpy() {
        let files = expected_files();
        assert!(files.iter().any(|(f, _)| *f == platform::exe_name("adb")));
        assert!(files
            .iter()
            .any(|(f, _)| *f == platform::exe_name("scrcpy")));
        assert!(!SCRCPY_VERSION.is_empty());
    }
}
