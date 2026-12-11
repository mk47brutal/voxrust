//! System tray: VoxRust keeps running when the window is closed.

use crate::state::AppState;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager,
};

pub fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open VoxRust", true, None::<&str>)?;
    let processing =
        CheckMenuItem::with_id(app, "processing", "Processing", true, false, None::<&str>)?;
    let bypass = CheckMenuItem::with_id(
        app,
        "bypass",
        "Bypass (original voice)",
        true,
        false,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &sep, &processing, &bypass, &sep, &quit])?;

    let (p, b) = (processing.clone(), bypass.clone());
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().cloned().expect("app icon"))
        .tooltip("VoxRust")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            let state = app.state::<AppState>();
            match event.id().as_ref() {
                "open" => show_main_window(app),
                "processing" => {
                    if state.is_running() {
                        state.stop_engine();
                    } else if let Err(e) = state.start_engine(app) {
                        tracing::warn!("tray start: {e:#}");
                    }
                    AppState::notify(app);
                }
                "bypass" => {
                    let on = !state.bypass.load(std::sync::atomic::Ordering::Relaxed);
                    state.set_bypass(on);
                    AppState::notify(app);
                }
                "quit" => {
                    state.stop_engine();
                    app.exit(0);
                }
                _ => {}
            }
            let _ = p.set_checked(state.is_running());
            let _ = b.set_checked(state.bypass.load(std::sync::atomic::Ordering::Relaxed));
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    // Keep the check marks in step when things change elsewhere.
    let app2 = app.clone();
    tauri::Listener::listen(app, "state-changed", move |_| {
        let state = app2.state::<AppState>();
        let _ = processing.set_checked(state.is_running());
        let _ = bypass.set_checked(state.bypass.load(std::sync::atomic::Ordering::Relaxed));
    });
    Ok(())
}
