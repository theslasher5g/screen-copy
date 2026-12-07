//! Optional global start/stop hotkey (Tauri global-shortcut plugin).
//!
//! The shortcut is registered from Rust only; the webview has no permission
//! for the plugin's commands. The accepted syntax is limited by
//! `domain::hotkey` (at least one of Ctrl/Alt/Super plus a letter, digit or
//! F1–F12), so the app can never grab plain typing keys.

use super::actions;
use super::state::{AppState, HotkeyStatus};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

/// Ignores key repeat and double presses.
const DEBOUNCE: Duration = Duration::from_millis(800);

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new().build()
}

/// Registers `hotkey` (canonical form) or clears the registration.
pub fn apply(app: &AppHandle, state: &Arc<AppState>, hotkey: Option<&str>) -> HotkeyStatus {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let status = match hotkey {
        None => HotkeyStatus::Off,
        Some(text) => match text.parse::<Shortcut>() {
            Err(_) => HotkeyStatus::Failed,
            Ok(shortcut) => {
                let last: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
                let registered = gs.on_shortcut(shortcut, move |app, _, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    if let Ok(mut l) = last.lock() {
                        let now = Instant::now();
                        if l.is_some_and(|t| now.duration_since(t) < DEBOUNCE) {
                            return;
                        }
                        *l = Some(now);
                    }
                    let app = app.clone();
                    let state = app.state::<Arc<AppState>>().inner().clone();
                    // Starting adb/scrcpy must not block the shortcut thread.
                    let _ = thread::Builder::new()
                        .name("hotkey-action".into())
                        .spawn(move || actions::toggle(&app, &state));
                });
                if registered.is_ok() {
                    HotkeyStatus::Active
                } else {
                    HotkeyStatus::Failed
                }
            }
        },
    };
    if let Ok(mut h) = state.hotkey.lock() {
        *h = status;
    }
    let _ = app.emit("hotkey-status", status);
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::hotkey::normalize;

    /// Everything our grammar accepts must be understood by the plugin.
    #[test]
    fn grammar_is_a_subset_of_what_the_plugin_parses() {
        let keys: Vec<String> = ('A'..='Z')
            .map(String::from)
            .chain((0..=9).map(|d| d.to_string()))
            .chain((1..=12).map(|n| format!("F{n}")))
            .collect();
        for key in &keys {
            for mods in [
                "Ctrl",
                "Alt",
                "Super",
                "Ctrl+Alt",
                "Ctrl+Shift",
                "Ctrl+Alt+Shift",
                "Ctrl+Alt+Shift+Super",
            ] {
                let text = format!("{mods}+{key}");
                let canonical = normalize(&text).unwrap_or_else(|| panic!("{text}"));
                assert_eq!(canonical, text);
                assert!(
                    canonical.parse::<Shortcut>().is_ok(),
                    "plugin cannot parse {canonical}"
                );
            }
        }
    }
}
