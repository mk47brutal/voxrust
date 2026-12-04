use anyhow::Result;
use cpal::traits::{DeviceTrait, HostTrait};

fn main() -> Result<()> {
    tracing_subscriber::fmt::init();

    let host = cpal::default_host();
    let input = host
        .default_input_device()
        .ok_or_else(|| anyhow::anyhow!("No default input device found"))?;

    let name = input.name().unwrap_or_else(|_| "Unknown input".into());
    println!("VoxRust");
    println!("Input device: {name}");
    println!("Audio engine scaffold initialized.");

    Ok(())
}
