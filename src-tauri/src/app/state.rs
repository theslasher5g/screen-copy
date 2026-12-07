//! Shared application state.

use crate::domain::adb_parser::AdbVersion;
use crate::infra::binaries::{BinaryError, BinarySet};
use crate::service::connection::ConnectionService;
use crate::service::devices::DeviceService;
use crate::service::recent::RecentDevices;
use crate::service::wifi::WifiService;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// All backend services, available once the binaries are verified.
#[derive(Clone)]
pub struct Services {
    pub devices: Arc<DeviceService>,
    pub conn: Arc<ConnectionService>,
    pub wifi: Arc<WifiService>,
    pub recent: Arc<RecentDevices>,
}

pub enum Backend {
    Initializing,
    Unavailable(BinaryError),
    Ready {
        binaries: BinarySet,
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
    Ready {
        scrcpy_version: String,
        adb_version: Option<AdbVersion>,
    },
}

pub struct AppState {
    pub backend: RwLock<Backend>,
    pub stop: AtomicBool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            backend: RwLock::new(Backend::Initializing),
            stop: AtomicBool::new(false),
        }
    }
}

impl AppState {
    pub fn status(&self) -> BackendStatus {
        match self.backend.read().as_deref() {
            Ok(Backend::Initializing) | Err(_) => BackendStatus::Initializing,
            Ok(Backend::Unavailable(e)) => BackendStatus::Unavailable { error: e.clone() },
            Ok(Backend::Ready {
                binaries,
                adb_version,
                ..
            }) => BackendStatus::Ready {
                scrcpy_version: binaries.scrcpy_version.clone(),
                adb_version: adb_version.clone(),
            },
        }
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
