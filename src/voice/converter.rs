use anyhow::Result;

pub trait VoiceConverter: Send {
    /// Human-readable description shown in the UI and logs.
    fn name(&self) -> String;

    /// Converts one block of mono audio. Output length may differ from input
    /// length when the model changes sample rate.
    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()>;
}

/// Safe fallback used when no model is selected.
pub struct PassthroughConverter;

impl VoiceConverter for PassthroughConverter {
    fn name(&self) -> String {
        "Passthrough".into()
    }

    fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        output.clear();
        output.extend_from_slice(input);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_copies_input() {
        let mut out = vec![9.0];
        PassthroughConverter
            .convert(&[0.1, -0.1], &mut out)
            .unwrap();
        assert_eq!(out, vec![0.1, -0.1]);
    }
}
