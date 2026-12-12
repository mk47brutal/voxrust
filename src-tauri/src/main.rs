#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod hotkeys;
mod mic;
mod models;
mod state;
mod tray;

use state::{lock, AppState};
use tauri::{Manager, WindowEvent};

/// Command-line flag the autostart entry uses: start hidden in the tray.
const MINIMIZED_FLAG: &str = "--minimized";

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(String::as_str) == Some("--setup-mic") {
            std::process::exit(mic::run_setup_mic(&args[2..]));
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "voxrust=info,voxrust_app=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![MINIMIZED_FLAG]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(hotkeys::handle)
                .build(),
        )
        .setup(|app| {
            let handle = app.handle().clone();
            app.manage(AppState::load(&handle)?);
            if let Err(e) = hotkeys::register_all(&handle) {
                tracing::warn!("hotkeys: {e}");
            }
            tray::create(&handle)?;

            let state = handle.state::<AppState>();
            let (auto_start, minimized) = (
                lock(&state.settings).auto_start_processing,
                std::env::args().any(|a| a == MINIMIZED_FLAG),
            );
            if minimized {
                if let Some(w) = handle.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            if auto_start {
                if let Err(e) = state.start_engine(&handle) {
                    tracing::warn!("auto start: {e:#}");
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it to the tray (when enabled) so
            // the voice keeps working in other apps.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<AppState>();
                if lock(&state.settings).minimize_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    state.stop_engine();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_devices,
            commands::list_voices,
            commands::get_snapshot,
            commands::set_params,
            commands::load_preset,
            commands::save_preset_as,
            commands::save_preset,
            commands::rename_preset,
            commands::delete_preset,
            commands::reset_preset,
            commands::list_presets,
            commands::export_presets,
            commands::import_presets,
            commands::open_preset_folder,
            commands::start_engine,
            commands::stop_engine,
            commands::engine_status,
            commands::set_bypass,
            commands::set_monitor,
            commands::update_settings,
            commands::pick_folder,
            commands::preview_voice,
            models::list_models,
            models::models_folder,
            models::pick_model,
            mic::virtual_mic_status,
            mic::diagnose_virtual_mic,
            mic::setup_virtual_mic,
            commands::measure_input,
            commands::recommend_audio,
            mic::open_cable_homepage,
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoxRust");
}
