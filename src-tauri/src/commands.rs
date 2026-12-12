//! Tauri commands: the UI's only way to talk to the engine.

use crate::hotkeys;
use crate::state::{err, lock, AppState, CmdResult, Current};
use serde::Serialize;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;
use voxrust::{
    audio::{self, DeviceInfo, LatencyMode},
    calibrate::{self, PhaseStats, Recommendation},
    chain::ChainParams,
    presets::Preset,
    preview::{self, PreviewPhase, PreviewReport},
    settings::AppSettings,
    voice::{self, VoiceInfo},
    EngineStatus, ModelConfig,
};

#[derive(Serialize)]
pub struct Devices {
    inputs: Vec<DeviceInfo>,
    outputs: Vec<DeviceInfo>,
}

#[tauri::command(async)]
pub fn list_devices() -> CmdResult<Devices> {
    Ok(Devices {
        inputs: audio::list_input_devices().map_err(err)?,
        outputs: audio::list_output_devices().map_err(err)?,
    })
}

/// Voice characters for the Voice section. Robot, Radio and Cave are
/// effects in the chain now, so they aren't offered as characters.
#[tauri::command]
pub fn list_voices() -> Vec<VoiceInfo> {
    voice::list_voices()
        .into_iter()
        .filter(|v| !matches!(v.id, "robot" | "radio" | "cave"))
        .collect()
}

/// Everything the UI needs on start-up.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    settings: AppSettings,
    presets: Vec<Preset>,
    current: Current,
    running: bool,
    bypass: bool,
    preset_dir: String,
}

#[tauri::command]
pub fn get_snapshot(state: State<'_, AppState>) -> Snapshot {
    let presets = lock(&state.presets);
    Snapshot {
        settings: lock(&state.settings).clone(),
        presets: presets.list(),
        preset_dir: presets.dir().display().to_string(),
        current: lock(&state.current).clone(),
        running: state.is_running(),
        bypass: state.bypass.load(Ordering::Relaxed),
    }
}

#[tauri::command]
pub fn set_params(state: State<'_, AppState>, params: ChainParams) -> Current {
    state.set_params(params);
    lock(&state.current).clone()
}

#[tauri::command]
pub fn load_preset(state: State<'_, AppState>, id: String) -> CmdResult<Current> {
    state.load_preset(&id).map_err(err)
}

/// Saves the current parameters as a new custom preset and selects it.
#[tauri::command]
pub fn save_preset_as(state: State<'_, AppState>, name: String) -> CmdResult<Preset> {
    let params = lock(&state.current).params.clone();
    let preset = lock(&state.presets).create(&name, params).map_err(err)?;
    state.after_preset_change(Some(&preset));
    Ok(preset)
}

/// Overwrites the selected custom preset with the current parameters.
#[tauri::command]
pub fn save_preset(state: State<'_, AppState>) -> CmdResult<Preset> {
    let cur = lock(&state.current).clone();
    let id = cur.preset_id.ok_or("No preset selected; use Save as")?;
    let preset = lock(&state.presets).update(&id, cur.params).map_err(err)?;
    state.after_preset_change(Some(&preset));
    Ok(preset)
}

#[tauri::command]
pub fn rename_preset(state: State<'_, AppState>, id: String, name: String) -> CmdResult<Preset> {
    let preset = lock(&state.presets).rename(&id, &name).map_err(err)?;
    state.after_preset_change(None);
    Ok(preset)
}

#[tauri::command]
pub fn delete_preset(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    lock(&state.presets).delete(&id).map_err(err)?;
    state.after_preset_change(None);
    Ok(())
}

/// Throws away unsaved changes to the selected preset.
#[tauri::command]
pub fn reset_preset(state: State<'_, AppState>) -> CmdResult<Current> {
    let id = lock(&state.current)
        .preset_id
        .clone()
        .ok_or("No preset selected")?;
    state.load_preset(&id).map_err(err)
}

#[tauri::command]
pub fn list_presets(state: State<'_, AppState>) -> Vec<Preset> {
    lock(&state.presets).list()
}

/// Exports the given presets (all custom ones when empty) to a file.
#[tauri::command(async)]
pub fn export_presets(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> CmdResult<Option<usize>> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("VoxRust presets", &["json"])
        .set_file_name("voxrust-presets.json")
        .blocking_save_file()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(None);
    };
    lock(&state.presets)
        .export(&ids, &path)
        .map(Some)
        .map_err(err)
}

#[tauri::command(async)]
pub fn import_presets(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Vec<Preset>> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("VoxRust presets", &["json"])
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(Vec::new());
    };
    lock(&state.presets).import(&path).map_err(err)
}

#[tauri::command]
pub fn open_preset_folder(state: State<'_, AppState>) -> CmdResult<()> {
    let dir = lock(&state.presets).dir().to_path_buf();
    open_path(&dir.display().to_string())
}

pub fn open_path(target: &str) -> CmdResult<()> {
    #[cfg(windows)]
    let cmd = std::process::Command::new("explorer").arg(target).spawn();
    #[cfg(target_os = "macos")]
    let cmd = std::process::Command::new("open").arg(target).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = std::process::Command::new("xdg-open").arg(target).spawn();
    cmd.map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn start_engine(
    app: AppHandle,
    state: State<'_, AppState>,
    model: Option<ModelConfig>,
) -> CmdResult<EngineStatus> {
    *lock(&state.model) = model;
    state.start_engine(&app).map_err(err)?;
    AppState::notify(&app);
    Ok(engine_status(state))
}

#[tauri::command(async)]
pub fn stop_engine(app: AppHandle, state: State<'_, AppState>) {
    state.stop_engine();
    AppState::notify(&app);
}

#[tauri::command]
pub fn engine_status(state: State<'_, AppState>) -> EngineStatus {
    lock(&state.engine)
        .as_ref()
        .map(|e| e.status())
        .unwrap_or_else(EngineStatus::stopped)
}

#[tauri::command]
pub fn set_bypass(app: AppHandle, state: State<'_, AppState>, on: bool) {
    state.set_bypass(on);
    AppState::notify(&app);
}

#[tauri::command]
pub fn set_monitor(state: State<'_, AppState>, on: bool) {
    lock(&state.settings).monitor_enabled = on;
    state.save_settings();
    if let Some(e) = lock(&state.engine).as_ref() {
        e.set_monitor(on);
    }
}

/// Records one phase of the mic test (quiet, or speech) and returns its
/// measured statistics. Refuses while processing is running, because the
/// test needs exclusive use of the microphone.
#[tauri::command(async)]
pub fn measure_input(
    state: State<'_, AppState>,
    device: Option<String>,
    seconds: f32,
) -> CmdResult<PhaseStats> {
    if lock(&state.engine)
        .as_ref()
        .map(|e| e.status().running)
        .unwrap_or(false)
    {
        return Err("Stop processing before running the mic test.".to_string());
    }
    let secs = seconds.clamp(0.3, 10.0);
    calibrate::measure(device.as_deref(), secs).map_err(err)
}

/// Turns two measured phases into recommended settings. Pure; no device use.
#[tauri::command(async)]
pub fn recommend_audio(
    noise: PhaseStats,
    speech: PhaseStats,
    device_name: String,
    latency: LatencyMode,
) -> Recommendation {
    calibrate::recommend(&noise, &speech, &device_name, latency)
}

/// Saves settings and applies them: hotkeys are re-registered, start with
/// Windows is updated, and a running engine restarts if audio devices or
/// formats changed.
#[tauri::command(async)]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> CmdResult<AppSettings> {
    AppSettings::check_hotkeys(&settings.hotkeys).map_err(err)?;
    let old = lock(&state.settings).clone();
    *lock(&state.settings) = settings.clone();
    state.save_settings();

    if let Err(e) = hotkeys::register_all(&app) {
        *lock(&state.settings) = old;
        state.save_settings();
        let _ = hotkeys::register_all(&app);
        return Err(format!("Hotkeys not saved: {e}"));
    }

    if settings.start_with_windows != old.start_with_windows {
        let al = app.autolaunch();
        let r = if settings.start_with_windows {
            al.enable()
        } else {
            al.disable()
        };
        r.map_err(|e| format!("Could not change start with Windows: {e}"))?;
    }

    let audio_changed = settings.input_device != old.input_device
        || settings.output_device != old.output_device
        || settings.monitor_device != old.monitor_device
        || settings.audio != old.audio;
    if audio_changed && state.is_running() {
        state.start_engine(&app).map_err(err)?;
    }
    if settings.push_to_talk != old.push_to_talk {
        if let Some(e) = lock(&state.engine).as_ref() {
            e.set_muted(settings.push_to_talk);
        }
    }
    if let Some(dir) = settings
        .preset_dir
        .clone()
        .filter(|d| Some(d) != old.preset_dir.as_ref())
    {
        let store = voxrust::presets::PresetStore::open(dir).map_err(err)?;
        *lock(&state.presets) = store;
    }
    AppState::notify(&app);
    Ok(settings)
}

#[tauri::command]
pub fn pick_folder(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
}

#[derive(Clone, Serialize)]
struct PreviewEvent {
    phase: PreviewPhase,
}

/// Records a few seconds from the mic and plays them back through the
/// current parameters, on the monitor device or default speakers.
#[tauri::command(async)]
pub fn preview_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    seconds: Option<f32>,
) -> CmdResult<PreviewReport> {
    if state.previewing.swap(true, Ordering::SeqCst) {
        return Err("A preview is already running.".into());
    }
    let (input, monitor) = {
        let s = lock(&state.settings);
        (s.input_device.clone(), s.monitor_device.clone())
    };
    let params = lock(&state.current).params.clone();
    let result = preview::record_and_play(
        input.as_deref(),
        monitor.as_deref(),
        &params,
        seconds.unwrap_or(3.0),
        |phase| {
            let _ = app.emit("preview", PreviewEvent { phase });
        },
    );
    state.previewing.store(false, Ordering::SeqCst);
    result.map_err(err)
}
