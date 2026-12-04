//! Voice conversion abstraction and worker pipeline.
//!
//! Model inference stays behind the VoiceConverter trait so the real-time
//! audio engine does not depend on a particular model format.

pub mod converter;
pub mod model;
pub mod worker;

pub use converter::{PassthroughConverter, VoiceConverter, VoiceProfile};
pub use model::{discover_models, ModelInfo};
pub use worker::ConversionWorker;
