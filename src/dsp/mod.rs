//! Real-time DSP building blocks. Everything here processes one mono
//! sample at a time, allocates only when constructed, and can be retuned
//! without clearing its state (so parameter changes don't click).

mod basics;
pub mod delay;
pub mod dynamics;
pub mod vocoder;

pub(crate) use basics::{soft_limit, Biquad, Comb, Echo, Lfo, SmoothNoise};

/// Converts decibels to a linear gain.
#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Converts a linear level to decibels (floored at -120 dB).
#[inline]
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-6).log10()
}

/// One-pole smoothing coefficient for a time constant in milliseconds.
#[inline]
pub fn smoothing(sample_rate: f32, ms: f32) -> f32 {
    1.0 - (-1.0 / (sample_rate * ms.max(0.01) / 1000.0)).exp()
}
