use anyhow::Result;

#[derive(Debug, Clone)]
pub struct VoiceProfile {
    pub name: String,
    pub model_path: String,
}

pub trait VoiceConverter: Send {
    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()>;
}

/// Safe fallback used when no compatible model is configured.
pub struct PassthroughConverter;

impl VoiceConverter for PassthroughConverter {
    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        output.clear();
        output.extend_from_slice(input);
        Ok(())
    }
}
