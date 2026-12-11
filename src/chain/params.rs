//! Every audio-processing parameter VoxRust has. A preset *is* a
//! [`ChainParams`]; the UI edits one and sends it to the engine.
//!
//! All structs use `#[serde(default)]` so presets saved by older versions
//! keep loading when new parameters are added.

use crate::voice::{VoicePreset, VoiceSettings};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChainParams {
    /// Gain applied to the microphone before anything else, in dB.
    pub input_gain_db: f32,
    /// Gain applied after processing, in dB.
    pub output_gain_db: f32,
    /// 0 = only the original voice, 1 = only the processed voice.
    pub mix: f32,
    /// Voice character plus pitch and formant shift.
    pub voice: VoiceSettings,
    pub gate: GateParams,
    pub effects: EffectsParams,
    pub eq: EqParams,
    pub compressor: CompressorParams,
}

impl Default for ChainParams {
    fn default() -> Self {
        Self {
            input_gain_db: 0.0,
            output_gain_db: 0.0,
            mix: 1.0,
            voice: VoiceSettings::new(VoicePreset::Natural),
            gate: GateParams::default(),
            effects: EffectsParams::default(),
            eq: EqParams::default(),
            compressor: CompressorParams::default(),
        }
    }
}

impl ChainParams {
    /// Clamps every value into its supported range (for imported presets).
    pub fn sanitized(mut self) -> Self {
        let f = |v: f32, lo: f32, hi: f32, default: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            }
        };
        self.input_gain_db = f(self.input_gain_db, -24.0, 24.0, 0.0);
        self.output_gain_db = f(self.output_gain_db, -24.0, 24.0, 0.0);
        self.mix = f(self.mix, 0.0, 1.0, 1.0);
        self.voice.pitch_semitones = f(self.voice.pitch_semitones, -12.0, 12.0, 0.0);
        self.voice.formant_semitones = f(self.voice.formant_semitones, -6.0, 6.0, 0.0);
        self.gate.threshold_db = f(self.gate.threshold_db, -90.0, 0.0, -50.0);
        self.gate.release_ms = f(self.gate.release_ms, 10.0, 2000.0, 150.0);
        let e = &mut self.effects;
        e.robot.frequency_hz = f(e.robot.frequency_hz, 20.0, 400.0, 55.0);
        e.robot.metallic = f(e.robot.metallic, 0.0, 1.0, 0.5);
        e.radio.drive = f(e.radio.drive, 0.0, 1.0, 0.5);
        e.megaphone.drive = f(e.megaphone.drive, 0.0, 1.0, 0.6);
        e.echo.time_ms = f(e.echo.time_ms, 20.0, 1000.0, 280.0);
        e.echo.feedback = f(e.echo.feedback, 0.0, 0.9, 0.35);
        e.echo.mix = f(e.echo.mix, 0.0, 1.0, 0.35);
        e.reverb.size = f(e.reverb.size, 0.0, 1.0, 0.6);
        e.reverb.damping = f(e.reverb.damping, 0.0, 1.0, 0.4);
        e.reverb.mix = f(e.reverb.mix, 0.0, 1.0, 0.3);
        e.distortion.drive = f(e.distortion.drive, 0.0, 1.0, 0.5);
        e.distortion.tone = f(e.distortion.tone, 0.0, 1.0, 0.5);
        e.distortion.mix = f(e.distortion.mix, 0.0, 1.0, 1.0);
        e.chorus.rate_hz = f(e.chorus.rate_hz, 0.05, 5.0, 0.8);
        e.chorus.depth = f(e.chorus.depth, 0.0, 1.0, 0.5);
        e.chorus.mix = f(e.chorus.mix, 0.0, 1.0, 0.5);
        e.flanger.rate_hz = f(e.flanger.rate_hz, 0.05, 5.0, 0.25);
        e.flanger.depth = f(e.flanger.depth, 0.0, 1.0, 0.7);
        e.flanger.feedback = f(e.flanger.feedback, 0.0, 0.9, 0.6);
        e.flanger.mix = f(e.flanger.mix, 0.0, 1.0, 0.5);
        e.vocoder.carrier_hz = f(e.vocoder.carrier_hz, 40.0, 800.0, 110.0);
        e.vocoder.mix = f(e.vocoder.mix, 0.0, 1.0, 1.0);
        self.eq.low_db = f(self.eq.low_db, -15.0, 15.0, 0.0);
        self.eq.mid_db = f(self.eq.mid_db, -15.0, 15.0, 0.0);
        self.eq.high_db = f(self.eq.high_db, -15.0, 15.0, 0.0);
        let c = &mut self.compressor;
        c.threshold_db = f(c.threshold_db, -60.0, 0.0, -18.0);
        c.ratio = f(c.ratio, 1.0, 20.0, 3.0);
        c.makeup_db = f(c.makeup_db, 0.0, 24.0, 4.0);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GateParams {
    pub enabled: bool,
    pub threshold_db: f32,
    pub release_ms: f32,
}

impl Default for GateParams {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -50.0,
            release_ms: 150.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EqParams {
    pub enabled: bool,
    /// Low shelf at 150 Hz.
    pub low_db: f32,
    /// Bell at 1.2 kHz.
    pub mid_db: f32,
    /// High shelf at 5 kHz.
    pub high_db: f32,
}

impl Default for EqParams {
    fn default() -> Self {
        Self {
            enabled: false,
            low_db: 0.0,
            mid_db: 0.0,
            high_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompressorParams {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub makeup_db: f32,
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -18.0,
            ratio: 3.0,
            makeup_db: 4.0,
        }
    }
}

/// Effects, applied in this order after the voice stage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EffectsParams {
    pub robot: RobotParams,
    pub vocoder: VocoderParams,
    pub radio: RadioParams,
    pub megaphone: MegaphoneParams,
    pub distortion: DistortionParams,
    pub chorus: ChorusParams,
    pub flanger: FlangerParams,
    pub echo: EchoParams,
    pub reverb: ReverbParams,
}

impl EffectsParams {
    /// Names of the enabled effects, in processing order.
    pub fn enabled_names(&self) -> Vec<&'static str> {
        [
            (self.robot.enabled, "Robot"),
            (self.vocoder.enabled, "Vocoder"),
            (self.radio.enabled, "Radio"),
            (self.megaphone.enabled, "Megaphone"),
            (self.distortion.enabled, "Distortion"),
            (self.chorus.enabled, "Chorus"),
            (self.flanger.enabled, "Flanger"),
            (self.echo.enabled, "Echo"),
            (self.reverb.enabled, "Reverb"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RobotParams {
    pub enabled: bool,
    /// Ring-modulator frequency: lower is more "Dalek".
    pub frequency_hz: f32,
    /// Amount of metallic comb resonance.
    pub metallic: f32,
}

impl Default for RobotParams {
    fn default() -> Self {
        Self {
            enabled: false,
            frequency_hz: 55.0,
            metallic: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VocoderParams {
    pub enabled: bool,
    pub carrier_hz: f32,
    pub mix: f32,
}

impl Default for VocoderParams {
    fn default() -> Self {
        Self {
            enabled: false,
            carrier_hz: 110.0,
            mix: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RadioParams {
    pub enabled: bool,
    pub drive: f32,
}

impl Default for RadioParams {
    fn default() -> Self {
        Self {
            enabled: false,
            drive: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MegaphoneParams {
    pub enabled: bool,
    pub drive: f32,
}

impl Default for MegaphoneParams {
    fn default() -> Self {
        Self {
            enabled: false,
            drive: 0.6,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DistortionParams {
    pub enabled: bool,
    pub drive: f32,
    /// 0 = dark, 1 = bright.
    pub tone: f32,
    pub mix: f32,
}

impl Default for DistortionParams {
    fn default() -> Self {
        Self {
            enabled: false,
            drive: 0.5,
            tone: 0.5,
            mix: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChorusParams {
    pub enabled: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub mix: f32,
}

impl Default for ChorusParams {
    fn default() -> Self {
        Self {
            enabled: false,
            rate_hz: 0.8,
            depth: 0.5,
            mix: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FlangerParams {
    pub enabled: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for FlangerParams {
    fn default() -> Self {
        Self {
            enabled: false,
            rate_hz: 0.25,
            depth: 0.7,
            feedback: 0.6,
            mix: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EchoParams {
    pub enabled: bool,
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for EchoParams {
    fn default() -> Self {
        Self {
            enabled: false,
            time_ms: 280.0,
            feedback: 0.35,
            mix: 0.35,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReverbParams {
    pub enabled: bool,
    pub size: f32,
    pub damping: f32,
    pub mix: f32,
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self {
            enabled: false,
            size: 0.6,
            damping: 0.4,
            mix: 0.3,
        }
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_missing_fields_default() {
        let p = ChainParams::default();
        let json = serde_json::to_string(&p).unwrap();
        let back: ChainParams = serde_json::from_str(&json).unwrap();
        assert_eq!(p, back);

        // A preset from an older version with only some fields.
        let old: ChainParams = serde_json::from_str(
            r#"{"voice":{"preset":"robot"},"effects":{"echo":{"enabled":true}}}"#,
        )
        .unwrap();
        assert_eq!(old.voice.preset, VoicePreset::Robot);
        assert!(old.effects.echo.enabled);
        assert_eq!(old.effects.echo.time_ms, 280.0);
        assert_eq!(old.mix, 1.0);
    }

    #[test]
    fn sanitize_clamps_and_fixes_nan() {
        let mut p = ChainParams::default();
        p.mix = 5.0;
        p.input_gain_db = f32::NAN;
        p.effects.echo.feedback = 3.0;
        let s = p.sanitized();
        assert_eq!(s.mix, 1.0);
        assert_eq!(s.input_gain_db, 0.0);
        assert_eq!(s.effects.echo.feedback, 0.9);
    }

    #[test]
    fn enabled_names_follow_processing_order() {
        let mut e = EffectsParams::default();
        e.reverb.enabled = true;
        e.robot.enabled = true;
        assert_eq!(e.enabled_names(), vec!["Robot", "Reverb"]);
    }
}
