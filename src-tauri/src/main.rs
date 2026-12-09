#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use voxrust::{
    audio::{self, DeviceInfo},
    preview::{self, PreviewPhase, PreviewReport},
    virtual_mic::{self, MicStatus},
    voice::{self, ModelInfo, VoiceInfo, VoiceSettings},
    Engine, EngineConfig, EngineInfo, EngineStatus,
};

/// The running session, if any.
#[derive(Default)]
struct AppState {
    engine: Mutex<Option<Engine>>,
    previewing: AtomicBool,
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

#[tauri::command(async)]
fn virtual_mic_status() -> MicStatus {
    virtual_mic::status()
}

/// Folder holding the bundled VB-CABLE installer.
#[cfg(windows)]
fn cable_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    let dir = app.path().resource_dir().ok()?.join("vbcable");
    dir.join("VBCABLE_Setup_x64.exe").is_file().then_some(dir)
}

/// Installs VB-CABLE if needed and renames it to "VoxRust Mic". Shows one
/// UAC prompt (plus Windows' own driver prompt on first install).
#[tauri::command(async)]
fn setup_virtual_mic(app: tauri::AppHandle) -> CmdResult<MicStatus> {
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("VoxRust Mic setup is only available on Windows.".into())
    }
    #[cfg(windows)]
    {
        let before = virtual_mic::status();
        let mut args = String::from("--setup-mic");
        if !before.installed {
            let dir = cable_dir(&app).ok_or(
                "The VB-CABLE installer is not bundled with this build. Install VB-CABLE from vb-audio.com/Cable, then press Set up again.",
            )?;
            args.push_str(&format!(" \"{}\"", dir.display()));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let log = setup_log_path();
        let _ = std::fs::remove_file(&log);
        let code = virtual_mic::run_elevated(&exe, &args).map_err(err)?;
        if code != 0 {
            let detail = std::fs::read_to_string(&log).unwrap_or_default();
            return Err(format!(
                "VoxRust Mic setup failed (code {code}). {}",
                detail.trim()
            ));
        }
        // Windows can take a moment to publish renamed endpoints.
        for _ in 0..20 {
            let status = virtual_mic::status();
            if status.ready() {
                return Ok(status);
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        Ok(virtual_mic::status())
    }
}

#[tauri::command]
fn open_cable_homepage() -> CmdResult<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(virtual_mic::CABLE_HOMEPAGE)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Clone, Serialize)]
struct PreviewEvent {
    phase: PreviewPhase,
}

/// Records a few seconds from the mic and plays them back through `voice`.
#[tauri::command(async)]
fn preview_voice(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: Option<String>,
    voice: Option<VoiceSettings>,
    seconds: Option<f32>,
) -> CmdResult<PreviewReport> {
    if state.previewing.swap(true, Ordering::SeqCst) {
        return Err("A preview is already running.".into());
    }
    let result = preview::record_and_play(
        input.as_deref(),
        None,
        voice,
        seconds.unwrap_or(3.0),
        |phase| {
            let _ = app.emit("preview", PreviewEvent { phase });
        },
    );
    state.previewing.store(false, Ordering::SeqCst);
    result.map_err(err)
}

#[cfg(windows)]
fn setup_log_path() -> PathBuf {
    std::env::temp_dir().join("voxrust-mic-setup.log")
}

/// Elevated helper: `VoxRust.exe --setup-mic [VBCABLE_DIR]`.
#[cfg(windows)]
fn run_setup_mic(args: &[String]) -> i32 {
    let log = |msg: &str| {
        let _ = std::fs::write(setup_log_path(), msg);
    };
    if let Some(dir) = args.first() {
        if let Err(e) = virtual_mic::install_cable(std::path::Path::new(dir)) {
            log(&format!("{e:#}"));
            return 2;
        }
        // Wait for the new endpoints to appear.
        for _ in 0..40 {
            if virtual_mic::status().installed {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        if !virtual_mic::status().installed {
            log("VB-CABLE was installed, but its devices did not appear yet. Restart Windows, then press Set up again.");
            return 4;
        }
    }
    match virtual_mic::rename_endpoints() {
        Ok(_) => 0,
        Err(e) => {
            log(&format!("{e:#}"));
            3
        }
    }
}

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(String::as_str) == Some("--setup-mic") {
            std::process::exit(run_setup_mic(&args[2..]));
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
            set_voice,
            virtual_mic_status,
            setup_virtual_mic,
            open_cable_homepage,
            preview_voice
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoxRust");
}
