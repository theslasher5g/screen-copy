//! Process execution behind a trait so the domain and service layers can be
//! tested with a fake (no phone, no adb needed).

#[cfg(test)]
pub mod fake;
pub mod real;

use std::ffi::OsString;
use std::time::Duration;

/// The only programs this application can ever start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Program {
    Adb,
    #[expect(dead_code, reason = "scrcpy is started from step c on")]
    Scrcpy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("process could not be started: {0}")]
    Spawn(std::io::ErrorKind),
    #[error("process timed out")]
    Timeout,
    #[error("i/o error while running process: {0}")]
    Io(std::io::ErrorKind),
}

pub trait ProcessRunner: Send + Sync {
    /// Runs a program to completion with the given arguments (never through a
    /// shell) and a hard timeout; the process is killed when it expires.
    fn run(
        &self,
        program: Program,
        args: &[OsString],
        timeout: Duration,
    ) -> Result<ExecOutput, ExecError>;
}

/// Convenience to build an argument vector from string slices.
pub fn args<I, S>(items: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    items.into_iter().map(Into::into).collect()
}
