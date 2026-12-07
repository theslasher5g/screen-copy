//! Windows-specific process handling.

use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::sync::OnceLock;

/// A job object with KILL_ON_JOB_CLOSE. Every child is assigned to it; when
/// this process exits or crashes, Windows closes the handle and terminates
/// all children (no orphaned scrcpy/adb).
fn job() -> Option<&'static win32job::Job> {
    static JOB: OnceLock<Option<win32job::Job>> = OnceLock::new();
    JOB.get_or_init(|| {
        let job = win32job::Job::create().ok()?;
        let mut info = job.query_extended_limit_info().ok()?;
        info.limit_kill_on_job_close();
        job.set_extended_limit_info(&info).ok()?;
        Some(job)
    })
    .as_ref()
}

pub fn kill_with_parent(_cmd: &mut Command) {}

/// Assigns a freshly spawned child to the job object.
pub fn after_spawn(child: &Child) {
    if let Some(job) = job() {
        let _ = job.assign_process(child.as_raw_handle() as isize);
    }
}

/// Windows has no SIGTERM for console programs; termination happens via kill.
pub fn request_terminate(_child: &Child) {}
