use super::config::{choose_config, AudioPrefs, ChosenConfig, StreamHealth};
use anyhow::{Context, Result};
use cpal::{
    traits::{DeviceTrait, StreamTrait},
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use ringbuf::{traits::Consumer, traits::Observer, HeapCons};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

/// Counters written by the output callback.
#[derive(Default)]
pub struct OutputCounters {
    /// Frames played as silence because the worker had nothing ready.
    pub underrun_frames: AtomicU64,
    /// Mono samples waiting in the ring buffer at the last callback.
    pub buffered: AtomicU64,
}

pub struct OutputSession {
    pub stream: Stream,
    pub sample_rate: u32,
    pub channels: u16,
    pub notes: Vec<String>,
}

/// Reads the device's preferred configuration without starting a stream, so
/// the worker can resample to the right rate before playback begins.
pub fn output_config(device: &Device) -> Result<(StreamConfig, SampleFormat)> {
    let supported = device
        .default_output_config()
        .context("Failed to read default output configuration")?;
    Ok((supported.clone().into(), supported.sample_format()))
}

/// Resolves the config [`start_output_with`] will open for `prefs`.
pub fn choose_output_config(
    device: &Device,
    prefs: &AudioPrefs,
    what: &str,
) -> Result<ChosenConfig> {
    let default = device
        .default_output_config()
        .with_context(|| format!("Failed to read the {what} configuration"))?;
    let supported: Vec<_> = device
        .supported_output_configs()
        .map(|c| c.collect())
        .unwrap_or_default();
    Ok(choose_config(default, &supported, prefs, what))
}

/// Starts playback of mono samples from `source` with the device's
/// default format.
pub fn start_output(
    device: &Device,
    source: HeapCons<f32>,
    counters: Arc<OutputCounters>,
) -> Result<OutputSession> {
    let chosen = choose_output_config(device, &AudioPrefs::default(), "output")?;
    start_output_with(
        device,
        &chosen,
        20.0,
        source,
        counters,
        Arc::new(StreamHealth::default()),
    )
}

/// Starts playback of mono samples from `source`, duplicated to every
/// output channel, after `prefill_ms` of audio has queued up.
pub fn start_output_with(
    device: &Device,
    chosen: &ChosenConfig,
    prefill_ms: f32,
    source: HeapCons<f32>,
    counters: Arc<OutputCounters>,
    health: Arc<StreamHealth>,
) -> Result<OutputSession> {
    let config = chosen.config.clone();
    let ctx = OutputCtx {
        source,
        counters,
        health,
        prefill_ms,
    };
    let stream = match chosen.format {
        SampleFormat::F32 => build_output::<f32>(device, &config, ctx)?,
        SampleFormat::I16 => build_output::<i16>(device, &config, ctx)?,
        SampleFormat::U16 => build_output::<u16>(device, &config, ctx)?,
        SampleFormat::I32 => build_output::<i32>(device, &config, ctx)?,
        other => anyhow::bail!("Unsupported output sample format: {other:?}"),
    };

    stream.play().context("Failed to start the output device")?;

    Ok(OutputSession {
        stream,
        sample_rate: config.sample_rate.0,
        channels: config.channels,
        notes: chosen.notes.clone(),
    })
}

struct OutputCtx {
    source: HeapCons<f32>,
    counters: Arc<OutputCounters>,
    health: Arc<StreamHealth>,
    prefill_ms: f32,
}

fn build_output<T>(device: &Device, config: &StreamConfig, ctx: OutputCtx) -> Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let OutputCtx {
        mut source,
        counters,
        health,
        prefill_ms,
    } = ctx;
    let rate = config.sample_rate.0 as usize;
    let mut gate = PlaybackGate::with_prefill(
        ((rate as f32 * prefill_ms / 1000.0) as usize).max(1),
        (rate * 3) / 1000,
    );
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            let available = source.occupied_len();
            let underruns = gate.fill(data, channels, available, || source.try_pop());
            if underruns > 0 {
                counters
                    .underrun_frames
                    .fetch_add(underruns as u64, Ordering::Relaxed);
            }
            counters
                .buffered
                .store(source.occupied_len() as u64, Ordering::Relaxed);
        },
        move |err| health.report("Output device", &err),
        None,
    )?)
}

/// Jitter buffer for the output callback.
///
/// Audio arrives from the worker in blocks while the device pulls at its
/// own pace, so playing the instant a sample exists makes the buffer run
/// dry on tiny timing differences, which you hear as crackles. The gate
/// waits until `prefill` samples are queued before playing, re-primes after
/// running dry, fades in after each wait, and decays the last sample
/// instead of jumping to zero when it runs out.
pub(crate) struct PlaybackGate {
    prefill: usize,
    primed: bool,
    fade_in: usize,
    fade_len: usize,
    last: f32,
}

impl PlaybackGate {
    pub(crate) fn with_prefill(prefill: usize, fade_len: usize) -> Self {
        Self {
            prefill: prefill.max(1),
            primed: false,
            fade_in: 0,
            fade_len: fade_len.max(1),
            last: 0.0,
        }
    }

    /// Fills `data` (interleaved, `channels` wide). `available` is how many
    /// samples are queued. Returns frames that had to be played as silence
    /// while the stream was supposed to be playing (true underruns).
    pub(crate) fn fill<T>(
        &mut self,
        data: &mut [T],
        channels: usize,
        available: usize,
        mut next: impl FnMut() -> Option<f32>,
    ) -> usize
    where
        T: SizedSample + FromSample<f32>,
    {
        if !self.primed && available >= self.prefill {
            self.primed = true;
            self.fade_in = 0;
        }
        let mut underruns = 0;
        for frame in data.chunks_mut(channels.max(1)) {
            let sample = if self.primed {
                match next() {
                    Some(s) => {
                        let s = if self.fade_in < self.fade_len {
                            self.fade_in += 1;
                            s * self.fade_in as f32 / self.fade_len as f32
                        } else {
                            s
                        };
                        self.last = s;
                        s
                    }
                    None => {
                        // Ran dry: wait for a fresh prefill.
                        self.primed = false;
                        underruns += 1;
                        self.decay()
                    }
                }
            } else {
                self.decay()
            };
            let value = T::from_sample(sample.clamp(-1.0, 1.0));
            frame.iter_mut().for_each(|s| *s = value);
        }
        underruns
    }

    #[inline]
    fn decay(&mut self) -> f32 {
        self.last *= 0.97;
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_duplicates_mono_to_all_channels() {
        let mut gate = PlaybackGate::with_prefill(1, 1);
        let mut src = vec![0.5f32, -0.5].into_iter();
        let mut out = [9.0f32; 4];
        let underruns = gate.fill(&mut out, 2, 2, || src.next());
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);
        assert_eq!(underruns, 0);
    }

    #[test]
    fn gate_waits_for_prefill_then_plays() {
        let mut gate = PlaybackGate::with_prefill(4, 1);
        let mut out = [9.0f32; 3];
        // Only 2 queued: stays silent and does not consume.
        let mut src = vec![0.5f32, 0.5].into_iter();
        let u = gate.fill(&mut out, 1, 2, || src.next());
        assert_eq!(out, [0.0, 0.0, 0.0]);
        assert_eq!(u, 0);
        assert_eq!(src.len(), 2);

        // 6 queued: plays them.
        let mut src = vec![0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6].into_iter();
        let mut out = [0.0f32; 4];
        gate.fill(&mut out, 1, 6, || src.next());
        assert_eq!(out, [0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn gate_reprimes_and_decays_instead_of_clicking() {
        let mut gate = PlaybackGate::with_prefill(1, 1);
        let mut src = vec![0.8f32].into_iter();
        let mut out = [0.0f32; 4];
        let u = gate.fill(&mut out, 1, 1, || src.next());
        assert_eq!(out[0], 0.8);
        assert_eq!(u, 1);
        // After running dry the output decays smoothly, not a jump to 0.
        assert!(out[1] > 0.7 && out[1] < 0.8, "{:?}", out);
        assert!(out[3] < out[2]);
        // And it waits for a new prefill before playing again.
        let mut out = [0.0f32; 2];
        let mut src = vec![0.5f32].into_iter();
        gate.fill(&mut out, 1, 0, || src.next());
        assert_eq!(src.len(), 1);
    }

    #[test]
    fn gate_fades_in_after_priming() {
        let mut gate = PlaybackGate::with_prefill(1, 4);
        let mut src = std::iter::repeat(1.0f32);
        let mut out = [0.0f32; 6];
        gate.fill(&mut out, 1, 100, || src.next());
        assert_eq!(out, [0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn gate_converts_to_integer_formats() {
        let mut gate = PlaybackGate::with_prefill(1, 1);
        let mut out = [0i16; 1];
        gate.fill(&mut out, 1, 1, || Some(1.0));
        assert_eq!(out[0], i16::MAX);
    }
}
