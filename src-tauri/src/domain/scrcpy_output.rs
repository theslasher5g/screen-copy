//! Classification of how a scrcpy process ended, based on its exit code and
//! the tail of its output. The output is untrusted and only matched against
//! known phrases; any free text forwarded to the UI is scrubbed.

use crate::domain::redact::scrub_text;
use serde::Serialize;

/// scrcpy exit codes (app/src/scrcpy.h).
pub const EXIT_SUCCESS: i32 = 0;
pub const EXIT_DISCONNECTED: i32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum MirrorEnd {
    /// Stopped by the user via this app.
    Stopped,
    /// The scrcpy window was closed.
    WindowClosed,
    /// The device disconnected during mirroring.
    DeviceDisconnected,
    /// scrcpy failed; `kind` selects a translated explanation.
    Failed { kind: FailureKind, detail: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    Unauthorized,
    DeviceNotFound,
    UhidUnsupported,
    AudioUnsupported,
    EncoderFailed,
    /// No graphical session (SDL could not open a video device).
    NoDisplay,
    Unknown,
}

pub fn classify_exit(code: Option<i32>, tail: &str) -> MirrorEnd {
    match code {
        Some(EXIT_SUCCESS) => MirrorEnd::WindowClosed,
        Some(EXIT_DISCONNECTED) => MirrorEnd::DeviceDisconnected,
        _ => MirrorEnd::Failed {
            kind: failure_kind(tail),
            detail: error_detail(tail),
        },
    }
}

fn failure_kind(tail: &str) -> FailureKind {
    let t = tail.to_ascii_lowercase();
    if t.contains("could not initialize sdl video") || t.contains("no available video device") {
        FailureKind::NoDisplay
    } else if t.contains("unauthorized") || t.contains("not authorized") {
        FailureKind::Unauthorized
    } else if t.contains("could not find any adb device")
        || t.contains("device not found")
        || t.contains("no devices/emulators found")
    {
        FailureKind::DeviceNotFound
    } else if t.contains("uhid") {
        FailureKind::UhidUnsupported
    } else if t.contains("audio") && (t.contains("not supported") || t.contains("could not")) {
        FailureKind::AudioUnsupported
    } else if t.contains("encoder")
        || t.contains("mediacodec")
        || t.contains("could not open video")
    {
        FailureKind::EncoderFailed
    } else {
        FailureKind::Unknown
    }
}

/// Last few `ERROR:` lines (or the last line), scrubbed and length-limited.
fn error_detail(tail: &str) -> String {
    let errors: Vec<&str> = tail.lines().filter(|l| l.contains("ERROR")).collect();
    let picked: Vec<&str> = if errors.is_empty() {
        tail.lines().rev().take(1).collect()
    } else {
        errors.iter().rev().take(3).rev().copied().collect()
    };
    let text = scrub_text(&picked.join(" | "));
    text.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes() {
        assert_eq!(classify_exit(Some(0), ""), MirrorEnd::WindowClosed);
        assert_eq!(classify_exit(Some(2), ""), MirrorEnd::DeviceDisconnected);
    }

    #[test]
    fn classifies_known_failures() {
        let cases = [
            ("ERROR: Device is unauthorized", FailureKind::Unauthorized),
            (
                "ERROR: Could not find any ADB device",
                FailureKind::DeviceNotFound,
            ),
            (
                "ERROR: Could not create UHID keyboard",
                FailureKind::UhidUnsupported,
            ),
            (
                "WARN: Audio disabled: not supported before Android 11",
                FailureKind::AudioUnsupported,
            ),
            (
                "ERROR: Encoder error: MediaCodec failed",
                FailureKind::EncoderFailed,
            ),
            (
                "ERROR: Could not initialize SDL video: No available video device\nERROR: Could not list ADB devices",
                FailureKind::NoDisplay,
            ),
            ("ERROR: something else", FailureKind::Unknown),
        ];
        for (tail, kind) in cases {
            match classify_exit(Some(1), tail) {
                MirrorEnd::Failed { kind: k, .. } => assert_eq!(k, kind, "{tail}"),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn detail_is_scrubbed_and_limited() {
        let tail = format!(
            "INFO: starting\nERROR: adb connect 192.168.1.20:37123 failed\nERROR: {}",
            "x".repeat(400)
        );
        match classify_exit(Some(1), &tail) {
            MirrorEnd::Failed { detail, .. } => {
                assert!(!detail.contains("192.168"));
                assert!(detail.chars().count() <= 300);
                assert!(!detail.contains("INFO"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn killed_without_code_is_failure() {
        assert!(matches!(classify_exit(None, ""), MirrorEnd::Failed { .. }));
    }
}
