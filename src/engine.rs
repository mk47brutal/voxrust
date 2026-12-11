//! Owns a running capture → processing → playback session and keeps it
//! alive.
//!
//! cpal streams cannot move between threads, so a dedicated supervisor
//! thread builds and holds them. It also watches their health: if a device
//! reports an error or the microphone stops delivering audio (unplugged,
//! driver reset, exclusive-mode grab), the session is torn down and
//! reopened every second until the device is back. [`Engine`] itself is
//! `Send + Sync` and can live in the desktop app's shared state.

use crate::audio::{self, output::OutputCounters, AudioPrefs, StreamHealth};
use crate::chain::{ChainParams, Meters};
use crate::voice::{
    self, ConversionWorker, OnnxMonoConverter, PassthroughConverter, VoiceConverter, VoiceSettings,
    WorkerConfig, WorkerCounters, WorkerInput, WorkerSinks, WorkerSwitches,
};
use anyhow::{Context, Result};
use cpal::traits::DeviceTrait;
use ringbuf::{traits::Split, HeapRb};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, RecvTimeoutError, Sender},
    Arc, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the supervisor checks stream health.
const HEALTH_INTERVAL: Duration = Duration::from_millis(250);
/// The microphone is considered gone if no audio arrives for this long.
const STALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Delay between reconnection attempts.
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EngineConfig {
    /// Capture device name; `None` uses the system default.
    pub input_device: Option<String>,
    /// Main output device name; `None` uses the system default. This is
    /// normally the VoxRust Mic feed, so other apps hear the voice.
    pub output_device: Option<String>,
    /// Optional second output (headphones) to hear yourself.
    pub monitor_device: Option<String>,
    /// Start with monitoring on (needs `monitor_device`).
    pub monitor: bool,
    /// Voice model; `None` runs the passthrough converter.
    pub model: Option<ModelConfig>,
    /// All processing parameters (the current preset).
    pub params: ChainParams,
    /// Older field kept for compatibility: overrides `params.voice`.
    pub voice: Option<VoiceSettings>,
    pub audio: AudioPrefs,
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

/// Facts about the open session.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub input_device: String,
    pub output_device: String,
    pub monitor_device: Option<String>,
    pub input_rate: u32,
    pub output_rate: u32,
    pub converter: String,
    /// Latency added by fixed buffering (capture block, model chunk,
    /// voice shifter and playback prefill), in milliseconds.
    pub base_latency_ms: f32,
    /// Preferences that couldn't be honoured (unsupported rate, ...).
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineState {
    Stopped,
    Running,
    /// A device failed; the engine is retrying.
    Reconnecting,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeterStatus {
    pub input_peak: f32,
    pub output_peak: f32,
    pub input_clipped: bool,
    pub output_clipped: bool,
    pub gate_open: bool,
    pub compressor_db: f32,
}

impl From<Meters> for MeterStatus {
    fn from(m: Meters) -> Self {
        Self {
            input_peak: m.input_peak,
            output_peak: m.output_peak,
            input_clipped: m.input_clipped,
            output_clipped: m.output_clipped,
            gate_open: m.gate_open,
            compressor_db: m.compressor_db,
        }
    }
}

/// Live measurements for the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub running: bool,
    pub state: EngineState,
    /// Why the engine is reconnecting, or the last reconnect error.
    pub message: Option<String>,
    pub info: Option<EngineInfo>,
    pub voice: Option<VoiceSettings>,
    pub bypass: bool,
    pub monitor: bool,
    pub muted: bool,
    pub meters: MeterStatus,
    /// Same as `meters.input_peak` (kept for older UIs).
    pub input_level: f32,
    pub inference_ms: f32,
    pub buffered_ms: f32,
    /// Estimated microphone-to-output latency.
    pub latency_ms: f32,
    pub blocks: u64,
    pub dropped_ms: f32,
    pub underrun_ms: f32,
    pub errors: u64,
    pub reconnects: u64,
}

impl EngineStatus {
    pub fn stopped() -> Self {
        Self {
            running: false,
            state: EngineState::Stopped,
            message: None,
            info: None,
            voice: None,
            bypass: false,
            monitor: false,
            muted: false,
            meters: Meters::default().into(),
            input_level: 0.0,
            inference_ms: 0.0,
            buffered_ms: 0.0,
            latency_ms: 0.0,
            blocks: 0,
            dropped_ms: 0.0,
            underrun_ms: 0.0,
            errors: 0,
            reconnects: 0,
        }
    }
}

/// State shared between the [`Engine`] handle and its supervisor thread.
struct Shared {
    config: EngineConfig,
    params: Mutex<ChainParams>,
    params_tx: Mutex<Option<Sender<ChainParams>>>,
    switches: Arc<WorkerSwitches>,
    worker_counters: Arc<WorkerCounters>,
    output_counters: Arc<OutputCounters>,
    info: Mutex<Option<EngineInfo>>,
    state: Mutex<(EngineState, Option<String>)>,
    reconnects: AtomicU64,
}

pub struct Engine {
    shared: Arc<Shared>,
    stop_tx: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Opens devices, loads the model and starts audio. Returns once audio is
    /// flowing, or with the first error (so a wrong device is reported
    /// immediately instead of retried forever).
    pub fn start(mut config: EngineConfig) -> Result<Self> {
        if let Some(v) = config.voice.take() {
            config.params.voice = v;
        }
        let switches = Arc::new(WorkerSwitches::default());
        switches.monitor.store(config.monitor, Ordering::Relaxed);
        let shared = Arc::new(Shared {
            params: Mutex::new(config.params.clone()),
            config,
            params_tx: Mutex::new(None),
            switches,
            worker_counters: Arc::new(WorkerCounters::default()),
            output_counters: Arc::new(OutputCounters::default()),
            info: Mutex::new(None),
            state: Mutex::new((EngineState::Running, None)),
            reconnects: AtomicU64::new(0),
        });

        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let sup = shared.clone();
        let thread = std::thread::Builder::new()
            .name("voxrust-engine".into())
            .spawn(move || supervise(sup, ready_tx, stop_rx))
            .context("failed to start engine thread")?;

        ready_rx
            .recv()
            .context("engine thread exited during startup")??;

        Ok(Self {
            shared,
            stop_tx: Some(stop_tx),
            thread: Some(thread),
        })
    }

    /// The current session's facts. While reconnecting this is the last
    /// session that ran.
    pub fn info(&self) -> EngineInfo {
        self.shared
            .info
            .lock()
            .unwrap()
            .clone()
            .expect("engine started")
    }

    pub fn config(&self) -> &EngineConfig {
        &self.shared.config
    }

    /// Applies new processing parameters without restarting audio.
    pub fn set_params(&self, params: ChainParams) {
        if let Ok(tx) = self.shared.params_tx.lock() {
            if let Some(tx) = tx.as_ref() {
                let _ = tx.send(params.clone());
            }
        }
        *self.shared.params.lock().unwrap() = params;
    }

    pub fn params(&self) -> ChainParams {
        self.shared.params.lock().unwrap().clone()
    }

    /// Switches the voice character/pitch/formant without restarting audio.
    pub fn set_voice(&self, voice: Option<VoiceSettings>) {
        let mut p = self.params();
        p.voice = voice.unwrap_or(VoiceSettings::new(crate::voice::VoicePreset::Natural));
        self.set_params(p);
    }

    pub fn voice(&self) -> Option<VoiceSettings> {
        Some(self.params().voice)
    }

    /// Sends the unprocessed microphone (within one block, ramped).
    pub fn set_bypass(&self, on: bool) {
        self.shared.switches.bypass.store(on, Ordering::Relaxed);
    }

    pub fn bypass(&self) -> bool {
        self.shared.switches.bypass.load(Ordering::Relaxed)
    }

    /// Hear the processed voice on the monitor device.
    pub fn set_monitor(&self, on: bool) {
        self.shared.switches.monitor.store(on, Ordering::Relaxed);
    }

    /// Silences the output (push-to-talk released).
    pub fn set_muted(&self, muted: bool) {
        self.shared.switches.mute.store(muted, Ordering::Relaxed);
    }

    /// Current measurements. Reading resets the peak meters.
    pub fn status(&self) -> EngineStatus {
        let w = &self.shared.worker_counters;
        let o = &self.shared.output_counters;
        let info = self.shared.info.lock().unwrap().clone();
        let (state, message) = self.shared.state.lock().unwrap().clone();
        let out_rate = info.as_ref().map(|i| i.output_rate).unwrap_or(48_000) as f32;
        let to_ms = |samples: u64| samples as f32 * 1000.0 / out_rate;
        let inference_ms = w.last_inference_us.load(Ordering::Relaxed) as f32 / 1000.0;
        let buffered_ms = to_ms(o.buffered.load(Ordering::Relaxed));
        let meters: MeterStatus = w.take_meters().into();
        let switches = &self.shared.switches;

        EngineStatus {
            running: true,
            state,
            message,
            latency_ms: info.as_ref().map(|i| i.base_latency_ms).unwrap_or(0.0)
                + inference_ms
                + buffered_ms,
            info,
            voice: self.voice(),
            bypass: switches.bypass.load(Ordering::Relaxed),
            monitor: switches.monitor.load(Ordering::Relaxed),
            muted: switches.mute.load(Ordering::Relaxed),
            input_level: meters.input_peak,
            meters,
            inference_ms,
            buffered_ms,
            blocks: w.blocks.load(Ordering::Relaxed),
            dropped_ms: to_ms(w.dropped_samples.load(Ordering::Relaxed)),
            underrun_ms: to_ms(o.underrun_frames.load(Ordering::Relaxed)),
            errors: w.errors.load(Ordering::Relaxed),
            reconnects: self.shared.reconnects.load(Ordering::Relaxed),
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

/// Supervisor thread: open, watch, reopen.
fn supervise(shared: Arc<Shared>, ready: Sender<Result<()>>, stop: mpsc::Receiver<()>) {
    let mut session = match open(&shared) {
        Ok(s) => {
            let _ = ready.send(Ok(()));
            s
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };

    let mut last_blocks = 0;
    let mut last_progress = Instant::now();
    loop {
        match stop.recv_timeout(HEALTH_INTERVAL) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return, // stop requested or Engine dropped
        }

        let blocks = shared.worker_counters.blocks.load(Ordering::Relaxed);
        if blocks != last_blocks {
            last_blocks = blocks;
            last_progress = Instant::now();
        }
        let problem = if session.health.failed() {
            Some(
                session
                    .health
                    .message()
                    .unwrap_or_else(|| "An audio device stopped".into()),
            )
        } else if last_progress.elapsed() > STALL_TIMEOUT {
            Some("The microphone stopped sending audio".into())
        } else {
            None
        };
        let Some(reason) = problem else { continue };

        tracing::warn!("audio session failed: {reason}; reconnecting");
        *shared.params_tx.lock().unwrap() = None;
        drop(session);
        *shared.state.lock().unwrap() = (EngineState::Reconnecting, Some(reason));

        let mut attempts = 0u32;
        session = loop {
            match stop.recv_timeout(RETRY_INTERVAL) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return,
            }
            match open(&shared) {
                Ok(s) => break s,
                Err(e) => {
                    let msg = format!("Waiting for audio devices: {e:#}");
                    if attempts.is_multiple_of(10) {
                        tracing::warn!("{msg}");
                    }
                    attempts += 1;
                    shared.state.lock().unwrap().1 = Some(msg);
                }
            }
        };
        shared.reconnects.fetch_add(1, Ordering::Relaxed);
        *shared.state.lock().unwrap() = (EngineState::Running, None);
        last_progress = Instant::now();
        tracing::info!("audio session restored");
    }
}

/// Opens a session with the shared config and current parameters.
fn open(shared: &Shared) -> Result<Session> {
    let params = shared.params.lock().unwrap().clone();
    let (params_tx, params_rx) = mpsc::channel();
    let (info, session) = run_session(shared, params, params_rx)?;
    *shared.info.lock().unwrap() = Some(info);
    *shared.params_tx.lock().unwrap() = Some(params_tx);
    Ok(session)
}

/// Everything that must stay alive while audio runs. Field order matters:
/// capture stops first, which closes the worker's channel, then the worker
/// is joined, then playback stops.
struct Session {
    _capture: audio::CaptureSession,
    _worker: ConversionWorker,
    _output: audio::OutputSession,
    _monitor: Option<audio::OutputSession>,
    health: Arc<StreamHealth>,
}

fn run_session(
    shared: &Shared,
    params: ChainParams,
    params_rx: mpsc::Receiver<ChainParams>,
) -> Result<(EngineInfo, Session)> {
    let config = &shared.config;
    let prefs = &config.audio;
    let health = Arc::new(StreamHealth::default());

    let input = audio::find_input_device(config.input_device.as_deref())?;
    let output = audio::find_output_device(config.output_device.as_deref())?;
    let monitor = match config.monitor_device.as_deref().filter(|n| !n.is_empty()) {
        Some(name) => Some(audio::find_output_device(Some(name))?),
        None => None,
    };
    let input_name = input.name().unwrap_or_else(|_| "Unknown input".into());
    let output_name = output.name().unwrap_or_else(|_| "Unknown output".into());
    let monitor_name = monitor
        .as_ref()
        .map(|m| m.name().unwrap_or_else(|_| "Monitor".into()));

    // Load the model before opening streams so a bad model fails fast.
    let model = match &config.model {
        None => None,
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
            Some((OnnxMonoConverter::load(&model.path, &env)?, model.clone()))
        }
    };

    let (capture, channels) = audio::start_capture_with(&input, prefs, health.clone())?;
    let input_rate = capture.sample_rate;

    let (converter, model_in, model_out, chunk): (Box<dyn VoiceConverter>, u32, u32, usize) =
        match model {
            None => (Box::new(PassthroughConverter), input_rate, input_rate, 0),
            Some((conv, m)) => {
                let chunk = (m.input_rate as usize * m.chunk_ms as usize) / 1000;
                (Box::new(conv), m.input_rate, m.output_rate, chunk)
            }
        };
    let converter_name = converter.name();

    let out_chosen = audio::choose_output_config(&output, prefs, "Output device")?;
    let output_rate = out_chosen.config.sample_rate.0;
    let max_buffered = (output_rate as f32 * prefs.latency.max_buffered_ms() / 1000.0) as usize;

    let (main_prod, main_cons) = HeapRb::<f32>::new(max_buffered * 2).split();
    let output_session = audio::start_output_with(
        &output,
        &out_chosen,
        prefs.latency.prefill_ms(),
        main_cons,
        shared.output_counters.clone(),
        health.clone(),
    )?;

    let (monitor_session, monitor_prod, monitor_rate) = match &monitor {
        Some(dev) => {
            let chosen = audio::choose_output_config(dev, prefs, "Monitor device")?;
            let rate = chosen.config.sample_rate.0;
            let cap = (rate as f32 * prefs.latency.max_buffered_ms() / 1000.0) as usize * 2;
            let (prod, cons) = HeapRb::<f32>::new(cap).split();
            let s = audio::start_output_with(
                dev,
                &chosen,
                prefs.latency.prefill_ms(),
                cons,
                Arc::new(OutputCounters::default()),
                health.clone(),
            )?;
            (Some(s), Some(prod), Some(rate))
        }
        None => (None, None, None),
    };

    let worker_config = WorkerConfig {
        input_rate,
        model_input_rate: model_in,
        model_output_rate: model_out,
        output_rate,
        monitor_rate,
        model_chunk: chunk,
        max_buffered,
    };
    let voice_ms = params.voice.latency_ms();
    let worker = ConversionWorker::start(
        WorkerInput {
            blocks: channels.blocks,
            recycle: Some(channels.recycle),
        },
        WorkerSinks {
            main: main_prod,
            monitor: monitor_prod,
        },
        converter,
        params,
        params_rx,
        shared.switches.clone(),
        worker_config,
        shared.worker_counters.clone(),
    )?;

    let block_ms = capture.block_samples as f32 * 1000.0 / input_rate as f32;
    let chunk_ms = if chunk == 0 {
        0.0
    } else {
        chunk as f32 * 1000.0 / model_in as f32
    };
    let mut notes = capture.notes.clone();
    notes.extend(output_session.notes.iter().cloned());
    if let Some(m) = &monitor_session {
        notes.extend(m.notes.iter().cloned());
    }
    let info = EngineInfo {
        input_device: input_name,
        output_device: output_name,
        monitor_device: monitor_name,
        input_rate,
        output_rate,
        converter: converter_name,
        base_latency_ms: block_ms + chunk_ms + voice_ms + prefs.latency.prefill_ms(),
        notes,
    };

    tracing::info!(?info, "audio session started");

    Ok((
        info,
        Session {
            _capture: capture,
            _worker: worker,
            _output: output_session,
            _monitor: monitor_session,
            health,
        },
    ))
}
