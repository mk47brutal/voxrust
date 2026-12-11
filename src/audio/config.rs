//! Choosing stream formats, and tracking stream health.

use cpal::{
    BufferSize, SampleFormat, SampleRate, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange,
};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

/// Trade-off between delay and robustness against glitches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LatencyMode {
    /// Smallest buffers. Best for fast machines and wired headsets.
    Low,
    #[default]
    Balanced,
    /// Larger buffers for busy or slow machines and Bluetooth devices.
    Safe,
}

impl LatencyMode {
    /// Mono samples per capture block, at 48 kHz (scaled for other rates).
    pub fn block_ms(self) -> f32 {
        match self {
            LatencyMode::Low => 5.0,
            LatencyMode::Balanced => 10.0,
            LatencyMode::Safe => 20.0,
        }
    }

    /// Audio the playback side keeps queued before it starts playing.
    pub fn prefill_ms(self) -> f32 {
        match self {
            LatencyMode::Low => 10.0,
            LatencyMode::Balanced => 20.0,
            LatencyMode::Safe => 45.0,
        }
    }

    /// Most audio allowed to wait for playback before new audio is dropped.
    pub fn max_buffered_ms(self) -> f32 {
        match self {
            LatencyMode::Low => 60.0,
            LatencyMode::Balanced => 120.0,
            LatencyMode::Safe => 250.0,
        }
    }
}

/// User preferences for device streams. `None` means "device default".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioPrefs {
    pub sample_rate: Option<u32>,
    /// Device buffer size in frames.
    pub buffer_frames: Option<u32>,
    pub latency: LatencyMode,
}

/// What was actually opened, plus notes when a preference couldn't be met.
#[derive(Debug, Clone)]
pub struct ChosenConfig {
    pub config: StreamConfig,
    pub format: SampleFormat,
    pub notes: Vec<String>,
}

const FORMAT_PREFERENCE: [SampleFormat; 4] = [
    SampleFormat::F32,
    SampleFormat::I16,
    SampleFormat::I32,
    SampleFormat::U16,
];

/// Picks a stream config honouring `prefs` where the device supports it,
/// falling back to `default` (the device's own default) otherwise.
pub fn choose_config(
    default: SupportedStreamConfig,
    supported: &[SupportedStreamConfigRange],
    prefs: &AudioPrefs,
    what: &str,
) -> ChosenConfig {
    let mut notes = Vec::new();
    let mut chosen = default.clone();

    if let Some(rate) = prefs.sample_rate.filter(|r| *r != default.sample_rate().0) {
        let candidate = supported
            .iter()
            .filter(|r| r.channels() == default.channels())
            .filter(|r| FORMAT_PREFERENCE.contains(&r.sample_format()))
            .filter(|r| r.min_sample_rate().0 <= rate && rate <= r.max_sample_rate().0)
            .min_by_key(|r| {
                let same_format = r.sample_format() == default.sample_format();
                let rank = FORMAT_PREFERENCE
                    .iter()
                    .position(|f| *f == r.sample_format())
                    .unwrap_or(9);
                (!same_format, rank)
            });
        match candidate {
            Some(range) => chosen = range.with_sample_rate(SampleRate(rate)),
            None => notes.push(format!(
                "{what} does not support {rate} Hz; using {} Hz",
                default.sample_rate().0
            )),
        }
    }

    let mut config: StreamConfig = chosen.clone().into();
    if let Some(frames) = prefs.buffer_frames {
        match chosen.buffer_size() {
            SupportedBufferSize::Range { min, max } if *min <= frames && frames <= *max => {
                config.buffer_size = BufferSize::Fixed(frames);
            }
            SupportedBufferSize::Range { min, max } => {
                let clamped = frames.clamp(*min, *max);
                config.buffer_size = BufferSize::Fixed(clamped);
                notes.push(format!(
                    "{what} buffer {frames} frames is out of range; using {clamped}"
                ));
            }
            SupportedBufferSize::Unknown => {
                notes.push(format!(
                    "{what} does not report buffer sizes; using its default"
                ));
            }
        }
    }

    ChosenConfig {
        config,
        format: chosen.sample_format(),
        notes,
    }
}

/// Shared between the device callbacks and the engine supervisor: set when
/// a stream reports an error (device unplugged, driver reset, ...).
#[derive(Default)]
pub struct StreamHealth {
    failed: AtomicBool,
    message: Mutex<Option<String>>,
}

impl StreamHealth {
    /// Called from cpal's error callback: must not block for long.
    pub fn report(&self, what: &str, err: &cpal::StreamError) {
        // A dead device can report an error on every callback; keep the
        // first one and log it once.
        if !self.failed.swap(true, Ordering::AcqRel) {
            if let Ok(mut m) = self.message.try_lock() {
                *m = Some(format!("{what}: {err}"));
            }
            tracing::error!("{what} stream error: {err}");
        }
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub fn message(&self) -> Option<String> {
        self.message.lock().ok().and_then(|m| m.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(ch: u16, lo: u32, hi: u32, fmt: SampleFormat) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(
            ch,
            SampleRate(lo),
            SampleRate(hi),
            SupportedBufferSize::Range { min: 64, max: 4096 },
            fmt,
        )
    }

    fn default48() -> SupportedStreamConfig {
        range(2, 48_000, 48_000, SampleFormat::F32).with_sample_rate(SampleRate(48_000))
    }

    #[test]
    fn defaults_when_no_preferences() {
        let c = choose_config(default48(), &[], &AudioPrefs::default(), "Mic");
        assert_eq!(c.config.sample_rate.0, 48_000);
        assert_eq!(c.config.buffer_size, BufferSize::Default);
        assert!(c.notes.is_empty());
    }

    #[test]
    fn honours_supported_rate_and_buffer() {
        let supported = [range(2, 8_000, 96_000, SampleFormat::F32)];
        let prefs = AudioPrefs {
            sample_rate: Some(44_100),
            buffer_frames: Some(256),
            ..Default::default()
        };
        let c = choose_config(default48(), &supported, &prefs, "Mic");
        assert_eq!(c.config.sample_rate.0, 44_100);
        assert_eq!(c.config.buffer_size, BufferSize::Fixed(256));
        assert!(c.notes.is_empty());
    }

    #[test]
    fn falls_back_with_a_note_when_unsupported() {
        let supported = [range(2, 48_000, 48_000, SampleFormat::F32)];
        let prefs = AudioPrefs {
            sample_rate: Some(22_050),
            buffer_frames: Some(10),
            ..Default::default()
        };
        let c = choose_config(default48(), &supported, &prefs, "Mic");
        assert_eq!(c.config.sample_rate.0, 48_000);
        assert_eq!(c.config.buffer_size, BufferSize::Fixed(64));
        assert_eq!(c.notes.len(), 2, "{:?}", c.notes);
    }

    #[test]
    fn ignores_ranges_with_other_channel_counts() {
        let supported = [range(1, 44_100, 44_100, SampleFormat::F32)];
        let prefs = AudioPrefs {
            sample_rate: Some(44_100),
            ..Default::default()
        };
        let c = choose_config(default48(), &supported, &prefs, "Mic");
        assert_eq!(c.config.sample_rate.0, 48_000);
    }

    #[test]
    fn latency_modes_are_ordered() {
        assert!(LatencyMode::Low.prefill_ms() < LatencyMode::Balanced.prefill_ms());
        assert!(LatencyMode::Balanced.max_buffered_ms() < LatencyMode::Safe.max_buffered_ms());
    }
}
