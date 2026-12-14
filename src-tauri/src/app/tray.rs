//! System tray: status icon (drawn in code, no image files), tooltip and
//! menu (connect, disconnect, open window, quit).

use super::actions;
use super::state::{AppState, UiLang};
use crate::domain::connection_fsm::ConnState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Disconnected,
    Connected,
    Mirroring,
    Error,
}

/// Overall status from all device sessions: mirroring beats connected beats
/// error beats nothing.
pub fn overall(states: &[ConnState]) -> TrayStatus {
    let any = |f: fn(&ConnState) -> bool| states.iter().any(f);
    if any(|s| matches!(s, ConnState::Mirroring)) {
        TrayStatus::Mirroring
    } else if any(|s| {
        matches!(
            s,
            ConnState::Connected | ConnState::Reconnecting { .. } | ConnState::Pairing
        )
    }) {
        TrayStatus::Connected
    } else if any(|s| matches!(s, ConnState::Error { .. })) {
        TrayStatus::Error
    } else {
        TrayStatus::Disconnected
    }
}

struct Texts {
    open: &'static str,
    connect: &'static str,
    disconnect: &'static str,
    quit: &'static str,
    status: &'static str,
}

fn texts(lang: UiLang, status: TrayStatus) -> Texts {
    match lang {
        UiLang::De => Texts {
            open: "Fenster öffnen",
            connect: "Verbinden und spiegeln",
            disconnect: "Trennen",
            quit: "Beenden",
            status: match status {
                TrayStatus::Disconnected => "Screen Copy: nicht verbunden",
                TrayStatus::Connected => "Screen Copy: verbunden",
                TrayStatus::Mirroring => "Screen Copy: spiegelt",
                TrayStatus::Error => "Screen Copy: Fehler",
            },
        },
        UiLang::En => Texts {
            open: "Open window",
            connect: "Connect and mirror",
            disconnect: "Disconnect",
            quit: "Quit",
            status: match status {
                TrayStatus::Disconnected => "Screen Copy: not connected",
                TrayStatus::Connected => "Screen Copy: connected",
                TrayStatus::Mirroring => "Screen Copy: mirroring",
                TrayStatus::Error => "Screen Copy: error",
            },
        },
    }
}

const SIZE: usize = 32;

fn dot_color(status: TrayStatus) -> [u8; 3] {
    match status {
        TrayStatus::Disconnected => [0x8a, 0x8f, 0x98],
        TrayStatus::Connected => [0xff, 0xd1, 0x66],
        TrayStatus::Mirroring => [0x4c, 0xd9, 0x64],
        TrayStatus::Error => [0xff, 0x6b, 0x5e],
    }
}

/// A phone silhouette with a status dot, as 32×32 RGBA.
pub fn render_icon(status: TrayStatus) -> Vec<u8> {
    let mut px = vec![0u8; SIZE * SIZE * 4];
    let mut put = |x: usize, y: usize, c: [u8; 3], a: f32| {
        let i = (y * SIZE + x) * 4;
        let a_new = a.clamp(0.0, 1.0);
        let a_old = f32::from(px[i + 3]) / 255.0;
        let a_out = a_new + a_old * (1.0 - a_new);
        if a_out <= 0.0 {
            return;
        }
        for (k, v) in c.iter().enumerate() {
            let old = f32::from(px[i + k]);
            let mixed = (f32::from(*v) * a_new + old * a_old * (1.0 - a_new)) / a_out;
            px[i + k] = mixed.round() as u8;
        }
        px[i + 3] = (a_out * 255.0).round() as u8;
    };
    // Phone body: rounded rectangle x 7..21, y 2..30.
    let body = |x: f32, y: f32| -> f32 {
        let (cx, cy, hw, hh, r) = (14.0, 16.0, 7.0, 14.0, 3.0);
        let dx = (x - cx).abs() - (hw - r);
        let dy = (y - cy).abs() - (hh - r);
        let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
        (0.5 - d).clamp(0.0, 1.0)
    };
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            put(x, y, [0xe6, 0xe8, 0xec], body(fx, fy));
            // Screen (dark) inside the body.
            let inside = (10.0..18.0).contains(&fx) && (6.0..24.0).contains(&fy);
            if inside {
                put(x, y, [0x2a, 0x2e, 0x35], 1.0);
            }
        }
    }
    // Status dot with dark outline, bottom right.
    let (cx, cy) = (23.0f32, 23.0f32);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            put(x, y, [0x12, 0x14, 0x17], (7.5 - d).clamp(0.0, 1.0));
            put(x, y, dot_color(status), (5.8 - d).clamp(0.0, 1.0));
        }
    }
    px
}

pub struct TrayHandle {
    icon: TrayIcon<Wry>,
    shown: Mutex<Option<(TrayStatus, UiLang)>>,
}

/// False if the tray could not be created (e.g. no AppIndicator on Linux).
pub static AVAILABLE: AtomicBool = AtomicBool::new(false);

pub fn available() -> bool {
    AVAILABLE.load(Ordering::SeqCst)
}

fn build_menu(app: &AppHandle, t: &Texts) -> tauri::Result<Menu<Wry>> {
    let status = MenuItem::with_id(app, "status", t.status, false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", t.open, true, None::<&str>)?;
    let connect = MenuItem::with_id(app, "connect", t.connect, true, None::<&str>)?;
    let disconnect = MenuItem::with_id(app, "disconnect", t.disconnect, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", t.quit, true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    Menu::with_items(
        app,
        &[&status, &sep1, &connect, &disconnect, &open, &sep2, &quit],
    )
}

fn current_status(state: &AppState) -> TrayStatus {
    let states: Vec<ConnState> = state
        .services()
        .map(|s| s.conn.states().into_iter().map(|(_, st)| st).collect())
        .unwrap_or_default();
    overall(&states)
}

/// Creates the tray icon. Errors are not fatal: the app then simply has no
/// tray and closing the window quits it.
pub fn create(app: &AppHandle, state: &Arc<AppState>) {
    let status = TrayStatus::Disconnected;
    let lang = state.ui_lang();
    let t = texts(lang, status);
    let Ok(menu) = build_menu(app, &t) else {
        return;
    };
    let icon = Image::new_owned(render_icon(status), SIZE as u32, SIZE as u32);
    let built = TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip(t.status)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let app = app.clone();
            match event.id.as_ref() {
                "open" => actions::show_window(&app),
                "quit" => app.exit(0),
                id @ ("connect" | "disconnect") => {
                    let connect = id == "connect";
                    // adb/scrcpy calls block: never on the UI thread.
                    let _ = thread::Builder::new()
                        .name("tray-action".into())
                        .spawn(move || {
                            if connect {
                                actions::connect_and_mirror(&app, &state);
                            } else if let Some(s) = state.services() {
                                actions::disconnect_all(&app, &state, &s);
                            }
                        });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle().clone();
                match app.try_state::<Arc<AppState>>() {
                    // adb/scrcpy calls block: never on the event thread.
                    Some(state) => {
                        let state = state.inner().clone();
                        let _ = thread::Builder::new()
                            .name("tray-click".into())
                            .spawn(move || actions::tray_click(&app, &state));
                    }
                    None => actions::show_window(&app),
                }
            }
        })
        .build(app);
    if let Ok(icon) = built {
        AVAILABLE.store(true, Ordering::SeqCst);
        app.manage(TrayHandle {
            icon,
            shown: Mutex::new(Some((status, lang))),
        });
    }
}

/// Updates icon, tooltip and menu if status or language changed.
pub fn refresh(app: &AppHandle, state: &Arc<AppState>) {
    let Some(handle) = app.try_state::<TrayHandle>() else {
        return;
    };
    let status = current_status(state);
    let lang = state.ui_lang();
    let Ok(mut shown) = handle.shown.lock() else {
        return;
    };
    let previous = *shown;
    if previous == Some((status, lang)) {
        return;
    }
    let t = texts(lang, status);
    if previous.map(|p| p.0) != Some(status) {
        let _ = handle.icon.set_icon(Some(Image::new_owned(
            render_icon(status),
            SIZE as u32,
            SIZE as u32,
        )));
    }
    let _ = handle.icon.set_tooltip(Some(t.status));
    if let Ok(menu) = build_menu(app, &t) {
        let _ = handle.icon.set_menu(Some(menu));
    }
    *shown = Some((status, lang));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::connection_fsm::FailReason;

    #[test]
    fn overall_status_priority() {
        use ConnState::*;
        assert_eq!(overall(&[]), TrayStatus::Disconnected);
        assert_eq!(overall(&[Disconnected]), TrayStatus::Disconnected);
        assert_eq!(overall(&[Connected]), TrayStatus::Connected);
        assert_eq!(
            overall(&[Reconnecting { attempt: 2 }]),
            TrayStatus::Connected
        );
        assert_eq!(overall(&[Connected, Mirroring]), TrayStatus::Mirroring);
        let err = Error {
            reason: FailReason::ReconnectExhausted,
        };
        assert_eq!(overall(&[err]), TrayStatus::Error);
        assert_eq!(overall(&[err, Connected]), TrayStatus::Connected);
    }

    #[test]
    fn icons_have_the_right_size_and_distinct_status_dots() {
        let all = [
            TrayStatus::Disconnected,
            TrayStatus::Connected,
            TrayStatus::Mirroring,
            TrayStatus::Error,
        ];
        let icons: Vec<Vec<u8>> = all.iter().map(|s| render_icon(*s)).collect();
        for i in &icons {
            assert_eq!(i.len(), SIZE * SIZE * 4);
            assert!(i.chunks(4).any(|p| p[3] == 255), "has opaque pixels");
            assert_eq!(i[3], 0, "corner is transparent");
        }
        // The dot centre shows the status colour.
        let centre = (23 * SIZE + 23) * 4;
        for (icon, status) in icons.iter().zip(all) {
            assert_eq!(icon[centre..centre + 3], dot_color(status));
        }
        for a in 0..icons.len() {
            for b in a + 1..icons.len() {
                assert_ne!(icons[a], icons[b]);
            }
        }
    }

    #[test]
    fn menu_texts_exist_in_both_languages() {
        for lang in [UiLang::De, UiLang::En] {
            let t = texts(lang, TrayStatus::Mirroring);
            for s in [t.open, t.connect, t.disconnect, t.quit, t.status] {
                assert!(!s.is_empty());
            }
        }
    }
}
