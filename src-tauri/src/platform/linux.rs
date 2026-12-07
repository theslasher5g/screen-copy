//! Linux-specific process handling.

use std::process::{Child, Command};

/// Makes the kernel send SIGTERM to the child when the thread that spawned it
/// dies, i.e. when this app crashes or is killed. Without this an orphaned
/// scrcpy would keep mirroring after a crash.
///
/// Must be called from a long-lived thread (PDEATHSIG fires when the
/// *spawning thread* exits); see `exec::real::Spawner`.
#[allow(unsafe_code)]
pub fn kill_with_parent(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    let parent = rustix::process::getpid();
    // SAFETY: the closure runs in the forked child before exec. It only calls
    // async-signal-safe raw syscalls via rustix (prctl, getppid); no
    // allocation, no locks, no access to shared state of the parent.
    unsafe {
        cmd.pre_exec(move || {
            rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::TERM))
                .map_err(std::io::Error::from)?;
            // The parent may have died between fork and prctl.
            if rustix::process::getppid() != Some(parent) {
                return Err(std::io::Error::other("parent exited"));
            }
            Ok(())
        });
    }
}

/// Politely asks the child to quit (scrcpy restores the phone's screen state
/// on a clean shutdown).
pub fn request_terminate(child: &Child) {
    let pid = rustix::process::Pid::from_child(child);
    let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
}

/// True if a rules file for Android devices exists (e.g. `51-android.rules`
/// from `android-sdk-platform-tools-common`, or `android-udev-rules`).
pub fn udev_rules_found() -> bool {
    const DIRS: [&str; 4] = [
        "/etc/udev/rules.d",
        "/run/udev/rules.d",
        "/usr/lib/udev/rules.d",
        "/lib/udev/rules.d",
    ];
    DIRS.iter().any(|d| {
        std::fs::read_dir(d).is_ok_and(|rd| {
            rd.filter_map(Result::ok).any(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                n.ends_with(".rules") && (n.contains("android") || n.contains("adb"))
            })
        })
    })
}
