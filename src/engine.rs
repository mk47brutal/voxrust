//! Owns a running capture -> conversion -> playback session.
//!
//! cpal streams cannot move between threads, so the engine builds and holds
//! them on a dedicated control thread. [`Engine`] itself is `Send + Sync`
//! and can live in the desktop app's shared state.

use crate::audio::{self, output::OutputCounters};
use crate::voice::{
    self, ConversionWorker, OnnxMonoConverter, PassthroughConverter, VoiceConverter, VoiceSettings,
    WorkerConfig, WorkerCounters,
};
use anyhow::{Context, Result};
use cpal::traits::DeviceTrait;
use ringbuf::{traits::Split, HeapRb};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{
    atomic::Ordering,
    mpsc::{self, Sender},
    Arc, Mutex,
};
use std::thread::JoinHandle;

/// Largest playback backlog before new audio is dropped.
const MAX_BUFFERED_MS: u32 = 120;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineConfig {
    /// Capture device name; `None` uses the system default.
    pub input_device: Option<String>,
    /// Playback device name; `None` uses the system default. Choose a virtual
    /// cable here to route converted audio into other applications.
    pub output_device: Option<String>,
    /// Voice model; `None` runs the passthrough converter.
    pub model: Option<ModelConfig>,
    /// Built-in voice applied after the model (or to the raw microphone
    /// when there is no model). Can be changed live with [`Engine::set_voice`].
    #[serde(default)]
    pub voice: Option<VoiceSettings>,
    /// Explicit path to `onnxruntime.dll`.
    pub onnx_runtime: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelConfig {
    pub path: PathBuf,
    /// Sample rate the model expects.
    #[serde(default = "default_model_rate")]
    pub input_rate: u32,
    /// Sample rate the model produces.
    #[serde(default = "default_model_rate")]
    pub output_rate: u32,
    /// Audio per inference call in milliseconds. Larger chunks lower CPU use
    /// but add latency.
    #[serde(default = "default_chunk_ms")]
    pub chunk_ms: u32,
}

fn default_model_rate() -> u32 {
    16_000
}

fn default_chunk_ms() -> u32 {
    20
}

impl ModelConfig {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            input_rate: default_model_rate(),
            output_rate: default_model_rate(),
            chunk_ms: default_chunk_ms(),
        }
    }
}

/// Facts about a session, fixed once it has started.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub input_device: String,
    pub output_device: String,
    pub input_rate: u32,
    pub output_rate: u32,
    pub converter: String,
    /// Latency added by fixed buffering (capture block + model chunk +
    /// resampler delay), in milliseconds.
    pub base_latency_ms: f32,
}

/// Live measurements for the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub running: bool,
    pub info: Option<EngineInfo>,
    pub voice: Option<VoiceSettings>,
    pub input_level: f32,
    pub inference_ms: f32,
    pub buffered_ms: f32,
    /// Estimated microphone-to-speaker latency.
    pub latency_ms: f32,
    pub blocks: u64,
    pub dropped_ms: f32,
    pub underrun_ms: f32,
    pub errors: u64,
}

impl EngineStatus {
    pub fn stopped() -> Self {
        Self {
            running: false,
            info: None,
            voice: None,
            input_level: 0.0,
            inference_ms: 0.0,
            buffered_ms: 0.0,
            latency_ms: 0.0,
            blocks: 0,
            dropped_ms: 0.0,
            underrun_ms: 0.0,
            errors: 0,
        }
    }
}

pub struct Engine {
    info: EngineInfo,
    voice_tx: Mutex<Sender<Option<VoiceSettings>>>,
    voice: Mutex<Option<VoiceSettings>>,
    worker_counters: Arc<WorkerCounters>,
    output_counters: Arc<OutputCounters>,
    stop_tx: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Opens devices, loads the model and starts audio. Returns once audio is
    /// flowing, or with the first error encountered.
    pub fn start(config: EngineConfig) -> Result<Self> {
        let worker_counters = Arc::new(WorkerCounters::default());
        let output_counters = Arc::new(OutputCounters::default());
        let (ready_tx, ready_rx) = mpsc::channel::<Result<EngineInfo>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (voice_tx, voice_rx) = mpsc::channel::<Option<VoiceSettings>>();
        let voice = config.voice;

        let wc = worker_counters.clone();
        let oc = output_counters.clone();
        let thread = std::thread::Builder::new()
            .name("voxrust-engine".into())
            .spawn(move || match run_session(&config, voice_rx, wc, oc) {
                Ok((info, session)) => {
                    let _ = ready_tx.send(Ok(info));
                    // Hold the streams until asked to stop (or the Engine is dropped).
                    let _ = stop_rx.recv();
                    drop(session);
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                }
            })
            .context("failed to start engine thread")?;

        let info = ready_rx
            .recv()
            .context("engine thread exited during startup")??;

        Ok(Self {
            info,
            voice_tx: Mutex::new(voice_tx),
            voice: Mutex::new(voice),
            worker_counters,
            output_counters,
            stop_tx: Some(stop_tx),
            thread: Some(thread),
        })
    }

    pub fn info(&self) -> &EngineInfo {
        &self.info
    }

    /// Switches the built-in voice without restarting audio.
    pub fn set_voice(&self, voice: Option<VoiceSettings>) {
        if let Ok(tx) = self.voice_tx.lock() {
            let _ = tx.send(voice);
        }
        if let Ok(mut current) = self.voice.lock() {
            *current = voice;
        }
    }

    pub fn voice(&self) -> Option<VoiceSettings> {
        self.voice.lock().ok().and_then(|v| *v)
    }

    pub fn status(&self) -> EngineStatus {
        let w = &self.worker_counters;
        let o = &self.output_counters;
        let out_rate = self.info.output_rate as f32;
        let to_ms = |samples: u64| samples as f32 * 1000.0 / out_rate;

        let inference_ms = w.last_inference_us.load(Ordering::Relaxed) as f32 / 1000.0;
        let buffered_ms = to_ms(o.buffered.load(Ordering::Relaxed));

        EngineStatus {
            running: true,
            info: Some(self.info.clone()),
            voice: self.voice(),
            input_level: w.input_peak(),
            inference_ms,
            buffered_ms,
            latency_ms: self.info.base_latency_ms + inference_ms + buffered_ms,
            blocks: w.blocks.load(Ordering::Relaxed),
            dropped_ms: to_ms(w.dropped_samples.load(Ordering::Relaxed)),
            underrun_ms: to_ms(o.underrun_frames.load(Ordering::Relaxed)),
            errors: w.errors.load(Ordering::Relaxed),
        }
    }

    /// Stops audio and waits for every thread to finish.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Everything that must stay alive while audio runs. Field order matters:
/// capture stops first, which closes the worker's channel, then the worker
/// is joined, then playback stops.
struct Session {
    _capture: audio::CaptureSession,
    _worker: ConversionWorker,
    _output: audio::OutputSession,
}

fn run_session(
    config: &EngineConfig,
    voice_rx: mpsc::Receiver<Option<VoiceSettings>>,
    worker_counters: Arc<WorkerCounters>,
    output_counters: Arc<OutputCounters>,
) -> Result<(EngineInfo, Session)> {
    let input = audio::find_input_device(config.input_device.as_deref())?;
    let output = audio::find_output_device(config.output_device.as_deref())?;
    let input_name = input.name().unwrap_or_else(|_| "Unknown input".into());
    let output_name = output.name().unwrap_or_else(|_| "Unknown output".into());

    let input_rate = input
        .default_input_config()
        .context("Failed to read input configuration")?
        .sample_rate()
        .0;
    let (out_config, _) = audio::output::output_config(&output)?;
    let output_rate = out_config.sample_rate.0;

    // Load the model before opening streams so a bad model fails fast.
    let (converter, model_in, model_out, chunk): (Box<dyn VoiceConverter>, u32, u32, usize) =
        match &config.model {
            None => (Box::new(PassthroughConverter), input_rate, input_rate, 0),
            Some(model) => {
                anyhow::ensure!(
                    model.input_rate > 0 && model.output_rate > 0,
                    "model sample rates must be positive"
                );
                anyhow::ensure!(
                    (1..=1000).contains(&model.chunk_ms),
                    "model chunk must be 1-1000 ms"
                );
                let env = voice::create_environment(config.onnx_runtime.as_deref())?;
                let converter = OnnxMonoConverter::load(&model.path, &env)?;
                let chunk = (model.input_rate as usize * model.chunk_ms as usize) / 1000;
                (
                    Box::new(converter),
                    model.input_rate,
                    model.output_rate,
                    chunk,
                )
            }
        };
    let converter_name = converter.name();

    let worker_config = WorkerConfig {
        input_rate,
        model_input_rate: model_in,
        model_output_rate: model_out,
        output_rate,
        model_chunk: chunk,
        max_buffered: (output_rate * MAX_BUFFERED_MS / 1000) as usize,
    };

    let ring = HeapRb::<f32>::new(worker_config.max_buffered * 2);
    let (producer, consumer) = ring.split();

    let output_session = audio::start_output(&output, consumer, output_counters)?;
    let (capture, blocks) = audio::start_capture(&input)?;
    let worker = ConversionWorker::start(
        blocks,
        producer,
        converter,
        config.voice,
        voice_rx,
        worker_config,
        worker_counters,
    )?;

    let block_ms = audio::BLOCK_SAMPLES as f32 * 1000.0 / input_rate as f32;
    // A pitch-shifting voice adds about half its 40 ms window.
    let voice_ms = config
        .voice
        .filter(|v| !v.is_neutral())
        .map(|_| 20.0)
        .unwrap_or(0.0);
    let chunk_ms = if chunk == 0 {
        0.0
    } else {
        chunk as f32 * 1000.0 / model_in as f32
    };
    let info = EngineInfo {
        input_device: input_name,
        output_device: output_name,
        input_rate,
        output_rate,
        converter: converter_name,
        base_latency_ms: block_ms + chunk_ms + voice_ms,
    };

    tracing::info!(?info, "engine started");

    Ok((
        info,
        Session {
            _capture: capture,
            _worker: worker,
            _output: output_session,
        },
    ))
}
