//! Tauri wiring. Commands here are thin: they validate input, delegate to the
//! service/infra layers and map errors to stable, translatable error codes.

mod actions;
mod commands;
mod hotkey;
mod poller;
mod state;
mod tray;

use crate::infra::audit::{AuditLog, Event};
use crate::infra::settings_file::SettingsFile;
use crate::service::settings::SettingsService;
use state::AppState;
use std::sync::Arc;
use tauri::{Manager, RunEvent, WindowEvent};

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(hotkey::plugin())
        .on_window_event(|window, event| {
            // Closing the window keeps the app in the tray (if there is one
            // and the user wants it); otherwise the app quits normally.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let keep = window
                    .app_handle()
                    .try_state::<Arc<AppState>>()
                    .is_some_and(|s| s.settings.get().close_to_tray)
                    && tray::available();
                if keep {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::backend_status,
            commands::list_devices,
            commands::refresh_devices,
            commands::default_mirror_options,
            commands::start_mirror,
            commands::stop_mirror,
            commands::sessions,
            commands::pair_device,
            commands::pair_discovered,
            commands::connect_device,
            commands::connect_discovered,
            commands::discover_devices,
            commands::disconnect_device,
            commands::recent_devices,
            commands::connect_recent,
            commands::forget_recent,
            commands::get_settings,
            commands::set_language,
            commands::set_mirror_selection,
            commands::save_profile,
            commands::delete_profile,
            commands::keystore_status,
            commands::confirm_path_binaries,
            commands::revoke_path_binaries,
            commands::touch_activity,
            commands::extend_session,
            commands::set_limits,
            commands::set_close_to_tray,
            commands::set_startup,
            commands::set_hotkey,
            commands::hotkey_status,
            commands::set_ui_language,
            commands::audit_recent,
            commands::run_diagnostics,
        ])
        .setup(|app| {
            // Settings are read synchronously (small local file) so the UI
            // starts with the right language and options.
            let file = app
                .path()
                .app_config_dir()
                .ok()
                .map(|dir| SettingsFile::new(&dir));
            let audit = AuditLog::new(app.path().app_log_dir().ok());
            let state = Arc::new(AppState::new(SettingsService::open(file), audit));
            app.manage(state.clone());
            state.audit.record(Event::AppStart, None);
            tray::create(app.handle(), &state);
            // The window starts hidden (tauri.conf.json) and is shown here,
            // unless the user wants to start in the tray and a tray exists.
            if !(state.settings.get().start_in_tray && tray::available()) {
                actions::show_window(app.handle());
            }
            hotkey::apply(app.handle(), &state, state.settings.get().hotkey.as_deref());
            poller::start(app.handle().clone(), state);
            Ok(())
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(err) => {
            eprintln!("fatal: failed to start application: {err}");
            std::process::exit(1);
        }
    };

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<Arc<AppState>>() {
                state.shutdown();
                state.audit.record(Event::AppExit, None);
            }
        }
    });
}
