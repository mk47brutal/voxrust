use anyhow::{Context, Result};
use ort::{
    environment::Environment,
    session::{builder::GraphOptimizationLevel, Session},
};
use std::path::{Path, PathBuf};

/// Loaded ONNX graph used by the model adapter.
pub struct OnnxVoiceModel {
    pub path: PathBuf,
    pub session: Session,
}

impl OnnxVoiceModel {
    pub fn load(path: impl AsRef<Path>, environment: &Environment) -> Result<Self> {
        let path = path.as_ref().to_path_buf();

        if !path.is_file() {
            anyhow::bail!("ONNX model does not exist: {}", path.display());
        }

        let session = Session::builder(environment)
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

    pub fn input_names(&self) -> Vec<String> {
        self.session
            .inputs()
            .iter()
            .map(|input| input.name().to_string())
            .collect()
    }

    pub fn output_names(&self) -> Vec<String> {
        self.session
            .outputs()
            .iter()
            .map(|output| output.name().to_string())
            .collect()
    }
}
