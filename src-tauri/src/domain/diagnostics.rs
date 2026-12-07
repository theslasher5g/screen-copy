//! Diagnostics: turns the facts the app knows (binaries, adb version, device
//! states, keystore …) into a list of findings, each with a severity. The UI
//! maps every finding code to a translated text with a concrete next step.
//! Pure logic: the facts are collected elsewhere, nothing is executed here.

use crate::domain::adb_parser::{AdbVersion, DeviceState};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinariesFact {
    Initializing,
    Unavailable,
    NeedsConfirmation,
    Bundled,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeystoreFact {
    Checking,
    Available,
    Unavailable,
}

/// Everything the checks need. Collected by the caller.
#[derive(Debug, Clone)]
pub struct Facts {
    pub platform: Platform,
    pub binaries: BinariesFact,
    pub adb_version: Option<AdbVersion>,
    /// Oldest supported platform-tools version.
    pub min_adb: (u32, u32, u32),
    pub device_states: Vec<DeviceState>,
    /// Linux: some udev rule for Android devices is installed (heuristic).
    pub udev_rules_found: bool,
    pub keystore: KeystoreFact,
    pub hotkey_failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Ok,
    /// Works, but something should be looked at.
    Warn,
    /// Blocks the main function.
    Fail,
}

/// One finding. `code` plus fields select the translated message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "code",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Finding {
    BinariesInitializing,
    BinariesUnavailable,
    BinariesNeedConfirmation,
    BinariesBundled,
    BinariesPath,
    AdbVersionOk {
        version: String,
    },
    AdbVersionTooOld {
        found: String,
        required: String,
    },
    AdbVersionUnknown,
    NoDevice,
    /// Windows: nothing is listed; a missing USB driver is a common cause.
    NoDeviceWindowsDriver,
    DeviceReady {
        count: u32,
    },
    DeviceUnauthorized {
        count: u32,
    },
    DeviceOffline {
        count: u32,
    },
    DeviceNoPermissions {
        count: u32,
    },
    DeviceOther {
        count: u32,
    },
    UdevOk,
    /// A device reports "no permissions": rules are certainly missing.
    UdevMissing,
    /// No rules found and no device works yet (the check is a heuristic).
    UdevNotDetected,
    KeystoreOk,
    KeystoreChecking,
    KeystoreUnavailable,
    HotkeyFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub severity: Severity,
    pub finding: Finding,
}

fn check(severity: Severity, finding: Finding) -> Check {
    Check { severity, finding }
}

fn fmt_version(v: (u32, u32, u32)) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

fn count(states: &[DeviceState], wanted: DeviceState) -> u32 {
    u32::try_from(states.iter().filter(|s| **s == wanted).count()).unwrap_or(u32::MAX)
}

pub fn run(f: &Facts) -> Vec<Check> {
    let mut out = Vec::new();

    out.push(match f.binaries {
        BinariesFact::Initializing => check(Severity::Warn, Finding::BinariesInitializing),
        BinariesFact::Unavailable => check(Severity::Fail, Finding::BinariesUnavailable),
        BinariesFact::NeedsConfirmation => check(Severity::Warn, Finding::BinariesNeedConfirmation),
        BinariesFact::Bundled => check(Severity::Ok, Finding::BinariesBundled),
        BinariesFact::Path => check(Severity::Warn, Finding::BinariesPath),
    });

    // The adb version is only known once the binaries are usable.
    if matches!(f.binaries, BinariesFact::Bundled | BinariesFact::Path) {
        out.push(match &f.adb_version {
            None => check(Severity::Warn, Finding::AdbVersionUnknown),
            Some(v) => match v.platform_tools {
                Some(pt) if pt >= f.min_adb => check(
                    Severity::Ok,
                    Finding::AdbVersionOk {
                        version: fmt_version(pt),
                    },
                ),
                found => check(
                    Severity::Fail,
                    Finding::AdbVersionTooOld {
                        found: found.map_or_else(|| "?".to_owned(), fmt_version),
                        required: fmt_version(f.min_adb),
                    },
                ),
            },
        });
    }

    let states = &f.device_states;
    let ready = count(states, DeviceState::Connected);
    let unauthorized =
        count(states, DeviceState::Unauthorized) + count(states, DeviceState::Authorizing);
    let offline = count(states, DeviceState::Offline) + count(states, DeviceState::Connecting);
    let no_permissions = count(states, DeviceState::NoPermissions);
    let other = count(states, DeviceState::Other);

    if matches!(f.binaries, BinariesFact::Bundled | BinariesFact::Path) {
        if states.is_empty() {
            out.push(check(
                Severity::Warn,
                if f.platform == Platform::Windows {
                    Finding::NoDeviceWindowsDriver
                } else {
                    Finding::NoDevice
                },
            ));
        }
        if ready > 0 {
            out.push(check(Severity::Ok, Finding::DeviceReady { count: ready }));
        }
        if unauthorized > 0 {
            out.push(check(
                Severity::Warn,
                Finding::DeviceUnauthorized {
                    count: unauthorized,
                },
            ));
        }
        if offline > 0 {
            out.push(check(
                Severity::Warn,
                Finding::DeviceOffline { count: offline },
            ));
        }
        if no_permissions > 0 {
            out.push(check(
                Severity::Fail,
                Finding::DeviceNoPermissions {
                    count: no_permissions,
                },
            ));
        }
        if other > 0 {
            out.push(check(Severity::Warn, Finding::DeviceOther { count: other }));
        }
    }

    if f.platform == Platform::Linux {
        if no_permissions > 0 {
            out.push(check(Severity::Fail, Finding::UdevMissing));
        } else if f.udev_rules_found {
            out.push(check(Severity::Ok, Finding::UdevOk));
        } else if ready == 0 {
            // A working device proves access is fine (newer systemd ships
            // its own rules), so only warn while nothing works yet.
            out.push(check(Severity::Warn, Finding::UdevNotDetected));
        }
    }

    out.push(match f.keystore {
        KeystoreFact::Checking => check(Severity::Warn, Finding::KeystoreChecking),
        KeystoreFact::Available => check(Severity::Ok, Finding::KeystoreOk),
        KeystoreFact::Unavailable => check(Severity::Warn, Finding::KeystoreUnavailable),
    });

    if f.hotkey_failed {
        out.push(check(Severity::Warn, Finding::HotkeyFailed));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            platform: Platform::Linux,
            binaries: BinariesFact::Bundled,
            adb_version: Some(AdbVersion {
                protocol: (1, 0, 41),
                platform_tools: Some((37, 0, 1)),
            }),
            min_adb: (31, 0, 0),
            device_states: vec![DeviceState::Connected],
            udev_rules_found: true,
            keystore: KeystoreFact::Available,
            hotkey_failed: false,
        }
    }

    fn findings(f: &Facts) -> Vec<Finding> {
        run(f).into_iter().map(|c| c.finding).collect()
    }

    fn worst(f: &Facts) -> Severity {
        run(f)
            .iter()
            .map(|c| c.severity)
            .fold(Severity::Ok, |a, b| match (a, b) {
                (Severity::Fail, _) | (_, Severity::Fail) => Severity::Fail,
                (Severity::Warn, _) | (_, Severity::Warn) => Severity::Warn,
                _ => Severity::Ok,
            })
    }

    #[test]
    fn healthy_setup_is_all_ok() {
        assert_eq!(worst(&facts()), Severity::Ok);
    }

    #[test]
    fn old_adb_is_a_failure_with_versions() {
        let mut f = facts();
        f.binaries = BinariesFact::Path;
        f.adb_version = Some(AdbVersion {
            protocol: (1, 0, 39),
            platform_tools: Some((28, 0, 1)),
        });
        assert!(findings(&f).contains(&Finding::AdbVersionTooOld {
            found: "28.0.1".into(),
            required: "31.0.0".into()
        }));
        // Very old adb without a platform-tools line.
        f.adb_version = Some(AdbVersion {
            protocol: (1, 0, 32),
            platform_tools: None,
        });
        assert!(findings(&f).contains(&Finding::AdbVersionTooOld {
            found: "?".into(),
            required: "31.0.0".into()
        }));
    }

    #[test]
    fn unauthorized_device_is_reported_with_count() {
        let mut f = facts();
        f.device_states = vec![DeviceState::Unauthorized, DeviceState::Authorizing];
        let got = findings(&f);
        assert!(got.contains(&Finding::DeviceUnauthorized { count: 2 }));
        assert!(!got.contains(&Finding::DeviceReady { count: 1 }));
    }

    #[test]
    fn no_permissions_on_linux_points_to_udev() {
        let mut f = facts();
        f.device_states = vec![DeviceState::NoPermissions];
        f.udev_rules_found = true; // even with rules present: the device says no
        let got = findings(&f);
        assert!(got.contains(&Finding::DeviceNoPermissions { count: 1 }));
        assert!(got.contains(&Finding::UdevMissing));
        assert_eq!(worst(&f), Severity::Fail);
    }

    #[test]
    fn missing_rules_only_warn_while_no_device_works() {
        let mut f = facts();
        f.udev_rules_found = false;
        assert!(!findings(&f).contains(&Finding::UdevNotDetected));
        f.device_states.clear();
        assert!(findings(&f).contains(&Finding::UdevNotDetected));
    }

    #[test]
    fn no_device_on_windows_mentions_the_driver() {
        let mut f = facts();
        f.platform = Platform::Windows;
        f.device_states.clear();
        let got = findings(&f);
        assert!(got.contains(&Finding::NoDeviceWindowsDriver));
        assert!(!got.iter().any(|x| matches!(
            x,
            Finding::UdevOk | Finding::UdevMissing | Finding::UdevNotDetected
        )));
    }

    #[test]
    fn nothing_about_devices_before_binaries_are_usable() {
        let mut f = facts();
        f.binaries = BinariesFact::Unavailable;
        f.device_states.clear();
        let got = findings(&f);
        assert!(got.contains(&Finding::BinariesUnavailable));
        assert!(!got.contains(&Finding::NoDevice));
        assert!(!got
            .iter()
            .any(|x| matches!(x, Finding::AdbVersionOk { .. })));
        assert_eq!(worst(&f), Severity::Fail);
    }

    #[test]
    fn keystore_and_hotkey_problems_are_warnings() {
        let mut f = facts();
        f.keystore = KeystoreFact::Unavailable;
        f.hotkey_failed = true;
        let got = findings(&f);
        assert!(got.contains(&Finding::KeystoreUnavailable));
        assert!(got.contains(&Finding::HotkeyFailed));
        assert_eq!(worst(&f), Severity::Warn);
    }
}
