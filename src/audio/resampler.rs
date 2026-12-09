use anyhow::{Context, Result};
use rubato::{FftFixedIn, Resampler};

/// Input frames per internal resampler chunk. Small enough for real-time use,
/// large enough to keep FFT overhead low.
const CHUNK_FRAMES: usize = 480;

/// Mono resampler that accepts arbitrarily sized input and returns whatever
/// output is ready. When both rates match it is a zero-cost passthrough.
pub struct StreamResampler {
    input_rate: u32,
    output_rate: u32,
    inner: Option<FftFixedIn<f32>>,
    pending: Vec<f32>,
    scratch_out: Vec<Vec<f32>>,
}

impl StreamResampler {
    pub fn new(input_rate: u32, output_rate: u32) -> Result<Self> {
        anyhow::ensure!(
            input_rate > 0 && output_rate > 0,
            "sample rates must be positive"
        );

        let inner = if input_rate == output_rate {
            None
        } else {
            Some(
                FftFixedIn::<f32>::new(
                    input_rate as usize,
                    output_rate as usize,
                    CHUNK_FRAMES,
                    1,
                    1,
                )
                .with_context(|| {
                    format!("Failed to create {input_rate} Hz -> {output_rate} Hz resampler")
                })?,
            )
        };

        let scratch_out = match &inner {
            Some(r) => vec![vec![0.0; r.output_frames_max()]],
            None => Vec::new(),
        };

        Ok(Self {
            input_rate,
            output_rate,
            inner,
            pending: Vec::with_capacity(CHUNK_FRAMES * 2),
            scratch_out,
        })
    }

    /// Feeds `input` and appends every completed output sample to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
        let Some(inner) = self.inner.as_mut() else {
            output.extend_from_slice(input);
            return Ok(());
        };

        self.pending.extend_from_slice(input);
        loop {
            let needed = inner.input_frames_next();
            if self.pending.len() < needed {
                break;
            }
            let (_, written) = inner
                .process_into_buffer(&[&self.pending[..needed]], &mut self.scratch_out, None)
                .context("Sample-rate conversion failed")?;
            output.extend_from_slice(&self.scratch_out[0][..written]);
            self.pending.drain(..needed);
        }
        Ok(())
    }

    pub fn is_passthrough(&self) -> bool {
        self.inner.is_none()
    }

    /// Algorithmic delay in output samples (0 for passthrough).
    pub fn delay_samples(&self) -> usize {
        self.inner.as_ref().map(|r| r.output_delay()).unwrap_or(0)
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_rates_pass_through_unchanged() {
        let mut r = StreamResampler::new(48_000, 48_000).unwrap();
        let mut out = Vec::new();
        r.process(&[0.1, 0.2, 0.3], &mut out).unwrap();
        assert!(r.is_passthrough());
        assert_eq!(out, vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn output_length_follows_rate_ratio() {
        let mut r = StreamResampler::new(48_000, 16_000).unwrap();
        let input = vec![0.0f32; 48_000];
        let mut out = Vec::new();
        // Feed in uneven pieces to exercise internal buffering.
        for piece in input.chunks(333) {
            r.process(piece, &mut out).unwrap();
        }
        let expected = 16_000.0;
        let ratio = out.len() as f64 / expected;
        assert!((0.95..=1.0).contains(&ratio), "got {} samples", out.len());
    }

    #[test]
    fn upsampling_preserves_a_tone() {
        let mut r = StreamResampler::new(16_000, 48_000).unwrap();
        let tone: Vec<f32> = (0..16_000)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin() * 0.5)
            .collect();
        let mut out = Vec::new();
        r.process(&tone, &mut out).unwrap();
        let peak = out
            .iter()
            .skip(r.delay_samples())
            .fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((0.4..0.6).contains(&peak), "peak {peak}");
    }

    #[test]
    fn rejects_zero_rate() {
        assert!(StreamResampler::new(0, 48_000).is_err());
    }
}
