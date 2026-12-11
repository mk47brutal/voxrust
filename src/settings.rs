//! Persistent application settings (devices, hotkeys, behaviour).

use crate::audio::AudioPrefs;
use crate::chain::ChainParams;
use crate::presets::write_atomic;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What a global hotkey does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "preset", rename_all = "camelCase")]
pub enum HotkeyAction {
    /// Load a preset by id.
    Preset(String),
    /// Toggle bypass (send the unprocessed microphone).
    Bypass,
    /// Hold to talk; output is silent while released (when push-to-talk is on).
    PushToTalk,
    /// Start or stop processing.
    ToggleProcessing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hotkey {
    /// Accelerator string, e.g. "F2", "Ctrl+Shift+R".
    pub shortcut: String,
    pub action: HotkeyAction,
}

fn hk(shortcut: &str, action: HotkeyAction) -> Hotkey {
    Hotkey {
        shortcut: shortcut.into(),
        action,
    }
}

pub fn default_hotkeys() -> Vec<Hotkey> {
    vec![
        hk("F1", HotkeyAction::Preset("normal".into())),
        hk("F2", HotkeyAction::Preset("deep".into())),
        hk("F3", HotkeyAction::Preset("robot".into())),
        hk("F4", HotkeyAction::Preset("high".into())),
        hk("F5", HotkeyAction::Bypass),
        hk("F6", HotkeyAction::PushToTalk),
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub monitor_device: Option<String>,
    pub monitor_enabled: bool,
    pub audio: AudioPrefs,
    /// Preset loaded last, and its (possibly unsaved) parameters.
    pub last_preset: Option<String>,
    pub last_params: Option<ChainParams>,
    pub hotkeys: Vec<Hotkey>,
    pub hotkeys_enabled: bool,
    /// When on, output is silent unless the push-to-talk key is held.
    pub push_to_talk: bool,
    pub start_with_windows: bool,
    pub minimize_to_tray: bool,
    /// Start processing as soon as the app opens.
    pub auto_start_processing: bool,
    pub remember_devices: bool,
    pub remember_preset: bool,
    /// Custom preset folder; `None` uses the app data folder.
    pub preset_dir: Option<PathBuf>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            monitor_device: None,
            monitor_enabled: false,
            audio: AudioPrefs::default(),
            last_preset: Some("normal".into()),
            last_params: None,
            hotkeys: default_hotkeys(),
            hotkeys_enabled: true,
            push_to_talk: false,
            start_with_windows: false,
            minimize_to_tray: true,
            auto_start_processing: false,
            remember_devices: true,
            remember_preset: true,
            preset_dir: None,
        }
    }
}

impl AppSettings {
    /// Loads settings, falling back to defaults if the file is missing or
    /// unreadable (a broken settings file must never stop the app).
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).context("can't create settings folder")?;
        }
        write_atomic(path, &serde_json::to_string_pretty(self)?)
    }

    /// Validates hotkeys: no duplicate shortcuts, no empty ones.
    pub fn check_hotkeys(hotkeys: &[Hotkey]) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for h in hotkeys {
            let key = h.shortcut.trim().to_lowercase();
            anyhow::ensure!(!key.is_empty(), "A hotkey has no key assigned");
            anyhow::ensure!(seen.insert(key), "{} is assigned twice", h.shortcut);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("voxrust-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = AppSettings::default();
        s.input_device = Some("USB Mic".into());
        s.push_to_talk = true;
        s.save(&path).unwrap();
        assert_eq!(AppSettings::load(&path), s);

        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(AppSettings::load(&path), AppSettings::default());
        std::fs::write(&path, r#"{"minimizeToTray":false}"#).unwrap();
        let partial = AppSettings::load(&path);
        assert!(!partial.minimize_to_tray);
        assert_eq!(partial.hotkeys, default_hotkeys());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_hotkeys_match_the_spec_and_validate() {
        let h = default_hotkeys();
        assert_eq!(h[0].shortcut, "F1");
        assert_eq!(h[4].action, HotkeyAction::Bypass);
        AppSettings::check_hotkeys(&h).unwrap();
        let mut dup = h.clone();
        dup[1].shortcut = "f1".into();
        assert!(AppSettings::check_hotkeys(&dup).is_err());
    }

    #[test]
    fn hotkey_action_json_shape() {
        let j = serde_json::to_string(&HotkeyAction::Preset("robot".into())).unwrap();
        assert_eq!(j, r#"{"type":"preset","preset":"robot"}"#);
        let j = serde_json::to_string(&HotkeyAction::Bypass).unwrap();
        assert_eq!(j, r#"{"type":"bypass"}"#);
    }
}
