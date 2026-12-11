//! Voice conversion abstraction and local model pipeline.
//!
//! Model inference stays behind the VoiceConverter trait so the real-time
//! audio engine does not depend on a particular model format.

pub mod converter;
pub mod effects;
pub mod model;
pub mod onnx;
pub mod onnx_converter;
pub mod spectral;
pub mod worker;

pub use converter::{PassthroughConverter, VoiceConverter};
pub use effects::{list_voices, VoiceEffect, VoiceInfo, VoicePreset, VoiceSettings};
pub use model::{discover_models, ModelInfo};
pub use onnx::{create_environment, OnnxVoiceModel};
pub use onnx_converter::OnnxMonoConverter;
pub use worker::{
    ConversionWorker, WorkerConfig, WorkerCounters, WorkerInput, WorkerSinks, WorkerSwitches,
};
