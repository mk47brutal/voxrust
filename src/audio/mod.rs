//! Real-time audio input and transport.

pub mod capture;
pub mod pipeline;
pub mod resampler;

pub use capture::{start_default_capture, CaptureSession, InputDeviceInfo, BLOCK_SAMPLES};
pub use resampler::MonoResampler;
