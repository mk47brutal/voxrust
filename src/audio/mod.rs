//! Real-time audio input, output and sample-rate conversion.

pub mod capture;
pub mod config;
pub mod devices;
pub mod output;
pub mod resampler;

pub use capture::{
    start_capture, start_capture_with, CaptureChannels, CaptureSession, BLOCK_SAMPLES,
};
pub use config::{AudioPrefs, LatencyMode, StreamHealth};
pub use devices::{
    find_input_device, find_output_device, list_input_devices, list_output_devices, DeviceInfo,
};
pub use output::{choose_output_config, start_output, start_output_with, OutputSession};
pub use resampler::StreamResampler;
