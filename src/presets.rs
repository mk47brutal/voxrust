//! Presets: named [`ChainParams`]. Built-in presets live in code; custom
//! presets are stored as JSON in the app's preset folder.

use crate::chain::ChainParams;
use crate::voice::{VoicePreset, VoiceSettings};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "presets.json";
const EXPORT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    pub params: ChainParams,
}

#[derive(Serialize, Deserialize)]
struct PresetFile {
    version: u32,
    presets: Vec<Preset>,
}

fn builtin(id: &str, name: &str, edit: impl FnOnce(&mut ChainParams)) -> Preset {
    let mut params = ChainParams::default();
    edit(&mut params);
    Preset {
        id: id.into(),
        name: name.into(),
        builtin: true,
        params,
    }
}

fn voice(preset: VoicePreset) -> VoiceSettings {
    VoiceSettings::new(preset)
}

/// Starter presets. They only use real chain parameters, so loading one and
/// tweaking it in the UI behaves exactly like a custom preset.
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        builtin("normal", "Normal", |_| {}),
        builtin("deep", "Deep Voice", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.eq.enabled = true;
            p.eq.low_db = 3.0;
        }),
        builtin("high", "High Voice", |p| {
            p.voice.pitch_semitones = 6.0;
            p.voice.formant_semitones = 2.0;
        }),
        builtin("robot", "Robot", |p| {
            p.effects.robot.enabled = true;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.25;
            p.effects.reverb.mix = 0.15;
        }),
        builtin("radio", "Radio", |p| {
            p.effects.radio.enabled = true;
            p.gate.enabled = true;
        }),
        builtin("megaphone", "Megaphone", |p| {
            p.effects.megaphone.enabled = true;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.5;
            p.effects.reverb.mix = 0.12;
        }),
        builtin("alien", "Alien", |p| {
            p.voice = voice(VoicePreset::Alien);
            p.effects.flanger.enabled = true;
            p.effects.flanger.mix = 0.4;
        }),
        builtin("monster", "Monster", |p| {
            p.voice = voice(VoicePreset::Monster);
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.7;
            p.effects.reverb.mix = 0.2;
        }),
        builtin("woman", "Woman", |p| p.voice = voice(VoicePreset::Woman)),
        builtin("girl", "Girl", |p| p.voice = voice(VoicePreset::Girl)),
        builtin("child", "Child", |p| p.voice = voice(VoicePreset::Child)),
        builtin("oldWoman", "Old Woman", |p| {
            p.voice = voice(VoicePreset::OldWoman)
        }),
        builtin("oldMan", "Old Man", |p| p.voice = voice(VoicePreset::Old)),
        builtin("vocoder", "Vocoder", |p| p.effects.vocoder.enabled = true),
        builtin("cave", "Cave", |p| {
            p.effects.echo.enabled = true;
            p.effects.echo.time_ms = 170.0;
            p.effects.echo.feedback = 0.45;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.85;
            p.effects.reverb.mix = 0.35;
        }),
        // --- Characters -------------------------------------------------
        builtin("darkLord", "Dark Lord", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -3.0;
            p.voice.formant_semitones = -2.0;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.2;
            p.effects.distortion.tone = 0.3;
            p.effects.distortion.mix = 0.3;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.5;
            p.effects.reverb.damping = 0.5;
            p.effects.reverb.mix = 0.18;
            p.eq.enabled = true;
            p.eq.low_db = 4.0;
            p.eq.mid_db = -2.0;
            p.compressor.enabled = true;
        }),
        builtin("cyborg", "Cyborg", |p| {
            p.effects.robot.enabled = true;
            p.effects.robot.frequency_hz = 70.0;
            p.effects.robot.metallic = 0.6;
            p.effects.vocoder.enabled = true;
            p.effects.vocoder.carrier_hz = 120.0;
            p.effects.vocoder.mix = 0.35;
            p.eq.enabled = true;
            p.eq.high_db = 2.0;
        }),
        builtin("droid", "Droid", |p| {
            p.voice.pitch_semitones = 5.0;
            p.voice.formant_semitones = 3.0;
            p.effects.robot.enabled = true;
            p.effects.robot.frequency_hz = 140.0;
            p.effects.robot.metallic = 0.7;
            p.effects.radio.enabled = true;
            p.effects.radio.drive = 0.3;
        }),
        builtin("astronaut", "Astronaut", |p| {
            p.effects.radio.enabled = true;
            p.effects.radio.drive = 0.4;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.3;
            p.effects.reverb.damping = 0.6;
            p.effects.reverb.mix = 0.2;
            p.gate.enabled = true;
            p.eq.enabled = true;
            p.eq.mid_db = 2.0;
        }),
        builtin("goblin", "Goblin", |p| {
            p.voice.pitch_semitones = 2.0;
            p.voice.formant_semitones = 3.0;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.25;
            p.effects.distortion.tone = 0.6;
            p.effects.distortion.mix = 0.4;
            p.eq.enabled = true;
            p.eq.mid_db = 3.0;
        }),
        builtin("ogre", "Ogre", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -2.0;
            p.voice.formant_semitones = -4.0;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.2;
            p.effects.distortion.tone = 0.25;
            p.effects.distortion.mix = 0.3;
            p.eq.enabled = true;
            p.eq.low_db = 5.0;
        }),
        builtin("demon", "Demon", |p| {
            p.voice = voice(VoicePreset::Monster);
            p.voice.pitch_semitones = -2.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 0.3;
            p.effects.chorus.depth = 0.7;
            p.effects.chorus.mix = 0.5;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.3;
            p.effects.distortion.mix = 0.3;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.7;
            p.effects.reverb.mix = 0.25;
        }),
        builtin("vampire", "Vampire", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.formant_semitones = -1.0;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.45;
            p.effects.reverb.mix = 0.15;
            p.eq.enabled = true;
            p.eq.low_db = 2.0;
            p.eq.high_db = 1.0;
            p.compressor.enabled = true;
        }),
        builtin("pixie", "Pixie", |p| {
            p.voice = voice(VoicePreset::Chipmunk);
            p.voice.pitch_semitones = 3.0;
            p.voice.formant_semitones = 4.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 1.2;
            p.effects.chorus.depth = 0.6;
            p.effects.chorus.mix = 0.5;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.4;
            p.effects.reverb.mix = 0.2;
            p.eq.enabled = true;
            p.eq.high_db = 4.0;
        }),
        builtin("angel", "Angel", |p| {
            p.voice.pitch_semitones = 2.0;
            p.voice.formant_semitones = 2.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 0.5;
            p.effects.chorus.depth = 0.6;
            p.effects.chorus.mix = 0.6;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.9;
            p.effects.reverb.damping = 0.3;
            p.effects.reverb.mix = 0.35;
            p.eq.enabled = true;
            p.eq.high_db = 3.0;
        }),
        // --- Rooms & spaces ---------------------------------------------
        builtin("bathroom", "Bathroom", |p| {
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.3;
            p.effects.reverb.damping = 0.15;
            p.effects.reverb.mix = 0.3;
            p.eq.enabled = true;
            p.eq.high_db = 3.0;
        }),
        builtin("hangar", "Hangar", |p| {
            p.effects.echo.enabled = true;
            p.effects.echo.time_ms = 220.0;
            p.effects.echo.feedback = 0.4;
            p.effects.echo.mix = 0.25;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.9;
            p.effects.reverb.damping = 0.25;
            p.effects.reverb.mix = 0.33;
            p.eq.enabled = true;
            p.eq.high_db = 2.0;
        }),
        builtin("concertHall", "Concert Hall", |p| {
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.9;
            p.effects.reverb.damping = 0.4;
            p.effects.reverb.mix = 0.28;
            p.eq.enabled = true;
            p.eq.low_db = 1.0;
            p.eq.high_db = 2.0;
        }),
        builtin("stadium", "Stadium", |p| {
            p.effects.echo.enabled = true;
            p.effects.echo.time_ms = 350.0;
            p.effects.echo.feedback = 0.5;
            p.effects.echo.mix = 0.3;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.95;
            p.effects.reverb.damping = 0.2;
            p.effects.reverb.mix = 0.3;
            p.compressor.enabled = true;
            p.eq.enabled = true;
            p.eq.mid_db = 2.0;
        }),
        // --- Broadcast & devices ----------------------------------------
        builtin("telephone", "Telephone", |p| {
            p.effects.megaphone.enabled = true;
            p.effects.megaphone.drive = 0.35;
            p.gate.enabled = true;
            p.eq.enabled = true;
            p.eq.low_db = -8.0;
            p.eq.mid_db = 4.0;
            p.eq.high_db = -6.0;
        }),
        builtin("announcer", "Announcer", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -1.0;
            p.compressor.enabled = true;
            p.compressor.threshold_db = -22.0;
            p.compressor.ratio = 4.0;
            p.compressor.makeup_db = 5.0;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.35;
            p.effects.reverb.mix = 0.1;
            p.eq.enabled = true;
            p.eq.low_db = 3.0;
            p.eq.mid_db = 1.0;
            p.eq.high_db = 2.0;
        }),
        // --- More Voxal-lineup voices ----------------------------------
        builtin("amRadio", "AM Radio", |p| {
            p.effects.radio.enabled = true;
            p.effects.radio.drive = 0.6;
            p.eq.enabled = true;
            p.eq.low_db = -6.0;
            p.eq.mid_db = 3.0;
            p.eq.high_db = -8.0;
        }),
        builtin("cbRadio", "CB Radio", |p| {
            p.effects.radio.enabled = true;
            p.effects.radio.drive = 0.5;
            p.gate.enabled = true;
            p.eq.enabled = true;
            p.eq.mid_db = 4.0;
            p.eq.high_db = -6.0;
        }),
        builtin("caveMonster", "Cave Monster", |p| {
            p.voice = voice(VoicePreset::Monster);
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.85;
            p.effects.reverb.mix = 0.3;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.2;
            p.effects.distortion.mix = 0.2;
            p.eq.enabled = true;
            p.eq.low_db = 3.0;
        }),
        builtin("frankenstein", "Frankenstein", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -4.0;
            p.voice.formant_semitones = -3.0;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.15;
            p.effects.distortion.tone = 0.3;
            p.effects.distortion.mix = 0.25;
            p.eq.enabled = true;
            p.eq.low_db = 3.0;
        }),
        builtin("heroic", "Heroic", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -1.0;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.35;
            p.effects.reverb.mix = 0.12;
            p.compressor.enabled = true;
            p.eq.enabled = true;
            p.eq.low_db = 2.0;
            p.eq.mid_db = 1.0;
            p.eq.high_db = 1.0;
        }),
        builtin("pirate", "Pirate", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.2;
            p.effects.distortion.tone = 0.5;
            p.effects.distortion.mix = 0.35;
            p.eq.enabled = true;
            p.eq.mid_db = 3.0;
        }),
        builtin("superVillain", "Super Villain", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -3.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 0.25;
            p.effects.chorus.depth = 0.6;
            p.effects.chorus.mix = 0.4;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.6;
            p.effects.reverb.mix = 0.2;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.2;
            p.effects.distortion.mix = 0.2;
        }),
        builtin("fairy", "Fairy", |p| {
            p.voice = voice(VoicePreset::Chipmunk);
            p.voice.pitch_semitones = 5.0;
            p.voice.formant_semitones = 3.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 1.5;
            p.effects.chorus.depth = 0.6;
            p.effects.chorus.mix = 0.5;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.5;
            p.effects.reverb.mix = 0.25;
            p.eq.enabled = true;
            p.eq.high_db = 4.0;
        }),
        builtin("auditorium", "Auditorium", |p| {
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.7;
            p.effects.reverb.damping = 0.4;
            p.effects.reverb.mix = 0.25;
        }),
        builtin("grandCanyon", "Grand Canyon", |p| {
            p.effects.echo.enabled = true;
            p.effects.echo.time_ms = 500.0;
            p.effects.echo.feedback = 0.55;
            p.effects.echo.mix = 0.4;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.9;
            p.effects.reverb.mix = 0.3;
        }),
        builtin("well", "Stuck in a Well", |p| {
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.5;
            p.effects.reverb.damping = 0.7;
            p.effects.reverb.mix = 0.35;
            p.eq.enabled = true;
            p.eq.low_db = 3.0;
            p.eq.high_db = -6.0;
        }),
        builtin("bigGuy", "Big Guy", |p| {
            p.voice = voice(VoicePreset::Deep);
            p.voice.pitch_semitones = -3.0;
            p.voice.formant_semitones = -5.0;
            p.eq.enabled = true;
            p.eq.low_db = 5.0;
            p.compressor.enabled = true;
        }),
        builtin("cartoon", "Cartoon", |p| {
            p.voice = voice(VoicePreset::Chipmunk);
            p.voice.pitch_semitones = 4.0;
            p.voice.formant_semitones = 2.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 2.0;
            p.effects.chorus.depth = 0.5;
            p.effects.chorus.mix = 0.4;
        }),
        builtin("ethereal", "Ethereal", |p| {
            p.voice.pitch_semitones = 1.0;
            p.voice.formant_semitones = 1.0;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 0.4;
            p.effects.chorus.depth = 0.6;
            p.effects.chorus.mix = 0.6;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.95;
            p.effects.reverb.damping = 0.3;
            p.effects.reverb.mix = 0.4;
            p.eq.enabled = true;
            p.eq.high_db = 3.0;
        }),
        builtin("geek", "Geek", |p| {
            p.voice.pitch_semitones = 2.0;
            p.voice.formant_semitones = 3.0;
            p.eq.enabled = true;
            p.eq.mid_db = 4.0;
            p.eq.high_db = 2.0;
        }),
        builtin("klaxon", "Klaxon", |p| {
            p.effects.robot.enabled = true;
            p.effects.robot.frequency_hz = 110.0;
            p.effects.robot.metallic = 0.8;
            p.effects.distortion.enabled = true;
            p.effects.distortion.drive = 0.4;
            p.effects.distortion.mix = 0.4;
        }),
        builtin("squeaky", "Squeaky", |p| {
            p.voice = voice(VoicePreset::Chipmunk);
            p.voice.pitch_semitones = 8.0;
            p.voice.formant_semitones = 5.0;
        }),
        builtin("jellyfish", "Jellyfish", |p| {
            p.effects.flanger.enabled = true;
            p.effects.flanger.rate_hz = 0.4;
            p.effects.flanger.depth = 0.8;
            p.effects.flanger.feedback = 0.5;
            p.effects.flanger.mix = 0.6;
            p.effects.chorus.enabled = true;
            p.effects.chorus.rate_hz = 0.6;
            p.effects.chorus.depth = 0.5;
            p.effects.chorus.mix = 0.4;
            p.eq.enabled = true;
            p.eq.high_db = -4.0;
        }),
        builtin("lostInSpace", "Lost in Space", |p| {
            p.effects.radio.enabled = true;
            p.effects.radio.drive = 0.4;
            p.effects.flanger.enabled = true;
            p.effects.flanger.rate_hz = 0.3;
            p.effects.flanger.depth = 0.6;
            p.effects.flanger.mix = 0.4;
            p.effects.reverb.enabled = true;
            p.effects.reverb.size = 0.8;
            p.effects.reverb.mix = 0.3;
        }),
        builtin("streamer", "Clean Streamer", |p| {
            p.gate.enabled = true;
            p.gate.threshold_db = -45.0;
            p.eq.enabled = true;
            p.eq.low_db = -2.0;
            p.eq.high_db = 3.0;
            p.compressor.enabled = true;
        }),
    ]
}

/// Built-in plus custom presets, with the custom ones persisted to disk.
pub struct PresetStore {
    dir: PathBuf,
    custom: Vec<Preset>,
}

impl PresetStore {
    /// Loads custom presets from `dir` (created if missing). A corrupt
    /// file is kept aside as `presets.json.bad` rather than lost.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("can't create preset folder {}", dir.display()))?;
        let path = dir.join(FILE_NAME);
        let custom = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<PresetFile>(&text) {
                Ok(file) => file.presets.into_iter().map(Self::as_custom).collect(),
                Err(e) => {
                    let _ = std::fs::rename(&path, dir.join("presets.json.bad"));
                    tracing::warn!("preset file was unreadable ({e}); started fresh");
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Ok(Self { dir, custom })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn as_custom(mut p: Preset) -> Preset {
        p.builtin = false;
        p.params = p.params.sanitized();
        p
    }

    /// Built-in presets first, then custom ones.
    pub fn list(&self) -> Vec<Preset> {
        let mut all = builtin_presets();
        all.extend(self.custom.iter().cloned());
        all
    }

    pub fn get(&self, id: &str) -> Option<Preset> {
        self.list().into_iter().find(|p| p.id == id)
    }

    fn unique_id(&self, name: &str) -> String {
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let base = format!("custom-{}", if slug.is_empty() { "preset" } else { &slug });
        let taken = |id: &str| self.list().iter().any(|p| p.id == id);
        if !taken(&base) {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|id| !taken(id))
            .unwrap()
    }

    fn clean_name(name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Preset name can't be empty");
        }
        Ok(name.chars().take(60).collect())
    }

    /// Saves `params` as a new custom preset.
    pub fn create(&mut self, name: &str, params: ChainParams) -> Result<Preset> {
        let name = Self::clean_name(name)?;
        let preset = Preset {
            id: self.unique_id(&name),
            name,
            builtin: false,
            params: params.sanitized(),
        };
        self.custom.push(preset.clone());
        self.save()?;
        Ok(preset)
    }

    fn custom_mut(&mut self, id: &str) -> Result<&mut Preset> {
        if builtin_presets().iter().any(|p| p.id == id) {
            bail!("Built-in presets can't be changed. Save your changes as a new preset.");
        }
        self.custom
            .iter_mut()
            .find(|p| p.id == id)
            .with_context(|| format!("Preset not found: {id}"))
    }

    /// Overwrites a custom preset's parameters.
    pub fn update(&mut self, id: &str, params: ChainParams) -> Result<Preset> {
        let p = self.custom_mut(id)?;
        p.params = params.sanitized();
        let p = p.clone();
        self.save()?;
        Ok(p)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<Preset> {
        let name = Self::clean_name(name)?;
        let p = self.custom_mut(id)?;
        p.name = name;
        let p = p.clone();
        self.save()?;
        Ok(p)
    }

    pub fn delete(&mut self, id: &str) -> Result<()> {
        self.custom_mut(id)?;
        self.custom.retain(|p| p.id != id);
        self.save()
    }

    /// The saved parameters of a preset: for a built-in its factory
    /// values, for a custom preset its last saved values. Used to throw
    /// away unsaved tweaks.
    pub fn reset(&self, id: &str) -> Result<ChainParams> {
        self.get(id)
            .map(|p| p.params)
            .with_context(|| format!("Preset not found: {id}"))
    }

    /// Writes the given presets (any, built-in included) to a file.
    pub fn export(&self, ids: &[String], path: &Path) -> Result<usize> {
        let presets: Vec<Preset> = if ids.is_empty() {
            self.custom.clone()
        } else {
            ids.iter().filter_map(|id| self.get(id)).collect()
        };
        let file = PresetFile {
            version: EXPORT_VERSION,
            presets,
        };
        write_atomic(path, &serde_json::to_string_pretty(&file)?)?;
        Ok(file.presets.len())
    }

    /// Adds every preset in `path` as a new custom preset (names that
    /// clash get a number). Accepts a single preset object as well.
    pub fn import(&mut self, path: &Path) -> Result<Vec<Preset>> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("can't read {}", path.display()))?;
        let incoming: Vec<Preset> = match serde_json::from_str::<PresetFile>(&text) {
            Ok(f) => f.presets,
            Err(_) => {
                vec![serde_json::from_str::<Preset>(&text).context("not a VoxRust preset file")?]
            }
        };
        let mut added = Vec::new();
        for p in incoming {
            let mut name = Self::clean_name(&p.name).unwrap_or_else(|_| "Imported".into());
            if self.list().iter().any(|e| e.name == name) {
                name = (2..)
                    .map(|n| format!("{name} ({n})"))
                    .find(|n| !self.list().iter().any(|e| &e.name == n))
                    .unwrap();
            }
            let preset = Preset {
                id: self.unique_id(&name),
                name,
                builtin: false,
                params: p.params.sanitized(),
            };
            self.custom.push(preset.clone());
            added.push(preset);
        }
        self.save()?;
        Ok(added)
    }

    fn save(&self) -> Result<()> {
        let file = PresetFile {
            version: EXPORT_VERSION,
            presets: self.custom.clone(),
        };
        write_atomic(
            &self.dir.join(FILE_NAME),
            &serde_json::to_string_pretty(&file)?,
        )
    }
}

/// Writes via a temporary file and rename, so a crash mid-write never
/// leaves a half-written file behind.
pub fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents).with_context(|| format!("can't write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("can't write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("voxrust-presets-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn builtins_are_distinct_real_parameter_sets() {
        let all = builtin_presets();
        let ids: std::collections::HashSet<_> = all.iter().map(|p| &p.id).collect();
        assert_eq!(ids.len(), all.len());
        for name in [
            "Normal",
            "Deep Voice",
            "High Voice",
            "Robot",
            "Radio",
            "Megaphone",
            "Alien",
            "Monster",
        ] {
            assert!(all.iter().any(|p| p.name == name), "missing {name}");
        }
        // Every non-Normal preset differs from defaults.
        for p in all.iter().filter(|p| p.id != "normal") {
            assert_ne!(
                p.params,
                ChainParams::default(),
                "{} changes nothing",
                p.name
            );
        }
    }

    #[test]
    fn create_update_rename_delete_persist() {
        let dir = temp_dir("crud");
        let mut store = PresetStore::open(&dir).unwrap();
        let mut params = ChainParams::default();
        params.voice.pitch_semitones = 3.0;
        let p = store.create("My Voice!", params.clone()).unwrap();
        assert_eq!(p.id, "custom-my-voice");
        assert!(!p.builtin);

        params.voice.pitch_semitones = -2.0;
        store.update(&p.id, params.clone()).unwrap();
        store.rename(&p.id, "Deeper me").unwrap();

        // Reload from disk.
        let store2 = PresetStore::open(&dir).unwrap();
        let loaded = store2.get(&p.id).unwrap();
        assert_eq!(loaded.name, "Deeper me");
        assert_eq!(loaded.params.voice.pitch_semitones, -2.0);

        let mut store2 = store2;
        store2.delete(&p.id).unwrap();
        assert!(PresetStore::open(&dir).unwrap().get(&p.id).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtins_are_read_only_and_reset_to_factory() {
        let dir = temp_dir("ro");
        let mut store = PresetStore::open(&dir).unwrap();
        assert!(store.update("robot", ChainParams::default()).is_err());
        assert!(store.rename("robot", "x").is_err());
        assert!(store.delete("robot").is_err());
        assert!(store.reset("robot").unwrap().effects.robot.enabled);
        assert!(store.create("   ", ChainParams::default()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ids_and_names_stay_unique() {
        let dir = temp_dir("uniq");
        let mut store = PresetStore::open(&dir).unwrap();
        let a = store.create("Voice", ChainParams::default()).unwrap();
        let b = store.create("Voice", ChainParams::default()).unwrap();
        assert_ne!(a.id, b.id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_and_import_round_trip() {
        let dir = temp_dir("io");
        let mut store = PresetStore::open(&dir).unwrap();
        let mut params = ChainParams::default();
        params.effects.echo.enabled = true;
        let p = store.create("Echoey", params).unwrap();
        let file = dir.join("export.json");
        assert_eq!(
            store
                .export(&[p.id.clone(), "robot".into()], &file)
                .unwrap(),
            2
        );

        let dir2 = temp_dir("io2");
        let mut other = PresetStore::open(&dir2).unwrap();
        let added = other.import(&file).unwrap();
        assert_eq!(added.len(), 2);
        assert!(added.iter().all(|p| !p.builtin));
        assert_eq!(added[1].name, "Robot (2)", "clashes with the built-in name");
        assert!(added[0].params.effects.echo.enabled);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn corrupt_file_is_set_aside() {
        let dir = temp_dir("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE_NAME), "{ not json").unwrap();
        let store = PresetStore::open(&dir).unwrap();
        assert!(store.list().iter().all(|p| p.builtin));
        assert!(dir.join("presets.json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_sanitizes_values() {
        let dir = temp_dir("san");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("one.json");
        std::fs::write(
            &f,
            r#"{"id":"x","name":"Loud","params":{"outputGainDb":99,"mix":-3}}"#,
        )
        .unwrap();
        let mut store = PresetStore::open(&dir).unwrap();
        let added = store.import(&f).unwrap();
        assert_eq!(added[0].params.output_gain_db, 24.0);
        assert_eq!(added[0].params.mix, 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
