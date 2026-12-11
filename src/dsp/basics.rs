//! Small real-time DSP building blocks shared by voices and effects.

use std::f32::consts::TAU;

/// Keeps output below full scale without hard clipping.
#[inline]
pub(crate) fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let over = (a - KNEE) / (1.0 - KNEE);
        x.signum() * (KNEE + (1.0 - KNEE) * over.tanh())
    }
}

/// Sine oscillator.
pub(crate) struct Lfo {
    phase: f32,
    step: f32,
}

impl Lfo {
    pub(crate) fn new(sample_rate: f32, freq: f32) -> Self {
        Self {
            phase: 0.0,
            step: freq / sample_rate,
        }
    }

    #[inline]
    pub(crate) fn set_freq(&mut self, sample_rate: f32, freq: f32) {
        self.step = freq / sample_rate;
    }

    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        let v = (self.phase * TAU).sin();
        self.phase = (self.phase + self.step).fract();
        v
    }
}

/// Smoothly wandering random value in about [-1, 1] (low-passed noise),
/// used for natural irregularity.
pub(crate) struct SmoothNoise {
    state: u32,
    target: f32,
    value: f32,
    countdown: u32,
    period: u32,
    smooth: f32,
}

impl SmoothNoise {
    pub(crate) fn new(sample_rate: f32, rate_hz: f32, seed: u32) -> Self {
        let period = (sample_rate / rate_hz).max(1.0) as u32;
        Self {
            state: 0x9E37_79B9 ^ seed.wrapping_mul(0x85EB_CA6B),
            target: 0.0,
            value: 0.0,
            countdown: 0,
            period,
            smooth: 1.0 / period as f32 * 2.0,
        }
    }

    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        if self.countdown == 0 {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 17;
            self.state ^= self.state << 5;
            self.target = (self.state >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
            self.countdown = self.period;
        }
        self.countdown -= 1;
        self.value += (self.target - self.value) * self.smooth;
        self.value
    }
}

/// Feedback comb filter, gives the robot its metallic ring.
pub(crate) struct Comb {
    buf: Vec<f32>,
    pos: usize,
    feedback: f32,
}

impl Comb {
    pub(crate) fn new(sample_rate: f32, delay_secs: f32, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; ((sample_rate * delay_secs) as usize).max(1)],
            pos: 0,
            feedback,
        }
    }

    pub(crate) fn set_feedback(&mut self, feedback: f32) {
        self.feedback = feedback.clamp(0.0, 0.95);
    }

    #[inline]
    pub(crate) fn tick(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        let y = x + delayed * self.feedback;
        self.buf[self.pos] = y;
        self.pos = (self.pos + 1) % self.buf.len();
        y * (1.0 - self.feedback)
    }
}

/// Feedback echo with a darkening filter in the loop.
pub(crate) struct Echo {
    buf: Vec<f32>,
    pos: usize,
    feedback: f32,
    mix: f32,
    damp: f32,
    lp: f32,
}

impl Echo {
    pub(crate) fn new(sample_rate: f32, delay_secs: f32, feedback: f32, mix: f32) -> Self {
        Self {
            buf: vec![0.0; ((sample_rate * delay_secs) as usize).max(1)],
            pos: 0,
            feedback,
            mix,
            damp: 0.35,
            lp: 0.0,
        }
    }

    #[inline]
    pub(crate) fn tick(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        self.lp += (delayed - self.lp) * (1.0 - self.damp);
        self.buf[self.pos] = x + self.lp * self.feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        x * (1.0 - self.mix * 0.5) + delayed * self.mix
    }
}

/// RBJ cookbook biquad (transposed direct form II).
#[derive(Clone)]
pub(crate) struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn from_coeffs(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn omega(sr: f32, freq: f32) -> (f32, f32) {
        let w = TAU * freq.min(sr * 0.45) / sr;
        (w.sin(), w.cos())
    }

    /// Takes over another filter's coefficients but keeps this filter's
    /// state, so a parameter change does not click.
    pub(crate) fn retune(&mut self, other: Biquad) {
        self.b0 = other.b0;
        self.b1 = other.b1;
        self.b2 = other.b2;
        self.a1 = other.a1;
        self.a2 = other.a2;
    }

    /// Band-pass with 0 dB peak gain (RBJ "constant peak").
    pub(crate) fn band_pass(sr: f32, freq: f32, q: f32) -> Self {
        let (s, c) = Self::omega(sr, freq);
        let alpha = s / (2.0 * q);
        Self::from_coeffs(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    pub(crate) fn low_pass(sr: f32, freq: f32, q: f32) -> Self {
        let (s, c) = Self::omega(sr, freq);
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub(crate) fn high_pass(sr: f32, freq: f32, q: f32) -> Self {
        let (s, c) = Self::omega(sr, freq);
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub(crate) fn high_shelf(sr: f32, freq: f32, gain_db: f32) -> Self {
        let (s, c) = Self::omega(sr, freq);
        let a = 10f32.powf(gain_db / 40.0);
        let alpha = s / 2.0 * 2f32.sqrt();
        let sq = 2.0 * a.sqrt() * alpha;
        Self::from_coeffs(
            a * ((a + 1.0) + (a - 1.0) * c + sq),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - sq),
            (a + 1.0) - (a - 1.0) * c + sq,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - sq,
        )
    }

    pub(crate) fn peaking(sr: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let (s, c) = Self::omega(sr, freq);
        let a = 10f32.powf(gain_db / 40.0);
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            1.0 + alpha * a,
            -2.0 * c,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * c,
            1.0 - alpha / a,
        )
    }

    pub(crate) fn low_shelf(sr: f32, freq: f32, gain_db: f32) -> Self {
        let (s, c) = Self::omega(sr, freq);
        let a = 10f32.powf(gain_db / 40.0);
        let alpha = s / 2.0 * 2f32.sqrt();
        let sq = 2.0 * a.sqrt() * alpha;
        Self::from_coeffs(
            a * ((a + 1.0) - (a - 1.0) * c + sq),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - sq),
            (a + 1.0) + (a - 1.0) * c + sq,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - sq,
        )
    }

    #[inline]
    pub(crate) fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}
