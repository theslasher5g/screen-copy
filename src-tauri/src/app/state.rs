//! Shared application state.

use crate::domain::adb_parser::AdbVersion;
use crate::domain::session_guard::{Limits, SessionGuard};
use crate::infra::audit::AuditLog;
use crate::infra::binaries::{BinaryError, BinarySet};
use crate::infra::keystore::SecretStore;
use crate::infra::path_binaries::PathCandidate;
use crate::service::connection::ConnectionService;
use crate::service::devices::DeviceService;
use crate::service::recent::RecentDevices;
use crate::service::settings::SettingsService;
use crate::service::wifi::WifiService;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use zeroize::Zeroizing;

/// All backend services, available once the binaries are verified.
#[derive(Clone)]
pub struct Services {
    pub devices: Arc<DeviceService>,
    pub conn: Arc<ConnectionService>,
    pub wifi: Arc<WifiService>,
    pub recent: Arc<RecentDevices>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BinarySource {
    /// Bundled with the app, verified against the embedded hashes.
    Bundled,
    /// From `PATH`, explicitly confirmed by the user.
    Path,
}

pub enum Backend {
    Initializing,
    Unavailable(BinaryError),
    /// No bundled binaries, but adb/scrcpy were found in `PATH`. They are
    /// not executed before the user confirms them.
    NeedsPathConfirmation {
        candidate: PathCandidate,
        /// True if different files had been confirmed before.
        changed: bool,
    },
    Ready {
        binaries: BinarySet,
        source: BinarySource,
        adb_version: Option<AdbVersion>,
        services: Services,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum BackendStatus {
    Initializing,
    Unavailable {
        error: BinaryError,
    },
    NeedsPathConfirmation {
        adb_path: String,
        adb_sha256: String,
        scrcpy_path: String,
        scrcpy_sha256: String,
        changed: bool,
    },
    Ready {
        scrcpy_version: String,
        adb_version: Option<AdbVersion>,
        source: BinarySource,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeystoreStatus {
    Checking,
    Available,
    /// No keystore (or locked / access denied): nothing sensitive is stored.
    Unavailable,
}

pub struct KeystoreState {
    pub status: KeystoreStatus,
    pub store: Option<Arc<dyn SecretStore>>,
    /// Key for pseudonymous device ids in the audit log (step f).
    pub audit_key: Option<Zeroizing<[u8; 32]>>,
}

/// Language the UI currently shows (used for tray texts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLang {
    De,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyStatus {
    Off,
    Active,
    /// Could not be registered (taken by another app, or not supported, e.g.
    /// on Wayland).
    Failed,
}

pub struct AppState {
    pub backend: RwLock<Backend>,
    pub stop: AtomicBool,
    pub settings: Arc<SettingsService>,
    pub keystore: RwLock<KeystoreState>,
    pub audit: Arc<AuditLog>,
    pub guard: Mutex<SessionGuard>,
    pub ui_lang: RwLock<UiLang>,
    pub hotkey: Mutex<HotkeyStatus>,
}

impl AppState {
    pub fn new(settings: SettingsService, audit: AuditLog) -> Self {
        Self {
            audit: Arc::new(audit),
            guard: Mutex::new(SessionGuard::new(Instant::now())),
            ui_lang: RwLock::new(UiLang::De),
            hotkey: Mutex::new(HotkeyStatus::Off),
            backend: RwLock::new(Backend::Initializing),
            stop: AtomicBool::new(false),
            settings: Arc::new(settings),
            keystore: RwLock::new(KeystoreState {
                status: KeystoreStatus::Checking,
                store: None,
                audit_key: None,
            }),
        }
    }

    pub fn status(&self) -> BackendStatus {
        match self.backend.read().as_deref() {
            Ok(Backend::Initializing) | Err(_) => BackendStatus::Initializing,
            Ok(Backend::Unavailable(e)) => BackendStatus::Unavailable { error: e.clone() },
            Ok(Backend::NeedsPathConfirmation { candidate, changed }) => {
                BackendStatus::NeedsPathConfirmation {
                    adb_path: candidate.adb.to_string_lossy().into_owned(),
                    adb_sha256: candidate.adb_sha256.clone(),
                    scrcpy_path: candidate.scrcpy.to_string_lossy().into_owned(),
                    scrcpy_sha256: candidate.scrcpy_sha256.clone(),
                    changed: *changed,
                }
            }
            Ok(Backend::Ready {
                binaries,
                source,
                adb_version,
                ..
            }) => BackendStatus::Ready {
                scrcpy_version: binaries.scrcpy_version.clone(),
                adb_version: adb_version.clone(),
                source: *source,
            },
        }
    }

    /// Session and idle limits from the current settings.
    pub fn limits(&self) -> Limits {
        let s = self.settings.get();
        Limits::from_minutes(s.session_limit_minutes, s.idle_minutes)
    }

    pub fn ui_lang(&self) -> UiLang {
        self.ui_lang.read().map_or(UiLang::De, |l| *l)
    }

    pub fn hotkey_status(&self) -> HotkeyStatus {
        self.hotkey.lock().map_or(HotkeyStatus::Failed, |h| *h)
    }

    pub fn keystore_status(&self) -> KeystoreStatus {
        self.keystore
            .read()
            .map_or(KeystoreStatus::Unavailable, |k| k.status)
    }

    pub fn keystore_store(&self) -> Option<Arc<dyn SecretStore>> {
        self.keystore.read().ok().and_then(|k| k.store.clone())
    }

    pub fn services(&self) -> Option<Services> {
        match self.backend.read().as_deref() {
            Ok(Backend::Ready { services, .. }) => Some(services.clone()),
            _ => None,
        }
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Called on app exit: stops the background threads, terminates every
    /// scrcpy process (clean shutdown first, then kill) and disconnects all
    /// Wi-Fi devices this app connected.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(s) = self.services() {
            s.conn.stop_all();
            for serial in s.conn.wifi_serials() {
                let _ = s.wifi.disconnect(&serial);
                s.conn.disconnect(&serial);
            }
        }
    }
}
