//! Real process runner based on `std::process::Command`.

use super::{ChildProcess, ExecError, ExecOutput, ExitInfo, ProcessRunner, Program};
use crate::infra::binaries::BinarySet;
use crate::platform;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Upper bound for captured stdout/stderr per call (defence against a
/// misbehaving process filling memory).
const MAX_OUTPUT: u64 = 1024 * 1024;
/// Lines kept from a long-running process's output.
const TAIL_LINES: usize = 40;
/// Max length of a single captured line.
const MAX_LINE: usize = 500;

type SpawnRequest = (Command, mpsc::Sender<std::io::Result<Child>>);

/// All children are spawned from one dedicated, long-lived thread: on Linux
/// the parent-death signal is tied to the spawning *thread*, so spawning from
/// short-lived worker threads would kill scrcpy when that thread exits.
struct Spawner {
    tx: Mutex<mpsc::Sender<SpawnRequest>>,
}

impl Spawner {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel::<SpawnRequest>();
        let started = thread::Builder::new()
            .name("process-spawner".into())
            .spawn(move || {
                for (mut cmd, reply) in rx {
                    let res = cmd.spawn();
                    if let Ok(child) = &res {
                        platform::after_spawn(child);
                    }
                    let _ = reply.send(res);
                }
            });
        if started.is_err() {
            eprintln!("error: could not start process spawner thread");
        }
        Self { tx: Mutex::new(tx) }
    }

    fn spawn(&self, mut cmd: Command) -> Result<Child, ExecError> {
        platform::kill_with_parent(&mut cmd);
        let (reply_tx, reply_rx) = mpsc::channel();
        let sent = self
            .tx
            .lock()
            .map_err(|_| ExecError::Spawn(std::io::ErrorKind::Other))?
            .send((cmd, reply_tx));
        if sent.is_err() {
            return Err(ExecError::Spawn(std::io::ErrorKind::Other));
        }
        reply_rx
            .recv()
            .map_err(|_| ExecError::Spawn(std::io::ErrorKind::Other))?
            .map_err(|e| ExecError::Spawn(e.kind()))
    }
}

pub struct RealRunner {
    binaries: BinarySet,
    env: Vec<(OsString, OsString)>,
    spawner: Spawner,
}

impl RealRunner {
    pub fn new(binaries: BinarySet) -> Self {
        let env = platform::child_env(&binaries.dir, &binaries.adb);
        Self {
            binaries,
            env,
            spawner: Spawner::new(),
        }
    }

    fn command(&self, program: Program, args: &[OsString]) -> Command {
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
        let mut child = self.spawner.spawn(cmd)?;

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

    fn run_with_stdin(
        &self,
        program: Program,
        args: &[OsString],
        input: &[u8],
        timeout: Duration,
    ) -> Result<ExecOutput, ExecError> {
        let mut cmd = self.command(program, args);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = self.spawner.spawn(cmd)?;
        if let Some(mut stdin) = child.stdin.take() {
            // Small payload: fits into the pipe buffer, cannot block. Dropping
            // `stdin` closes the pipe so the child sees EOF.
            if let Err(e) = stdin.write_all(input) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ExecError::Io(e.kind()));
            }
        }
        let stdout = child.stdout.take().map(spawn_reader);
        let stderr = child.stderr.take().map(spawn_reader);
        let status = wait_with_timeout(&mut child, timeout)?;
        Ok(ExecOutput {
            success: status.success(),
            code: status.code(),
            stdout: stdout.map(join_reader).unwrap_or_default(),
            stderr: stderr.map(join_reader).unwrap_or_default(),
        })
    }

    fn spawn(
        &self,
        program: Program,
        args: &[OsString],
    ) -> Result<Box<dyn ChildProcess>, ExecError> {
        let mut cmd = self.command(program, args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = self.spawner.spawn(cmd)?;
        let tail = Arc::new(Mutex::new(VecDeque::with_capacity(TAIL_LINES)));
        if let Some(out) = child.stdout.take() {
            spawn_line_reader(out, tail.clone());
        }
        if let Some(err) = child.stderr.take() {
            spawn_line_reader(err, tail.clone());
        }
        Ok(Box::new(RealChild {
            child,
            tail,
            exited: None,
        }))
    }
}

struct RealChild {
    child: Child,
    tail: Arc<Mutex<VecDeque<String>>>,
    exited: Option<ExitInfo>,
}

fn exit_info(status: std::process::ExitStatus) -> ExitInfo {
    ExitInfo {
        success: status.success(),
        code: status.code(),
    }
}

impl ChildProcess for RealChild {
    fn try_wait(&mut self) -> Result<Option<ExitInfo>, ExecError> {
        if self.exited.is_some() {
            return Ok(self.exited);
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.exited = Some(exit_info(status));
                Ok(self.exited)
            }
            Ok(None) => Ok(None),
            Err(e) => Err(ExecError::Io(e.kind())),
        }
    }

    fn terminate(&mut self, grace: Duration) -> Option<ExitInfo> {
        if let Ok(Some(info)) = self.try_wait() {
            return Some(info);
        }
        platform::request_terminate(&self.child);
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            if let Ok(Some(info)) = self.try_wait() {
                return Some(info);
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let status = self.child.wait().ok().map(exit_info);
        self.exited = status;
        status
    }

    fn output_tail(&self) -> String {
        self.tail
            .lock()
            .map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n"))
            .unwrap_or_default()
    }
}

impl Drop for RealChild {
    fn drop(&mut self) {
        if self.exited.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn spawn_line_reader<R: Read + Send + 'static>(r: R, tail: Arc<Mutex<VecDeque<String>>>) {
    let _ = thread::Builder::new()
        .name("child-output".into())
        .spawn(move || {
            let reader = BufReader::new(r.take(64 * MAX_OUTPUT));
            for line in reader.split(b'\n') {
                let Ok(line) = line else { break };
                let mut text = String::from_utf8_lossy(&line).trim_end().to_owned();
                if text.is_empty() {
                    continue;
                }
                text.truncate(text.floor_char_boundary(MAX_LINE));
                if let Ok(mut t) = tail.lock() {
                    if t.len() == TAIL_LINES {
                        t.pop_front();
                    }
                    t.push_back(text);
                }
            }
        });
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

    /// Tests that talk to the real adb server run one at a time (one of them
    /// kills the server, which would end the others' processes).
    static REAL_ADB: Mutex<()> = Mutex::new(());

    /// Runs the real, verified adb if the binaries were fetched
    /// (`npm run binaries:fetch`, always done in CI). No phone needed.
    #[test]
    fn real_adb_version_runs_with_hardened_environment() {
        let _guard = REAL_ADB.lock();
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

    /// Long-running real process: `adb wait-for-device` blocks without a phone.
    #[test]
    fn real_spawn_and_terminate_reaps_process() {
        let _guard = REAL_ADB.lock();
        let Ok(set) = binaries::locate_and_verify(None) else {
            eprintln!("skipped: binaries not fetched");
            return;
        };
        let runner = RealRunner::new(set);
        let child = runner.spawn(Program::Adb, &args(["wait-for-device"]));
        let mut child = child.unwrap_or_else(|e| panic!("spawn failed: {e}"));
        thread::sleep(Duration::from_millis(300));
        assert!(matches!(child.try_wait(), Ok(None)), "should still run");
        let started = Instant::now();
        let info = child.terminate(Duration::from_secs(3));
        assert!(info.is_some(), "process must be reaped");
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = runner.run(
            Program::Adb,
            &args(["kill-server"]),
            Duration::from_secs(10),
        );
    }

    /// Linux: when the spawning thread goes away (here: the runner and its
    /// spawner thread are dropped; in production: the app crashes), the kernel
    /// sends SIGTERM to the child via PR_SET_PDEATHSIG.
    #[cfg(target_os = "linux")]
    #[test]
    fn child_dies_with_spawner_thread() {
        let _guard = REAL_ADB.lock();
        let Ok(set) = binaries::locate_and_verify(None) else {
            eprintln!("skipped: binaries not fetched");
            return;
        };
        let runner = RealRunner::new(set.clone());
        let child = runner.spawn(Program::Adb, &args(["wait-for-device"]));
        let mut child = child.unwrap_or_else(|e| panic!("spawn failed: {e}"));
        thread::sleep(Duration::from_millis(300));
        drop(runner);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut exited = false;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                exited = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(exited, "child must exit when its spawner thread dies");
        let cleanup = RealRunner::new(set);
        let _ = cleanup.run(
            Program::Adb,
            &args(["kill-server"]),
            Duration::from_secs(10),
        );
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
