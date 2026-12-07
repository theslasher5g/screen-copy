//! Stable error codes sent to the UI. The UI maps each code to a translated
//! message with a concrete next step. Errors never carry IPs, serials or
//! pairing codes; free-text details are scrubbed before they are attached.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case", tag = "code")]
pub enum AppError {
    /// scrcpy/adb missing or failed verification.
    #[error("binaries unavailable")]
    BinariesUnavailable { reason: String },
    /// adb could not be started at all.
    #[error("adb could not be started")]
    AdbNotStartable,
    /// adb did not answer in time.
    #[error("adb timed out")]
    AdbTimeout,
    /// adb returned an error; `detail` is scrubbed adb stderr.
    #[error("adb failed")]
    AdbFailed { detail: String },
    /// The requested device id is unknown (device gone or stale UI).
    #[error("unknown device")]
    UnknownDevice,
    /// An input value did not pass validation.
    #[error("invalid input")]
    InvalidInput { field: String },
    /// The device is not in a state that allows this action (e.g. unauthorized).
    #[error("device not ready")]
    DeviceNotReady,
    #[error("mirroring already running")]
    MirrorAlreadyRunning,
    #[error("mirroring not running")]
    MirrorNotRunning,
    #[error("scrcpy could not be started")]
    ScrcpyNotStartable,
    /// `adb pair` failed; `kind` selects the explanation.
    #[error("pairing failed")]
    PairingFailed { kind: PairFailure },
    /// `adb connect` failed.
    #[error("connect failed")]
    ConnectFailed {
        kind: crate::domain::adb_wifi::ConnectFailure,
    },
    /// The action only applies to Wi-Fi devices.
    #[error("not a wireless device")]
    NotWireless,
    /// The settings file could not be written.
    #[error("settings not saved")]
    SettingsNotSaved,
    /// A `PATH` binary changed since it was shown for confirmation.
    #[error("path binary changed")]
    PathBinaryChanged,
    /// A `PATH` binary is older than the supported minimum.
    #[error("path binary too old")]
    PathBinaryTooOld {
        program: String,
        found: String,
        required: String,
    },
    /// No `PATH` confirmation is pending.
    #[error("nothing to confirm")]
    NothingToConfirm,
    #[error("internal error")]
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairFailure {
    WrongCode,
    Unreachable,
    Unknown,
}

impl AppError {
    pub fn adb_failed(stderr: &str) -> Self {
        let detail = crate::domain::redact::scrub_text(stderr.trim());
        let detail: String = detail.chars().take(300).collect();
        Self::AdbFailed { detail }
    }
}

impl From<crate::exec::ExecError> for AppError {
    fn from(e: crate::exec::ExecError) -> Self {
        match e {
            crate::exec::ExecError::Spawn(_) => Self::AdbNotStartable,
            crate::exec::ExecError::Timeout => Self::AdbTimeout,
            crate::exec::ExecError::Io(_) => Self::Internal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_failed_scrubs_and_truncates() {
        let e = AppError::adb_failed(&format!(
            "cannot connect to 10.0.0.5:4444 {}",
            "x".repeat(500)
        ));
        match e {
            AppError::AdbFailed { detail } => {
                assert!(!detail.contains("10.0.0.5"));
                assert!(detail.chars().count() <= 300);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn serializes_with_code_tag() {
        let json = serde_json::to_string(&AppError::UnknownDevice).unwrap_or_default();
        assert_eq!(json, r#"{"code":"unknown_device"}"#);
    }
}
