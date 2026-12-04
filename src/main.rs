use anyhow::{Context, Result};
use cpal::traits::DeviceTrait;
use std::sync::mpsc;

mod audio;
mod voice;

fn main() -> Result<()> {
    tracing_subscriber::fmt::init();

    let session = audio::start_default_capture()?;
    let host = cpal::default_host();
    let input = host
        .default_input_device()
        .context("No default input device found")?;

    let name = input.name().unwrap_or_else(|_| "Unknown input".into());
    let channels = session.config.channels;
    let sample_rate = session.config.sample_rate.0;

    let (converted_tx, converted_rx) = mpsc::sync_channel(audio::pipeline::PIPELINE_CAPACITY);
    let worker = voice::ConversionWorker::start(session.receiver, converted_tx);

    println!("VoxRust");
    println!("Input device: {name}");
    println!("Input format: {channels} channel(s), {sample_rate} Hz");
    println!("Local conversion worker: running");
    println!("Press Ctrl+C to stop.");

    while let Ok(block) = converted_rx.recv() {
        tracing::debug!("converted {} mono samples", block.len());
    }

    worker.join();
    Ok(())
}
