//! Spectral pitch and formant shifter.
//!
//! A phase vocoder separates each frame into a smooth spectral envelope
//! (the vocal tract's resonances, or "formants", found by cepstral
//! liftering) and the fine harmonic structure (the pitch). Pitch and
//! formants can then move independently, which is what makes a voice sound
//! like a different gender or age instead of a sped-up recording.
//!
//! Pitch uses phase-locked peak shifting (Laroche & Dolson, 1999): every
//! spectral peak is moved as a whole region, keeping its shape and the
//! phase relations inside it, and its phase is rotated at exactly the
//! shifted frequency. That keeps frames coherent, which avoids the
//! "phasey"/metallic sound and level loss of a plain phase vocoder. An optional breath
//! component adds envelope-shaped noise for airy or hoarse voices.
//!
//! Latency is about 30 ms.

use realfft::{num_complex::Complex, ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::TAU;
use std::sync::Arc;

/// Analysis window length in seconds. Long enough to resolve the
/// harmonics of low male voices.
const WINDOW_SECS: f32 = 0.034;
/// Frames overlap 8x: smoother parameter changes and less phasiness.
const OVERLAP: usize = 8;
/// Cepstral cut-off: keeps envelope detail coarser than 1.2 ms, which is
/// below the pitch period of any voice (≤ 800 Hz).
const LIFTER_SECS: f32 = 0.0012;

pub struct SpectralShifter {
    n: usize,
    hop: usize,
    lifter: usize,
    sample_rate: f32,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    in_fifo: Vec<f32>,
    out_fifo: Vec<f32>,
    out_accum: Vec<f32>,
    fifo_pos: usize,
    last_phase: Vec<f32>,
    ana_phase: Vec<f32>,
    out_phase: Vec<f32>,
    rot: Vec<f32>,
    prev_rot: Vec<f32>,
    peaks: Vec<usize>,
    rng: u32,
    breath: f32,
    // Scratch buffers.
    time: Vec<f32>,
    spec: Vec<Complex<f32>>,
    mag: Vec<f32>,
    freq: Vec<f32>,
    env: Vec<f32>,
    new_mag: Vec<f32>,
    excitation: Vec<f32>,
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
            sample_rate: sr,
            lifter: ((sr * LIFTER_SECS) as usize).clamp(8, n / 4),
            window,
            fft,
            ifft,
            in_fifo: vec![0.0; n],
            out_fifo: vec![0.0; n],
            out_accum: vec![0.0; 2 * n],
            fifo_pos: n - hop,
            last_phase: vec![0.0; bins],
            ana_phase: vec![0.0; bins],
            out_phase: vec![0.0; bins],
            rot: vec![0.0; bins],
            prev_rot: vec![0.0; bins],
            peaks: Vec::with_capacity(bins / 2),
            rng: 0x1234_5678,
            breath: 0.0,
            time: vec![0.0; n],
            spec: vec![Complex::default(); bins],
            mag: vec![0.0; bins],
            freq: vec![0.0; bins],
            env: vec![0.0; bins],
            new_mag: vec![0.0; bins],
            excitation: vec![0.0; bins],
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

    /// Amount of envelope-shaped breath noise added above ~1 kHz (0..1).
    pub fn set_breath(&mut self, amount: f32) {
        self.breath = amount.clamp(0.0, 1.0);
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        // xorshift32, uniform in [0, 1).
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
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
            self.ana_phase[k] = phase;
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

        // --- Shift harmonics (pitch): move each peak region as a block ---
        let pitch = self.pitch;
        self.new_mag.iter_mut().for_each(|m| *m = 0.0);
        self.out_phase.iter_mut().for_each(|p| *p = 0.0);
        self.rot.iter_mut().for_each(|r| *r = 0.0);

        // Peaks of the flattened (envelope-free) spectrum.
        for k in 0..bins {
            self.excitation[k] = self.mag[k] / self.env[k];
        }
        let floor = self.excitation.iter().fold(0.0f32, |m, &v| m.max(v)) * 1e-3;
        self.peaks.clear();
        for k in 1..bins - 1 {
            let v = self.excitation[k];
            let l2 = if k >= 2 { self.excitation[k - 2] } else { 0.0 };
            let r2 = if k + 2 < bins {
                self.excitation[k + 2]
            } else {
                0.0
            };
            if v > floor
                && v > self.excitation[k - 1]
                && v >= self.excitation[k + 1]
                && v > l2
                && v >= r2
            {
                self.peaks.push(k);
            }
        }

        if (pitch - 1.0).abs() < 1e-4 || self.peaks.is_empty() {
            // Unshifted (or no tonal content): keep the analysis spectrum.
            for k in 0..bins {
                self.new_mag[k] = self.excitation[k];
                self.out_phase[k] = self.ana_phase[k];
            }
        } else {
            let mut start = 0usize;
            for (i, &p) in self.peaks.iter().enumerate() {
                let end = match self.peaks.get(i + 1) {
                    Some(&next) => (p + next) / 2,
                    None => bins - 1,
                };
                // Exact shifted frequency of this peak, in bins.
                let shift_bins = self.freq[p] * (pitch - 1.0);
                let offset = shift_bins.round() as isize;
                let target = p as isize + offset;
                if target > 0 && (target as usize) < bins {
                    // Phase rotation advances by the frequency shift each hop,
                    // continuing from whatever this output peak did last frame.
                    let rot =
                        (self.prev_rot[target as usize] + shift_bins * TAU / osamp).rem_euclid(TAU);
                    for k in start..=end {
                        let t = k as isize + offset;
                        if t < 0 || t as usize >= bins {
                            continue;
                        }
                        let t = t as usize;
                        let m = self.excitation[k];
                        if m > self.new_mag[t] {
                            self.new_mag[t] = m;
                            self.out_phase[t] = self.ana_phase[k] + rot;
                            self.rot[t] = rot;
                        }
                    }
                }
                start = end + 1;
            }
        }
        std::mem::swap(&mut self.rot, &mut self.prev_rot);

        // --- Apply the (possibly stretched) envelope: formants ---
        let formant = self.formant;
        for k in 0..bins {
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
            let (s, c) = self.out_phase[k].sin_cos();
            self.spec[k] = Complex::new(self.new_mag[k] * c, self.new_mag[k] * s);
        }
        // Breath: envelope-shaped noise with random phase.
        if self.breath > 0.0 {
            let start = (1000.0 * n as f32 / self.sample_rate) as usize;
            for k in start..bins {
                let src = k as f32 / self.formant;
                let i0 = (src as usize).min(bins - 1);
                let amp = self.breath * self.env[i0] * gain * 0.5 * self.noise();
                let (s, c) = (self.noise() * TAU).sin_cos();
                self.spec[k] += Complex::new(amp * c, amp * s);
            }
        }
        self.spec[0].im = 0.0;
        self.spec[bins - 1].im = 0.0;
        let _ = self
            .ifft
            .process_with_scratch(&mut self.spec, &mut self.time, &mut self.scratch_i);

        // Hann analysis + synthesis windows overlap-add to 3/8 * OVERLAP.
        let norm = 1.0 / (n as f32 * 0.375 * OVERLAP as f32);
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
