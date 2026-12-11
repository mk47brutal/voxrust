//! ONNX model discovery and the bundled runtime.

use crate::state::{err, CmdResult};
use std::path::PathBuf;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use voxrust::voice::{self, ModelInfo};

/// Model folders, in priority order: the per-user app data folder and a
/// `models` folder next to the executable (handy for portable installs).
pub fn model_dirs(app: &tauri::AppHandle) -> Vec<PathBuf> {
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
pub fn list_models(app: tauri::AppHandle) -> CmdResult<Vec<ModelInfo>> {
    let mut models = Vec::new();
    for dir in model_dirs(&app) {
        models.extend(voice::discover_models(&dir).map_err(err)?);
    }
    Ok(models)
}

#[tauri::command(async)]
pub fn models_folder(app: tauri::AppHandle) -> CmdResult<String> {
    let dir = model_dirs(&app)
        .into_iter()
        .next()
        .ok_or("no app data folder available")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.display().to_string())
}

#[tauri::command(async)]
pub fn pick_model(app: tauri::AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .add_filter("ONNX model", &["onnx"])
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
}

/// The ONNX Runtime library shipped with the installer, if present.
pub fn bundled_onnx_runtime(app: &tauri::AppHandle) -> Option<PathBuf> {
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
