//! Tauri wiring. Commands here are thin: they validate input, delegate to the
//! service/infra layers and map errors to stable, translatable error codes.

mod commands;
mod poller;
mod state;

use state::AppState;
use std::sync::Arc;
use tauri::{Manager, RunEvent};

pub fn run() {
    let app = tauri::Builder::default()
        .manage(Arc::new(AppState::default()))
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
        ])
        .setup(|app| {
            let state = app.state::<Arc<AppState>>().inner().clone();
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
            handle.state::<Arc<AppState>>().shutdown();
        }
    });
}
