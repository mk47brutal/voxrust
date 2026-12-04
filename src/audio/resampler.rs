use anyhow::{Context, Result};
use rubato::{FftFixedInOut, Resampler};

pub struct MonoResampler {
    input_rate: usize,
    output_rate: usize,
    inner: FftFixedInOut<f32>,
}

impl MonoResampler {
    pub fn new(input_rate: u32, output_rate: u32, chunk_size: usize) -> Result<Self> {
        if input_rate == output_rate {
            anyhow::bail!("Resampler is unnecessary when sample rates match");
        }

        let inner = FftFixedInOut::<f32>::new(
            input_rate as usize,
            output_rate as usize,
            chunk_size,
            1,
        )
        .context("Failed to create sample-rate converter")?;

        Ok(Self {
            input_rate: input_rate as usize,
            output_rate: output_rate as usize,
            inner,
        })
    }

    pub fn process(&mut self, input: &[f32]) -> Result<Vec<f32>> {
        let input_frames = self.inner.input_frames_next();
        if input.len() != input_frames {
            anyhow::bail!(
                "Resampler expected {input_frames} samples at {} Hz, got {}",
                self.input_rate,
                input.len()
            );
        }

        let output = self
            .inner
            .process(&[input.to_vec()], None)
            .context("Sample-rate conversion failed")?;

        Ok(output.into_iter().next().unwrap_or_default())
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate as u32
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate as u32
    }
}
