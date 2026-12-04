use anyhow::{Context, Result};
use cpal::traits::DeviceTrait;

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

    println!("VoxRust");
    println!("Input device: {name}");
    println!("Input format: {channels} channel(s), {sample_rate} Hz");
    println!("Capture pipeline started. Press Ctrl+C to stop.");

    loop {
        match session.receiver.recv() {
            Ok(block) => {
                tracing::debug!("captured {} mono samples", block.len());
            }
            Err(_) => break,
        }
    }

    Ok(())
}
