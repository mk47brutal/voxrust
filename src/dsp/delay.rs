//! Delay-based effects: echo, reverb, chorus and flanger.

use super::{smoothing, Biquad, Lfo};

/// Circular delay line with fractional (linearly interpolated) reads.
pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    pub fn new(max_samples: usize) -> Self {
        Self {
            buf: vec![0.0; max_samples.max(2) + 2],
            pos: 0,
        }
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }

    /// Value written `delay` samples ago (1.0 = the previous sample).
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let len = self.buf.len();
        let d = delay.clamp(1.0, (len - 2) as f32);
        let pos = (self.pos as f32 - d).rem_euclid(len as f32);
        let i0 = pos as usize % len;
        let i1 = (i0 + 1) % len;
        let t = pos - pos.floor();
        self.buf[i0] * (1.0 - t) + self.buf[i1] * t
    }
}

/// Feedback echo with a darkening filter in the loop.
pub struct FeedbackEcho {
    sr: f32,
    line: DelayLine,
    delay: f32,
    target_delay: f32,
    glide: f32,
    feedback: f32,
    damp: Biquad,
}

impl FeedbackEcho {
    pub fn new(sample_rate: f32, time_ms: f32, feedback: f32) -> Self {
        let mut e = Self {
            sr: sample_rate,
            line: DelayLine::new((sample_rate * 1.05) as usize),
            delay: 0.0,
            target_delay: 0.0,
            glide: smoothing(sample_rate, 80.0),
            feedback: 0.0,
            damp: Biquad::low_pass(sample_rate, 3500.0, 0.707),
        };
        e.set(time_ms, feedback);
        e.delay = e.target_delay;
        e
    }

    pub fn set(&mut self, time_ms: f32, feedback: f32) {
        self.target_delay = (time_ms.clamp(20.0, 1000.0) / 1000.0 * self.sr).max(1.0);
        self.feedback = feedback.clamp(0.0, 0.9);
    }

    /// Returns only the echoes (wet signal).
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        // Glide delay time changes so moving the slider doesn't crackle.
        self.delay += (self.target_delay - self.delay) * self.glide;
        let wet = self.line.read(self.delay);
        let fb = self.damp.tick(wet) * self.feedback;
        self.line.push(x + fb);
        wet
    }
}

/// Freeverb-style reverb (Jezar's design): 8 parallel damped combs feeding
/// 4 series all-passes. Delay lengths are scaled from the 44.1 kHz
/// originals.
pub struct Reverb {
    combs: Vec<(DelayLine, usize, f32)>,
    allpasses: Vec<(DelayLine, usize)>,
    feedback: f32,
    damp: f32,
}

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];

impl Reverb {
    pub fn new(sample_rate: f32, size: f32, damping: f32) -> Self {
        let scale = sample_rate / 44_100.0;
        let mut r = Self {
            combs: COMB_TUNING
                .iter()
                .map(|&n| {
                    let len = ((n as f32 * scale) as usize).max(1);
                    (DelayLine::new(len), len, 0.0)
                })
                .collect(),
            allpasses: ALLPASS_TUNING
                .iter()
                .map(|&n| {
                    let len = ((n as f32 * scale) as usize).max(1);
                    (DelayLine::new(len), len)
                })
                .collect(),
            feedback: 0.0,
            damp: 0.0,
        };
        r.set(size, damping);
        r
    }

    /// `size` and `damping` in 0..1.
    pub fn set(&mut self, size: f32, damping: f32) {
        self.feedback = 0.7 + 0.28 * size.clamp(0.0, 1.0);
        self.damp = 0.4 * damping.clamp(0.0, 1.0);
    }

    /// Returns the reverberated (wet) signal.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let input = x * 0.015;
        let mut out = 0.0;
        for (line, len, store) in &mut self.combs {
            let y = line.read(*len as f32);
            *store = y * (1.0 - self.damp) + *store * self.damp;
            line.push(input + *store * self.feedback);
            out += y;
        }
        for (line, len) in &mut self.allpasses {
            let buf = line.read(*len as f32);
            let y = -out + buf;
            line.push(out + buf * 0.5);
            out = y;
        }
        out
    }
}

/// Modulated short delay: chorus (several voices, ~20 ms, no feedback) or
/// flanger (one voice, ~1-6 ms, with feedback).
pub struct ModDelay {
    sr: f32,
    line: DelayLine,
    lfos: Vec<Lfo>,
    base_ms: f32,
    depth_ms: f32,
    feedback: f32,
    last: f32,
}

impl ModDelay {
    pub fn chorus(sample_rate: f32, rate_hz: f32, depth: f32) -> Self {
        let mut m = Self::new(sample_rate, 3);
        // Spread the voices' LFO phases and rates a little.
        for (i, lfo) in m.lfos.iter_mut().enumerate() {
            for _ in 0..(i * 4_000) {
                lfo.next();
            }
        }
        m.base_ms = 18.0;
        m.set(rate_hz, depth, 0.0);
        m
    }

    pub fn flanger(sample_rate: f32, rate_hz: f32, depth: f32, feedback: f32) -> Self {
        let mut m = Self::new(sample_rate, 1);
        m.base_ms = 1.0;
        m.set(rate_hz, depth, feedback);
        m
    }

    fn new(sample_rate: f32, voices: usize) -> Self {
        Self {
            sr: sample_rate,
            line: DelayLine::new((sample_rate * 0.05) as usize),
            lfos: (0..voices).map(|_| Lfo::new(sample_rate, 0.5)).collect(),
            base_ms: 10.0,
            depth_ms: 2.0,
            feedback: 0.0,
            last: 0.0,
        }
    }

    /// `depth` in 0..1 maps to a sensible millisecond range for the mode.
    pub fn set(&mut self, rate_hz: f32, depth: f32, feedback: f32) {
        let rate = rate_hz.clamp(0.05, 8.0);
        let n = self.lfos.len();
        for (i, lfo) in self.lfos.iter_mut().enumerate() {
            lfo.set_freq(self.sr, rate * (1.0 + 0.13 * i as f32));
        }
        let depth = depth.clamp(0.0, 1.0);
        self.depth_ms = if n > 1 {
            1.0 + 6.0 * depth
        } else {
            0.3 + 4.5 * depth
        };
        self.feedback = feedback.clamp(-0.9, 0.9);
    }

    /// Returns the modulated (wet) signal.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.line.push(x + self.last * self.feedback);
        let ms_to_samples = self.sr / 1000.0;
        let mut out = 0.0;
        for lfo in &mut self.lfos {
            let ms = self.base_ms + self.depth_ms * (0.5 + 0.5 * lfo.next());
            out += self.line.read(ms * ms_to_samples);
        }
        out /= self.lfos.len() as f32;
        self.last = out;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn delay_line_reads_back_in_time() {
        let mut d = DelayLine::new(16);
        for i in 0..10 {
            d.push(i as f32);
        }
        assert_eq!(d.read(1.0), 9.0);
        assert_eq!(d.read(3.0), 7.0);
        assert!((d.read(1.5) - 8.5).abs() < 1e-6);
    }

    #[test]
    fn echo_repeats_after_its_delay() {
        let mut e = FeedbackEcho::new(SR, 100.0, 0.5);
        let mut out = Vec::new();
        for i in 0..(SR as usize / 2) {
            out.push(e.tick(if i == 0 { 1.0 } else { 0.0 }));
        }
        let first = out.iter().position(|v| v.abs() > 0.1).unwrap();
        assert!(
            (first as f32 - 4_800.0).abs() < 3.0,
            "first echo at {first}"
        );
        assert!(
            out[9_000..10_000].iter().any(|v| v.abs() > 0.01),
            "second echo"
        );
    }

    #[test]
    fn reverb_has_a_decaying_tail() {
        let mut r = Reverb::new(SR, 0.7, 0.3);
        let out: Vec<f32> = (0..SR as usize * 2)
            .map(|i| r.tick(if i < 480 { 0.8 } else { 0.0 }))
            .collect();
        let e = |a: usize, b: usize| out[a..b].iter().map(|v| v * v).sum::<f32>();
        let early = e(4_800, 24_000);
        let late = e(48_000, 72_000);
        assert!(early > 0.0 && late < early, "early {early} late {late}");
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 2.0));
    }

    #[test]
    fn chorus_and_flanger_stay_bounded_and_change_the_signal() {
        let input: Vec<f32> = (0..SR as usize)
            .map(|i| (i as f32 * 0.03).sin() * 0.5)
            .collect();
        for mut m in [
            ModDelay::chorus(SR, 0.8, 0.5),
            ModDelay::flanger(SR, 0.25, 0.7, 0.6),
        ] {
            let out: Vec<f32> = input.iter().map(|&x| m.tick(x)).collect();
            assert!(out.iter().all(|v| v.is_finite() && v.abs() < 2.0));
            let diff: f32 = out
                .iter()
                .zip(&input)
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>();
            assert!(diff > 100.0);
        }
    }
}
