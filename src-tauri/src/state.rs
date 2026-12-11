//! Shared application state and the operations commands, hotkeys and the
//! tray all go through, so every entry point behaves the same.

use serde::Serialize;
use std::path::PathBuf;
use std::sync::{atomic::AtomicBool, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager};
use voxrust::{
    chain::ChainParams,
    presets::{Preset, PresetStore},
    settings::AppSettings,
    Engine, EngineConfig, ModelConfig,
};

/// Commands return errors as strings so the UI can show them directly.
pub type CmdResult<T> = Result<T, String>;

pub fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// The preset being edited.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Current {
    pub preset_id: Option<String>,
    pub params: ChainParams,
    /// Params differ from the preset's saved values.
    pub dirty: bool,
}

pub struct AppState {
    pub engine: Mutex<Option<Engine>>,
    pub settings: Mutex<AppSettings>,
    pub settings_path: PathBuf,
    pub presets: Mutex<PresetStore>,
    pub current: Mutex<Current>,
    pub model: Mutex<Option<ModelConfig>>,
    /// Bypass survives engine restarts.
    pub bypass: AtomicBool,
    pub previewing: AtomicBool,
}

/// Locks a mutex, recovering from poisoning: a panic elsewhere must not
/// take the whole UI down with it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl AppState {
    pub fn load(app: &AppHandle) -> anyhow::Result<Self> {
        let config_dir = app.path().app_config_dir()?;
        let settings_path = config_dir.join("settings.json");
        let settings = AppSettings::load(&settings_path);
        let preset_dir = settings.preset_dir.clone().unwrap_or_else(|| {
            app.path()
                .app_data_dir()
                .map(|d| d.join("presets"))
                .unwrap_or(config_dir.join("presets"))
        });
        let presets = PresetStore::open(preset_dir)?;

        let preset_id = if settings.remember_preset {
            settings.last_preset.clone()
        } else {
            Some("normal".into())
        };
        let saved = preset_id
            .as_deref()
            .and_then(|id| presets.get(id))
            .map(|p| p.params);
        let params = if settings.remember_preset {
            settings
                .last_params
                .clone()
                .or(saved.clone())
                .unwrap_or_default()
        } else {
            saved.clone().unwrap_or_default()
        };
        let dirty = saved.as_ref().is_some_and(|s| s != &params);

        Ok(Self {
            engine: Mutex::new(None),
            settings: Mutex::new(settings),
            settings_path,
            presets: Mutex::new(presets),
            current: Mutex::new(Current {
                preset_id,
                params,
                dirty,
            }),
            model: Mutex::new(None),
            bypass: AtomicBool::new(false),
            previewing: AtomicBool::new(false),
        })
    }

    pub fn save_settings(&self) {
        let s = lock(&self.settings).clone();
        if let Err(e) = s.save(&self.settings_path) {
            tracing::error!("could not save settings: {e:#}");
        }
    }

    /// Remembers the current preset and parameters (if enabled).
    fn remember_current(&self) {
        let cur = lock(&self.current).clone();
        {
            let mut s = lock(&self.settings);
            if !s.remember_preset {
                return;
            }
            s.last_preset = cur.preset_id;
            s.last_params = Some(cur.params);
        }
        self.save_settings();
    }

    /// Pushes the current parameters to the running engine.
    fn apply(&self) {
        let params = lock(&self.current).params.clone();
        if let Some(engine) = lock(&self.engine).as_ref() {
            engine.set_params(params);
        }
    }

    /// Edits from the UI controls.
    pub fn set_params(&self, params: ChainParams) {
        {
            let mut cur = lock(&self.current);
            let saved = cur
                .preset_id
                .as_deref()
                .and_then(|id| lock(&self.presets).get(id))
                .map(|p| p.params);
            cur.dirty = saved.as_ref() != Some(&params);
            cur.params = params;
        }
        self.apply();
        self.remember_current();
    }

    pub fn load_preset(&self, id: &str) -> anyhow::Result<Current> {
        let preset = lock(&self.presets)
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Preset not found: {id}"))?;
        {
            let mut cur = lock(&self.current);
            *cur = Current {
                preset_id: Some(preset.id),
                params: preset.params,
                dirty: false,
            };
        }
        self.apply();
        self.remember_current();
        Ok(lock(&self.current).clone())
    }

    /// After a preset was saved/renamed/deleted: keep `current` in step.
    pub fn after_preset_change(&self, now_current: Option<&Preset>) {
        let mut cur = lock(&self.current);
        if let Some(p) = now_current {
            cur.preset_id = Some(p.id.clone());
            cur.dirty = p.params != cur.params;
        } else if let Some(id) = cur.preset_id.clone() {
            if lock(&self.presets).get(&id).is_none() {
                cur.preset_id = None;
                cur.dirty = true;
            }
        }
        drop(cur);
        self.remember_current();
    }

    pub fn engine_config(&self, app: &AppHandle) -> EngineConfig {
        let s = lock(&self.settings).clone();
        let onnx_runtime = if std::env::var_os("ORT_DYLIB_PATH").is_none() {
            crate::models::bundled_onnx_runtime(app)
        } else {
            None
        };
        EngineConfig {
            input_device: s.input_device,
            output_device: s.output_device,
            monitor_device: s.monitor_device,
            monitor: s.monitor_enabled,
            model: lock(&self.model).clone(),
            params: lock(&self.current).params.clone(),
            voice: None,
            audio: s.audio,
            onnx_runtime,
        }
    }

    /// Starts (or restarts) processing with the current settings.
    pub fn start_engine(&self, app: &AppHandle) -> anyhow::Result<()> {
        let config = self.engine_config(app);
        let push_to_talk = lock(&self.settings).push_to_talk;
        let mut slot = lock(&self.engine);
        if let Some(old) = slot.take() {
            old.stop();
        }
        let engine = Engine::start(config)?;
        engine.set_bypass(self.bypass.load(std::sync::atomic::Ordering::Relaxed));
        // With push-to-talk on, stay silent until the key is held.
        engine.set_muted(push_to_talk);
        *slot = Some(engine);
        Ok(())
    }

    pub fn stop_engine(&self) {
        if let Some(engine) = lock(&self.engine).take() {
            engine.stop();
        }
    }

    pub fn is_running(&self) -> bool {
        lock(&self.engine).is_some()
    }

    pub fn set_bypass(&self, on: bool) {
        self.bypass.store(on, std::sync::atomic::Ordering::Relaxed);
        if let Some(e) = lock(&self.engine).as_ref() {
            e.set_bypass(on);
        }
    }

    /// Lets the UI know something changed outside it (hotkey, tray).
    pub fn notify(app: &AppHandle) {
        let _ = app.emit("state-changed", ());
    }
}
