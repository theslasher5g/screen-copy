//! Helpers shared by unit tests.

use crate::infra::binaries::hex;
use std::fs;
use std::path::PathBuf;

/// A unique temporary directory that is removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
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
