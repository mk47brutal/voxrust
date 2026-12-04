use anyhow::{Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, SampleFormat, Stream, StreamConfig, SupportedStreamConfig,
};
use std::sync::mpsc::{self, Receiver, SyncSender};

pub const BLOCK_SAMPLES: usize = 480;

#[derive(Debug, Clone)]
pub struct InputDeviceInfo {
    pub index: usize,
    pub name: String,
    pub sample_format: SampleFormat,
    pub channels: u16,
    pub sample_rate: u32,
}

pub fn list_input_devices() -> Result<Vec<InputDeviceInfo>> {
    let host = cpal::default_host();
    let devices = host
        .input_devices()
        .context("Failed to enumerate input devices")?;

    let mut result = Vec::new();
    for (index, device) in devices.enumerate() {
        let name = device.name().unwrap_or_else(|_| "Unknown input".to_string());
        if let Ok(config) = device.default_input_config() {
            result.push(InputDeviceInfo {
                index,
                name,
                sample_format: config.sample_format(),
                channels: config.channels(),
                sample_rate: config.sample_rate().0,
            });
        }
    }
    Ok(result)
}

pub struct CaptureSession {
    pub receiver: Receiver<Vec<f32>>,
    pub stream: Stream,
    pub config: StreamConfig,
}

pub fn start_default_capture() -> Result<CaptureSession> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .context("No default input device found")?;
    start_capture(device)
}

fn start_capture(device: Device) -> Result<CaptureSession> {
    let supported = device
        .default_input_config()
        .context("Failed to read default input configuration")?;

    let config: StreamConfig = supported.clone().into();
    let channels = config.channels as usize;
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(8);

    let err_fn = |err| tracing::error!("audio input stream error: {err}");

    let stream = match supported.sample_format() {
        SampleFormat::F32 => build_stream_f32(&device, &config, channels, tx, err_fn)?,
        SampleFormat::I16 => build_stream_i16(&device, &config, channels, tx, err_fn)?,
        SampleFormat::U16 => build_stream_u16(&device, &config, channels, tx, err_fn)?,
        other => anyhow::bail!("Unsupported input sample format: {other:?}"),
    };

    stream.play().context("Failed to start input stream")?;

    Ok(CaptureSession {
        receiver: rx,
        stream,
        config,
    })
}

fn push_block(
    tx: &SyncSender<Vec<f32>>,
    block: &mut Vec<f32>,
    channels: usize,
    samples: &[f32],
) {
    for frame in samples.chunks(channels) {
        let mono = frame.iter().copied().sum::<f32>() / channels as f32;
        block.push(mono.clamp(-1.0, 1.0));

        if block.len() >= BLOCK_SAMPLES {
            let full = std::mem::replace(block, Vec::with_capacity(BLOCK_SAMPLES));
            let _ = tx.try_send(full);
        }
    }
}

fn build_stream_f32(
    device: &Device,
    config: &StreamConfig,
    channels: usize,
    tx: SyncSender<Vec<f32>>,
    err_fn: impl Fn(cpal::StreamError) + Send + 'static,
) -> Result<Stream> {
    let mut block = Vec::with_capacity(BLOCK_SAMPLES);
    Ok(device.build_input_stream(
        config,
        move |data: &[f32], _| push_block(&tx, &mut block, channels, data),
        err_fn,
        None,
    )?)
}

fn build_stream_i16(
    device: &Device,
    config: &StreamConfig,
    channels: usize,
    tx: SyncSender<Vec<f32>>,
    err_fn: impl Fn(cpal::StreamError) + Send + 'static,
) -> Result<Stream> {
    let mut block = Vec::with_capacity(BLOCK_SAMPLES);
    Ok(device.build_input_stream(
        config,
        move |data: &[i16], _| {
            let mut converted = Vec::with_capacity(data.len());
            converted.extend(data.iter().map(|&s| s as f32 / i16::MAX as f32));
            push_block(&tx, &mut block, channels, &converted);
        },
        err_fn,
        None,
    )?)
}

fn build_stream_u16(
    device: &Device,
    config: &StreamConfig,
    channels: usize,
    tx: SyncSender<Vec<f32>>,
    err_fn: impl Fn(cpal::StreamError) + Send + 'static,
) -> Result<Stream> {
    let mut block = Vec::with_capacity(BLOCK_SAMPLES);
    Ok(device.build_input_stream(
        config,
        move |data: &[u16], _| {
            let mut converted = Vec::with_capacity(data.len());
            converted.extend(
                data.iter()
                    .map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0),
            );
            push_block(&tx, &mut block, channels, &converted);
        },
        err_fn,
        None,
    )?)
}
