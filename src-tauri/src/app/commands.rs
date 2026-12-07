//! Tauri commands callable from the UI. Inputs are untrusted: devices are
//! referenced by opaque ids only, options are strictly deserialized and
//! validated again in the service layer.

use super::poller::{emit_mirror_event, emit_sessions};
use super::state::{AppState, BackendStatus};
use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::MirrorOptions;
use crate::service::devices::{DeviceService, DeviceView};
use crate::service::mirror::MirrorService;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, State};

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
pub fn default_mirror_options() -> MirrorOptions {
    MirrorOptions::default()
}

fn services(state: &AppState) -> Result<(Arc<DeviceService>, Arc<MirrorService>), AppError> {
    state
        .services()
        .ok_or_else(|| AppError::BinariesUnavailable {
            reason: "not_ready".into(),
        })
}

/// Rejects ids that cannot possibly be ours before any lookup.
fn check_id(id: &str) -> Result<(), AppError> {
    if id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(AppError::InvalidInput {
            field: "deviceId".into(),
        })
    }
}

#[tauri::command]
pub async fn refresh_devices(state: State<'_, Arc<AppState>>) -> Result<Vec<DeviceView>, AppError> {
    let (devices, _) = services(&state)?;
    tauri::async_runtime::spawn_blocking(move || devices.refresh())
        .await
        .map_err(|_| AppError::Internal)?
}

#[tauri::command]
pub async fn start_mirror(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
    options: MirrorOptions,
) -> Result<(), AppError> {
    check_id(&device_id)?;
    let (devices, mirror) = services(&state)?;
    let device = devices.resolve(&device_id)?;
    let m = mirror.clone();
    tauri::async_runtime::spawn_blocking(move || m.start(&device, &options))
        .await
        .map_err(|_| AppError::Internal)??;
    emit_sessions(&app, &devices, &mirror);
    Ok(())
}

#[tauri::command]
pub async fn stop_mirror(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), AppError> {
    check_id(&device_id)?;
    let (devices, mirror) = services(&state)?;
    let device = devices.resolve(&device_id)?;
    let m = mirror.clone();
    let event = tauri::async_runtime::spawn_blocking(move || m.stop(&device.serial))
        .await
        .map_err(|_| AppError::Internal)??;
    emit_mirror_event(&app, &devices, &event);
    emit_sessions(&app, &devices, &mirror);
    Ok(())
}

#[tauri::command]
pub fn sessions(state: State<'_, Arc<AppState>>) -> Vec<super::poller::SessionView> {
    state
        .services()
        .map(|(d, m)| super::poller::session_views(&d, &m))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_reports_crate_version() {
        assert_eq!(app_info().version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn device_id_format_is_checked() {
        assert!(check_id("0123456789abcdef01234567").is_ok());
        for bad in [
            "",
            "abc",
            "192.168.1.20:37000",
            "0123456789abcdef0123456g",
            "--serial=x",
        ] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
    }
}
