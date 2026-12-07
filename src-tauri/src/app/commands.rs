//! Tauri commands callable from the UI. Inputs are untrusted.

use super::state::{AppState, BackendStatus};
use crate::domain::errors::AppError;
use crate::service::devices::DeviceView;
use serde::Serialize;
use std::sync::Arc;
use tauri::State;

#[derive(Debug, Serialize)]
pub struct AppInfo {
    version: &'static str,
    /// `linux` or `windows`, used for platform-specific help texts.
    os: &'static str,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
    }
}

#[tauri::command]
pub fn backend_status(state: State<'_, Arc<AppState>>) -> BackendStatus {
    state.status()
}

#[tauri::command]
pub fn list_devices(state: State<'_, Arc<AppState>>) -> Vec<DeviceView> {
    state.devices().map(|d| d.snapshot()).unwrap_or_default()
}

#[tauri::command]
pub async fn refresh_devices(state: State<'_, Arc<AppState>>) -> Result<Vec<DeviceView>, AppError> {
    let devices = state
        .devices()
        .ok_or_else(|| AppError::BinariesUnavailable {
            reason: "not_ready".into(),
        })?;
    tauri::async_runtime::spawn_blocking(move || devices.refresh())
        .await
        .map_err(|_| AppError::Internal)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_reports_crate_version() {
        assert_eq!(app_info().version, env!("CARGO_PKG_VERSION"));
    }
}
