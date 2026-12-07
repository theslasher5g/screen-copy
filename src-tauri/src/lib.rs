//! Screen Copy: a secure desktop front-end for scrcpy and adb.
//!
//! Layering (see SECURITY.md and README.md):
//! - `domain`: pure logic (parsers, argument builders, validation, state machine)
//! - `exec`: process execution behind a trait (real + fake implementation)
//! - `service`: orchestration of domain logic and processes (tested with the fake)
//! - `platform`: OS-specific details (paths, executable names, hints)
//! - `infra`: config, keystore, audit log, binary verification
//! - `app`: Tauri commands, tray, hotkey, timers

mod app;
mod domain;
mod exec;
mod infra;
mod platform;
mod service;
#[cfg(test)]
mod testutil;

pub fn run() {
    app::run();
}
