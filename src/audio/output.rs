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
}

/// Reads the device's preferred configuration without starting a stream, so
/// the worker can resample to the right rate before playback begins.
pub fn output_config(device: &Device) -> Result<(StreamConfig, SampleFormat)> {
    let supported = device
        .default_output_config()
        .context("Failed to read default output configuration")?;
    Ok((supported.clone().into(), supported.sample_format()))
}

/// Starts playback of mono samples from `source`, duplicated to every output
/// channel. Missing samples are played as silence.
pub fn start_output(
    device: &Device,
    source: HeapCons<f32>,
    counters: Arc<OutputCounters>,
) -> Result<OutputSession> {
    let (config, format) = output_config(device)?;

    let stream = match format {
        SampleFormat::F32 => build_output::<f32>(device, &config, source, counters)?,
        SampleFormat::I16 => build_output::<i16>(device, &config, source, counters)?,
        SampleFormat::U16 => build_output::<u16>(device, &config, source, counters)?,
        SampleFormat::I32 => build_output::<i32>(device, &config, source, counters)?,
        other => anyhow::bail!("Unsupported output sample format: {other:?}"),
    };

    stream.play().context("Failed to start output stream")?;

    Ok(OutputSession {
        stream,
        sample_rate: config.sample_rate.0,
        channels: config.channels,
    })
}

fn build_output<T>(
    device: &Device,
    config: &StreamConfig,
    mut source: HeapCons<f32>,
    counters: Arc<OutputCounters>,
) -> Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            let underruns = fill_interleaved(data, channels, || source.try_pop());
            if underruns > 0 {
                counters
                    .underrun_frames
                    .fetch_add(underruns as u64, Ordering::Relaxed);
            }
            counters
                .buffered
                .store(source.occupied_len() as u64, Ordering::Relaxed);
        },
        |err| tracing::error!("audio output stream error: {err}"),
        None,
    )?)
}

/// Fills an interleaved buffer from a mono source. Returns how many frames
/// had no sample available and were filled with silence.
pub(crate) fn fill_interleaved<T>(
    data: &mut [T],
    channels: usize,
    mut next: impl FnMut() -> Option<f32>,
) -> usize
where
    T: SizedSample + FromSample<f32>,
{
    let mut underruns = 0;
    for frame in data.chunks_mut(channels.max(1)) {
        let sample = next().unwrap_or_else(|| {
            underruns += 1;
            0.0
        });
        let value = T::from_sample(sample.clamp(-1.0, 1.0));
        frame.iter_mut().for_each(|s| *s = value);
    }
    underruns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_duplicates_mono_and_counts_underruns() {
        let mut src = vec![0.5f32, -0.5].into_iter();
        let mut out = [9.0f32; 6];
        let underruns = fill_interleaved(&mut out, 2, || src.next());
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5, 0.0, 0.0]);
        assert_eq!(underruns, 1);
    }

    #[test]
    fn fill_converts_to_integer_formats() {
        let mut out = [0i16; 1];
        fill_interleaved(&mut out, 1, || Some(1.0));
        assert_eq!(out[0], i16::MAX);
    }
}
