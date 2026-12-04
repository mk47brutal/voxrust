//! Voice conversion abstraction.
//!
//! Model-specific code will implement this trait. Keeping inference behind
//! an interface lets the audio engine remain independent of the model format.

pub mod converter;

pub use converter::{VoiceConverter, VoiceProfile};
