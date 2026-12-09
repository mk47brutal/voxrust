//! Spectral pitch and formant shifter.
//!
//! A phase vocoder separates each frame into a smooth spectral envelope
//! (the vocal tract's resonances, or "formants", found by cepstral
//! liftering) and the fine harmonic structure (the pitch). Pitch and
//! formants can then move independently, which is what makes a voice sound
//! like a different gender or age instead of a sped-up recording.
//!
//! Latency is one analysis window (about 32 ms).

use realfft::{num_complex::Complex, ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::TAU;
use std::sync::Arc;

/// Analysis window length in seconds.
const WINDOW_SECS: f32 = 0.032;
/// Frames overlap 4x.
const OVERLAP: usize = 4;
/// Cepstral cut-off: keeps envelope detail coarser than 1.2 ms, which is
/// below the pitch period of any voice (≤ 800 Hz).
const LIFTER_SECS: f32 = 0.0012;

pub struct SpectralShifter {
    n: usize,
    hop: usize,
    lifter: usize,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    in_fifo: Vec<f32>,
    out_fifo: Vec<f32>,
    out_accum: Vec<f32>,
    fifo_pos: usize,
    last_phase: Vec<f32>,
    sum_phase: Vec<f32>,
    // Scratch buffers.
    time: Vec<f32>,
    spec: Vec<Complex<f32>>,
    mag: Vec<f32>,
    freq: Vec<f32>,
    env: Vec<f32>,
    new_mag: Vec<f32>,
    new_freq: Vec<f32>,
    cep_time: Vec<f32>,
    cep_spec: Vec<Complex<f32>>,
    scratch_f: Vec<Complex<f32>>,
    scratch_i: Vec<Complex<f32>>,
    /// Parameters used for the next frame.
    pitch: f32,
    formant: f32,
    /// Smoothed loudness correction so shifted frames keep their energy.
    gain: f32,
}

impl SpectralShifter {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        // Even length, multiple of OVERLAP.
        let n = (((sr * WINDOW_SECS) as usize).max(256) / OVERLAP / 2) * OVERLAP * 2;
        let hop = n / OVERLAP;
        let bins = n / 2 + 1;
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(n);
        let ifft = planner.plan_fft_inverse(n);
        let scratch_f = fft.make_scratch_vec();
        let scratch_i = ifft.make_scratch_vec();
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos())
            .collect();
        Self {
            n,
            hop,
            lifter: ((sr * LIFTER_SECS) as usize).clamp(8, n / 4),
            window,
            fft,
            ifft,
            in_fifo: vec![0.0; n],
            out_fifo: vec![0.0; n],
            out_accum: vec![0.0; 2 * n],
            fifo_pos: n - hop,
            last_phase: vec![0.0; bins],
            sum_phase: vec![0.0; bins],
            time: vec![0.0; n],
            spec: vec![Complex::default(); bins],
            mag: vec![0.0; bins],
            freq: vec![0.0; bins],
            env: vec![0.0; bins],
            new_mag: vec![0.0; bins],
            new_freq: vec![0.0; bins],
            cep_time: vec![0.0; n],
            cep_spec: vec![Complex::default(); bins],
            scratch_f,
            scratch_i,
            pitch: 1.0,
            formant: 1.0,
            gain: 1.0,
        }
    }

    /// Latency in samples.
    pub fn latency(&self) -> usize {
        self.n - self.hop
    }

    /// Sets the pitch and formant ratios for upcoming frames
    /// (2.0 = one octave up).
    pub fn set_params(&mut self, pitch: f32, formant: f32) {
        self.pitch = pitch.clamp(0.25, 4.0);
        self.formant = formant.clamp(0.5, 2.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.in_fifo[self.fifo_pos] = x;
        let y = self.out_fifo[self.fifo_pos - (self.n - self.hop)];
        self.fifo_pos += 1;
        if self.fifo_pos >= self.n {
            self.fifo_pos = self.n - self.hop;
            self.process_frame();
        }
        y
    }

    fn process_frame(&mut self) {
        let n = self.n;
        let hop = self.hop;
        let bins = n / 2 + 1;
        let expected = TAU * hop as f32 / n as f32;
        let osamp = OVERLAP as f32;

        // --- Analysis ---
        for i in 0..n {
            self.time[i] = self.in_fifo[i] * self.window[i];
        }
        let _ = self
            .fft
            .process_with_scratch(&mut self.time, &mut self.spec, &mut self.scratch_f);

        for k in 0..bins {
            let c = self.spec[k];
            self.mag[k] = c.norm();
            let phase = c.im.atan2(c.re);
            let mut delta = phase - self.last_phase[k] - k as f32 * expected;
            self.last_phase[k] = phase;
            delta -= TAU * (delta / TAU).round();
            // True frequency in bins.
            self.freq[k] = k as f32 + delta * osamp / TAU;
        }

        // --- Spectral envelope (cepstral smoothing of log magnitude) ---
        for k in 0..bins {
            self.cep_spec[k] = Complex::new((self.mag[k] + 1e-9).ln(), 0.0);
        }
        self.cep_spec[0].im = 0.0;
        self.cep_spec[bins - 1].im = 0.0;
        let _ = self.ifft.process_with_scratch(
            &mut self.cep_spec,
            &mut self.cep_time,
            &mut self.scratch_i,
        );
        let scale = 1.0 / n as f32;
        let l = self.lifter;
        for (i, c) in self.cep_time.iter_mut().enumerate() {
            let keep = i < l || i > n - l;
            *c = if keep { *c * scale } else { 0.0 };
        }
        let _ = self.fft.process_with_scratch(
            &mut self.cep_time,
            &mut self.cep_spec,
            &mut self.scratch_f,
        );
        for k in 0..bins {
            self.env[k] = self.cep_spec[k].re.exp().max(1e-9);
        }

        // --- Shift harmonics (pitch) and envelope (formants) ---
        self.new_mag.iter_mut().for_each(|m| *m = 0.0);
        self.new_freq.iter_mut().for_each(|f| *f = 0.0);
        let pitch = self.pitch;
        for k in 0..bins {
            let target = (k as f32 * pitch).round() as usize;
            if target < bins {
                // Flatten by the source envelope; keep the louder partial.
                let excitation = self.mag[k] / self.env[k];
                if excitation > self.new_mag[target] {
                    self.new_mag[target] = excitation;
                    self.new_freq[target] = self.freq[k] * pitch;
                }
            }
        }
        let formant = self.formant;
        for k in 0..bins {
            // New envelope: the old one stretched by `formant`.
            let src = k as f32 / formant;
            let i0 = src.floor() as usize;
            let env = if i0 + 1 < bins {
                let t = src - i0 as f32;
                self.env[i0] * (1.0 - t) + self.env[i0 + 1] * t
            } else {
                self.env[bins - 1] * 0.1
            };
            self.new_mag[k] *= env;
        }

        // --- Keep loudness: merging/stretching partials changes energy ---
        let e_in: f32 = self.mag.iter().map(|m| m * m).sum();
        let e_out: f32 = self.new_mag.iter().map(|m| m * m).sum();
        if e_in > 1e-12 && e_out > 1e-12 {
            let target = (e_in / e_out).sqrt().clamp(0.25, 4.0);
            self.gain += (target - self.gain) * 0.3;
        }
        let gain = self.gain;
        self.new_mag.iter_mut().for_each(|m| *m *= gain);

        // --- Synthesis ---
        for k in 0..bins {
            self.sum_phase[k] += self.new_freq[k] * TAU / osamp;
            self.sum_phase[k] = self.sum_phase[k].rem_euclid(TAU);
            let (s, c) = self.sum_phase[k].sin_cos();
            self.spec[k] = Complex::new(self.new_mag[k] * c, self.new_mag[k] * s);
        }
        self.spec[0].im = 0.0;
        self.spec[bins - 1].im = 0.0;
        let _ = self
            .ifft
            .process_with_scratch(&mut self.spec, &mut self.time, &mut self.scratch_i);

        // Hann analysis + synthesis at 4x overlap sums to 1.5.
        let norm = 1.0 / (n as f32 * 1.5);
        for i in 0..n {
            self.out_accum[i] += self.time[i] * self.window[i] * norm;
        }
        self.out_fifo[..hop].copy_from_slice(&self.out_accum[..hop]);
        self.out_accum.copy_within(hop..hop + n, 0);
        self.out_accum[n..].iter_mut().for_each(|v| *v = 0.0);
        self.in_fifo.copy_within(hop.., 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn run(input: &[f32], pitch: f32, formant: f32) -> Vec<f32> {
        let mut s = SpectralShifter::new(SR);
        s.set_params(pitch, formant);
        input.iter().map(|&x| s.tick(x)).collect()
    }

    /// Harmonic-rich "voice": pulse train filtered by one resonance.
    fn buzz(f0: f32, formant_hz: f32, secs: f32) -> Vec<f32> {
        let n = (SR as f32 * secs) as usize;
        let period = SR as f32 / f0;
        // Two-pole resonator.
        let r = 0.995f32;
        let w = TAU * formant_hz / SR as f32;
        let (a1, a2) = (2.0 * r * w.cos(), -r * r);
        let (mut y1, mut y2) = (0.0f32, 0.0f32);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let x = if (i as f32 % period) < 1.0 { 1.0 } else { 0.0 };
            let y = x + a1 * y1 + a2 * y2;
            y2 = y1;
            y1 = y;
            out.push(y);
        }
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        out.iter().map(|s| s / peak * 0.5).collect()
    }

    fn spectrum_peak(signal: &[f32], lo: f32, hi: f32, step: f32) -> f32 {
        let mut best = (0.0, 0.0);
        let mut f = lo;
        while f <= hi {
            let w = TAU * f / SR as f32;
            let coeff = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &x in signal {
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = s1 * s1 + s2 * s2 - coeff * s1 * s2;
            if p > best.1 {
                best = (f, p);
            }
            f += step;
        }
        best.0
    }

    /// Fundamental by autocorrelation.
    fn f0(signal: &[f32]) -> f32 {
        let (lo, hi) = (SR as usize / 600, SR as usize / 60);
        let mut best = (0, f32::MIN);
        for lag in lo..hi {
            let c: f32 = signal.iter().zip(&signal[lag..]).map(|(a, b)| a * b).sum();
            if c > best.1 {
                best = (lag, c);
            }
        }
        SR as f32 / best.0 as f32
    }

    /// Centroid of the smoothed spectrum = where the resonance sits.
    fn centroid(signal: &[f32]) -> f32 {
        let mut num = 0.0;
        let mut den = 0.0;
        let mut f = 100.0;
        while f < 6000.0 {
            let w = TAU * f / SR as f32;
            let coeff = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &x in signal {
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
            num += f * p;
            den += p;
            f += 25.0;
        }
        num / den
    }

    fn steady(x: &[f32]) -> &[f32] {
        &x[SR as usize / 4..SR as usize * 3 / 4]
    }

    #[test]
    fn identity_keeps_level_pitch_and_resonance() {
        // A phase vocoder rebuilds phase, so compare what the ear hears.
        let input = buzz(120.0, 800.0, 1.0);
        let out = run(&input, 1.0, 1.0);
        let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        let level = rms(steady(&out)) / rms(steady(&input));
        assert!((0.8..1.25).contains(&level), "level ratio {level}");
        assert!((f0(steady(&out)) - 120.0).abs() < 6.0);
        let (ci, co) = (centroid(steady(&input)), centroid(steady(&out)));
        assert!((co / ci - 1.0).abs() < 0.1, "centroid {ci} -> {co}");
    }

    #[test]
    fn pitch_moves_but_formant_stays() {
        let input = buzz(120.0, 900.0, 1.0);
        let out = run(&input, 1.5, 1.0);
        let f = f0(steady(&out));
        assert!((f - 180.0).abs() < 8.0, "f0 {f}");
        let c_in = centroid(steady(&input));
        let c_out = centroid(steady(&out));
        assert!(
            (c_out / c_in - 1.0).abs() < 0.12,
            "centroid {c_in} -> {c_out}"
        );
    }

    #[test]
    fn formant_moves_but_pitch_stays() {
        let input = buzz(120.0, 900.0, 1.0);
        let out = run(&input, 1.0, 1.25);
        let f = f0(steady(&out));
        assert!((f - 120.0).abs() < 6.0, "f0 {f}");
        let peak_in = spectrum_peak(steady(&input), 400.0, 2000.0, 10.0);
        let peak_out = spectrum_peak(steady(&out), 400.0, 2000.0, 10.0);
        let ratio = peak_out / peak_in;
        assert!(
            (1.12..1.4).contains(&ratio),
            "resonance {peak_in} -> {peak_out}"
        );
    }

    #[test]
    fn stays_finite_on_silence_and_clicks() {
        let mut input = vec![0.0f32; SR as usize];
        input[1000] = 1.0;
        input[30_000] = -1.0;
        for (p, f) in [(0.5, 0.8), (2.0, 1.4), (1.0, 1.0)] {
            let out = run(&input, p, f);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() < 2.0));
        }
    }
}
