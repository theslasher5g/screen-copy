//! Scriptable fake runner for tests: records every call and answers with
//! pre-programmed responses.

use super::{ExecError, ExecOutput, ProcessRunner, Program};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::sync::Mutex;
use std::time::Duration;

pub type Call = (Program, Vec<String>);

#[derive(Default)]
pub struct FakeRunner {
    calls: Mutex<Vec<Call>>,
    queue: Mutex<VecDeque<Result<ExecOutput, ExecError>>>,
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

    /// Queues a response returned for the next call.
    pub fn push(&self, r: Result<ExecOutput, ExecError>) {
        if let Ok(mut q) = self.queue.lock() {
            q.push_back(r);
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

impl ProcessRunner for FakeRunner {
    fn run(
        &self,
        program: Program,
        args: &[OsString],
        _timeout: Duration,
    ) -> Result<ExecOutput, ExecError> {
        let call: Call = (
            program,
            args.iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
        );
        if let Ok(mut c) = self.calls.lock() {
            c.push(call.clone());
        }
        self.queue
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .unwrap_or_else(|| Self::fail(1, "fake: no response configured"))
    }
}
