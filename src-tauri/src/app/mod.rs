//! Tauri wiring. Commands here are thin: they validate input, delegate to the
//! service/infra layers and map errors to stable, translatable error codes.

mod commands;
mod poller;
mod state;

use crate::infra::settings_file::SettingsFile;
use crate::service::settings::SettingsService;
use state::AppState;
use std::sync::Arc;
use tauri::{Manager, RunEvent};

pub fn run() {
    let app = tauri::Builder::default()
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
        ])
        .setup(|app| {
            // Settings are read synchronously (small local file) so the UI
            // starts with the right language and options.
            let file = app
                .path()
                .app_config_dir()
                .ok()
                .map(|dir| SettingsFile::new(&dir));
            let state = Arc::new(AppState::new(SettingsService::open(file)));
            app.manage(state.clone());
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
            }
        }
    });
}
