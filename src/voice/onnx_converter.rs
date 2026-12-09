use anyhow::{Context, Result};
use ort::value::Tensor;
use std::path::Path;

use super::{OnnxVoiceModel, VoiceConverter};

/// Generic low-latency ONNX adapter for models whose first input and first
/// output are mono float tensors shaped like `[1, samples]`.
///
/// A real voice-conversion model can provide a specialized adapter when its
/// graph requires pitch, speaker embeddings, or other auxiliary inputs.
pub struct OnnxMonoConverter {
    model: OnnxVoiceModel,
    input_name: String,
}

impl OnnxMonoConverter {
    pub fn load(
        path: impl AsRef<Path>,
        environment: &ort::environment::Environment,
    ) -> Result<Self> {
        let model = OnnxVoiceModel::load(path, environment)?;
        let input_name = model
            .input_names()
            .into_iter()
            .next()
            .context("ONNX model has no inputs")?;
        anyhow::ensure!(
            !model.output_names().is_empty(),
            "ONNX model has no outputs"
        );
        Ok(Self { model, input_name })
    }

    pub fn model_path(&self) -> &Path {
        &self.model.path
    }
}

impl VoiceConverter for OnnxMonoConverter {
    fn name(&self) -> String {
        self.model
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| format!("ONNX: {s}"))
            .unwrap_or_else(|| "ONNX model".into())
    }

    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        let tensor = Tensor::from_array(([1usize, input.len()], input.to_vec().into_boxed_slice()))
            .context("failed to create ONNX audio tensor")?;

        let outputs = self
            .model
            .session
            .run(ort::inputs! { self.input_name.as_str() => tensor })
            .context("ONNX voice inference failed")?;

        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .context("ONNX model output is not an f32 tensor")?;

        output.clear();
        output.extend_from_slice(data);
        Ok(())
    }
}
