use anyhow::{Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait},
    Device,
};
use serde::Serialize;

/// A device as shown to the user. Devices are selected by name because cpal
/// indices change whenever hardware is plugged in or removed.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub sample_format: String,
    pub is_default: bool,
}

pub fn list_input_devices() -> Result<Vec<DeviceInfo>> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());
    let devices = host
        .input_devices()
        .context("Failed to enumerate input devices")?;

    let mut result = Vec::new();
    for device in devices {
        let Ok(name) = device.name() else { continue };
        if let Ok(config) = device.default_input_config() {
            result.push(DeviceInfo {
                is_default: default_name.as_deref() == Some(name.as_str()),
                name,
                channels: config.channels(),
                sample_rate: config.sample_rate().0,
                sample_format: format!("{:?}", config.sample_format()),
            });
        }
    }
    Ok(result)
}

pub fn list_output_devices() -> Result<Vec<DeviceInfo>> {
    let host = cpal::default_host();
    let default_name = host.default_output_device().and_then(|d| d.name().ok());
    let devices = host
        .output_devices()
        .context("Failed to enumerate output devices")?;

    let mut result = Vec::new();
    for device in devices {
        let Ok(name) = device.name() else { continue };
        if let Ok(config) = device.default_output_config() {
            result.push(DeviceInfo {
                is_default: default_name.as_deref() == Some(name.as_str()),
                name,
                channels: config.channels(),
                sample_rate: config.sample_rate().0,
                sample_format: format!("{:?}", config.sample_format()),
            });
        }
    }
    Ok(result)
}

/// Finds an input device by exact name, or the system default when `name`
/// is `None` or empty.
pub fn find_input_device(name: Option<&str>) -> Result<Device> {
    let host = cpal::default_host();
    match name.filter(|n| !n.is_empty()) {
        None => host
            .default_input_device()
            .context("No default input device found"),
        Some(wanted) => host
            .input_devices()
            .context("Failed to enumerate input devices")?
            .find(|d| d.name().map(|n| n == wanted).unwrap_or(false))
            .with_context(|| format!("Input device not found: {wanted}")),
    }
}

/// Finds an output device by exact name, or the system default when `name`
/// is `None` or empty. To feed Discord/OBS, pick a virtual cable's playback
/// side here (for example "CABLE Input (VB-Audio Virtual Cable)").
pub fn find_output_device(name: Option<&str>) -> Result<Device> {
    let host = cpal::default_host();
    match name.filter(|n| !n.is_empty()) {
        None => host
            .default_output_device()
            .context("No default output device found"),
        Some(wanted) => host
            .output_devices()
            .context("Failed to enumerate output devices")?
            .find(|d| d.name().map(|n| n == wanted).unwrap_or(false))
            .with_context(|| format!("Output device not found: {wanted}")),
    }
}
