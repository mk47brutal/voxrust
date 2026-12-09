#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;
use voxrust::{
    audio::{self, DeviceInfo},
    voice::{self, ModelInfo, VoiceInfo, VoiceSettings},
    Engine, EngineConfig, EngineInfo, EngineStatus,
};

/// The running session, if any.
#[derive(Default)]
struct AppState {
    engine: Mutex<Option<Engine>>,
}

#[derive(Serialize)]
struct Devices {
    inputs: Vec<DeviceInfo>,
    outputs: Vec<DeviceInfo>,
}

/// Commands return errors as strings so the UI can show them directly.
type CmdResult<T> = Result<T, String>;

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command(async)]
fn list_devices() -> CmdResult<Devices> {
    Ok(Devices {
        inputs: audio::list_input_devices().map_err(err)?,
        outputs: audio::list_output_devices().map_err(err)?,
    })
}

/// Model folders, in priority order: the per-user app data folder and a
/// `models` folder next to the executable (handy for portable installs).
fn model_dirs(app: &tauri::AppHandle) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(data) = app.path().app_data_dir() {
        dirs.push(data.join("models"));
    }
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        dirs.push(exe_dir.join("models"));
    }
    dirs
}

#[tauri::command(async)]
fn list_models(app: tauri::AppHandle) -> CmdResult<Vec<ModelInfo>> {
    let mut models = Vec::new();
    for dir in model_dirs(&app) {
        models.extend(voice::discover_models(&dir).map_err(err)?);
    }
    Ok(models)
}

#[tauri::command(async)]
fn models_folder(app: tauri::AppHandle) -> CmdResult<String> {
    let dir = model_dirs(&app)
        .into_iter()
        .next()
        .ok_or("no app data folder available")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.display().to_string())
}

#[tauri::command(async)]
fn pick_model(app: tauri::AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .add_filter("ONNX model", &["onnx"])
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
}

/// The ONNX Runtime library shipped with the installer, if present.
fn bundled_onnx_runtime(app: &tauri::AppHandle) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    };
    let dir = app.path().resource_dir().ok()?;
    [dir.join(name), dir.join("onnxruntime.dll")]
        .into_iter()
        .find(|p| p.is_file())
}

#[tauri::command(async)]
fn start_engine(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    mut config: EngineConfig,
) -> CmdResult<EngineInfo> {
    if config.onnx_runtime.is_none() && std::env::var_os("ORT_DYLIB_PATH").is_none() {
        config.onnx_runtime = bundled_onnx_runtime(&app);
    }
    let mut slot = state.engine.lock().map_err(|e| e.to_string())?;
    if let Some(old) = slot.take() {
        old.stop();
    }
    let engine = Engine::start(config).map_err(err)?;
    let info = engine.info().clone();
    *slot = Some(engine);
    Ok(info)
}

#[tauri::command(async)]
fn stop_engine(state: State<'_, AppState>) -> CmdResult<()> {
    let engine = state.engine.lock().map_err(|e| e.to_string())?.take();
    if let Some(engine) = engine {
        engine.stop();
    }
    Ok(())
}

#[tauri::command]
fn list_voices() -> Vec<VoiceInfo> {
    voice::list_voices()
}

/// Changes the built-in voice of the running session (no-op when stopped;
/// the UI passes the voice again with `start_engine`).
#[tauri::command]
fn set_voice(state: State<'_, AppState>, voice: Option<VoiceSettings>) -> CmdResult<()> {
    let slot = state.engine.lock().map_err(|e| e.to_string())?;
    if let Some(engine) = slot.as_ref() {
        engine.set_voice(voice);
    }
    Ok(())
}

#[tauri::command]
fn engine_status(state: State<'_, AppState>) -> CmdResult<EngineStatus> {
    let slot = state.engine.lock().map_err(|e| e.to_string())?;
    Ok(slot
        .as_ref()
        .map(Engine::status)
        .unwrap_or_else(EngineStatus::stopped))
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "voxrust=info,voxrust_app=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_devices,
            list_models,
            models_folder,
            pick_model,
            start_engine,
            stop_engine,
            engine_status,
            list_voices,
            set_voice
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoxRust");
}
