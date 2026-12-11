//! Command-line host for VoxRust.
//!
//! ```text
//! voxrust devices
//! voxrust voices
//! voxrust models [DIR]
//! voxrust render IN.wav OUT.wav --voice NAME [--pitch SEMITONES] [--formant SEMITONES]
//! voxrust run [--input NAME] [--output NAME] [--voice NAME] [--pitch SEMITONES]
//!             [--model FILE.onnx] [--model-rate HZ] [--model-output-rate HZ]
//!             [--chunk-ms MS] [--onnx-runtime PATH]
//! ```

use anyhow::{bail, Context, Result};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use voxrust::voice::{VoicePreset, VoiceSettings};
use voxrust::{audio, voice, Engine, EngineConfig, ModelConfig};

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "voxrust=info".into()),
        )
        .init();

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("devices") => print_devices(),
        Some("voices") => {
            print_voices();
            Ok(())
        }
        Some("presets") => {
            for p in voxrust::presets::builtin_presets() {
                println!("  {:<10} {}", p.id, p.name);
            }
            Ok(())
        }
        Some("render") => render(args.collect()),
        Some("models") => print_models(args.next().unwrap_or_else(|| "models".into())),
        Some("run") | None => run(parse_run_args(args)?),
        Some("-h" | "--help" | "help") => {
            print_help();
            Ok(())
        }
        Some(other) => {
            print_help();
            bail!("unknown command: {other}")
        }
    }
}

fn print_help() {
    println!(
        "VoxRust - local real-time voice conversion\n\n\
         USAGE:\n  voxrust devices\n  voxrust voices\n  voxrust models [DIR]\n  \
         voxrust render IN.wav OUT.wav --voice NAME [--pitch SEMITONES]\n  voxrust run [OPTIONS]\n\n\
         RUN OPTIONS:\n  --input NAME            capture device (default: system default)\n  \
         --output NAME           playback device, e.g. a virtual cable (default: system default)\n  \
         --preset ID             starting preset (see `voxrust presets`)\n  \
         --voice NAME            built-in voice (see `voxrust voices`)\n  \
         --pitch SEMITONES       extra pitch shift, -12 to 12\n  \
         --formant SEMITONES     extra formant shift, -6 to 6 (+ smaller/younger, - bigger/older)\n  \
         --model FILE            ONNX model; omit for passthrough\n  \
         --model-rate HZ         model input sample rate (default 16000)\n  \
         --model-output-rate HZ  model output sample rate (default: same as input)\n  \
         --chunk-ms MS           audio per inference call (default 20)\n  \
         --onnx-runtime PATH     path to onnxruntime.dll"
    );
}

fn print_devices() -> Result<()> {
    println!("Input devices:");
    for d in audio::list_input_devices()? {
        let mark = if d.is_default { "*" } else { " " };
        println!(
            " {mark} {}  ({} ch, {} Hz, {})",
            d.name, d.channels, d.sample_rate, d.sample_format
        );
    }
    println!("\nOutput devices:");
    for d in audio::list_output_devices()? {
        let mark = if d.is_default { "*" } else { " " };
        println!(
            " {mark} {}  ({} ch, {} Hz, {})",
            d.name, d.channels, d.sample_rate, d.sample_format
        );
    }
    Ok(())
}

fn print_voices() {
    println!("Built-in voices:");
    for v in voice::list_voices() {
        println!("  {:<10} {}", v.id, v.description);
    }
}

/// Parses `--voice` / `--pitch` / `--formant` into settings. Shifts alone
/// mean Natural.
fn voice_settings(
    preset: Option<String>,
    pitch: Option<f32>,
    formant: Option<f32>,
) -> Result<Option<VoiceSettings>> {
    let preset = match preset {
        Some(name) => Some(VoicePreset::from_id(&name).with_context(|| {
            format!("unknown voice '{name}' (run `voxrust voices` for the list)")
        })?),
        None => None,
    };
    if let Some(p) = pitch {
        anyhow::ensure!(
            (-12.0..=12.0).contains(&p),
            "--pitch must be between -12 and 12"
        );
    }
    if let Some(f) = formant {
        anyhow::ensure!(
            (-6.0..=6.0).contains(&f),
            "--formant must be between -6 and 6"
        );
    }
    Ok(match (preset, pitch, formant) {
        (None, None, None) => None,
        (preset, pitch, formant) => Some(VoiceSettings {
            preset: preset.unwrap_or(VoicePreset::Natural),
            pitch_semitones: pitch.unwrap_or(0.0),
            formant_semitones: formant.unwrap_or(0.0),
        }),
    })
}

/// Applies a built-in voice to a WAV file (any channel count; output is mono).
fn render(args: Vec<String>) -> Result<()> {
    let mut paths = Vec::new();
    let (mut preset, mut pitch, mut formant) = (None, None, None);
    let mut chain_preset: Option<voxrust::chain::ChainParams> = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--voice" => preset = Some(it.next().context("--voice needs a value")?),
            "--preset" => {
                let id = it.next().context("--preset needs a value")?;
                chain_preset = Some(
                    voxrust::presets::builtin_presets()
                        .into_iter()
                        .find(|p| p.id.eq_ignore_ascii_case(&id))
                        .with_context(|| format!("unknown preset '{id}'"))?
                        .params,
                );
            }
            "--pitch" => {
                pitch = Some(
                    it.next()
                        .context("--pitch needs a value")?
                        .parse()
                        .context("--pitch")?,
                )
            }
            "--formant" => {
                formant = Some(
                    it.next()
                        .context("--formant needs a value")?
                        .parse()
                        .context("--formant")?,
                )
            }
            _ if arg.starts_with("--") => bail!("unknown option: {arg}"),
            _ => paths.push(arg),
        }
    }
    let [input, output] = <[String; 2]>::try_from(paths).map_err(|_| {
        anyhow::anyhow!("usage: voxrust render IN.wav OUT.wav [--preset ID] [--voice NAME] [--pitch N] [--formant N]")
    })?;
    let voice = voice_settings(preset, pitch, formant)?;
    anyhow::ensure!(
        voice.is_some() || chain_preset.is_some(),
        "choose a --preset, --voice, --pitch and/or --formant"
    );
    let mut params = chain_preset.unwrap_or_default();
    if let Some(v) = voice {
        params.voice = v;
    }

    let mut reader =
        hound::WavReader::open(&input).with_context(|| format!("failed to open {input}"))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    };
    let mono: Vec<f32> = samples
        .chunks(channels)
        .map(|f| f.iter().sum::<f32>() / channels as f32)
        .collect();

    let mut chain = voxrust::chain::Chain::new(spec.sample_rate, params);
    let mut processed = Vec::new();
    chain.process(&mono, &mut processed);

    let out_spec = hound::WavSpec {
        channels: 1,
        sample_rate: spec.sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&output, out_spec)
        .with_context(|| format!("failed to create {output}"))?;
    for s in processed {
        writer.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
    }
    writer.finalize()?;
    println!("Wrote {output}");
    Ok(())
}

fn print_models(dir: String) -> Result<()> {
    let models = voice::discover_models(&dir)?;
    if models.is_empty() {
        println!("No .onnx models in {dir}");
    }
    for m in models {
        println!("{}  {}", m.name, m.path.display());
    }
    Ok(())
}

fn parse_run_args(mut args: impl Iterator<Item = String>) -> Result<EngineConfig> {
    let mut config = EngineConfig::default();
    let mut model_rate = None;
    let mut model_out_rate = None;
    let mut chunk_ms = None;
    let (mut preset, mut pitch, mut formant) = (None, None, None);

    while let Some(flag) = args.next() {
        let mut value = || args.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--input" => config.input_device = Some(value()?),
            "--output" => config.output_device = Some(value()?),
            "--model" => config.model = Some(ModelConfig::new(value()?)),
            "--model-rate" => model_rate = Some(value()?.parse().context("--model-rate")?),
            "--model-output-rate" => {
                model_out_rate = Some(value()?.parse().context("--model-output-rate")?)
            }
            "--chunk-ms" => chunk_ms = Some(value()?.parse().context("--chunk-ms")?),
            "--onnx-runtime" => config.onnx_runtime = Some(value()?.into()),
            "--voice" => preset = Some(value()?),
            "--preset" => {
                let id = value()?;
                let p = voxrust::presets::builtin_presets()
                    .into_iter()
                    .find(|p| p.id.eq_ignore_ascii_case(&id))
                    .with_context(|| format!("unknown preset '{id}' (run `voxrust presets`)"))?;
                config.params = p.params;
            }
            "--pitch" => pitch = Some(value()?.parse().context("--pitch")?),
            "--formant" => formant = Some(value()?.parse().context("--formant")?),
            other => bail!("unknown option: {other}"),
        }
    }

    if let Some(model) = config.model.as_mut() {
        if let Some(rate) = model_rate {
            model.input_rate = rate;
            model.output_rate = rate;
        }
        if let Some(rate) = model_out_rate {
            model.output_rate = rate;
        }
        if let Some(ms) = chunk_ms {
            model.chunk_ms = ms;
        }
    } else if model_rate.is_some() || model_out_rate.is_some() || chunk_ms.is_some() {
        bail!("--model-rate, --model-output-rate and --chunk-ms need --model");
    }

    if let Some(v) = voice_settings(preset, pitch, formant)? {
        config.params.voice = v;
    }
    Ok(config)
}

fn run(config: EngineConfig) -> Result<()> {
    let engine = Engine::start(config)?;
    let info = engine.info().clone();

    println!("VoxRust");
    println!("Input:     {} ({} Hz)", info.input_device, info.input_rate);
    println!(
        "Output:    {} ({} Hz)",
        info.output_device, info.output_rate
    );
    println!("Converter: {}", info.converter);
    println!(
        "Voice:     {}",
        engine.voice().map(|v| v.preset.label()).unwrap_or("None")
    );
    println!("Type a voice name and press Enter to switch (`voices` lists them); press Enter on an empty line to stop.");

    let engine = Arc::new(engine);
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        let engine = engine.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let cmd = line.trim();
                if cmd.is_empty() {
                    break;
                }
                if cmd == "voices" {
                    print_voices();
                    continue;
                }
                match VoicePreset::from_id(cmd) {
                    Some(preset) => {
                        // Keep the user's pitch/formant offsets across switches.
                        let current = engine.voice().unwrap_or(VoiceSettings::new(preset));
                        engine.set_voice(Some(VoiceSettings { preset, ..current }));
                        println!("Voice: {}", preset.label());
                    }
                    None => println!("Unknown voice '{cmd}'. Type `voices` for the list."),
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
    }

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        let s = engine.status();
        tracing::info!(
            "level {:.2} | latency ~{:.0} ms | inference {:.1} ms | dropped {:.0} ms | underrun {:.0} ms",
            s.input_level, s.latency_ms, s.inference_ms, s.dropped_ms, s.underrun_ms
        );
    }

    match Arc::try_unwrap(engine) {
        Ok(engine) => engine.stop(),
        Err(engine) => drop(engine), // input thread still holds a handle; Drop stops audio
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> impl Iterator<Item = String> + '_ {
        s.split_whitespace().map(String::from)
    }

    #[test]
    fn parses_model_options() {
        let c = parse_run_args(args(
            "--input Mic --model v.onnx --model-rate 40000 --chunk-ms 50",
        ))
        .unwrap();
        assert_eq!(c.input_device.as_deref(), Some("Mic"));
        let m = c.model.unwrap();
        assert_eq!(
            (m.input_rate, m.output_rate, m.chunk_ms),
            (40_000, 40_000, 50)
        );
    }

    #[test]
    fn parses_voice_and_preset_options() {
        let c = parse_run_args(args("--voice robot --pitch -3")).unwrap();
        assert_eq!(
            c.params.voice,
            VoiceSettings {
                pitch_semitones: -3.0,
                ..VoiceSettings::new(VoicePreset::Robot)
            }
        );
        let c = parse_run_args(args("--voice girl --formant -1.5")).unwrap();
        assert_eq!(c.params.voice.formant_semitones, -1.5);
        assert!(parse_run_args(args("--formant 9")).is_err());
        let c = parse_run_args(args("--pitch 5")).unwrap();
        assert_eq!(c.params.voice.preset, VoicePreset::Natural);
        assert!(parse_run_args(args("--voice nope")).is_err());
        assert!(parse_run_args(args("--pitch 30")).is_err());
        assert!(parse_run_args(args("")).unwrap().params.voice.is_neutral());

        let c = parse_run_args(args("--preset robot")).unwrap();
        assert!(c.params.effects.robot.enabled);
        // A voice option on top of a preset changes only the voice.
        let c = parse_run_args(args("--preset megaphone --pitch 4")).unwrap();
        assert!(c.params.effects.megaphone.enabled);
        assert_eq!(c.params.voice.pitch_semitones, 4.0);
        assert!(parse_run_args(args("--preset nope")).is_err());
    }

    #[test]
    fn rejects_model_options_without_model() {
        assert!(parse_run_args(args("--chunk-ms 10")).is_err());
        assert!(parse_run_args(args("--bogus")).is_err());
        assert!(parse_run_args(args("--input")).is_err());
    }
}
