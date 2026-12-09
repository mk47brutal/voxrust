//! Command-line host for VoxRust.
//!
//! ```text
//! voxrust devices
//! voxrust models [DIR]
//! voxrust run [--input NAME] [--output NAME] [--model FILE.onnx]
//!             [--model-rate HZ] [--model-output-rate HZ] [--chunk-ms MS]
//!             [--onnx-runtime PATH]
//! ```

use anyhow::{bail, Context, Result};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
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
         USAGE:\n  voxrust devices\n  voxrust models [DIR]\n  voxrust run [OPTIONS]\n\n\
         RUN OPTIONS:\n  --input NAME            capture device (default: system default)\n  \
         --output NAME           playback device, e.g. a virtual cable (default: system default)\n  \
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
    println!("Press Enter to stop.");

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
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

    engine.stop();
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
    fn rejects_model_options_without_model() {
        assert!(parse_run_args(args("--chunk-ms 10")).is_err());
        assert!(parse_run_args(args("--bogus")).is_err());
        assert!(parse_run_args(args("--input")).is_err());
    }
}
