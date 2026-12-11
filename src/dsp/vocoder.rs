//! Channel vocoder: the voice's band-by-band loudness (modulator) shapes a
//! buzzy synthetic carrier, giving the classic "talking synth" sound.

use super::{smoothing, Biquad};

const BANDS: usize = 16;
const LOW_HZ: f32 = 120.0;
const HIGH_HZ: f32 = 7_000.0;

pub struct Vocoder {
    sr: f32,
    modulator: Vec<[Biquad; 2]>,
    carrier: Vec<[Biquad; 2]>,
    env: Vec<f32>,
    attack: f32,
    release: f32,
    phase: f32,
    step: f32,
    noise: u32,
    /// Unvoiced sounds (s, f, t) need noise in the carrier to stay intelligible.
    noise_mix: f32,
    makeup: f32,
}

impl Vocoder {
    pub fn new(sample_rate: f32, carrier_hz: f32) -> Self {
        let nyquist_safe = HIGH_HZ.min(sample_rate * 0.42);
        let ratio = (nyquist_safe / LOW_HZ).powf(1.0 / (BANDS - 1) as f32);
        // Bandwidth of one band in octaves -> Q.
        let q = {
            let bw = ratio.log2();
            let p = 2f32.powf(bw);
            p.sqrt() / (p - 1.0)
        };
        let bank = |f: f32| {
            [
                Biquad::band_pass(sample_rate, f, q),
                Biquad::band_pass(sample_rate, f, q),
            ]
        };
        let freqs: Vec<f32> = (0..BANDS).map(|i| LOW_HZ * ratio.powi(i as i32)).collect();
        let mut v = Self {
            sr: sample_rate,
            modulator: freqs.iter().map(|&f| bank(f)).collect(),
            carrier: freqs.iter().map(|&f| bank(f)).collect(),
            env: vec![0.0; BANDS],
            attack: smoothing(sample_rate, 3.0),
            release: smoothing(sample_rate, 30.0),
            phase: 0.0,
            step: 0.0,
            noise: 0x2545_F491,
            noise_mix: 0.15,
            makeup: 14.5,
        };
        v.set(carrier_hz);
        v
    }

    /// Carrier pitch: the note the robot voice "sings" on.
    pub fn set(&mut self, carrier_hz: f32) {
        self.step = carrier_hz.clamp(40.0, 800.0) / self.sr;
    }

    #[inline]
    fn carrier_sample(&mut self) -> f32 {
        // Band-limited enough at voice pitches: plain sawtooth + white noise.
        self.phase = (self.phase + self.step).fract();
        let saw = 2.0 * self.phase - 1.0;
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = (self.noise >> 8) as f32 / (1u32 << 23) as f32 - 1.0;
        saw * (1.0 - self.noise_mix) + white * self.noise_mix
    }

    /// Returns the vocoded (wet) signal.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let c = self.carrier_sample();
        let mut out = 0.0;
        for b in 0..BANDS {
            let [m1, m2] = &mut self.modulator[b];
            let level = m2.tick(m1.tick(x)).abs();
            let coef = if level > self.env[b] {
                self.attack
            } else {
                self.release
            };
            self.env[b] += (level - self.env[b]) * coef;
            let [c1, c2] = &mut self.carrier[b];
            out += c2.tick(c1.tick(c)) * self.env[b];
        }
        out * self.makeup
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn silent_in_silent_out() {
        let mut v = Vocoder::new(SR, 110.0);
        let out: Vec<f32> = (0..24_000).map(|_| v.tick(0.0)).collect();
        assert!(out.iter().all(|s| s.abs() < 1e-6));
    }

    #[test]
    fn follows_the_voice_and_sings_on_the_carrier() {
        let mut v = Vocoder::new(SR, 110.0);
        // A "voice" at 300 Hz.
        let out: Vec<f32> = (0..SR as usize)
            .map(|i| v.tick((i as f32 * 300.0 * std::f32::consts::TAU / SR).sin() * 0.3))
            .collect();
        let tail = &out[SR as usize / 2..];
        let rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
        assert!(rms > 0.02 && rms < 1.0, "rms {rms}");
        // Output is periodic at the 110 Hz carrier, not the 300 Hz input.
        let lag = (SR / 110.0).round() as usize;
        let corr = |l: usize| tail.iter().zip(&tail[l..]).map(|(a, b)| a * b).sum::<f32>();
        assert!(corr(lag) > corr((SR / 300.0).round() as usize));
    }
}
