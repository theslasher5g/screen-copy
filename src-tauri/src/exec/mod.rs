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
    Scrcpy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitInfo {
    pub success: bool,
    pub code: Option<i32>,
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

/// A long-running child process (scrcpy). Dropping it kills and reaps the
/// process, so no zombie or orphan is left behind.
pub trait ChildProcess: Send {
    /// Non-blocking check whether the process has exited.
    fn try_wait(&mut self) -> Result<Option<ExitInfo>, ExecError>;
    /// Asks the process to quit (SIGTERM on Unix), waits up to `grace`, then
    /// kills it. Always reaps the process.
    fn terminate(&mut self, grace: Duration) -> Option<ExitInfo>;
    /// The last lines of combined stdout/stderr (bounded).
    fn output_tail(&self) -> String;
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

    /// Like [`ProcessRunner::run`], but writes `input` to the child's stdin
    /// (used for secrets such as the pairing code, so they never appear in
    /// the process list).
    fn run_with_stdin(
        &self,
        program: Program,
        args: &[OsString],
        input: &[u8],
        timeout: Duration,
    ) -> Result<ExecOutput, ExecError>;

    /// Starts a long-running program (never through a shell).
    fn spawn(
        &self,
        program: Program,
        args: &[OsString],
    ) -> Result<Box<dyn ChildProcess>, ExecError>;
}

/// Convenience to build an argument vector from string slices.
pub fn args<I, S>(items: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    items.into_iter().map(Into::into).collect()
}
