use anyhow::{Context, Result};
use cpal::{
    traits::{DeviceTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use std::sync::mpsc::{self, Receiver, SyncSender};

/// Mono samples per block sent from the audio callback to the worker.
/// 480 samples is 10 ms at 48 kHz.
pub const BLOCK_SAMPLES: usize = 480;

/// Blocks queued between the capture callback and the worker. If the worker
/// falls behind, new blocks are dropped instead of growing latency.
const CAPTURE_QUEUE: usize = 8;

/// A running input stream. Dropping it stops capture and closes the block
/// channel returned by [`start_capture`], which lets the worker thread exit.
pub struct CaptureSession {
    pub stream: Stream,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Starts capturing from `device` and returns the session together with a
/// receiver of mono blocks of [`BLOCK_SAMPLES`] samples.
pub fn start_capture(device: &Device) -> Result<(CaptureSession, Receiver<Vec<f32>>)> {
    let supported = device
        .default_input_config()
        .context("Failed to read default input configuration")?;

    let config: StreamConfig = supported.clone().into();
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(CAPTURE_QUEUE);

    let stream = match supported.sample_format() {
        SampleFormat::F32 => build_input::<f32>(device, &config, tx)?,
        SampleFormat::I16 => build_input::<i16>(device, &config, tx)?,
        SampleFormat::U16 => build_input::<u16>(device, &config, tx)?,
        SampleFormat::I32 => build_input::<i32>(device, &config, tx)?,
        other => anyhow::bail!("Unsupported input sample format: {other:?}"),
    };

    stream.play().context("Failed to start input stream")?;

    let session = CaptureSession {
        stream,
        sample_rate: config.sample_rate.0,
        channels: config.channels,
    };
    Ok((session, rx))
}

fn build_input<T>(
    device: &Device,
    config: &StreamConfig,
    tx: SyncSender<Vec<f32>>,
) -> Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let mut block = Vec::with_capacity(BLOCK_SAMPLES);
    let mut frame = Vec::with_capacity(channels);

    Ok(device.build_input_stream(
        config,
        move |data: &[T], _| {
            for chunk in data.chunks(channels) {
                frame.clear();
                frame.extend(chunk.iter().map(|&s| f32::from_sample(s)));
                push_frame(&tx, &mut block, &frame);
            }
        },
        |err| tracing::error!("audio input stream error: {err}"),
        None,
    )?)
}

/// Downmixes one interleaved frame to mono and emits a block when full.
fn push_frame(tx: &SyncSender<Vec<f32>>, block: &mut Vec<f32>, frame: &[f32]) {
    block.push(downmix(frame));
    if block.len() >= BLOCK_SAMPLES {
        let full = std::mem::replace(block, Vec::with_capacity(BLOCK_SAMPLES));
        // Never block inside the audio callback.
        let _ = tx.try_send(full);
    }
}

pub(crate) fn downmix(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    (frame.iter().sum::<f32>() / frame.len() as f32).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_averages_and_clamps() {
        assert_eq!(downmix(&[0.5, -0.5]), 0.0);
        assert_eq!(downmix(&[0.25]), 0.25);
        assert_eq!(downmix(&[2.0, 2.0]), 1.0);
        assert_eq!(downmix(&[]), 0.0);
    }

    #[test]
    fn push_frame_emits_full_blocks() {
        let (tx, rx) = mpsc::sync_channel(4);
        let mut block = Vec::new();
        for _ in 0..BLOCK_SAMPLES * 2 + 3 {
            push_frame(&tx, &mut block, &[0.1, 0.3]);
        }
        assert_eq!(rx.try_recv().unwrap().len(), BLOCK_SAMPLES);
        assert_eq!(rx.try_recv().unwrap().len(), BLOCK_SAMPLES);
        assert!(rx.try_recv().is_err());
        assert_eq!(block.len(), 3);
    }
}
