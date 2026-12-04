use anyhow::{Context, Result};
use ort::{session::Session, session::builder::GraphOptimizationLevel};
use std::path::{Path, PathBuf};

/// A loaded ONNX graph. Model-specific voice-conversion adapters can build
/// tensors around this session once a compatible model is selected.
pub struct OnnxVoiceModel {
    pub path: PathBuf,
    pub session: Session,
}

impl OnnxVoiceModel {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();

        if !path.is_file() {
            anyhow::bail!("ONNX model does not exist: {}", path.display());
        }

        let session = Session::builder()
            .context("failed to create ONNX session builder")?
            .with_optimization_level(GraphOptimizationLevel::Level1)
            .context("failed to configure ONNX optimization")?
            .with_intra_threads(1)
            .context("failed to configure ONNX worker threads")?
            .commit_from_file(&path)
            .with_context(|| format!("failed to load ONNX model: {}", path.display()))?;

        Ok(Self { path, session })
    }

    pub fn model_path(&self) -> &Path {
        &self.path
    }
}
