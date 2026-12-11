#![allow(clippy::field_reassign_with_default)]

use super::*;
use crate::voice::{VoicePreset, VoiceSettings};
use std::f32::consts::TAU;

const SR: u32 = 48_000;

/// Voice-like harmonic signal.
fn voice(f0: f32, secs: f32, amp: f32) -> Vec<f32> {
    (0..(SR as f32 * secs) as usize)
        .map(|i| {
            (1..=20)
                .map(|h| (i as f32 * f0 * h as f32 * TAU / SR as f32).sin() / h as f32)
                .sum::<f32>()
                * amp
        })
        .collect()
}

fn run(chain: &mut Chain, input: &[f32]) -> Vec<f32> {
    let mut out = Vec::new();
    chain.process(input, &mut out);
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn diff(a: &[f32], b: &[f32]) -> f32 {
    rms(&a.iter().zip(b).map(|(x, y)| x - y).collect::<Vec<_>>())
}

fn dominant(signal: &[f32], lo: f32, hi: f32) -> f32 {
    let mut best = (0.0, 0.0);
    let mut f = lo;
    while f <= hi {
        let w = TAU * f / SR as f32;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &x in signal {
            let s0 = x + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let p = s1 * s1 + s2 * s2 - c * s1 * s2;
        if p > best.1 {
            best = (f, p);
        }
        f += 2.0;
    }
    best.0
}

#[test]
fn default_chain_is_transparent() {
    let input = voice(150.0, 0.5, 0.05);
    let out = run(&mut Chain::new(SR, ChainParams::default()), &input);
    assert!(diff(&out, &input) < 1e-6);
}

#[test]
fn every_effect_changes_the_sound_and_stays_bounded() {
    let input = voice(150.0, 1.0, 0.06);
    type Enable = (&'static str, fn(&mut EffectsParams));
    let enable: [Enable; 9] = [
        ("robot", |e| e.robot.enabled = true),
        ("vocoder", |e| e.vocoder.enabled = true),
        ("radio", |e| e.radio.enabled = true),
        ("megaphone", |e| e.megaphone.enabled = true),
        ("distortion", |e| e.distortion.enabled = true),
        ("chorus", |e| e.chorus.enabled = true),
        ("flanger", |e| e.flanger.enabled = true),
        ("echo", |e| e.echo.enabled = true),
        ("reverb", |e| e.reverb.enabled = true),
    ];
    for (name, on) in enable {
        let mut p = ChainParams::default();
        on(&mut p.effects);
        let out = run(&mut Chain::new(SR, p), &input);
        let d = diff(&out[24_000..], &input[24_000..]) / rms(&input[24_000..]);
        assert!(d > 0.1, "{name} barely changed the signal ({d})");
        assert!(
            out.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
            "{name} out of range"
        );
        assert!(rms(&out[24_000..]) > 0.005, "{name} went silent");
    }
}

#[test]
fn gains_and_mix_work() {
    let input = voice(150.0, 0.5, 0.05);
    let mut p = ChainParams::default();
    p.input_gain_db = 6.0;
    p.output_gain_db = 6.0;
    let out = run(&mut Chain::new(SR, p), &input);
    let g = rms(&out[12_000..]) / rms(&input[12_000..]);
    assert!((g - 4.0).abs() < 0.1, "gain {g}");

    // Mix 0 = dry, even with a heavy voice and effect.
    let mut p = ChainParams::default();
    p.mix = 0.0;
    p.voice = VoiceSettings::new(VoicePreset::Monster);
    p.effects.robot.enabled = true;
    let mut chain = Chain::new(SR, p);
    let latency = chain.voice.as_ref().unwrap().latency_samples();
    let out = run(&mut chain, &input);
    assert!(
        diff(
            &out[12_000..],
            &input[12_000 - latency..input.len() - latency]
        ) < 1e-3
    );
}

#[test]
fn pitch_slider_changes_pitch_live() {
    let input = voice(150.0, 2.0, 0.05);
    let mut p = ChainParams::default();
    p.voice.pitch_semitones = 7.0;
    let mut chain = Chain::new(SR, p.clone());
    let a = run(&mut chain, &input[..48_000]);
    assert!((dominant(&a[24_000..], 100.0, 400.0) - 150.0 * 1.4983).abs() < 6.0);

    // Same character, new pitch: retuned in place (no new shifter).
    p.voice.pitch_semitones = -5.0;
    chain.set_params(&p);
    assert!(chain.fading_voice.is_none());
    let b = run(&mut chain, &input[48_000..]);
    assert!((dominant(&b[24_000..], 60.0, 300.0) - 150.0 * 0.7492).abs() < 5.0);
}

#[test]
fn formant_slider_changes_the_spectrum() {
    let input = voice(150.0, 1.0, 0.05);
    let mut p = ChainParams::default();
    p.voice.formant_semitones = 5.0;
    let out = run(&mut Chain::new(SR, p), &input);
    let base = run(&mut Chain::new(SR, ChainParams::default()), &input);
    let centroid = |x: &[f32]| {
        let spec: Vec<f32> = (1..60)
            .map(|h| {
                let f = h as f32 * 100.0;
                let w = TAU * f / SR as f32;
                let c = 2.0 * w.cos();
                let (mut s1, mut s2) = (0.0f32, 0.0f32);
                for &v in x {
                    let s0 = v + c * s1 - s2;
                    s2 = s1;
                    s1 = s0;
                }
                (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0)
            })
            .collect();
        spec.iter()
            .enumerate()
            .map(|(i, p)| (i + 1) as f32 * 100.0 * p)
            .sum::<f32>()
            / spec.iter().sum::<f32>()
    };
    assert!(centroid(&out[24_000..]) > centroid(&base[24_000..]) * 1.15);
}

#[test]
fn gate_silences_background_noise() {
    let mut p = ChainParams::default();
    p.gate.enabled = true;
    p.gate.threshold_db = -40.0;
    let noise = voice(150.0, 1.0, 0.0005);
    let out = run(&mut Chain::new(SR, p), &noise);
    assert!(rms(&out[24_000..]) < rms(&noise[24_000..]) * 0.05);
}

#[test]
fn bypass_returns_the_raw_microphone() {
    let mut p = ChainParams::default();
    p.effects.megaphone.enabled = true;
    p.input_gain_db = 10.0;
    let mut chain = Chain::new(SR, p);
    let input = voice(150.0, 0.5, 0.05);
    chain.set_bypass(true);
    let out = run(&mut chain, &input);
    assert!(diff(&out[4_800..], &input[4_800..]) < 1e-4);
    chain.set_bypass(false);
    let out = run(&mut chain, &input);
    assert!(diff(&out[4_800..], &input[4_800..]) > 0.01);
}

#[test]
fn meters_report_levels_and_clipping() {
    let mut p = ChainParams::default();
    p.output_gain_db = 12.0;
    let mut chain = Chain::new(SR, p);
    let mut input = voice(150.0, 0.2, 0.1);
    input[100] = 1.0;
    let out = run(&mut chain, &input);
    let m = chain.take_meters();
    assert!(m.input_clipped && m.output_clipped);
    assert!(m.input_peak >= 0.99 && m.output_peak > 1.0);
    assert!(
        out.iter().all(|s| s.abs() <= 1.0),
        "limiter keeps output in range"
    );
    let m2 = chain.take_meters();
    assert!(
        !m2.input_clipped && m2.input_peak == 0.0,
        "meters reset after reading"
    );
}

#[test]
fn toggling_an_effect_does_not_click() {
    let input = voice(150.0, 1.0, 0.05);
    let mut p = ChainParams::default();
    let mut chain = Chain::new(SR, p.clone());
    let mut out = run(&mut chain, &input[..24_000]);
    p.effects.distortion.enabled = true;
    p.effects.distortion.drive = 1.0;
    chain.set_params(&p);
    out.extend(run(&mut chain, &input[24_000..]));
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let steady = step(&out[30_000..47_000]);
    let around = step(&out[23_000..26_000]);
    assert!(
        around <= steady * 1.2,
        "toggle step {around} vs steady {steady}"
    );
}

#[test]
fn compressor_reports_gain_reduction() {
    let mut p = ChainParams::default();
    p.compressor.enabled = true;
    p.compressor.threshold_db = -30.0;
    p.compressor.ratio = 8.0;
    let mut chain = Chain::new(SR, p);
    run(&mut chain, &voice(150.0, 0.5, 0.2));
    assert!(chain.take_meters().compressor_db < -6.0);
}
