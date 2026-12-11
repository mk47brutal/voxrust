//! Built-in, model-free voice effects.
//!
//! Every effect is a small real-time DSP block that processes one mono
//! sample at a time. Pitch-only voices use a low-latency time-domain
//! shifter (~20 ms); gender and age voices also move formants with the
//! spectral shifter in `spectral.rs` (~24 ms).

use super::spectral::SpectralShifter;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// A built-in voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoicePreset {
    /// No effect (the pitch and formant sliders still apply).
    Natural,
    Girl,
    Woman,
    Boy,
    Child,
    OldWoman,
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
    pub const ALL: [VoicePreset; 14] = [
        VoicePreset::Natural,
        VoicePreset::Girl,
        VoicePreset::Woman,
        VoicePreset::Boy,
        VoicePreset::Child,
        VoicePreset::OldWoman,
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
            VoicePreset::Woman => "woman",
            VoicePreset::OldWoman => "oldWoman",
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
            VoicePreset::Woman => "Woman",
            VoicePreset::OldWoman => "Old Woman",
            VoicePreset::Boy => "Boy",
            VoicePreset::Child => "Child",
            VoicePreset::Old => "Old Man",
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
            VoicePreset::Girl => "Young girl: high, light and bright.",
            VoicePreset::Woman => "Adult woman: natural female pitch and tone.",
            VoicePreset::OldWoman => "Grandma: shaky, breathy and thin.",
            VoicePreset::Boy => "Young boy or teen: a bit higher and smaller.",
            VoicePreset::Child => "Small kid: high pitch and a tiny voice.",
            VoicePreset::Old => "Grandpa: shaky, hoarse and thin.",
            VoicePreset::Deep => "Lower, heavier voice.",
            VoicePreset::Chipmunk => "High and squeaky.",
            VoicePreset::Robot => "Metallic, monotone machine.",
            VoicePreset::Monster => "Very low, growling and distorted.",
            VoicePreset::Alien => "Raised pitch with an eerie wobble.",
            VoicePreset::Radio => "Thin, crackly walkie-talkie.",
            VoicePreset::Cave => "Big echoing space.",
        }
    }

    /// Accepts ids case-insensitively, ignoring `-`, `_` and spaces
    /// (`old-woman`, `Old Woman`, `oldWoman` all work).
    pub fn from_id(id: &str) -> Option<Self> {
        let norm = |s: &str| {
            s.chars()
                .filter(|c| !matches!(c, '-' | '_' | ' '))
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        let wanted = norm(id);
        Self::ALL
            .into_iter()
            .find(|p| norm(p.id()) == wanted || norm(p.label()) == wanted)
    }

    /// For voices of a kind of person: the target pitch (Hz) and formant
    /// position (semitones relative to an adult male). These adapt to the
    /// speaker, so they sound right whoever talks.
    pub fn person_target(self) -> Option<(f32, f32)> {
        match self {
            VoicePreset::Girl => Some((255.0, 3.8)),
            VoicePreset::Woman => Some((200.0, 3.0)),
            VoicePreset::Boy => Some((165.0, 2.0)),
            VoicePreset::Child => Some((290.0, 6.0)),
            VoicePreset::OldWoman => Some((185.0, 2.4)),
            VoicePreset::Old => Some((125.0, -0.4)),
            _ => None,
        }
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

    /// Fixed (pitch, formant) shift in semitones for character voices,
    /// which move formants along with pitch (cartoonish). Person voices use
    /// [`VoicePreset::person_target`] instead and adapt to the speaker.
    pub fn preset_shift(&self) -> (f32, f32) {
        match self.preset {
            VoicePreset::Deep => (-5.0, -2.5),
            VoicePreset::Chipmunk => (8.0, 6.0),
            VoicePreset::Monster => (-9.0, -4.0),
            VoicePreset::Alien => (4.0, 3.0),
            _ => (0.0, 0.0),
        }
    }

    fn total_shift(&self) -> (f32, f32) {
        let (p, f) = self.preset_shift();
        (
            p + self.pitch_semitones.clamp(-12.0, 12.0),
            f + self.formant_semitones.clamp(-6.0, 6.0),
        )
    }

    /// True when the voice runs through the spectral pitch/formant shifter.
    pub fn uses_shifter(&self) -> bool {
        let (p, f) = self.total_shift();
        p.abs() > 0.01
            || f.abs() > 0.01
            || self.preset.person_target().is_some()
            || self.preset == VoicePreset::Alien
    }

    /// Approximate latency the voice adds, in milliseconds.
    pub fn latency_ms(&self) -> f32 {
        if self.uses_shifter() {
            30.0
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
    shifter: Option<SpectralShifter>,
    pitch_semitones: f32,
    formant_semitones: f32,
    /// Vibrato depth (semitones) and LFO.
    vibrato: Option<(f32, Lfo)>,
    /// Slowly varies the vibrato depth, so a tremor is irregular rather
    /// than a singer's even vibrato.
    vibrato_wander: Option<SmoothNoise>,
    /// Random pitch wander (semitones) and smoothed noise: vocal "jitter".
    jitter: Option<(f32, SmoothNoise)>,
    /// Amplitude modulation depth and LFO.
    tremolo: Option<(f32, Lfo)>,
    /// Random amplitude wander: vocal "shimmer".
    shimmer: Option<(f32, SmoothNoise)>,
    ring: Option<(Lfo, f32)>,
    comb: Option<Comb>,
    filters: Vec<Biquad>,
    drive: f32,
    echo: Option<Echo>,
    gain: f32,
    /// Shifter parameters are refreshed every few samples, not every sample.
    param_countdown: u32,
    /// Person voices: tracks the speaker's pitch to aim at a target.
    tracker: Option<SpeakerTracker>,
    /// Person voices: (target Hz, target formant vs adult male).
    target: Option<(f32, f32)>,
    /// The user's slider offsets, added on top of any adaptive shift.
    user_pitch: f32,
    user_formant: f32,
}

impl VoiceEffect {
    pub fn new(settings: VoiceSettings, sample_rate: u32) -> Self {
        let sr = sample_rate as f32;
        let (pitch, formant) = settings.total_shift();
        let mut fx = VoiceEffect {
            shifter: None,
            pitch_semitones: pitch,
            formant_semitones: formant,
            vibrato: None,
            vibrato_wander: None,
            jitter: None,
            tremolo: None,
            shimmer: None,
            ring: None,
            comb: None,
            filters: Vec::new(),
            drive: 0.0,
            echo: None,
            gain: 1.0,
            param_countdown: 0,
            tracker: None,
            target: settings.preset.person_target(),
            user_pitch: settings.pitch_semitones.clamp(-12.0, 12.0),
            user_formant: settings.formant_semitones.clamp(-6.0, 6.0),
        };
        if fx.target.is_some() {
            fx.tracker = Some(SpeakerTracker::new(sr));
            fx.retarget();
        }
        let mut breath = 0.0;

        match settings.preset {
            VoicePreset::Natural => {}
            VoicePreset::Girl => {
                // Breathier, softer female tone: stronger first harmonic
                // (higher H1-H2) and a gentler top, plus aspiration noise.
                breath = 0.14;
                fx.filters.push(Biquad::high_pass(sr, 150.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 255.0, 1.4, 4.0));
                fx.filters.push(Biquad::high_shelf(sr, 2500.0, -3.0));
                fx.filters.push(Biquad::peaking(sr, 5000.0, 1.0, 2.0));
                fx.gain = 1.35;
            }
            VoicePreset::Woman => {
                // Adult female (~200 Hz). Pitch alone leaves a "pitched-up
                // man"; listeners also expect a breathier, softer tone, so
                // boost the first harmonic (H1-H2), tilt the top down and
                // add aspiration noise.
                breath = 0.14;
                fx.filters.push(Biquad::high_pass(sr, 140.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 200.0, 1.4, 4.0));
                fx.filters.push(Biquad::high_shelf(sr, 2500.0, -3.0));
                fx.filters.push(Biquad::peaking(sr, 5000.0, 1.0, 2.0));
                fx.gain = 1.3;
            }
            VoicePreset::OldWoman => {
                // Modelled on an elderly female voice: tremor, irregular
                // pitch and loudness, breathy and thin, bright upper mids.
                breath = 0.32;
                // Age tremor is mostly pitch, ~4-5.5 Hz, and irregular.
                fx.vibrato = Some((0.6, Lfo::new(sr, 4.6)));
                fx.vibrato_wander = Some(SmoothNoise::new(sr, 1.5, 13));
                fx.jitter = Some((0.45, SmoothNoise::new(sr, 16.0, 3)));
                fx.tremolo = Some((0.07, Lfo::new(sr, 4.6)));
                fx.shimmer = Some((0.14, SmoothNoise::new(sr, 22.0, 5)));
                fx.filters.push(Biquad::high_pass(sr, 150.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 2400.0, 0.9, 3.5));
                fx.filters.push(Biquad::low_pass(sr, 6000.0, 0.707));
                fx.gain = 1.45;
            }
            VoicePreset::Boy => {
                breath = 0.04;
                fx.filters.push(Biquad::high_pass(sr, 110.0, 0.707));
                fx.gain = 1.2;
            }
            VoicePreset::Child => {
                breath = 0.06;
                fx.filters.push(Biquad::high_pass(sr, 220.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 4000.0, 1.0, 2.0));
                fx.gain = 1.4;
            }
            VoicePreset::Old => {
                // Tremor, jitter, shimmer and a hoarse, thin tone.
                breath = 0.35;
                fx.vibrato = Some((0.5, Lfo::new(sr, 4.4)));
                fx.vibrato_wander = Some(SmoothNoise::new(sr, 1.5, 17));
                fx.jitter = Some((0.35, SmoothNoise::new(sr, 18.0, 7)));
                fx.tremolo = Some((0.06, Lfo::new(sr, 4.4)));
                fx.shimmer = Some((0.12, SmoothNoise::new(sr, 25.0, 11)));
                fx.filters.push(Biquad::high_pass(sr, 220.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 1800.0, 0.8, 3.0));
                fx.filters.push(Biquad::low_pass(sr, 5000.0, 0.707));
                fx.gain = 1.45;
            }
            VoicePreset::Deep => {
                fx.filters.push(Biquad::low_shelf(sr, 200.0, 4.0));
            }
            VoicePreset::Chipmunk => {}
            VoicePreset::Robot => {
                fx.ring = Some((Lfo::new(sr, 55.0), 1.0));
                fx.comb = Some(Comb::new(sr, 0.0065, 0.55));
                fx.filters.push(Biquad::high_pass(sr, 120.0, 0.707));
                fx.gain = 2.5;
            }
            VoicePreset::Monster => {
                fx.filters.push(Biquad::low_pass(sr, 2800.0, 0.707));
                fx.filters.push(Biquad::low_shelf(sr, 150.0, 6.0));
                fx.drive = 3.0;
                fx.gain = 0.42;
            }
            VoicePreset::Alien => {
                fx.vibrato = Some((0.6, Lfo::new(sr, 6.0)));
                fx.ring = Some((Lfo::new(sr, 420.0), 0.25));
                fx.gain = 1.55;
            }
            VoicePreset::Radio => {
                // Two stages each side give the steep band edges of a cheap speaker.
                fx.filters.push(Biquad::high_pass(sr, 450.0, 0.707));
                fx.filters.push(Biquad::high_pass(sr, 450.0, 0.707));
                fx.filters.push(Biquad::low_pass(sr, 3000.0, 0.707));
                fx.filters.push(Biquad::low_pass(sr, 3000.0, 0.707));
                fx.filters.push(Biquad::peaking(sr, 1500.0, 1.0, 6.0));
                fx.drive = 4.0;
                fx.gain = 0.4;
            }
            VoicePreset::Cave => {
                fx.echo = Some(Echo::new(sr, 0.17, 0.5, 0.45));
                fx.filters.push(Biquad::low_pass(sr, 5000.0, 0.707));
            }
        }

        if settings.uses_shifter() {
            let mut shifter = SpectralShifter::new(sample_rate);
            shifter.set_breath(breath);
            shifter.set_params(semitones_to_ratio(pitch), semitones_to_ratio(formant));
            fx.shifter = Some(shifter);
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

    /// Person voices: recompute the shift from the tracked speaker pitch.
    fn retarget(&mut self) {
        let (Some((target_hz, target_formant)), Some(tracker)) =
            (self.target, self.tracker.as_ref())
        else {
            return;
        };
        let speaker = tracker.f0();
        let pitch = 12.0 * (target_hz / speaker).log2();
        // Bigger/lower voices have longer vocal tracts: roughly 0.26 st of
        // formant per semitone of average pitch (men ~110 Hz, women ~210 Hz,
        // formants ~18% apart).
        let speaker_formant = 0.26 * 12.0 * (speaker / 110.0).log2();
        self.pitch_semitones = (pitch.clamp(-18.0, 18.0) + self.user_pitch).clamp(-24.0, 24.0);
        self.formant_semitones = ((target_formant - speaker_formant).clamp(-6.0, 6.0)
            + self.user_formant)
            .clamp(-10.0, 10.0);
    }

    /// The speaker pitch a person voice is currently adapting to, in Hz.
    pub fn speaker_f0(&self) -> Option<f32> {
        self.tracker.as_ref().map(SpeakerTracker::f0)
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let mut s = x;

        if let Some(tracker) = self.tracker.as_mut() {
            if tracker.push(x) {
                self.retarget();
            }
        }

        // Modulators run every sample so their rates stay exact.
        let mut semis = self.pitch_semitones;
        if let Some((depth, lfo)) = self.vibrato.as_mut() {
            let extent = match self.vibrato_wander.as_mut() {
                Some(w) => 0.6 + 0.4 * w.next(),
                None => 1.0,
            };
            semis += *depth * extent * lfo.next();
        }
        if let Some((depth, noise)) = self.jitter.as_mut() {
            semis += *depth * noise.next();
        }

        if let Some(shifter) = self.shifter.as_mut() {
            if self.param_countdown == 0 {
                shifter.set_params(
                    semitones_to_ratio(semis),
                    semitones_to_ratio(self.formant_semitones),
                );
                self.param_countdown = 32;
            }
            self.param_countdown -= 1;
            s = shifter.tick(s);
        }

        if let Some((depth, lfo)) = self.tremolo.as_mut() {
            s *= 1.0 - *depth * (0.5 + 0.5 * lfo.next());
        }
        if let Some((depth, noise)) = self.shimmer.as_mut() {
            s *= 1.0 + *depth * noise.next();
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

/// Follows the speaker's average pitch, so person voices can aim at an
/// absolute target (a woman's voice is ~210 Hz whoever is speaking).
///
/// Runs a small YIN pitch detector on a 12 kHz copy of the input every
/// 20 ms and keeps a slow average of voiced frames. Only the average moves
/// the shift, so the speaker's own intonation is preserved.
pub struct SpeakerTracker {
    decim: usize,
    decim_acc: f32,
    decim_n: usize,
    buf: Vec<f32>,
    pos: usize,
    filled: usize,
    hop: usize,
    since: usize,
    diff: Vec<f32>,
    log_f0: f32,
    voiced: u32,
}

/// Assumed speaker pitch before any voice is heard (adult male).
const DEFAULT_SPEAKER_HZ: f32 = 120.0;

impl SpeakerTracker {
    pub fn new(sample_rate: f32) -> Self {
        let decim = ((sample_rate / 12_000.0).round() as usize).max(1);
        let rate = sample_rate / decim as f32;
        let len = (rate * 0.045) as usize;
        let max_lag = (rate / 65.0) as usize;
        Self {
            decim,
            decim_acc: 0.0,
            decim_n: 0,
            buf: vec![0.0; len],
            pos: 0,
            filled: 0,
            hop: (rate * 0.02) as usize,
            since: 0,
            diff: vec![0.0; max_lag + 1],
            log_f0: DEFAULT_SPEAKER_HZ.ln(),
            voiced: 0,
        }
    }

    /// Current estimate in Hz.
    pub fn f0(&self) -> f32 {
        self.log_f0.exp()
    }

    /// Feeds one input sample. Returns true when the estimate was updated.
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        self.decim_acc += x;
        self.decim_n += 1;
        if self.decim_n < self.decim {
            return false;
        }
        let v = self.decim_acc / self.decim as f32;
        self.decim_acc = 0.0;
        self.decim_n = 0;

        let len = self.buf.len();
        self.buf[self.pos] = v;
        self.pos = (self.pos + 1) % len;
        self.filled = (self.filled + 1).min(len);
        self.since += 1;
        if self.since < self.hop || self.filled < len {
            return false;
        }
        self.since = 0;
        self.analyse()
    }

    fn analyse(&mut self) -> bool {
        let len = self.buf.len();
        let max_lag = self.diff.len() - 1;
        let rate = len as f32 / 0.045;
        let min_lag = (rate / 500.0) as usize;
        let w = len - max_lag;
        // Oldest-first view of the ring buffer.
        let at = |i: usize| self.buf[(self.pos + i) % len];

        let mut energy = 0.0;
        for i in 0..w {
            energy += at(i) * at(i);
        }
        if (energy / w as f32).sqrt() < 0.01 {
            return false;
        }

        // YIN difference function + cumulative mean normalisation.
        let mut running = 0.0;
        let mut best: Option<usize> = None;
        for (lag, slot) in self.diff.iter_mut().enumerate().skip(1) {
            let mut d = 0.0;
            for i in 0..w {
                let e = self.buf[(self.pos + i) % len] - self.buf[(self.pos + i + lag) % len];
                d += e * e;
            }
            running += d;
            *slot = d * lag as f32 / running.max(1e-12);
        }
        for lag in min_lag..max_lag {
            if self.diff[lag] < 0.25 {
                let mut l = lag;
                while l + 1 < max_lag && self.diff[l + 1] < self.diff[l] {
                    l += 1;
                }
                best = Some(l);
                break;
            }
        }
        let Some(lag) = best else { return false };
        let lf = (rate / lag as f32).ln();

        if self.voiced < 8 {
            // Quick start: plain average of the first frames.
            self.log_f0 = if self.voiced == 0 {
                lf
            } else {
                (self.log_f0 * self.voiced as f32 + lf) / (self.voiced + 1) as f32
            };
        } else {
            // Ignore octave errors far from the established voice.
            if (lf - self.log_f0).abs() > 0.6 {
                return false;
            }
            self.log_f0 += (lf - self.log_f0) * 0.03;
        }
        self.voiced += 1;
        true
    }
}

/// Smoothly wandering random value in about [-1, 1] (low-passed noise),
/// used for natural irregularity.
struct SmoothNoise {
    state: u32,
    target: f32,
    value: f32,
    countdown: u32,
    period: u32,
    smooth: f32,
}

impl SmoothNoise {
    fn new(sample_rate: f32, rate_hz: f32, seed: u32) -> Self {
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
    fn next(&mut self) -> f32 {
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

    fn high_shelf(sr: f32, freq: f32, gain_db: f32) -> Self {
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
        // Voice-like: a harmonic series, not a lone sine (which has no
        // spectral envelope for formant preservation to keep).
        let input: Vec<f32> = (0..SR as usize)
            .map(|i| {
                (1..=20)
                    .map(|h| (i as f32 * 120.0 * h as f32 * TAU / SR as f32).sin() / h as f32)
                    .sum::<f32>()
                    * 0.2
            })
            .collect();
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
    fn pitch_and_formant_voices_use_the_shifter() {
        for p in [
            VoicePreset::Girl,
            VoicePreset::Boy,
            VoicePreset::Child,
            VoicePreset::Old,
            VoicePreset::Deep,
            VoicePreset::Chipmunk,
            VoicePreset::Monster,
            VoicePreset::Alien,
        ] {
            let s = VoiceSettings::new(p);
            assert!(s.uses_shifter(), "{p:?}");
            assert!(VoiceEffect::new(s, SR).shifter.is_some());
            assert_eq!(s.latency_ms(), 30.0);
        }
        for p in [
            VoicePreset::Natural,
            VoicePreset::Robot,
            VoicePreset::Radio,
            VoicePreset::Cave,
        ] {
            let s = VoiceSettings::new(p);
            assert!(!s.uses_shifter(), "{p:?}");
            assert_eq!(s.latency_ms(), 0.0);
        }
        let nudged = VoiceSettings {
            formant_semitones: 2.0,
            ..VoiceSettings::new(VoicePreset::Robot)
        };
        assert!(nudged.uses_shifter());
        assert!(!VoiceSettings {
            formant_semitones: 1.0,
            ..VoiceSettings::new(VoicePreset::Natural)
        }
        .is_neutral());
    }

    /// Voice-like test signal: harmonic series at `f0`.
    fn harmonics(f0: f32, secs: f32) -> Vec<f32> {
        (0..(SR as f32 * secs) as usize)
            .map(|i| {
                (1..=25)
                    .map(|h| (i as f32 * f0 * h as f32 * TAU / SR as f32).sin() / h as f32)
                    .sum::<f32>()
                    * 0.15
            })
            .collect()
    }

    #[test]
    fn person_voices_reach_their_target_from_any_speaker() {
        for speaker in [110.0, 210.0] {
            let input = harmonics(speaker, 2.5);
            for preset in [
                VoicePreset::Girl,
                VoicePreset::Woman,
                VoicePreset::Boy,
                VoicePreset::Child,
                VoicePreset::OldWoman,
                VoicePreset::Old,
            ] {
                let (target, _) = preset.person_target().unwrap();
                let out = run(VoiceSettings::new(preset), &input);
                // After the tracker has settled.
                let f = dominant_freq(&out[SR as usize * 3 / 2..], 60.0, 400.0);
                assert!(
                    (f - target).abs() < target * 0.05,
                    "{preset:?} from {speaker} Hz: got {f} Hz, want {target}"
                );
            }
        }
    }

    #[test]
    fn high_shelf_cuts_highs_and_keeps_lows() {
        let gain = |freq: f32| {
            let mut f = Biquad::high_shelf(SR as f32, 2500.0, -3.0);
            let out: Vec<f32> = sine(freq, 0.5, 0.5).iter().map(|&x| f.tick(x)).collect();
            rms(&out[SR as usize / 10..]) / rms(&sine(freq, 0.5, 0.5)[SR as usize / 10..])
        };
        assert!((gain(200.0) - 1.0).abs() < 0.03, "low {}", gain(200.0));
        let hi = 20.0 * gain(8000.0).log10();
        assert!((-3.3..-2.6).contains(&hi), "high {hi} dB");
    }

    #[test]
    fn speaker_tracker_finds_the_voice_pitch() {
        for f0 in [95.0, 130.0, 210.0, 280.0] {
            let mut t = SpeakerTracker::new(SR as f32);
            for x in harmonics(f0, 2.0) {
                t.push(x);
            }
            assert!((t.f0() - f0).abs() < f0 * 0.03, "{f0} -> {}", t.f0());
        }
        // Silence keeps the default.
        let mut t = SpeakerTracker::new(SR as f32);
        for _ in 0..SR {
            t.push(0.0);
        }
        assert_eq!(t.f0().round(), 120.0);
    }

    #[test]
    fn woman_voice_barely_changes_a_woman() {
        let fx = {
            let mut fx = VoiceEffect::new(VoiceSettings::new(VoicePreset::Woman), SR);
            for x in harmonics(200.0, 2.0) {
                fx.tick(x);
            }
            fx
        };
        assert!(
            fx.pitch_semitones.abs() < 0.5,
            "pitch {}",
            fx.pitch_semitones
        );
        assert!(
            fx.formant_semitones.abs() < 0.5,
            "formant {}",
            fx.formant_semitones
        );
        assert!((fx.speaker_f0().unwrap() - 200.0).abs() < 6.0);
    }

    #[test]
    fn extreme_pitch_is_clamped() {
        let s = VoiceSettings {
            preset: VoicePreset::Natural,
            pitch_semitones: 40.0,
            formant_semitones: 0.0,
        };
        let fx = VoiceEffect::new(s, SR);
        assert_eq!(fx.pitch_semitones, 12.0);
        let s = VoiceSettings {
            formant_semitones: -20.0,
            ..VoiceSettings::new(VoicePreset::Natural)
        };
        assert_eq!(VoiceEffect::new(s, SR).formant_semitones, -6.0);
    }
}
