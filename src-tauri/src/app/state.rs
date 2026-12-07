//! Shared application state.

use crate::domain::adb_parser::AdbVersion;
use crate::infra::binaries::{BinaryError, BinarySet};
use crate::service::devices::DeviceService;
use crate::service::mirror::MirrorService;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

pub enum Backend {
    Initializing,
    Unavailable(BinaryError),
    Ready {
        binaries: BinarySet,
        adb_version: Option<AdbVersion>,
        devices: Arc<DeviceService>,
        mirror: Arc<MirrorService>,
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

    pub fn devices(&self) -> Option<Arc<DeviceService>> {
        match self.backend.read().as_deref() {
            Ok(Backend::Ready { devices, .. }) => Some(devices.clone()),
            _ => None,
        }
    }

    pub fn services(&self) -> Option<(Arc<DeviceService>, Arc<MirrorService>)> {
        match self.backend.read().as_deref() {
            Ok(Backend::Ready {
                devices, mirror, ..
            }) => Some((devices.clone(), mirror.clone())),
            _ => None,
        }
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Called on app exit: stops the poller and terminates every scrcpy
    /// process (clean shutdown first, then kill). Later steps also disconnect
    /// Wi-Fi devices here.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some((_, mirror)) = self.services() {
            mirror.stop_all();
        }
    }
}
