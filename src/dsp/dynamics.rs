//! Noise gate and compressor.

use super::{db_to_gain, gain_to_db, smoothing};

/// Closes when the input stays below `threshold_db`, so room noise and
/// keyboard clicks don't reach the voice chain. Uses hold time and
/// smoothed gain so words aren't chopped.
pub struct NoiseGate {
    sr: f32,
    threshold: f32,
    env: f32,
    env_attack: f32,
    env_release: f32,
    gain: f32,
    open_coef: f32,
    close_coef: f32,
    hold: usize,
    hold_left: usize,
}

impl NoiseGate {
    pub fn new(sample_rate: f32, threshold_db: f32, release_ms: f32) -> Self {
        let mut g = Self {
            sr: sample_rate,
            threshold: 0.0,
            env: 0.0,
            env_attack: smoothing(sample_rate, 1.0),
            env_release: smoothing(sample_rate, 20.0),
            gain: 0.0,
            open_coef: smoothing(sample_rate, 2.0),
            close_coef: 0.0,
            hold: (sample_rate * 0.08) as usize,
            hold_left: 0,
        };
        g.set(threshold_db, release_ms);
        g
    }

    pub fn set(&mut self, threshold_db: f32, release_ms: f32) {
        self.threshold = db_to_gain(threshold_db.clamp(-90.0, 0.0));
        self.close_coef = smoothing(self.sr, release_ms.clamp(10.0, 2000.0));
    }

    /// True while the gate is (mostly) open.
    pub fn is_open(&self) -> bool {
        self.gain > 0.5
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let coef = if a > self.env {
            self.env_attack
        } else {
            self.env_release
        };
        self.env += (a - self.env) * coef;
        let target = if self.env >= self.threshold {
            self.hold_left = self.hold;
            1.0
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
            1.0
        } else {
            0.0
        };
        let coef = if target > self.gain {
            self.open_coef
        } else {
            self.close_coef
        };
        self.gain += (target - self.gain) * coef;
        x * self.gain
    }
}

/// Feed-forward compressor with a soft knee: evens out loud and quiet
/// words so the voice sits at a steady level in calls.
pub struct Compressor {
    sr: f32,
    threshold_db: f32,
    ratio: f32,
    makeup: f32,
    knee_db: f32,
    env_db: f32,
    attack: f32,
    release: f32,
    /// Gain reduction applied to the last sample, in dB (≤ 0).
    pub reduction_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32, threshold_db: f32, ratio: f32, makeup_db: f32) -> Self {
        let mut c = Self {
            sr: sample_rate,
            threshold_db: 0.0,
            ratio: 1.0,
            makeup: 1.0,
            knee_db: 6.0,
            env_db: -120.0,
            attack: smoothing(sample_rate, 5.0),
            release: smoothing(sample_rate, 120.0),
            reduction_db: 0.0,
        };
        c.set(threshold_db, ratio, makeup_db);
        c
    }

    pub fn set(&mut self, threshold_db: f32, ratio: f32, makeup_db: f32) {
        self.threshold_db = threshold_db.clamp(-60.0, 0.0);
        self.ratio = ratio.clamp(1.0, 20.0);
        self.makeup = db_to_gain(makeup_db.clamp(0.0, 24.0));
        let _ = self.sr;
    }

    /// Static curve: output level for an input level, both in dB.
    pub fn curve(&self, in_db: f32) -> f32 {
        let over = in_db - self.threshold_db;
        let half = self.knee_db / 2.0;
        if over <= -half {
            in_db
        } else if over >= half {
            self.threshold_db + over / self.ratio
        } else {
            // Quadratic soft knee.
            in_db + (1.0 / self.ratio - 1.0) * (over + half).powi(2) / (2.0 * self.knee_db)
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let level_db = gain_to_db(x.abs());
        let coef = if level_db > self.env_db {
            self.attack
        } else {
            self.release
        };
        self.env_db += (level_db - self.env_db) * coef;
        let reduction = self.curve(self.env_db) - self.env_db;
        self.reduction_db = reduction;
        x * db_to_gain(reduction) * self.makeup
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn tone(amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (i as f32 * 0.05).sin() * amp).collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn gate_mutes_quiet_and_passes_loud() {
        let mut g = NoiseGate::new(SR, -40.0, 100.0);
        let quiet: Vec<f32> = tone(0.003, 48_000).iter().map(|&x| g.tick(x)).collect();
        assert!(
            rms(&quiet[24_000..]) < 1e-4,
            "quiet leaks {}",
            rms(&quiet[24_000..])
        );
        let loud: Vec<f32> = tone(0.3, 48_000).iter().map(|&x| g.tick(x)).collect();
        assert!(rms(&loud[4_800..]) > 0.2);
        assert!(g.is_open());
    }

    #[test]
    fn gate_holds_through_short_dips() {
        let mut g = NoiseGate::new(SR, -40.0, 100.0);
        for x in tone(0.3, 24_000) {
            g.tick(x);
        }
        // 30 ms of silence (shorter than the 80 ms hold) keeps it open.
        for _ in 0..1_440 {
            g.tick(0.0);
        }
        assert!(g.is_open());
    }

    #[test]
    fn compressor_curve_reduces_above_threshold() {
        let c = Compressor::new(SR, -20.0, 4.0, 0.0);
        assert_eq!(c.curve(-40.0), -40.0);
        assert!((c.curve(0.0) - (-15.0)).abs() < 1e-4);
    }

    #[test]
    fn compressor_evens_out_levels() {
        let mut c = Compressor::new(SR, -24.0, 6.0, 0.0);
        let loud: Vec<f32> = tone(0.8, 48_000).iter().map(|&x| c.tick(x)).collect();
        let mut c2 = Compressor::new(SR, -24.0, 6.0, 0.0);
        let soft: Vec<f32> = tone(0.1, 48_000).iter().map(|&x| c2.tick(x)).collect();
        let in_ratio = 0.8 / 0.1;
        let out_ratio = rms(&loud[24_000..]) / rms(&soft[24_000..]);
        assert!(out_ratio < in_ratio / 2.0, "ratio {out_ratio}");
        assert!(c.reduction_db < -6.0);
    }
}
