//! Strict input validation via newtypes. A value of these types can only be
//! constructed through the validating constructor, so every function taking a
//! `Serial` can rely on it being safe to pass to adb as a single argument.

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("invalid device serial")]
    Serial,
}

/// An adb device serial.
///
/// Allowed forms (examples):
/// - USB: `A1B2C3D4E5`, `emulator-5554`
/// - Wi-Fi (direct): `192.168.1.20:37123`, `[fe80::1]:37123`
/// - Wi-Fi (mDNS): `adb-A1B2C3-xYz12._adb-tls-connect._tcp`
///
/// Rules: 1..=128 chars from `[A-Za-z0-9._:-[]]`, must not start with `-`
/// (so it can never be mistaken for a command-line option).
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Serial(String);

impl Serial {
    pub const MAX_LEN: usize = 128;

    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        let ok_len = !raw.is_empty() && raw.len() <= Self::MAX_LEN;
        let ok_chars = raw.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-' | b'[' | b']')
        });
        if ok_len && ok_chars && !raw.starts_with('-') {
            Ok(Self(raw.to_owned()))
        } else {
            Err(ValidationError::Serial)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Debug output is redacted so serials never end up in logs by accident.
impl fmt::Debug for Serial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Serial({})", crate::domain::redact::mask_serial(&self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_typical_serials() {
        for s in [
            "A1B2C3D4E5",
            "emulator-5554",
            "192.168.1.20:37123",
            "[fe80::1]:37123",
            "adb-A1B2C3-xYz12._adb-tls-connect._tcp",
        ] {
            assert!(Serial::parse(s).is_ok(), "{s}");
        }
    }

    #[test]
    fn rejects_dangerous_or_malformed_serials() {
        for s in [
            "",
            "-s",
            "--help",
            "abc def",
            "abc;rm -rf /",
            "a|b",
            "a$(id)",
            "a`id`",
            "a\nb",
            "a\0b",
            "ä",
            "a/b",
            "a\\b",
            "\"quoted\"",
        ] {
            assert!(Serial::parse(s).is_err(), "{s:?}");
        }
        assert!(Serial::parse(&"a".repeat(Serial::MAX_LEN + 1)).is_err());
        assert!(Serial::parse(&"a".repeat(Serial::MAX_LEN)).is_ok());
    }

    #[test]
    fn debug_is_redacted() {
        let s = Serial::parse("192.168.1.20:37123").unwrap_or_else(|_| unreachable!());
        let dbg = format!("{s:?}");
        assert!(!dbg.contains("192.168"));
    }
}
