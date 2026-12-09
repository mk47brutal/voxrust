//! "Preview": record a few seconds from the microphone and play them back
//! through the chosen voice, on speakers/headphones rather than the virtual
//! mic, so you can hear what others will hear.

use crate::audio::{self, output::OutputCounters, StreamResampler};
use crate::virtual_mic::CABLE_ADAPTER;
use crate::voice::{VoiceEffect, VoiceSettings};
use anyhow::{bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait};
use ringbuf::{traits::Producer, traits::Split, HeapRb};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest allowed preview.
pub const MAX_SECONDS: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewPhase {
    Recording,
    Playing,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewReport {
    /// Loudest input sample, 0..1. Very low means the mic heard nothing.
    pub input_peak: f32,
    pub played_on: String,
    pub seconds: f32,
}

/// Applies `voice` to a mono clip and converts it to `out_rate`.
pub fn render_clip(
    clip: &[f32],
    in_rate: u32,
    out_rate: u32,
    voice: Option<VoiceSettings>,
) -> Result<Vec<f32>> {
    let mut voiced = Vec::with_capacity(clip.len());
    match voice.filter(|v| !v.is_neutral()) {
        Some(v) => VoiceEffect::new(v, in_rate).process(clip, &mut voiced),
        None => voiced.extend_from_slice(clip),
    }
    // Flush the pitch shifter / echo tail with a little silence.
    let mut out = Vec::with_capacity(voiced.len() * out_rate as usize / in_rate as usize + 1024);
    let mut resampler = StreamResampler::new(in_rate, out_rate)?;
    resampler.process(&voiced, &mut out)?;
    resampler.process(&vec![0.0; in_rate as usize / 10], &mut out)?;
    Ok(out)
}

/// Picks where to play the preview: the named device, else the system
/// default output, skipping the virtual mic's feed so the user can hear it.
fn monitor_device(name: Option<&str>) -> Result<cpal::Device> {
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        return audio::find_output_device(Some(name));
    }
    let host = cpal::default_host();
    if let Some(dev) = host.default_output_device() {
        if !dev
            .name()
            .map(|n| n.contains(CABLE_ADAPTER))
            .unwrap_or(false)
        {
            return Ok(dev);
        }
    }
    host.output_devices()
        .context("Failed to enumerate output devices")?
        .find(|d| !d.name().map(|n| n.contains(CABLE_ADAPTER)).unwrap_or(true))
        .context("No speakers or headphones found to play the preview on")
}

/// Records `seconds` of audio from `input` (default mic when `None`), then
/// plays it back through `voice` on `monitor` (default speakers when `None`).
/// Blocks until playback ends. `on_phase` is told when playback starts.
pub fn record_and_play(
    input: Option<&str>,
    monitor: Option<&str>,
    voice: Option<VoiceSettings>,
    seconds: f32,
    mut on_phase: impl FnMut(PreviewPhase),
) -> Result<PreviewReport> {
    if !(0.5..=MAX_SECONDS).contains(&seconds) {
        bail!("preview length must be between 0.5 and {MAX_SECONDS} seconds");
    }

    let mic = audio::find_input_device(input)?;
    on_phase(PreviewPhase::Recording);
    let (session, blocks) = audio::start_capture(&mic)?;
    let in_rate = session.sample_rate;
    let wanted = (in_rate as f32 * seconds) as usize;
    let deadline = Instant::now() + Duration::from_secs_f32(seconds + 2.0);

    let mut clip = Vec::with_capacity(wanted);
    while clip.len() < wanted {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match blocks.recv_timeout(left) {
            Ok(block) => clip.extend_from_slice(&block),
            Err(_) => break,
        }
    }
    drop(session);
    clip.truncate(wanted);
    if clip.is_empty() {
        bail!("The microphone produced no audio");
    }
    let input_peak = clip.iter().fold(0.0f32, |m, s| m.max(s.abs()));

    let speakers = monitor_device(monitor)?;
    let played_on = speakers.name().unwrap_or_else(|_| "speakers".into());
    let (out_config, _) = audio::output::output_config(&speakers)?;
    let out_rate = out_config.sample_rate.0;
    let rendered = render_clip(&clip, in_rate, out_rate, voice)?;

    let (mut producer, consumer) = HeapRb::<f32>::new(rendered.len() + 1).split();
    producer.push_slice(&rendered);
    on_phase(PreviewPhase::Playing);
    let playback = audio::start_output(&speakers, consumer, Arc::new(OutputCounters::default()))?;
    std::thread::sleep(Duration::from_secs_f32(
        rendered.len() as f32 / out_rate as f32 + 0.15,
    ));
    drop(playback);

    Ok(PreviewReport {
        input_peak,
        played_on,
        seconds: clip.len() as f32 / in_rate as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::VoicePreset;

    #[test]
    fn render_without_voice_only_resamples() {
        let clip = vec![0.25f32; 4800];
        let out = render_clip(&clip, 48_000, 48_000, None).unwrap();
        assert_eq!(&out[..4800], &clip[..]);
        assert_eq!(out.len(), 4800 + 4800); // plus 100 ms flush
    }

    #[test]
    fn render_applies_voice_and_rate() {
        let clip: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let out = render_clip(
            &clip,
            16_000,
            48_000,
            Some(VoiceSettings::new(VoicePreset::Robot)),
        )
        .unwrap();
        // ~1.1 s at 48 kHz (clip + flush), minus resampler delay.
        assert!((50_000..=53_000).contains(&out.len()), "len {}", out.len());
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn rejects_bad_length() {
        assert!(record_and_play(None, None, None, 0.0, |_| {}).is_err());
        assert!(record_and_play(None, None, None, 60.0, |_| {}).is_err());
    }
}
