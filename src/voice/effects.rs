//! Built-in, model-free voice effects.
//!
//! Every effect is a small real-time DSP block that processes one mono
//! sample at a time. Pitch-only voices use a low-latency time-domain
//! shifter (~20 ms); gender and age voices also move formants with the
//! spectral shifter in `spectral.rs` (~24 ms).

use super::spectral::SpectralShifter;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// A built-in voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoicePreset {
    /// No effect (the pitch and formant sliders still apply).
    Natural,
    Girl,
    Boy,
    Child,
    Old,
    Deep,
    Chipmunk,
    Robot,
    Monster,
    Alien,
    Radio,
    Cave,
}

impl VoicePreset {
    pub const ALL: [VoicePreset; 12] = [
        VoicePreset::Natural,
        VoicePreset::Girl,
        VoicePreset::Boy,
        VoicePreset::Child,
        VoicePreset::Old,
        VoicePreset::Deep,
        VoicePreset::Chipmunk,
        VoicePreset::Robot,
        VoicePreset::Monster,
        VoicePreset::Alien,
        VoicePreset::Radio,
        VoicePreset::Cave,
    ];

    pub fn id(self) -> &'static str {
        match self {
            VoicePreset::Natural => "natural",
            VoicePreset::Girl => "girl",
            VoicePreset::Boy => "boy",
            VoicePreset::Child => "child",
            VoicePreset::Old => "old",
            VoicePreset::Deep => "deep",
            VoicePreset::Chipmunk => "chipmunk",
            VoicePreset::Robot => "robot",
            VoicePreset::Monster => "monster",
            VoicePreset::Alien => "alien",
            VoicePreset::Radio => "radio",
            VoicePreset::Cave => "cave",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VoicePreset::Natural => "Natural",
            VoicePreset::Girl => "Girl",
            VoicePreset::Boy => "Boy",
            VoicePreset::Child => "Child",
            VoicePreset::Old => "Old",
            VoicePreset::Deep => "Deep",
            VoicePreset::Chipmunk => "Chipmunk",
            VoicePreset::Robot => "Robot",
            VoicePreset::Monster => "Monster",
            VoicePreset::Alien => "Alien",
            VoicePreset::Radio => "Radio",
            VoicePreset::Cave => "Cave",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            VoicePreset::Natural => "Your own voice, with optional pitch and formant.",
            VoicePreset::Girl => "Feminine voice: higher pitch, brighter tone.",
            VoicePreset::Boy => "Masculine voice: lower pitch, fuller tone.",
            VoicePreset::Child => "Small kid: high pitch, small vocal tract.",
            VoicePreset::Old => "Elderly: lower, thinner and shaky.",
            VoicePreset::Deep => "Lower, heavier voice.",
            VoicePreset::Chipmunk => "High and squeaky.",
            VoicePreset::Robot => "Metallic, monotone machine.",
            VoicePreset::Monster => "Very low, growling and distorted.",
            VoicePreset::Alien => "Raised pitch with an eerie wobble.",
            VoicePreset::Radio => "Thin, crackly walkie-talkie.",
            VoicePreset::Cave => "Big echoing space.",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(id))
    }
}

/// What the user picked: a preset plus pitch and formant offsets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSettings {
    pub preset: VoicePreset,
    /// Added to the preset's own pitch, in semitones (clamped to ±12).
    #[serde(default)]
    pub pitch_semitones: f32,
    /// Added to the preset's formant shift, in semitones (clamped to ±6).
    /// Positive sounds smaller/younger/more feminine, negative bigger/older.
    #[serde(default)]
    pub formant_semitones: f32,
}

impl VoiceSettings {
    pub fn new(preset: VoicePreset) -> Self {
        Self {
            preset,
            pitch_semitones: 0.0,
            formant_semitones: 0.0,
        }
    }

    /// True when the settings would leave audio untouched.
    pub fn is_neutral(&self) -> bool {
        self.preset == VoicePreset::Natural
            && self.pitch_semitones.abs() < 0.01
            && self.formant_semitones.abs() < 0.01
    }

    /// The preset's built-in (pitch, formant) shift in semitones.
    pub fn preset_shift(&self) -> (f32, f32) {
        match self.preset {
            VoicePreset::Girl => (6.0, 2.8),
            VoicePreset::Boy => (-5.0, -2.2),
            VoicePreset::Child => (9.0, 4.5),
            VoicePreset::Old => (-2.0, -0.8),
            VoicePreset::Deep => (-5.0, 0.0),
            VoicePreset::Chipmunk => (8.0, 0.0),
            VoicePreset::Monster => (-9.0, 0.0),
            VoicePreset::Alien => (4.0, 0.0),
            _ => (0.0, 0.0),
        }
    }

    /// True when the voice needs the spectral (formant-aware) shifter.
    pub fn uses_formants(&self) -> bool {
        (self.preset_shift().1 + self.formant_semitones.clamp(-6.0, 6.0)).abs() > 0.01
    }

    /// Approximate latency the voice adds, in milliseconds.
    pub fn latency_ms(&self) -> f32 {
        if self.is_neutral() {
            0.0
        } else if self.uses_formants() {
            24.0
        } else if (self.preset_shift().0 + self.pitch_semitones).abs() > 0.01
            || self.preset == VoicePreset::Alien
        {
            20.0
        } else {
            0.0
        }
    }
}

/// Info for UIs.
#[derive(Debug, Clone, Serialize)]
pub struct VoiceInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub fn list_voices() -> Vec<VoiceInfo> {
    VoicePreset::ALL
        .into_iter()
        .map(|p| VoiceInfo {
            id: p.id(),
            label: p.label(),
            description: p.description(),
        })
        .collect()
}

/// A ready-to-run chain of effects for one sample rate.
pub struct VoiceEffect {
    pitch: Option<PitchShifter>,
    spectral: Option<SpectralShifter>,
    formant_semitones: f32,
    tremolo: Option<(f32, Lfo)>,
    /// Vibrato depth in semitones and rate in Hz (Alien).
    vibrato: Option<(f32, Lfo)>,
    base_semitones: f32,
    ring: Option<(Lfo, f32)>,
    comb: Option<Comb>,
    filters: Vec<Biquad>,
    drive: f32,
    echo: Option<Echo>,
    gain: f32,
}

impl VoiceEffect {
    pub fn new(settings: VoiceSettings, sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let extra = settings.pitch_semitones.clamp(-12.0, 12.0);
        let (preset_pitch, preset_formant) = settings.preset_shift();
        let mut fx = VoiceEffect {
            pitch: None,
            spectral: None,
            formant_semitones: preset_formant + settings.formant_semitones.clamp(-6.0, 6.0),
            tremolo: None,
            vibrato: None,
            base_semitones: extra + preset_pitch,
            ring: None,
            comb: None,
            filters: Vec::new(),
            drive: 0.0,
            echo: None,
            gain: 1.0,
        };

        match settings.preset {
            VoicePreset::Natural => {}
            VoicePreset::Girl => {
                // A little air and presence.
                fx.filters.push(Biquad::high_pass(sr, 140.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 3500.0, 1.0, 2.0));
                fx.gain = 1.5;
            }
            VoicePreset::Boy => {
                fx.filters.push(Biquad::low_shelf(sr, 180.0, 2.5));
                fx.gain = 1.2;
            }
            VoicePreset::Child => {
                fx.filters.push(Biquad::high_pass(sr, 200.0, 0.707));
                fx.gain = 1.6;
            }
            VoicePreset::Old => {
                // Shaky, thinner voice.
                fx.vibrato = Some((0.35, Lfo::new(sr, 5.5)));
                fx.tremolo = Some((0.12, Lfo::new(sr, 5.5)));
                fx.filters.push(Biquad::high_pass(sr, 160.0, 0.707));
                fx.filters.push(Biquad::low_pass(sr, 5500.0, 0.707));
                fx.gain = 1.5;
            }
            VoicePreset::Deep => {
                fx.filters.push(Biquad::low_shelf(sr, 200.0, 4.0));
            }
            VoicePreset::Chipmunk => {}
            VoicePreset::Robot => {
                fx.ring = Some((Lfo::new(sr, 55.0), 1.0));
                fx.comb = Some(Comb::new(sr, 0.0065, 0.55));
                fx.filters.push(Biquad::high_pass(sr, 120.0, 0.707));
                fx.gain = 1.4;
            }
            VoicePreset::Monster => {
                fx.filters.push(Biquad::low_pass(sr, 2800.0, 0.707));
                fx.filters.push(Biquad::low_shelf(sr, 150.0, 6.0));
                fx.drive = 3.0;
                fx.gain = 0.9;
            }
            VoicePreset::Alien => {
                fx.vibrato = Some((0.6, Lfo::new(sr, 6.0)));
                fx.ring = Some((Lfo::new(sr, 420.0), 0.25));
            }
            VoicePreset::Radio => {
                // Two stages each side give the steep band edges of a cheap speaker.
                fx.filters.push(Biquad::high_pass(sr, 450.0, 0.707));
                fx.filters.push(Biquad::high_pass(sr, 450.0, 0.707));
                fx.filters.push(Biquad::low_pass(sr, 3000.0, 0.707));
                fx.filters.push(Biquad::low_pass(sr, 3000.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 1500.0, 1.0, 6.0));
                fx.drive = 4.0;
                fx.gain = 0.8;
            }
            VoicePreset::Cave => {
                fx.echo = Some(Echo::new(sr, 0.17, 0.5, 0.45));
                fx.filters.push(Biquad::low_pass(sr, 5000.0, 0.707));
            }
        }

        if settings.uses_formants() {
            fx.spectral = Some(SpectralShifter::new(sample_rate));
        } else if fx.base_semitones.abs() > 0.01 || fx.vibrato.is_some() {
            fx.pitch = Some(PitchShifter::new(sr, 0.040));
        }
        fx
    }

    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        output.clear();
        output.reserve(input.len());
        for &x in input {
            output.push(self.tick(x));
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let mut s = x;

        let mut semis = self.base_semitones;
        if let Some((depth, lfo)) = self.vibrato.as_mut() {
            semis += *depth * lfo.next();
        }
        if let Some(shifter) = self.spectral.as_mut() {
            shifter.set_params(
                semitones_to_ratio(semis),
                semitones_to_ratio(self.formant_semitones),
            );
            s = shifter.tick(s);
        } else if let Some(shifter) = self.pitch.as_mut() {
            s = shifter.tick(s, semitones_to_ratio(semis));
        }

        if let Some((depth, lfo)) = self.tremolo.as_mut() {
            s *= 1.0 - *depth * (0.5 + 0.5 * lfo.next());
        }

        if let Some((lfo, mix)) = self.ring.as_mut() {
            let carrier = lfo.next();
            s = s * (1.0 - *mix) + s * carrier * *mix;
        }

        if let Some(comb) = self.comb.as_mut() {
            s = comb.tick(s);
        }

        for f in &mut self.filters {
            s = f.tick(s);
        }

        if self.drive > 0.0 {
            s = (s * self.drive).tanh() / self.drive.tanh();
        }

        if let Some(echo) = self.echo.as_mut() {
            s = echo.tick(s);
        }

        soft_limit(s * self.gain)
    }
}

pub fn semitones_to_ratio(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.0)
}

/// Keeps output below full scale without hard clipping.
#[inline]
fn soft_limit(x: f32) -> f32 {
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
struct Lfo {
    phase: f32,
    step: f32,
}

impl Lfo {
    fn new(sample_rate: f32, freq: f32) -> Self {
        Self {
            phase: 0.0,
            step: freq / sample_rate,
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        let v = (self.phase * TAU).sin();
        self.phase = (self.phase + self.step).fract();
        v
    }
}

/// Low-latency time-domain pitch shifter: two read taps sweep through a
/// delay line half a window apart and are crossfaded with complementary
/// sin² windows, so the summed gain is always 1.
struct PitchShifter {
    buf: Vec<f32>,
    write: usize,
    window: f32,
    phase: f32,
}

impl PitchShifter {
    fn new(sample_rate: f32, window_secs: f32) -> Self {
        let window = (sample_rate * window_secs).max(64.0);
        Self {
            buf: vec![0.0; window as usize + 8],
            write: 0,
            window,
            phase: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32, ratio: f32) -> f32 {
        let len = self.buf.len();
        self.buf[self.write] = x;

        // Delay shrinks for ratio > 1 (taps catch up with the writer) and
        // grows for ratio < 1.
        self.phase = (self.phase + (1.0 - ratio) / self.window).rem_euclid(1.0);
        let p2 = (self.phase + 0.5).fract();

        let a = self.read(1.0 + self.phase * self.window);
        let b = self.read(1.0 + p2 * self.window);
        let ga = (PI * self.phase).sin().powi(2);
        let gb = (PI * p2).sin().powi(2);

        self.write = (self.write + 1) % len;
        a * ga + b * gb
    }

    /// Reads `delay` samples behind the write head with linear interpolation.
    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let len = self.buf.len();
        let pos = self.write as f32 - delay;
        let pos = pos.rem_euclid(len as f32);
        let i0 = pos as usize % len;
        let i1 = (i0 + 1) % len;
        let frac = pos - pos.floor();
        self.buf[i0] * (1.0 - frac) + self.buf[i1] * frac
    }
}

/// Feedback comb filter, gives the robot its metallic ring.
struct Comb {
    buf: Vec<f32>,
    pos: usize,
    feedback: f32,
}

impl Comb {
    fn new(sample_rate: f32, delay_secs: f32, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; ((sample_rate * delay_secs) as usize).max(1)],
            pos: 0,
            feedback,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        let y = x + delayed * self.feedback;
        self.buf[self.pos] = y;
        self.pos = (self.pos + 1) % self.buf.len();
        y * (1.0 - self.feedback)
    }
}

/// Feedback echo with a darkening filter in the loop.
struct Echo {
    buf: Vec<f32>,
    pos: usize,
    feedback: f32,
    mix: f32,
    damp: f32,
    lp: f32,
}

impl Echo {
    fn new(sample_rate: f32, delay_secs: f32, feedback: f32, mix: f32) -> Self {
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
    fn tick(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        self.lp += (delayed - self.lp) * (1.0 - self.damp);
        self.buf[self.pos] = x + self.lp * self.feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        x * (1.0 - self.mix * 0.5) + delayed * self.mix
    }
}

/// RBJ cookbook biquad (transposed direct form II).
#[derive(Clone)]
struct Biquad {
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

    fn low_pass(sr: f32, freq: f32, q: f32) -> Self {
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

    fn high_pass(sr: f32, freq: f32, q: f32) -> Self {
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

    fn peaking(sr: f32, freq: f32, q: f32, gain_db: f32) -> Self {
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

    fn low_shelf(sr: f32, freq: f32, gain_db: f32) -> Self {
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
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn sine(freq: f32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(SR as f32 * secs) as usize)
            .map(|i| (i as f32 * freq * TAU / SR as f32).sin() * amp)
            .collect()
    }

    /// Dominant frequency by checking a range of candidates (Goertzel).
    fn dominant_freq(signal: &[f32], lo: f32, hi: f32) -> f32 {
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
            let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
            if power > best.1 {
                best = (f, power);
            }
            f += 5.0;
        }
        best.0
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(settings: VoiceSettings, input: &[f32]) -> Vec<f32> {
        let mut fx = VoiceEffect::new(settings, SR);
        let mut out = Vec::new();
        fx.process(input, &mut out);
        out
    }

    #[test]
    fn octave_up_doubles_frequency() {
        let s = VoiceSettings {
            preset: VoicePreset::Natural,
            pitch_semitones: 12.0,
            formant_semitones: 0.0,
        };
        let out = run(s, &sine(300.0, 1.0, 0.5));
        let f = dominant_freq(&out[SR as usize / 4..], 100.0, 1500.0);
        assert!((f - 600.0).abs() <= 10.0, "got {f} Hz");
    }

    #[test]
    fn fifth_down_lowers_frequency() {
        let s = VoiceSettings {
            preset: VoicePreset::Natural,
            pitch_semitones: -7.0,
            formant_semitones: 0.0,
        };
        let out = run(s, &sine(450.0, 1.0, 0.5));
        let expected = 450.0 * semitones_to_ratio(-7.0);
        let f = dominant_freq(&out[SR as usize / 4..], 100.0, 1000.0);
        assert!(
            (f - expected).abs() <= 10.0,
            "got {f} Hz, expected {expected}"
        );
    }

    #[test]
    fn pitch_shift_keeps_level() {
        let input = sine(300.0, 1.0, 0.5);
        let out = run(
            VoiceSettings {
                preset: VoicePreset::Natural,
                pitch_semitones: 5.0,
                formant_semitones: 0.0,
            },
            &input,
        );
        let ratio = rms(&out[SR as usize / 4..]) / rms(&input);
        assert!((0.8..1.2).contains(&ratio), "level ratio {ratio}");
    }

    #[test]
    fn natural_without_pitch_is_transparent() {
        let input = sine(440.0, 0.1, 0.5);
        let out = run(VoiceSettings::new(VoicePreset::Natural), &input);
        assert_eq!(out, input);
        assert!(VoiceSettings::new(VoicePreset::Natural).is_neutral());
    }

    #[test]
    fn radio_removes_low_frequencies() {
        let input = sine(80.0, 1.0, 0.5);
        let out = run(VoiceSettings::new(VoicePreset::Radio), &input);
        assert!(rms(&out[SR as usize / 2..]) < rms(&input) * 0.1);
    }

    #[test]
    fn cave_adds_an_echo_after_the_sound_stops() {
        let mut input = sine(500.0, 0.1, 0.5);
        input.extend(std::iter::repeat_n(0.0, SR as usize / 2));
        let out = run(VoiceSettings::new(VoicePreset::Cave), &input);
        let tail = &out[(SR as f32 * 0.2) as usize..(SR as f32 * 0.35) as usize];
        assert!(rms(tail) > 0.02, "tail rms {}", rms(tail));
    }

    #[test]
    fn every_preset_is_finite_and_bounded() {
        // Loud, broadband-ish input: two tones plus a click.
        let mut input: Vec<f32> = sine(220.0, 1.0, 0.9)
            .iter()
            .zip(sine(3100.0, 1.0, 0.5))
            .map(|(a, b)| (a + b).clamp(-1.0, 1.0))
            .collect();
        input[1000] = 1.0;
        for preset in VoicePreset::ALL {
            for pitch in [-12.0, 0.0, 12.0] {
                let out = run(
                    VoiceSettings {
                        preset,
                        pitch_semitones: pitch,
                        formant_semitones: pitch / 4.0,
                    },
                    &input,
                );
                assert_eq!(out.len(), input.len());
                assert!(
                    out.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
                    "{preset:?} {pitch}"
                );
                assert!(rms(&out) > 0.01, "{preset:?} {pitch} went silent");
            }
        }
    }

    #[test]
    fn presets_round_trip_by_id_and_json() {
        for p in VoicePreset::ALL {
            assert_eq!(VoicePreset::from_id(p.id()), Some(p));
        }
        let s: VoiceSettings =
            serde_json::from_str(r#"{"preset":"robot","pitchSemitones":-3}"#).unwrap();
        assert_eq!(
            s,
            VoiceSettings {
                pitch_semitones: -3.0,
                ..VoiceSettings::new(VoicePreset::Robot)
            }
        );
        let s: VoiceSettings = serde_json::from_str(r#"{"preset":"deep"}"#).unwrap();
        assert_eq!((s.pitch_semitones, s.formant_semitones), (0.0, 0.0));
        let s: VoiceSettings =
            serde_json::from_str(r#"{"preset":"girl","formantSemitones":1.5}"#).unwrap();
        assert_eq!(s.formant_semitones, 1.5);
        assert_eq!(list_voices().len(), VoicePreset::ALL.len());
    }

    #[test]
    fn gender_and_age_voices_use_formants() {
        for p in [
            VoicePreset::Girl,
            VoicePreset::Boy,
            VoicePreset::Child,
            VoicePreset::Old,
        ] {
            let s = VoiceSettings::new(p);
            assert!(s.uses_formants(), "{p:?}");
            assert!(VoiceEffect::new(s, SR).spectral.is_some());
            assert_eq!(s.latency_ms(), 24.0);
        }
        let deep = VoiceSettings::new(VoicePreset::Deep);
        assert!(!deep.uses_formants());
        assert!(VoiceEffect::new(deep, SR).pitch.is_some());
        let nudged = VoiceSettings {
            formant_semitones: 2.0,
            ..deep
        };
        assert!(nudged.uses_formants());
        assert!(!VoiceSettings {
            formant_semitones: 1.0,
            ..VoiceSettings::new(VoicePreset::Natural)
        }
        .is_neutral());
    }

    #[test]
    fn girl_raises_and_boy_lowers_pitch() {
        // Start after the spectral shifter's latency has filled.
        let input = sine(150.0, 1.0, 0.5);
        let girl = run(VoiceSettings::new(VoicePreset::Girl), &input);
        let boy = run(VoiceSettings::new(VoicePreset::Boy), &input);
        let fg = dominant_freq(&girl[SR as usize / 4..], 60.0, 600.0);
        let fb = dominant_freq(&boy[SR as usize / 4..], 60.0, 600.0);
        assert!(
            (fg - 150.0 * semitones_to_ratio(6.0)).abs() < 10.0,
            "girl {fg}"
        );
        assert!(
            (fb - 150.0 * semitones_to_ratio(-5.0)).abs() < 10.0,
            "boy {fb}"
        );
    }

    #[test]
    fn extreme_pitch_is_clamped() {
        let s = VoiceSettings {
            preset: VoicePreset::Natural,
            pitch_semitones: 40.0,
            formant_semitones: 0.0,
        };
        let fx = VoiceEffect::new(s, SR);
        assert_eq!(fx.base_semitones, 12.0);
        let s = VoiceSettings {
            formant_semitones: -20.0,
            ..VoiceSettings::new(VoicePreset::Natural)
        };
        assert_eq!(VoiceEffect::new(s, SR).formant_semitones, -6.0);
    }
}
