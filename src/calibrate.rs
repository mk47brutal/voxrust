//! Microphone self-test: record the real input, measure it, and recommend
//! settings that fix the common causes of bad sound — wrong input level, a
//! noise gate that doesn't match the room, low-frequency rumble, and
//! resampling from a non-native rate.
//!
//! Nothing here is faked: the statistics come from a real capture stream, and
//! every recommendation is derived from those numbers. The capture helper
//! lives alongside pure analysis functions that are unit-tested on every
//! platform.

use crate::audio::{find_input_device, start_capture_with, AudioPrefs, LatencyMode, StreamHealth};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

const EPS: f32 = 1e-9;

fn dbfs(x: f32) -> f32 {
    20.0 * x.abs().max(EPS).log10()
}

/// Measured statistics from one capture phase (quiet, or speech).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseStats {
    /// RMS level in dBFS (−120 = silence, 0 = full scale).
    pub rms_dbfs: f32,
    /// Peak level in dBFS.
    pub peak_dbfs: f32,
    /// Fraction of samples at or above full scale (clipping).
    pub clipped_fraction: f32,
    /// Energy below ~120 Hz as a fraction of total (rumble indicator).
    pub low_freq_ratio: f32,
    pub sample_rate: u32,
    pub samples: usize,
}

impl PhaseStats {
    fn silent(sample_rate: u32) -> Self {
        Self {
            rms_dbfs: -120.0,
            peak_dbfs: -120.0,
            clipped_fraction: 0.0,
            low_freq_ratio: 0.0,
            sample_rate,
            samples: 0,
        }
    }
}

/// Settings the test recommends, plus plain-language notes and warnings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    pub input_gain_db: f32,
    pub gate_enabled: bool,
    pub gate_threshold_db: f32,
    pub eq_enabled: bool,
    pub eq_low_db: f32,
    pub sample_rate: Option<u32>,
    pub latency: LatencyMode,
    /// Things the test set and why.
    pub notes: Vec<String>,
    /// Problems the user must fix at the device (the app can't).
    pub warnings: Vec<String>,
}

/// Fraction of energy below roughly 120 Hz, via a one-pole low-pass — a cheap
/// rumble detector. Pure and deterministic.
pub fn low_freq_ratio(samples: &[f32], sample_rate: u32) -> f32 {
    if samples.len() < 2 || sample_rate == 0 {
        return 0.0;
    }
    // One-pole low-pass coefficient for ~80 Hz — below normal voice
    // fundamentals, so it flags true rumble (hum, handling noise) rather
    // than a deep but legitimate voice.
    let fc = 80.0f32;
    let dt = 1.0 / sample_rate as f32;
    let rc = 1.0 / (2.0 * std::f32::consts::PI * fc);
    let alpha = dt / (rc + dt);
    let mut lp = 0.0f32;
    let mut low_energy = 0.0f64;
    let mut total_energy = 0.0f64;
    for &s in samples {
        lp += alpha * (s - lp);
        low_energy += (lp as f64) * (lp as f64);
        total_energy += (s as f64) * (s as f64);
    }
    if total_energy <= f64::from(EPS) {
        return 0.0;
    }
    (low_energy / total_energy) as f32
}

/// Pure analysis of a mono buffer in roughly [-1, 1].
pub fn analyze(samples: &[f32], sample_rate: u32) -> PhaseStats {
    if samples.is_empty() {
        return PhaseStats::silent(sample_rate);
    }
    let n = samples.len();
    let mut sumsq = 0.0f64;
    let mut peak = 0.0f32;
    let mut clipped = 0usize;
    for &s in samples {
        let a = s.abs();
        sumsq += (s as f64) * (s as f64);
        if a > peak {
            peak = a;
        }
        if a >= 0.999 {
            clipped += 1;
        }
    }
    let rms = (sumsq / n as f64).sqrt() as f32;
    PhaseStats {
        rms_dbfs: dbfs(rms),
        peak_dbfs: dbfs(peak),
        clipped_fraction: clipped as f32 / n as f32,
        low_freq_ratio: low_freq_ratio(samples, sample_rate),
        sample_rate,
        samples: n,
    }
}

/// Turn two measured phases into concrete settings. Pure and unit-tested.
///
/// - **Input gain** aims the loudest speech peak at −9 dBFS of headroom.
/// - **Noise gate** opens just above the measured noise floor, but only when
///   speech sits well clear of it (otherwise the gate would clip words).
/// - **Sample rate** is pinned to the device's native rate to avoid resampling.
/// - **Latency** is raised to Safe for wireless devices (name heuristic — the
///   only honest signal available without a full-load dropout test).
/// - **Low EQ** trims when there's clear sub-120 Hz rumble.
pub fn recommend(
    noise: &PhaseStats,
    speech: &PhaseStats,
    device_name: &str,
    current_latency: LatencyMode,
) -> Recommendation {
    let mut notes = Vec::new();
    let mut warnings = Vec::new();

    // --- Input gain: put the speech peak at -9 dBFS. ---
    const TARGET_PEAK_DB: f32 = -9.0;
    let input_gain_db = (TARGET_PEAK_DB - speech.peak_dbfs).clamp(-12.0, 24.0);
    if speech.samples == 0 || speech.peak_dbfs < -45.0 {
        warnings.push(
            "Barely heard your voice — check the right microphone is selected and speak closer."
                .to_string(),
        );
    }
    if speech.clipped_fraction > 0.001 || speech.peak_dbfs > -0.5 {
        warnings.push(
            "Your microphone is clipping. Lower its level in Windows Sound settings, then re-test."
                .to_string(),
        );
    }
    notes.push(format!(
        "Input gain set to {input_gain_db:+.1} dB so your voice peaks around {TARGET_PEAK_DB:.0} dBFS."
    ));

    // --- Noise gate from the measured noise floor. ---
    let headroom = speech.rms_dbfs - noise.rms_dbfs;
    let gate_enabled = noise.rms_dbfs > -65.0 && headroom > 12.0;
    // A few dB above the noise floor, but safely below speech.
    let gate_threshold_db = (noise.rms_dbfs + 8.0)
        .min(speech.rms_dbfs - 8.0)
        .clamp(-70.0, -20.0);
    if gate_enabled {
        notes.push(format!(
            "Noise floor {:.0} dBFS — gate set to {:.0} dBFS to mute the room between words.",
            noise.rms_dbfs, gate_threshold_db
        ));
    } else if noise.rms_dbfs <= -65.0 {
        notes.push("Very quiet background — no noise gate needed.".to_string());
    } else {
        notes.push(
            "Background and speech are too close in level — leaving the gate off so it can't clip your words. A quieter room or a closer mic would help."
                .to_string(),
        );
    }

    // --- Native sample rate (avoid resampling). ---
    let sample_rate = (speech.sample_rate != 0).then_some(speech.sample_rate);
    if let Some(sr) = sample_rate {
        notes.push(format!(
            "Using the device's native {sr} Hz to avoid resampling."
        ));
    }

    // --- Latency: honest device-name heuristic only. ---
    let lower = device_name.to_lowercase();
    let wireless = ["bluetooth", "wireless", "airpods", "hands-free", "a2dp"]
        .iter()
        .any(|k| lower.contains(k));
    let latency = if wireless {
        notes.push("Wireless device detected — using Safe latency to avoid dropouts.".to_string());
        LatencyMode::Safe
    } else {
        current_latency
    };

    // --- Low-frequency rumble trim. ---
    let rumble = noise.low_freq_ratio.max(speech.low_freq_ratio);
    let (eq_enabled, eq_low_db) = if rumble > 0.55 {
        notes.push("Low-frequency rumble detected — trimming the low band by 4 dB.".to_string());
        (true, -4.0)
    } else {
        (false, 0.0)
    };

    Recommendation {
        input_gain_db,
        gate_enabled,
        gate_threshold_db,
        eq_enabled,
        eq_low_db,
        sample_rate,
        latency,
        notes,
        warnings,
    }
}

/// Records mono audio from the given input device for `seconds`, using the
/// device's native format. Runs the cpal stream on the calling thread.
pub fn capture_mono(device_name: Option<&str>, seconds: f32) -> Result<(Vec<f32>, u32)> {
    let device = find_input_device(device_name)?;
    let health = Arc::new(StreamHealth::default());
    let prefs = AudioPrefs::default();
    let (session, channels) = start_capture_with(&device, &prefs, health.clone())?;
    let sr = session.sample_rate;
    let want = (sr as f32 * seconds).ceil() as usize;
    let mut out: Vec<f32> = Vec::with_capacity(want + sr as usize);
    let deadline = Instant::now() + Duration::from_secs_f32(seconds + 1.5);

    while out.len() < want && Instant::now() < deadline {
        match channels.blocks.recv_timeout(Duration::from_millis(100)) {
            Ok(block) => {
                out.extend_from_slice(&block);
                let _ = channels.recycle.try_send(block);
            }
            Err(_) => {
                if health.failed() {
                    break;
                }
            }
        }
    }
    drop(session); // stops the stream

    if out.is_empty() {
        if let Some(msg) = health.message() {
            bail!(msg);
        }
        bail!("No audio was captured from the microphone.");
    }
    if want > 0 && out.len() > want {
        out.truncate(want);
    }
    Ok((out, sr))
}

/// Records one phase and analyses it in a single call.
pub fn measure(device_name: Option<&str>, seconds: f32) -> Result<PhaseStats> {
    let (samples, sr) = capture_mono(device_name, seconds)?;
    Ok(analyze(&samples, sr))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, amp: f32, sr: u32, secs: f32) -> Vec<f32> {
        let n = (sr as f32 * secs) as usize;
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin())
            .collect()
    }

    #[test]
    fn analyze_measures_level_and_peak() {
        let s = tone(220.0, 0.5, 48_000, 0.5);
        let st = analyze(&s, 48_000);
        // 0.5 amplitude sine: peak ~ -6 dBFS, rms ~ -9 dBFS.
        assert!((st.peak_dbfs - (-6.0)).abs() < 0.5, "peak {}", st.peak_dbfs);
        assert!((st.rms_dbfs - (-9.0)).abs() < 0.6, "rms {}", st.rms_dbfs);
        assert_eq!(st.clipped_fraction, 0.0);
    }

    #[test]
    fn analyze_detects_clipping() {
        let s = tone(220.0, 1.2, 48_000, 0.2); // over full scale
        let st = analyze(&s, 48_000);
        assert!(st.clipped_fraction > 0.1);
        assert!(st.peak_dbfs >= -0.1);
    }

    #[test]
    fn low_freq_ratio_high_for_rumble_low_for_treble() {
        let bass = tone(40.0, 0.5, 48_000, 0.5);
        let treble = tone(6000.0, 0.5, 48_000, 0.5);
        assert!(
            low_freq_ratio(&bass, 48_000) > 0.6,
            "bass should be low-heavy"
        );
        assert!(low_freq_ratio(&treble, 48_000) < 0.1, "treble should not");
    }

    #[test]
    fn recommend_sets_gain_toward_target() {
        // Quiet speech peaking at -24 dBFS should get +15 dB (to reach -9).
        let noise = analyze(&tone(100.0, 0.001, 48_000, 0.3), 48_000);
        let speech = analyze(&tone(200.0, 0.063, 48_000, 0.5), 48_000); // ~-24 dBFS peak
        let r = recommend(&noise, &speech, "USB Microphone", LatencyMode::Balanced);
        assert!(
            r.input_gain_db > 10.0 && r.input_gain_db < 20.0,
            "{}",
            r.input_gain_db
        );
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn recommend_enables_gate_for_noisy_room() {
        let noise = analyze(&tone(100.0, 0.02, 48_000, 0.3), 48_000); // ~-34 dBFS
        let speech = analyze(&tone(200.0, 0.5, 48_000, 0.5), 48_000); // ~-6 dBFS
        let r = recommend(&noise, &speech, "Headset", LatencyMode::Balanced);
        assert!(r.gate_enabled);
        assert!(r.gate_threshold_db > noise.rms_dbfs && r.gate_threshold_db < speech.rms_dbfs);
    }

    #[test]
    fn recommend_leaves_gate_off_when_quiet() {
        let noise = analyze(&tone(100.0, 0.0002, 48_000, 0.3), 48_000); // ~-74 dBFS
        let speech = analyze(&tone(200.0, 0.4, 48_000, 0.5), 48_000);
        let r = recommend(&noise, &speech, "Mic", LatencyMode::Balanced);
        assert!(!r.gate_enabled);
    }

    #[test]
    fn recommend_warns_on_clipping() {
        let noise = analyze(&tone(100.0, 0.01, 48_000, 0.3), 48_000);
        let speech = analyze(&tone(200.0, 1.1, 48_000, 0.5), 48_000);
        let r = recommend(&noise, &speech, "Mic", LatencyMode::Balanced);
        assert!(r.warnings.iter().any(|w| w.contains("clipping")));
    }

    #[test]
    fn recommend_safe_latency_for_bluetooth() {
        let noise = analyze(&tone(100.0, 0.01, 48_000, 0.3), 48_000);
        let speech = analyze(&tone(200.0, 0.3, 48_000, 0.5), 48_000);
        let r = recommend(&noise, &speech, "Headset (Bluetooth)", LatencyMode::Low);
        assert_eq!(r.latency, LatencyMode::Safe);
    }

    #[test]
    fn recommend_picks_native_rate() {
        let noise = analyze(&tone(100.0, 0.01, 44_100, 0.3), 44_100);
        let speech = analyze(&tone(200.0, 0.3, 44_100, 0.5), 44_100);
        let r = recommend(&noise, &speech, "Mic", LatencyMode::Balanced);
        assert_eq!(r.sample_rate, Some(44_100));
    }
}
