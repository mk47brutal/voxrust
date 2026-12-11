//! The effect stages of the chain. Each one owns its DSP state, takes
//! parameter changes without resetting that state, and returns its fully
//! mixed output (its own wet/dry mix included).

use super::params::*;
use crate::dsp::delay::{FeedbackEcho, ModDelay, Reverb};
use crate::dsp::vocoder::Vocoder;
use crate::dsp::{Biquad, Comb, Lfo};

/// Fades an effect in and out over ~15 ms when it is toggled, so enabling
/// or disabling an effect never clicks. A fully-off effect costs nothing.
pub struct Slot<T> {
    pub fx: T,
    level: f32,
    target: f32,
    /// Linear ramp step per sample, so a fade ends exactly on time.
    step: f32,
}

impl<T> Slot<T> {
    pub fn new(sample_rate: f32, fx: T, enabled: bool) -> Self {
        Self {
            fx,
            level: if enabled { 1.0 } else { 0.0 },
            target: if enabled { 1.0 } else { 0.0 },
            step: 1.0 / (sample_rate * 0.015),
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.target = if enabled { 1.0 } else { 0.0 };
    }

    pub fn is_active(&self) -> bool {
        self.level > 0.0 || self.target > 0.0
    }

    #[inline]
    pub fn run(&mut self, x: f32, f: impl FnOnce(&mut T, f32) -> f32) -> f32 {
        if !self.is_active() {
            self.level = 0.0;
            return x;
        }
        if self.level < self.target {
            self.level = (self.level + self.step).min(self.target);
        } else if self.level > self.target {
            self.level = (self.level - self.step).max(self.target);
        }
        let y = f(&mut self.fx, x);
        x + (y - x) * self.level
    }
}

#[inline]
fn drive_curve(x: f32, drive: f32) -> f32 {
    (x * drive).tanh() / drive.tanh().max(1e-3)
}

pub struct RobotFx {
    ring: Lfo,
    comb: Comb,
    hp: Biquad,
    sr: f32,
}

impl RobotFx {
    pub fn new(sr: f32, p: &RobotParams) -> Self {
        let mut r = Self {
            ring: Lfo::new(sr, p.frequency_hz),
            comb: Comb::new(sr, 0.0065, 0.5),
            hp: Biquad::high_pass(sr, 120.0, 0.707),
            sr,
        };
        r.set(p);
        r
    }

    pub fn set(&mut self, p: &RobotParams) {
        self.ring
            .set_freq(self.sr, p.frequency_hz.clamp(20.0, 400.0));
        self.comb
            .set_feedback(0.2 + 0.6 * p.metallic.clamp(0.0, 1.0));
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let s = x * self.ring.next();
        let s = self.comb.tick(s);
        self.hp.tick(s) * 2.2
    }
}

/// Narrow, gritty band: a walkie-talkie or cheap radio speaker.
pub struct RadioFx {
    filters: [Biquad; 5],
    drive: f32,
}

impl RadioFx {
    pub fn new(sr: f32, p: &RadioParams) -> Self {
        let mut r = Self {
            filters: [
                Biquad::high_pass(sr, 450.0, 0.707),
                Biquad::high_pass(sr, 450.0, 0.707),
                Biquad::low_pass(sr, 3000.0, 0.707),
                Biquad::low_pass(sr, 3000.0, 0.707),
                Biquad::peaking(sr, 1500.0, 1.0, 6.0),
            ],
            drive: 1.0,
        };
        r.set(p);
        r
    }

    pub fn set(&mut self, p: &RadioParams) {
        self.drive = 1.0 + 7.0 * p.drive.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let mut s = x;
        for f in &mut self.filters {
            s = f.tick(s);
        }
        drive_curve(s * 1.5, self.drive) * 0.29
    }
}

/// Horn-loaded speaker: very narrow mid band, honky resonance, hard clip.
pub struct MegaphoneFx {
    filters: [Biquad; 5],
    drive: f32,
}

impl MegaphoneFx {
    pub fn new(sr: f32, p: &MegaphoneParams) -> Self {
        let mut m = Self {
            filters: [
                Biquad::high_pass(sr, 700.0, 0.8),
                Biquad::high_pass(sr, 700.0, 0.8),
                Biquad::low_pass(sr, 4000.0, 0.8),
                Biquad::low_pass(sr, 4000.0, 0.8),
                Biquad::peaking(sr, 1800.0, 1.2, 9.0),
            ],
            drive: 1.0,
        };
        m.set(p);
        m
    }

    pub fn set(&mut self, p: &MegaphoneParams) {
        self.drive = 2.0 + 10.0 * p.drive.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let mut s = x;
        for f in &mut self.filters {
            s = f.tick(s);
        }
        drive_curve(s * 2.0, self.drive) * 0.2
    }
}

pub struct DistortionFx {
    sr: f32,
    pre: f32,
    tone: Biquad,
    mix: f32,
    level: f32,
}

impl DistortionFx {
    pub fn new(sr: f32, p: &DistortionParams) -> Self {
        let mut d = Self {
            sr,
            pre: 1.0,
            tone: Biquad::low_pass(sr, 4000.0, 0.707),
            mix: 1.0,
            level: 1.0,
        };
        d.set(p);
        d
    }

    pub fn set(&mut self, p: &DistortionParams) {
        let drive = p.drive.clamp(0.0, 1.0);
        self.pre = 1.0 + 40.0 * drive * drive;
        self.level = 0.5 / (0.5 + drive);
        let cutoff = 1500.0 + 8000.0 * p.tone.clamp(0.0, 1.0);
        self.tone.retune(Biquad::low_pass(self.sr, cutoff, 0.707));
        self.mix = p.mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        // Slight asymmetry adds even harmonics, like an overdriven amp.
        let s = x * self.pre;
        let y = if s >= 0.0 {
            s.tanh()
        } else {
            (s * 0.8).tanh() / 0.8
        };
        let wet = self.tone.tick(y) * self.level;
        x + (wet - x) * self.mix
    }
}

pub struct ChorusFx {
    md: ModDelay,
    mix: f32,
}

impl ChorusFx {
    pub fn new(sr: f32, p: &ChorusParams) -> Self {
        let mut c = Self {
            md: ModDelay::chorus(sr, p.rate_hz, p.depth),
            mix: 0.5,
        };
        c.set(p);
        c
    }

    pub fn set(&mut self, p: &ChorusParams) {
        self.md.set(p.rate_hz, p.depth, 0.0);
        self.mix = p.mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let wet = self.md.tick(x);
        x * (1.0 - self.mix * 0.5) + wet * self.mix
    }
}

pub struct FlangerFx {
    md: ModDelay,
    mix: f32,
}

impl FlangerFx {
    pub fn new(sr: f32, p: &FlangerParams) -> Self {
        let mut f = Self {
            md: ModDelay::flanger(sr, p.rate_hz, p.depth, p.feedback),
            mix: 0.5,
        };
        f.set(p);
        f
    }

    pub fn set(&mut self, p: &FlangerParams) {
        self.md.set(p.rate_hz, p.depth, p.feedback);
        self.mix = p.mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let wet = self.md.tick(x);
        (x + wet * self.mix) / (1.0 + self.mix * 0.5)
    }
}

pub struct EchoFx {
    echo: FeedbackEcho,
    mix: f32,
}

impl EchoFx {
    pub fn new(sr: f32, p: &EchoParams) -> Self {
        Self {
            echo: FeedbackEcho::new(sr, p.time_ms, p.feedback),
            mix: p.mix,
        }
    }

    pub fn set(&mut self, p: &EchoParams) {
        self.echo.set(p.time_ms, p.feedback);
        self.mix = p.mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        x + self.echo.tick(x) * self.mix
    }
}

pub struct ReverbFx {
    reverb: Reverb,
    mix: f32,
}

impl ReverbFx {
    pub fn new(sr: f32, p: &ReverbParams) -> Self {
        Self {
            reverb: Reverb::new(sr, p.size, p.damping),
            mix: p.mix,
        }
    }

    pub fn set(&mut self, p: &ReverbParams) {
        self.reverb.set(p.size, p.damping);
        self.mix = p.mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        x * (1.0 - self.mix * 0.4) + self.reverb.tick(x) * self.mix * 1.4
    }
}

pub struct VocoderFx {
    vocoder: Vocoder,
    mix: f32,
}

impl VocoderFx {
    pub fn new(sr: f32, p: &VocoderParams) -> Self {
        Self {
            vocoder: Vocoder::new(sr, p.carrier_hz),
            mix: p.mix,
        }
    }

    pub fn set(&mut self, p: &VocoderParams) {
        self.vocoder.set(p.carrier_hz);
        self.mix = p.mix.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        x * (1.0 - self.mix) + self.vocoder.tick(x) * self.mix
    }
}

/// Three-band EQ: low shelf 150 Hz, bell 1.2 kHz, high shelf 5 kHz.
pub struct EqFx {
    sr: f32,
    bands: [Biquad; 3],
}

impl EqFx {
    pub fn new(sr: f32, p: &EqParams) -> Self {
        let mut e = Self {
            sr,
            bands: [
                Biquad::low_shelf(sr, 150.0, 0.0),
                Biquad::peaking(sr, 1200.0, 0.9, 0.0),
                Biquad::high_shelf(sr, 5000.0, 0.0),
            ],
        };
        e.set(p);
        e
    }

    pub fn set(&mut self, p: &EqParams) {
        self.bands[0].retune(Biquad::low_shelf(
            self.sr,
            150.0,
            p.low_db.clamp(-15.0, 15.0),
        ));
        self.bands[1].retune(Biquad::peaking(
            self.sr,
            1200.0,
            0.9,
            p.mid_db.clamp(-15.0, 15.0),
        ));
        self.bands[2].retune(Biquad::high_shelf(
            self.sr,
            5000.0,
            p.high_db.clamp(-15.0, 15.0),
        ));
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.bands.iter_mut().fold(x, |s, b| b.tick(s))
    }
}

/// All effects, in processing order.
pub struct Effects {
    pub robot: Slot<RobotFx>,
    pub vocoder: Slot<VocoderFx>,
    pub radio: Slot<RadioFx>,
    pub megaphone: Slot<MegaphoneFx>,
    pub distortion: Slot<DistortionFx>,
    pub chorus: Slot<ChorusFx>,
    pub flanger: Slot<FlangerFx>,
    pub echo: Slot<EchoFx>,
    pub reverb: Slot<ReverbFx>,
}

impl Effects {
    pub fn new(sr: f32, p: &EffectsParams) -> Self {
        Self {
            robot: Slot::new(sr, RobotFx::new(sr, &p.robot), p.robot.enabled),
            vocoder: Slot::new(sr, VocoderFx::new(sr, &p.vocoder), p.vocoder.enabled),
            radio: Slot::new(sr, RadioFx::new(sr, &p.radio), p.radio.enabled),
            megaphone: Slot::new(sr, MegaphoneFx::new(sr, &p.megaphone), p.megaphone.enabled),
            distortion: Slot::new(
                sr,
                DistortionFx::new(sr, &p.distortion),
                p.distortion.enabled,
            ),
            chorus: Slot::new(sr, ChorusFx::new(sr, &p.chorus), p.chorus.enabled),
            flanger: Slot::new(sr, FlangerFx::new(sr, &p.flanger), p.flanger.enabled),
            echo: Slot::new(sr, EchoFx::new(sr, &p.echo), p.echo.enabled),
            reverb: Slot::new(sr, ReverbFx::new(sr, &p.reverb), p.reverb.enabled),
        }
    }

    pub fn set(&mut self, p: &EffectsParams) {
        self.robot.fx.set(&p.robot);
        self.robot.set_enabled(p.robot.enabled);
        self.vocoder.fx.set(&p.vocoder);
        self.vocoder.set_enabled(p.vocoder.enabled);
        self.radio.fx.set(&p.radio);
        self.radio.set_enabled(p.radio.enabled);
        self.megaphone.fx.set(&p.megaphone);
        self.megaphone.set_enabled(p.megaphone.enabled);
        self.distortion.fx.set(&p.distortion);
        self.distortion.set_enabled(p.distortion.enabled);
        self.chorus.fx.set(&p.chorus);
        self.chorus.set_enabled(p.chorus.enabled);
        self.flanger.fx.set(&p.flanger);
        self.flanger.set_enabled(p.flanger.enabled);
        self.echo.fx.set(&p.echo);
        self.echo.set_enabled(p.echo.enabled);
        self.reverb.fx.set(&p.reverb);
        self.reverb.set_enabled(p.reverb.enabled);
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let s = self.robot.run(x, RobotFx::tick);
        let s = self.vocoder.run(s, VocoderFx::tick);
        let s = self.radio.run(s, RadioFx::tick);
        let s = self.megaphone.run(s, MegaphoneFx::tick);
        let s = self.distortion.run(s, DistortionFx::tick);
        let s = self.chorus.run(s, ChorusFx::tick);
        let s = self.flanger.run(s, FlangerFx::tick);
        let s = self.echo.run(s, EchoFx::tick);
        self.reverb.run(s, ReverbFx::tick)
    }
}
