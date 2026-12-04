use anyhow::{Context, Result};
use ort::value::Tensor;
use std::path::{Path, PathBuf};

use super::{OnnxVoiceModel, VoiceConverter};

/// Generic low-latency ONNX adapter for models whose first input and first
/// output are mono float tensors shaped like [1, samples].
///
/// A real voice-conversion model can provide a specialized adapter when its
/// graph requires pitch, speaker embeddings, or other auxiliary inputs.
pub struct OnnxMonoConverter {
    model: OnnxVoiceModel,
}

impl OnnxMonoConverter {
    pub fn load(path: impl AsRef<Path>, environment: &ort::environment::Environment) -> Result<Self> {
        Ok(Self {
            model: OnnxVoiceModel::load(path, environment)?,
        })
    }

    pub fn model_path(&self) -> &Path {
        &self.model.path
    }

    pub fn input_names(&self) -> Vec<String> {
        self.model.input_names()
    }

    pub fn output_names(&self) -> Vec<String> {
        self.model.output_names()
    }
}

impl VoiceConverter for OnnxMonoConverter {
    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        if self.model.session.inputs().is_empty() {
            anyhow::bail!("ONNX model has no inputs");
        }
        if self.model.session.outputs().is_empty() {
            anyhow::bail!("ONNX model has no outputs");
        }

        let input_name = self.model.session.inputs()[0].name().to_string();
        let tensor = Tensor::from_array(([1usize, input.len()], input.to_vec().into_boxed_slice()))
            .context("failed to create ONNX audio tensor")?;

        let outputs = self
            .model
            .session
            .run(ort::inputs! { input_name => tensor })
            .context("ONNX voice inference failed")?;

        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .context("ONNX model output is not an f32 tensor")?;

        output.clear();
        output.extend_from_slice(data);
        Ok(())
    }
}

#[allow(dead_code)]
fn _keep_path_type_used(_: PathBuf) {}
