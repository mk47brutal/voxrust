use super::config::{choose_config, AudioPrefs, StreamHealth};
use anyhow::{Context, Result};
use cpal::{
    traits::{DeviceTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use std::sync::{
    mpsc::{self, Receiver, SyncSender},
    Arc,
};

/// Mono samples per block at 48 kHz in the default latency mode (10 ms).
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
    pub block_samples: usize,
    /// Preferences that couldn't be honoured.
    pub notes: Vec<String>,
}

/// Blocks flow from the callback to the worker on `blocks`; the worker
/// hands emptied buffers back on `recycle`, so the callback never
/// allocates once running.
pub struct CaptureChannels {
    pub blocks: Receiver<Vec<f32>>,
    pub recycle: SyncSender<Vec<f32>>,
}

/// Starts capturing from `device` with the device's default format.
pub fn start_capture(device: &Device) -> Result<(CaptureSession, Receiver<Vec<f32>>)> {
    let (session, channels) = start_capture_with(
        device,
        &AudioPrefs::default(),
        Arc::new(StreamHealth::default()),
    )?;
    Ok((session, channels.blocks))
}

/// Starts capturing with the given preferences. Errors from the device are
/// reported to `health`.
pub fn start_capture_with(
    device: &Device,
    prefs: &AudioPrefs,
    health: Arc<StreamHealth>,
) -> Result<(CaptureSession, CaptureChannels)> {
    let default = device
        .default_input_config()
        .context("Failed to read the microphone's configuration")?;
    let supported: Vec<_> = device
        .supported_input_configs()
        .map(|c| c.collect())
        .unwrap_or_default();
    let chosen = choose_config(default, &supported, prefs, "Microphone");
    let config = chosen.config.clone();
    let block =
        ((config.sample_rate.0 as f32 * prefs.latency.block_ms() / 1000.0) as usize).max(64);

    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(CAPTURE_QUEUE);
    let (recycle_tx, recycle_rx) = mpsc::sync_channel::<Vec<f32>>(CAPTURE_QUEUE + 4);
    // Pre-fill the pool so the callback never needs to allocate.
    for _ in 0..CAPTURE_QUEUE + 2 {
        let _ = recycle_tx.try_send(Vec::with_capacity(block));
    }
    let ctx = CallbackCtx {
        tx,
        recycle: recycle_rx,
        block,
        health,
    };

    let stream = match chosen.format {
        SampleFormat::F32 => build_input::<f32>(device, &config, ctx)?,
        SampleFormat::I16 => build_input::<i16>(device, &config, ctx)?,
        SampleFormat::U16 => build_input::<u16>(device, &config, ctx)?,
        SampleFormat::I32 => build_input::<i32>(device, &config, ctx)?,
        other => anyhow::bail!("Unsupported microphone sample format: {other:?}"),
    };

    stream.play().context("Failed to start the microphone")?;

    let session = CaptureSession {
        stream,
        sample_rate: config.sample_rate.0,
        channels: config.channels,
        block_samples: block,
        notes: chosen.notes,
    };
    Ok((
        session,
        CaptureChannels {
            blocks: rx,
            recycle: recycle_tx,
        },
    ))
}

struct CallbackCtx {
    tx: SyncSender<Vec<f32>>,
    recycle: Receiver<Vec<f32>>,
    block: usize,
    health: Arc<StreamHealth>,
}

fn build_input<T>(device: &Device, config: &StreamConfig, ctx: CallbackCtx) -> Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let CallbackCtx {
        tx,
        recycle,
        block,
        health,
    } = ctx;
    let mut assembler = BlockAssembler::new(tx, recycle, block);
    let mut frame = Vec::with_capacity(channels);
    let err_health = health.clone();

    Ok(device.build_input_stream(
        config,
        move |data: &[T], _| {
            for chunk in data.chunks(channels) {
                frame.clear();
                frame.extend(chunk.iter().map(|&s| f32::from_sample(s)));
                assembler.push(downmix(&frame));
            }
        },
        move |err| err_health.report("Microphone", &err),
        None,
    )?)
}

/// Collects mono samples into fixed-size blocks inside the callback,
/// reusing buffers the worker sends back.
struct BlockAssembler {
    tx: SyncSender<Vec<f32>>,
    recycle: Receiver<Vec<f32>>,
    block: Vec<f32>,
    len: usize,
}

impl BlockAssembler {
    fn new(tx: SyncSender<Vec<f32>>, recycle: Receiver<Vec<f32>>, len: usize) -> Self {
        let block = recycle
            .try_recv()
            .unwrap_or_else(|_| Vec::with_capacity(len));
        Self {
            tx,
            recycle,
            block,
            len,
        }
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.block.push(sample);
        if self.block.len() >= self.len {
            let next = self
                .recycle
                .try_recv()
                .unwrap_or_else(|_| Vec::with_capacity(self.len));
            let full = std::mem::replace(&mut self.block, next);
            // Never block inside the audio callback. If the worker is
            // behind, this block is dropped.
            let _ = self.tx.try_send(full);
        }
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
    fn assembler_emits_full_blocks_and_reuses_buffers() {
        let (tx, rx) = mpsc::sync_channel(4);
        let (rtx, rrx) = mpsc::sync_channel(4);
        let recycled = Vec::with_capacity(4);
        let ptr = recycled.as_ptr();
        rtx.send(Vec::with_capacity(4)).unwrap();
        rtx.send(recycled).unwrap();
        let mut a = BlockAssembler::new(tx, rrx, 4);
        for i in 0..9 {
            a.push(i as f32);
        }
        let first = rx.try_recv().unwrap();
        assert_eq!(first, vec![0.0, 1.0, 2.0, 3.0]);
        let second = rx.try_recv().unwrap();
        assert_eq!(second, vec![4.0, 5.0, 6.0, 7.0]);
        assert_eq!(
            second.as_ptr(),
            ptr,
            "second block reused the recycled buffer"
        );
        assert!(rx.try_recv().is_err());
    }
}
