//! Scriptable fake runner for tests: records every call and answers with
//! pre-programmed responses.

use super::{ChildProcess, ExecError, ExecOutput, ExitInfo, ProcessRunner, Program};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Call = (Program, Vec<String>);

#[derive(Default)]
pub struct FakeRunner {
    calls: Mutex<Vec<Call>>,
    stdin: Mutex<Vec<Vec<u8>>>,
    queue: Mutex<VecDeque<Result<ExecOutput, ExecError>>>,
    children: Mutex<VecDeque<Result<FakeChildCtl, ExecError>>>,
}

#[derive(Default)]
struct CtlState {
    exit: Option<ExitInfo>,
    tail: String,
    terminated: bool,
    dropped: bool,
}

/// Test-side handle controlling a spawned fake child.
#[derive(Clone, Default)]
pub struct FakeChildCtl(Arc<Mutex<CtlState>>);

impl FakeChildCtl {
    pub fn new() -> Self {
        Self::default()
    }
    /// Makes the child exit with `code` (as if scrcpy ended on its own).
    pub fn exit(&self, code: i32, tail: &str) {
        if let Ok(mut s) = self.0.lock() {
            s.exit = Some(ExitInfo {
                success: code == 0,
                code: Some(code),
            });
            tail.clone_into(&mut s.tail);
        }
    }
    pub fn was_terminated(&self) -> bool {
        self.0.lock().map(|s| s.terminated).unwrap_or(false)
    }
    pub fn was_dropped(&self) -> bool {
        self.0.lock().map(|s| s.dropped).unwrap_or(false)
    }
}

struct FakeChild(FakeChildCtl);

impl ChildProcess for FakeChild {
    fn try_wait(&mut self) -> Result<Option<ExitInfo>, ExecError> {
        Ok(self.0 .0.lock().ok().and_then(|s| s.exit))
    }
    fn terminate(&mut self, _grace: Duration) -> Option<ExitInfo> {
        let mut s = self.0 .0.lock().ok()?;
        s.terminated = true;
        if s.exit.is_none() {
            s.exit = Some(ExitInfo {
                success: false,
                code: None,
            });
        }
        s.exit
    }
    fn output_tail(&self) -> String {
        self.0 .0.lock().map(|s| s.tail.clone()).unwrap_or_default()
    }
}

impl Drop for FakeChild {
    fn drop(&mut self) {
        if let Ok(mut s) = self.0 .0.lock() {
            s.dropped = true;
        }
    }
}

impl FakeRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ok(stdout: &str) -> Result<ExecOutput, ExecError> {
        Ok(ExecOutput {
            success: true,
            code: Some(0),
            stdout: stdout.to_owned(),
            stderr: String::new(),
        })
    }

    pub fn fail(code: i32, stderr: &str) -> Result<ExecOutput, ExecError> {
        Ok(ExecOutput {
            success: false,
            code: Some(code),
            stdout: String::new(),
            stderr: stderr.to_owned(),
        })
    }

    /// Queues a response returned for the next `run` call.
    pub fn push(&self, r: Result<ExecOutput, ExecError>) {
        if let Ok(mut q) = self.queue.lock() {
            q.push_back(r);
        }
    }

    /// Queues the result of the next `spawn` call and returns its control handle.
    pub fn push_child(&self) -> FakeChildCtl {
        let ctl = FakeChildCtl::new();
        if let Ok(mut q) = self.children.lock() {
            q.push_back(Ok(ctl.clone()));
        }
        ctl
    }

    pub fn push_spawn_error(&self, e: ExecError) {
        if let Ok(mut q) = self.children.lock() {
            q.push_back(Err(e));
        }
    }

    /// Everything written to stdin, per `run_with_stdin` call.
    pub fn stdin_inputs(&self) -> Vec<Vec<u8>> {
        self.stdin.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }

    fn record(&self, program: Program, args: &[OsString]) {
        let call: Call = (
            program,
            args.iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
        );
        if let Ok(mut c) = self.calls.lock() {
            c.push(call);
        }
    }
}

impl ProcessRunner for FakeRunner {
    fn run(
        &self,
        program: Program,
        args: &[OsString],
        _timeout: Duration,
    ) -> Result<ExecOutput, ExecError> {
        self.record(program, args);
        self.queue
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .unwrap_or_else(|| Self::fail(1, "fake: no response configured"))
    }

    fn run_with_stdin(
        &self,
        program: Program,
        args: &[OsString],
        input: &[u8],
        timeout: Duration,
    ) -> Result<ExecOutput, ExecError> {
        if let Ok(mut s) = self.stdin.lock() {
            s.push(input.to_vec());
        }
        self.run(program, args, timeout)
    }

    fn spawn(
        &self,
        program: Program,
        args: &[OsString],
    ) -> Result<Box<dyn ChildProcess>, ExecError> {
        self.record(program, args);
        let next = self
            .children
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .unwrap_or(Err(ExecError::Spawn(std::io::ErrorKind::NotFound)));
        next.map(|ctl| Box::new(FakeChild(ctl)) as Box<dyn ChildProcess>)
    }
}
