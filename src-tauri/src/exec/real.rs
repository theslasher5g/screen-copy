//! Real process runner based on `std::process::Command`.

use super::{ExecError, ExecOutput, ProcessRunner, Program};
use crate::infra::binaries::BinarySet;
use crate::platform;
use std::ffi::OsString;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Upper bound for captured stdout/stderr per call (defence against a
/// misbehaving process filling memory).
const MAX_OUTPUT: u64 = 1024 * 1024;

pub struct RealRunner {
    binaries: BinarySet,
    env: Vec<(OsString, OsString)>,
}

impl RealRunner {
    pub fn new(binaries: BinarySet) -> Self {
        let env = platform::child_env(&binaries.dir, &binaries.adb);
        Self { binaries, env }
    }

    pub fn command(&self, program: Program, args: &[OsString]) -> Command {
        let path = match program {
            Program::Adb => &self.binaries.adb,
            Program::Scrcpy => &self.binaries.scrcpy,
        };
        let mut cmd = Command::new(path);
        cmd.args(args);
        cmd.current_dir(&self.binaries.dir);
        platform::harden_command(&mut cmd, &self.env);
        cmd
    }
}

impl ProcessRunner for RealRunner {
    fn run(
        &self,
        program: Program,
        args: &[OsString],
        timeout: Duration,
    ) -> Result<ExecOutput, ExecError> {
        let mut cmd = self.command(program, args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| ExecError::Spawn(e.kind()))?;

        let stdout = child.stdout.take().map(spawn_reader);
        let stderr = child.stderr.take().map(spawn_reader);

        let status = wait_with_timeout(&mut child, timeout)?;
        let stdout = stdout.map(join_reader).unwrap_or_default();
        let stderr = stderr.map(join_reader).unwrap_or_default();
        Ok(ExecOutput {
            success: status.success(),
            code: status.code(),
            stdout,
            stderr,
        })
    }
}

fn spawn_reader<R: Read + Send + 'static>(r: R) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        // Errors simply end the capture; the exit status is authoritative.
        let _ = r.take(MAX_OUTPUT).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

fn join_reader(h: thread::JoinHandle<String>) -> String {
    h.join().unwrap_or_default()
}

fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
) -> Result<std::process::ExitStatus, ExecError> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                // Kill and reap so no zombie is left behind.
                let _ = child.kill();
                let _ = child.wait();
                return Err(ExecError::Timeout);
            }
            Ok(None) => thread::sleep(Duration::from_millis(15)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ExecError::Io(e.kind()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::args;
    use crate::infra::binaries;

    /// Runs the real, verified adb if the binaries were fetched
    /// (`npm run binaries:fetch`, always done in CI). No phone needed.
    #[test]
    fn real_adb_version_runs_with_hardened_environment() {
        let Ok(set) = binaries::locate_and_verify(None) else {
            eprintln!("skipped: binaries not fetched");
            return;
        };
        let runner = RealRunner::new(set);
        let out = runner.run(Program::Adb, &args(["version"]), Duration::from_secs(10));
        let out = out.unwrap_or_else(|e| panic!("adb failed: {e}"));
        assert!(out.success, "{}", out.stderr);
        assert!(out.stdout.contains("Android Debug Bridge"));
    }

    #[test]
    fn missing_program_is_a_spawn_error() {
        let set = BinarySet {
            dir: std::env::temp_dir(),
            adb: std::env::temp_dir().join("definitely-not-here-adb"),
            scrcpy: std::env::temp_dir().join("definitely-not-here-scrcpy"),
            scrcpy_version: String::new(),
        };
        let runner = RealRunner::new(set);
        let res = runner.run(Program::Adb, &args(["version"]), Duration::from_secs(1));
        assert!(matches!(res, Err(ExecError::Spawn(_))));
    }
}
