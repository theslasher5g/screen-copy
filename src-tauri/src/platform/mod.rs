//! Platform-specific details: executable names, child-process environment and
//! process creation flags. Everything OS-dependent lives here.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{kill_with_parent, request_terminate};
#[cfg(windows)]
pub use windows::{kill_with_parent, request_terminate};

/// Linux: is a udev rule for Android devices installed? Only looks at file
/// names in the standard rule directories (a heuristic: newer systemd ships
/// its own rules, so "not found" is a hint, never proof). False elsewhere.
pub fn udev_rules_found() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::udev_rules_found()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Hook after a child process was spawned (Windows: assign to job object).
pub fn after_spawn(_child: &std::process::Child) {
    #[cfg(windows)]
    windows::after_spawn(_child);
}

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

/// adb server address. Pinned to the loopback interface so the server never
/// listens on the LAN (adb would only do that with `-a`, which we never pass).
pub const ADB_SERVER_SOCKET: &str = "tcp:localhost:5037";

pub fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_owned()
    }
}

/// Environment variables passed through to adb/scrcpy. Everything else is
/// dropped (`env_clear`) so that e.g. `ADB_VENDOR_KEYS`, `ANDROID_ADB_SERVER_ADDRESS`,
/// `LD_PRELOAD` or a manipulated `PATH` cannot influence the child processes.
#[cfg(windows)]
const PASSTHROUGH_ENV: &[&str] = &[
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "TEMP",
    "TMP",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
];

#[cfg(not(windows))]
const PASSTHROUGH_ENV: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
    "PULSE_SERVER",
    "PULSE_RUNTIME_PATH",
    "PIPEWIRE_RUNTIME_DIR",
];

/// Builds the complete environment for a child process.
pub fn child_env(binaries_dir: &Path, adb_path: &Path) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = PASSTHROUGH_ENV
        .iter()
        .filter_map(|k| std::env::var_os(k).map(|v| (OsString::from(k), v)))
        .collect();
    env.push(("ADB_SERVER_SOCKET".into(), ADB_SERVER_SOCKET.into()));
    // Built-in mDNS discovery (needed to find the phone's changing port).
    env.push(("ADB_MDNS_OPENSCREEN".into(), "1".into()));
    // scrcpy uses $ADB to find adb: point it at the verified binary.
    env.push(("ADB".into(), adb_path.as_os_str().to_owned()));
    env.push(("PATH".into(), minimal_path(binaries_dir)));
    env
}

fn minimal_path(binaries_dir: &Path) -> OsString {
    let mut p = OsString::from(binaries_dir.as_os_str());
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        p.push(";");
        p.push(&root);
        p.push("\\System32");
    } else {
        p.push(":/usr/bin:/bin");
    }
    p
}

/// Applies environment, stdio and OS-specific flags to a command.
pub fn harden_command(cmd: &mut Command, env: &[(OsString, OsString)]) {
    cmd.env_clear();
    cmd.envs(env.iter().map(|(k, v)| (k, v)));
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashing up for adb calls.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Removes the Windows verbatim prefix (`\\?\C:\…` → `C:\…`) that
/// `canonicalize` produces, because some tools (and scrcpy's `$ADB`) do not
/// accept it. UNC verbatim paths are left untouched. No-op elsewhere.
pub fn simplify_path(p: &Path) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
            return std::path::PathBuf::from(rest);
        }
    }
    p.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn child_env_contains_only_allowed_keys() {
        let dir = PathBuf::from("bin");
        let env = child_env(&dir, &dir.join("adb"));
        let allowed: Vec<&str> = PASSTHROUGH_ENV
            .iter()
            .copied()
            .chain(["ADB_SERVER_SOCKET", "ADB_MDNS_OPENSCREEN", "ADB", "PATH"])
            .collect();
        for (k, _) in &env {
            let k = k.to_string_lossy();
            assert!(allowed.contains(&k.as_ref()), "unexpected env var {k}");
        }
        assert!(env
            .iter()
            .any(|(k, v)| k == "ADB_SERVER_SOCKET" && v == ADB_SERVER_SOCKET));
    }

    #[test]
    fn server_socket_is_loopback() {
        assert!(ADB_SERVER_SOCKET.starts_with("tcp:localhost:"));
    }

    #[test]
    fn simplifies_verbatim_drive_paths_only() {
        assert_eq!(
            simplify_path(Path::new(r"\\?\C:\Program Files\x")),
            PathBuf::from(r"C:\Program Files\x")
        );
        assert_eq!(
            simplify_path(Path::new(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share")
        );
        assert_eq!(
            simplify_path(Path::new("/usr/lib/x")),
            PathBuf::from("/usr/lib/x")
        );
    }

    #[test]
    fn path_starts_with_binaries_dir() {
        let p = minimal_path(Path::new("bindir"));
        assert!(p.to_string_lossy().starts_with("bindir"));
    }
}
