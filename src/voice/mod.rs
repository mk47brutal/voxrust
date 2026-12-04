//! Voice conversion abstraction and local model pipeline.
//!
//! Model inference stays behind the VoiceConverter trait so the real-time
//! audio engine does not depend on a particular model format.

pub mod converter;
pub mod model;
pub mod onnx;
pub mod worker;

pub use converter::{PassthroughConverter, VoiceConverter, VoiceProfile};
pub use model::{discover_models, ModelInfo};
pub use onnx::OnnxVoiceModel;
pub use worker::ConversionWorker;
