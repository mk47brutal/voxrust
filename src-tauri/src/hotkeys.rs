//! Global hotkeys: work even when VoxRust isn't focused (in a game).

use crate::state::{lock, AppState};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};
use voxrust::settings::HotkeyAction;

/// Re-registers every configured hotkey. Fails (and registers nothing new)
/// if a shortcut is invalid or taken by another app.
pub fn register_all(app: &AppHandle) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let state = app.state::<AppState>();
    let (enabled, hotkeys) = {
        let s = lock(&state.settings);
        (s.hotkeys_enabled, s.hotkeys.clone())
    };
    if !enabled {
        return Ok(());
    }
    let mut failed = Vec::new();
    for h in hotkeys {
        let parsed: Shortcut = match h.shortcut.parse() {
            Ok(s) => s,
            Err(e) => {
                failed.push(format!("{} ({e})", h.shortcut));
                continue;
            }
        };
        if let Err(e) = gs.register(parsed) {
            failed.push(format!("{} ({e})", h.shortcut));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("couldn't register {}", failed.join(", ")))
    }
}

/// Called by the global-shortcut plugin for every press and release.
pub fn handle(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    let state = app.state::<AppState>();
    let action = {
        let s = lock(&state.settings);
        s.hotkeys
            .iter()
            .find(|h| h.shortcut.parse::<Shortcut>().ok().as_ref() == Some(shortcut))
            .map(|h| h.action.clone())
    };
    let Some(action) = action else { return };
    let pressed = event.state == ShortcutState::Pressed;

    match action {
        HotkeyAction::PushToTalk => {
            if lock(&state.settings).push_to_talk {
                if let Some(e) = lock(&state.engine).as_ref() {
                    e.set_muted(!pressed);
                }
            }
        }
        _ if !pressed => {}
        HotkeyAction::Preset(id) => {
            if let Err(e) = state.load_preset(&id) {
                tracing::warn!("hotkey preset: {e:#}");
            }
        }
        HotkeyAction::Bypass => {
            let on = !state.bypass.load(std::sync::atomic::Ordering::Relaxed);
            state.set_bypass(on);
        }
        HotkeyAction::ToggleProcessing => {
            if state.is_running() {
                state.stop_engine();
            } else if let Err(e) = state.start_engine(app) {
                tracing::warn!("hotkey start: {e:#}");
            }
        }
    }
    AppState::notify(app);
}
