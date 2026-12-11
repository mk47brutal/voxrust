//! The processing chain, independent of devices and threads:
//!
//! ```text
//! input gain → noise gate → voice (pitch/formant) → effects → EQ
//!   → compressor → dry/wet mix → output gain → limiter → bypass
//! ```
//!
//! [`Chain::set_params`] applies a new [`ChainParams`] between blocks.
//! Filters are retuned in place, effects fade in/out, and voice changes
//! crossfade, so nothing clicks when controls move.

pub mod effects;
pub mod params;

use crate::dsp::delay::DelayLine;
use crate::dsp::dynamics::{Compressor, NoiseGate};
use crate::dsp::{db_to_gain, smoothing, soft_limit};
use crate::voice::VoiceEffect;
use effects::{Effects, EqFx, Slot};
pub use params::*;

/// Peak levels and clipping seen since the meters were last read.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Meters {
    /// Peak after input gain (0..1+).
    pub input_peak: f32,
    /// Peak of the processed output, before the safety limiter.
    pub output_peak: f32,
    /// The raw microphone signal hit full scale.
    pub input_clipped: bool,
    /// The processed signal exceeded full scale (the limiter caught it).
    pub output_clipped: bool,
    pub gate_open: bool,
    /// Current compressor gain reduction in dB (≤ 0).
    pub compressor_db: f32,
}

/// A value that glides to its target so gain changes don't zipper.
struct Smoothed {
    value: f32,
    target: f32,
    coef: f32,
}

impl Smoothed {
    fn new(sr: f32, value: f32) -> Self {
        Self {
            value,
            target: value,
            coef: smoothing(sr, 20.0),
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        self.value += (self.target - self.value) * self.coef;
        self.value
    }
}

pub struct Chain {
    sr: f32,
    params: ChainParams,
    input_gain: Smoothed,
    output_gain: Smoothed,
    mix: Smoothed,
    gate: Slot<NoiseGate>,
    voice: Option<VoiceEffect>,
    /// Previous voice, faded out after a character change.
    fading_voice: Option<VoiceEffect>,
    fade_pos: usize,
    fade_len: usize,
    /// Delays the dry signal by the voice's latency so the dry/wet mix
    /// doesn't comb-filter.
    dry_line: DelayLine,
    dry_delay: Smoothed,
    effects: Effects,
    eq: Slot<EqFx>,
    compressor: Slot<Compressor>,
    /// 0 = processed, 1 = unprocessed microphone. Ramped linearly over
    /// 10 ms so the switch is instant but click-free.
    bypass: f32,
    bypass_target: f32,
    bypass_step: f32,
    meters: Meters,
}

impl Chain {
    pub fn new(sample_rate: u32, params: ChainParams) -> Self {
        let sr = sample_rate as f32;
        let p = params.clone().sanitized();
        let voice = (!p.voice.is_neutral()).then(|| VoiceEffect::new(p.voice, sample_rate));
        let latency = voice
            .as_ref()
            .map(VoiceEffect::latency_samples)
            .unwrap_or(0) as f32;
        let mut chain = Self {
            sr,
            input_gain: Smoothed::new(sr, db_to_gain(p.input_gain_db)),
            output_gain: Smoothed::new(sr, db_to_gain(p.output_gain_db)),
            mix: Smoothed::new(sr, p.mix),
            gate: Slot::new(
                sr,
                NoiseGate::new(sr, p.gate.threshold_db, p.gate.release_ms),
                p.gate.enabled,
            ),
            voice,
            fading_voice: None,
            fade_pos: 0,
            fade_len: (sr * 0.04) as usize,
            dry_line: DelayLine::new((sr * 0.2) as usize),
            dry_delay: Smoothed::new(sr, latency),
            effects: Effects::new(sr, &p.effects),
            eq: Slot::new(sr, EqFx::new(sr, &p.eq), p.eq.enabled),
            compressor: Slot::new(
                sr,
                Compressor::new(
                    sr,
                    p.compressor.threshold_db,
                    p.compressor.ratio,
                    p.compressor.makeup_db,
                ),
                p.compressor.enabled,
            ),
            bypass: 0.0,
            bypass_target: 0.0,
            bypass_step: 1.0 / (sr * 0.01),
            meters: Meters::default(),
            params: p,
        };
        chain.dry_delay.coef = smoothing(sr, 60.0);
        chain
    }

    pub fn params(&self) -> &ChainParams {
        &self.params
    }

    /// Applies new parameters. Call between blocks, never from a device
    /// callback: a voice-character change builds a new FFT shifter.
    pub fn set_params(&mut self, params: &ChainParams) {
        let p = params.clone().sanitized();
        self.input_gain.target = db_to_gain(p.input_gain_db);
        self.output_gain.target = db_to_gain(p.output_gain_db);
        self.mix.target = p.mix;

        self.gate.fx.set(p.gate.threshold_db, p.gate.release_ms);
        self.gate.set_enabled(p.gate.enabled);

        if p.voice != self.params.voice {
            self.set_voice(p.voice);
        }

        self.effects.set(&p.effects);
        self.eq.fx.set(&p.eq);
        self.eq.set_enabled(p.eq.enabled);
        self.compressor.fx.set(
            p.compressor.threshold_db,
            p.compressor.ratio,
            p.compressor.makeup_db,
        );
        self.compressor.set_enabled(p.compressor.enabled);
        self.params = p;
    }

    fn set_voice(&mut self, next: crate::voice::VoiceSettings) {
        let in_place = match self.voice.as_mut() {
            Some(v) if v.can_update_to(&next) => {
                v.set_offsets(next.pitch_semitones, next.formant_semitones);
                true
            }
            None if next.is_neutral() => true,
            _ => false,
        };
        if !in_place {
            let new = (!next.is_neutral()).then(|| VoiceEffect::new(next, self.sr as u32));
            self.fading_voice = std::mem::replace(&mut self.voice, new);
            self.fade_pos = 0;
        }
        self.dry_delay.target = self
            .voice
            .as_ref()
            .map(VoiceEffect::latency_samples)
            .unwrap_or(0) as f32;
    }

    /// Switches between processed and raw voice (10 ms ramp).
    pub fn set_bypass(&mut self, bypass: bool) {
        self.bypass_target = if bypass { 1.0 } else { 0.0 };
    }

    /// Returns and resets the meters.
    pub fn take_meters(&mut self) -> Meters {
        let m = self.meters;
        self.meters = Meters {
            gate_open: m.gate_open,
            compressor_db: m.compressor_db,
            ..Meters::default()
        };
        m
    }

    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        output.clear();
        output.reserve(input.len());
        for &x in input {
            output.push(self.tick(x));
        }
        self.meters.gate_open = !self.gate.is_active() || self.gate.fx.is_open();
        self.meters.compressor_db = if self.compressor.is_active() {
            self.compressor.fx.reduction_db
        } else {
            0.0
        };
    }

    #[inline]
    fn voice_tick(&mut self, x: f32) -> f32 {
        let current = match self.voice.as_mut() {
            Some(v) => v.tick(x),
            None => x,
        };
        if self.fade_pos >= self.fade_len {
            self.fading_voice = None;
            return current;
        }
        let old = match self.fading_voice.as_mut() {
            Some(v) => v.tick(x),
            None => x,
        };
        let t = self.fade_pos as f32 / self.fade_len as f32;
        self.fade_pos += 1;
        current * t + old * (1.0 - t)
    }

    #[inline]
    fn tick(&mut self, raw: f32) -> f32 {
        if raw.abs() >= 0.999 {
            self.meters.input_clipped = true;
        }
        let x = raw * self.input_gain.next();
        self.meters.input_peak = self.meters.input_peak.max(x.abs());

        let gated = self.gate.run(x, NoiseGate::tick);
        let voiced = self.voice_tick(gated);

        let delay = self.dry_delay.next();
        self.dry_line.push(gated);
        // read(1.0) is the sample just pushed, so add one.
        let dry = if delay < 0.5 {
            gated
        } else {
            self.dry_line.read(delay + 1.0)
        };

        let wet = self.effects.tick(voiced);
        let wet = self.eq.run(wet, EqFx::tick);
        let wet = self.compressor.run(wet, Compressor::tick);

        let mix = self.mix.next();
        let out = (dry * (1.0 - mix) + wet * mix) * self.output_gain.next();
        if out.abs() > 1.0 {
            self.meters.output_clipped = true;
        }
        self.meters.output_peak = self.meters.output_peak.max(out.abs());
        let processed = soft_limit(out);

        if self.bypass < self.bypass_target {
            self.bypass = (self.bypass + self.bypass_step).min(self.bypass_target);
        } else if self.bypass > self.bypass_target {
            self.bypass = (self.bypass - self.bypass_step).max(self.bypass_target);
        }
        let b = self.bypass;
        if b == 0.0 {
            processed
        } else {
            processed * (1.0 - b) + raw * b
        }
    }
}

#[cfg(test)]
mod tests;
