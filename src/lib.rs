//! VoxRust core: real-time capture, local voice conversion and playback.
//!
//! The desktop app (`src-tauri`) and the command-line host (`src/main.rs`)
//! both drive the audio graph through [`engine::Engine`].

pub mod audio;
pub mod engine;
pub mod voice;

pub use engine::{Engine, EngineConfig, EngineInfo, EngineStatus, ModelConfig};
