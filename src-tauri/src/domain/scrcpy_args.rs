//! Mirror options and the scrcpy argument builder.
//!
//! Options arrive from the UI as JSON and are validated against fixed ranges.
//! The builder emits a fixed set of flags only, each as its own argument
//! (never a shell string). It cannot produce `--tcpip`, `--otg`, recording or
//! any other flag not listed here.

use crate::domain::validate::Serial;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    /// Android system API (default, works everywhere).
    Sdk,
    /// Simulated physical HID keyboard/mouse (better for games / layouts).
    Uhid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MirrorOptions {
    /// Longest edge in pixels; `None` = device resolution.
    pub max_size: Option<u16>,
    /// Video bit rate in kbit/s.
    pub video_bit_rate_kbps: u32,
    /// Frame-rate limit; `None` = no limit.
    pub max_fps: Option<u16>,
    pub turn_screen_off: bool,
    pub stay_awake: bool,
    pub audio: bool,
    pub input_mode: InputMode,
    /// Sync the clipboard between computer and phone in both directions.
    /// Off by default: a password copied on one side must not land on the
    /// other. (`#[serde(default)]` keeps settings files from before this
    /// option loadable.)
    #[serde(default)]
    pub clipboard_sync: bool,
    /// Keep the phone window above other windows.
    #[serde(default)]
    pub always_on_top: bool,
    /// No window frame. Off by default: on some window managers (and on
    /// Wayland) a borderless window is hard to move or close.
    #[serde(default)]
    pub borderless: bool,
}

impl Default for MirrorOptions {
    fn default() -> Self {
        Self {
            max_size: Some(1920),
            video_bit_rate_kbps: 8_000,
            max_fps: Some(60),
            turn_screen_off: false,
            stay_awake: true,
            audio: true,
            input_mode: InputMode::Sdk,
            clipboard_sync: false,
            always_on_top: false,
            borderless: false,
        }
    }
}

pub const MAX_SIZE_RANGE: (u16, u16) = (240, 4096);
pub const BIT_RATE_RANGE_KBPS: (u32, u32) = (500, 100_000);
pub const FPS_RANGE: (u16, u16) = (5, 144);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid option: {field}")]
pub struct OptionError {
    pub field: &'static str,
}

impl MirrorOptions {
    pub fn validate(&self) -> Result<(), OptionError> {
        let in_range = |v, (lo, hi)| v >= lo && v <= hi;
        if let Some(s) = self.max_size {
            if !in_range(s, MAX_SIZE_RANGE) {
                return Err(OptionError { field: "maxSize" });
            }
        }
        if !(BIT_RATE_RANGE_KBPS.0..=BIT_RATE_RANGE_KBPS.1).contains(&self.video_bit_rate_kbps) {
            return Err(OptionError {
                field: "videoBitRateKbps",
            });
        }
        if let Some(f) = self.max_fps {
            if !in_range(f, FPS_RANGE) {
                return Err(OptionError { field: "maxFps" });
            }
        }
        Ok(())
    }
}

/// Window title shown by scrcpy. Only a sanitized model name is included.
pub fn window_title(model: Option<&str>) -> String {
    match model {
        Some(m)
            if !m.is_empty()
                && m.len() <= 64
                && m.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')) =>
        {
            format!("Screen Copy · {}", m.replace('_', " "))
        }
        _ => "Screen Copy".to_owned(),
    }
}

/// Builds the scrcpy argument vector. Options must have been validated.
pub fn build_args(serial: &Serial, opts: &MirrorOptions, title: &str) -> Vec<OsString> {
    let mut a: Vec<String> = Vec::with_capacity(12);
    a.push(format!("--serial={}", serial.as_str()));
    a.push(format!("--window-title={title}"));
    if let Some(s) = opts.max_size {
        a.push(format!("--max-size={s}"));
    }
    a.push(format!("--video-bit-rate={}K", opts.video_bit_rate_kbps));
    if let Some(f) = opts.max_fps {
        a.push(format!("--max-fps={f}"));
    }
    if opts.turn_screen_off {
        a.push("--turn-screen-off".into());
    }
    if opts.stay_awake {
        a.push("--stay-awake".into());
    }
    if !opts.audio {
        a.push("--no-audio".into());
    }
    // scrcpy syncs the clipboard in both directions unless told otherwise.
    if !opts.clipboard_sync {
        a.push("--no-clipboard-autosync".into());
    }
    if opts.always_on_top {
        a.push("--always-on-top".into());
    }
    if opts.borderless {
        a.push("--window-borderless".into());
    }
    match opts.input_mode {
        InputMode::Sdk => {
            a.push("--keyboard=sdk".into());
            a.push("--mouse=sdk".into());
        }
        InputMode::Uhid => {
            a.push("--keyboard=uhid".into());
            a.push("--mouse=uhid".into());
        }
    }
    a.into_iter().map(OsString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serial() -> Serial {
        Serial::parse("ABC123").unwrap_or_else(|_| unreachable!())
    }

    fn strs(v: &[OsString]) -> Vec<String> {
        v.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn default_options_are_valid() {
        assert_eq!(MirrorOptions::default().validate(), Ok(()));
    }

    #[test]
    fn builds_default_args() {
        let args = strs(&build_args(
            &serial(),
            &MirrorOptions::default(),
            "Screen Copy",
        ));
        assert_eq!(
            args,
            vec![
                "--serial=ABC123",
                "--window-title=Screen Copy",
                "--max-size=1920",
                "--video-bit-rate=8000K",
                "--max-fps=60",
                "--stay-awake",
                "--no-clipboard-autosync",
                "--keyboard=sdk",
                "--mouse=sdk",
            ]
        );
    }

    #[test]
    fn builds_all_flags() {
        let opts = MirrorOptions {
            max_size: None,
            video_bit_rate_kbps: 2_000,
            max_fps: None,
            turn_screen_off: true,
            stay_awake: false,
            audio: false,
            input_mode: InputMode::Uhid,
            clipboard_sync: false,
            always_on_top: true,
            borderless: true,
        };
        let args = strs(&build_args(&serial(), &opts, "T"));
        assert_eq!(
            args,
            vec![
                "--serial=ABC123",
                "--window-title=T",
                "--video-bit-rate=2000K",
                "--turn-screen-off",
                "--no-audio",
                "--no-clipboard-autosync",
                "--always-on-top",
                "--window-borderless",
                "--keyboard=uhid",
                "--mouse=uhid",
            ]
        );
    }

    #[test]
    fn never_emits_forbidden_flags() {
        for input_mode in [InputMode::Sdk, InputMode::Uhid] {
            for b in [false, true] {
                let opts = MirrorOptions {
                    max_size: None,
                    video_bit_rate_kbps: 500,
                    max_fps: None,
                    turn_screen_off: b,
                    stay_awake: b,
                    audio: b,
                    input_mode,
                    clipboard_sync: b,
                    always_on_top: b,
                    borderless: b,
                };
                for a in strs(&build_args(&serial(), &opts, "T")) {
                    for bad in ["tcpip", "otg", "record", "select-tcpip", "kill-adb", "aoa"] {
                        assert!(!a.contains(bad), "{a}");
                    }
                    assert!(a.starts_with("--"));
                }
            }
        }
    }

    #[test]
    fn clipboard_sync_is_off_unless_asked_for() {
        let off = strs(&build_args(&serial(), &MirrorOptions::default(), "T"));
        assert!(off.contains(&"--no-clipboard-autosync".to_owned()));
        let on = MirrorOptions {
            clipboard_sync: true,
            ..MirrorOptions::default()
        };
        let on = strs(&build_args(&serial(), &on, "T"));
        assert!(!on.iter().any(|a| a.contains("clipboard")));
        // Window flags only appear when switched on.
        assert!(!off
            .iter()
            .any(|a| a == "--always-on-top" || a == "--window-borderless"));
    }

    #[test]
    fn options_from_before_the_new_fields_still_load() {
        let old = r#"{"maxSize":1024,"videoBitRateKbps":4000,"maxFps":30,"turnScreenOff":true,"stayAwake":false,"audio":false,"inputMode":"uhid"}"#;
        let o = serde_json::from_str::<MirrorOptions>(old).unwrap_or_default();
        assert!(!o.clipboard_sync && !o.always_on_top && !o.borderless);
        assert_eq!(o.max_size, Some(1024));
    }

    #[test]
    fn rejects_out_of_range_values() {
        let base = MirrorOptions::default();
        let bad = [
            MirrorOptions {
                max_size: Some(100),
                ..base.clone()
            },
            MirrorOptions {
                max_size: Some(10_000),
                ..base.clone()
            },
            MirrorOptions {
                video_bit_rate_kbps: 10,
                ..base.clone()
            },
            MirrorOptions {
                video_bit_rate_kbps: 1_000_000,
                ..base.clone()
            },
            MirrorOptions {
                max_fps: Some(0),
                ..base.clone()
            },
            MirrorOptions {
                max_fps: Some(500),
                ..base.clone()
            },
        ];
        for o in bad {
            assert!(o.validate().is_err(), "{o:?}");
        }
    }

    #[test]
    fn deserialization_is_strict() {
        let ok = r#"{"maxSize":1024,"videoBitRateKbps":4000,"maxFps":30,"turnScreenOff":true,"stayAwake":false,"audio":false,"inputMode":"uhid"}"#;
        assert!(serde_json::from_str::<MirrorOptions>(ok).is_ok());
        // Unknown field (e.g. an attempt to inject extra flags).
        let extra = r#"{"maxSize":1024,"videoBitRateKbps":4000,"maxFps":30,"turnScreenOff":true,"stayAwake":false,"audio":false,"inputMode":"uhid","extraArgs":["--tcpip"]}"#;
        assert!(serde_json::from_str::<MirrorOptions>(extra).is_err());
        // Wrong types / unknown enum values.
        let bad_mode = ok.replace("uhid", "aoa");
        assert!(serde_json::from_str::<MirrorOptions>(&bad_mode).is_err());
        let neg = ok.replace("4000", "-1");
        assert!(serde_json::from_str::<MirrorOptions>(&neg).is_err());
    }

    #[test]
    fn window_title_is_sanitized() {
        assert_eq!(window_title(Some("A065")), "Screen Copy · A065");
        assert_eq!(window_title(Some("Phone_3")), "Screen Copy · Phone 3");
        assert_eq!(window_title(Some("x\"; rm")), "Screen Copy");
        assert_eq!(window_title(None), "Screen Copy");
    }
}
