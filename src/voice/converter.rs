use anyhow::Result;

#[derive(Debug, Clone)]
pub struct VoiceProfile {
    pub name: String,
    pub model_path: String,
}

pub trait VoiceConverter: Send {
    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()>;
}

/// Placeholder converter used while the real local inference backend is integrated.
pub struct PassthroughConverter;

impl VoiceConverter for PassthroughConverter {
    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        output.clear();
        output.extend_from_slice(input);
        Ok(())
    }
}
