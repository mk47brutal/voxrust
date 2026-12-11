//! The processing thread: resamples captured blocks to the model rate,
//! runs the converter (ONNX model or passthrough) and the effect chain,
//! then feeds the playback ring buffers (virtual mic feed, and optionally a
//! monitor device). It never runs inside a device callback, so the chain
//! may allocate when its parameters change; the callbacks only move
//! samples through lock-free ring buffers.

use crate::audio::StreamResampler;
use crate::chain::{Chain, ChainParams};
use crate::voice::VoiceConverter;
use anyhow::Result;
use ringbuf::{
    traits::{Observer, Producer},
    HeapProd,
};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    mpsc::{Receiver, TryRecvError},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::Instant;

/// Sample rates and buffering for one conversion session.
#[derive(Debug, Clone, Copy)]
pub struct WorkerConfig {
    /// Rate of the capture device.
    pub input_rate: u32,
    /// Rate the converter expects on its input.
    pub model_input_rate: u32,
    /// Rate the converter produces (and the effect chain runs at).
    pub model_output_rate: u32,
    /// Rate of the main playback device (the virtual mic feed).
    pub output_rate: u32,
    /// Rate of the monitor device, when monitoring is set up.
    pub monitor_rate: Option<u32>,
    /// Samples (at `model_input_rate`) per converter call. 0 converts every
    /// block as soon as it arrives.
    pub model_chunk: usize,
    /// Upper bound on samples waiting for playback. Blocks that would exceed
    /// it are dropped so latency recovers after a stall.
    pub max_buffered: usize,
}

/// Counters written by the worker and read by the UI. Peaks hold the
/// largest value since the UI last read them; clip flags stay set until
/// read.
#[derive(Default)]
pub struct WorkerCounters {
    pub blocks: AtomicU64,
    pub dropped_samples: AtomicU64,
    pub errors: AtomicU64,
    pub last_inference_us: AtomicU64,
    /// `f32` bits of the input peak (after input gain).
    pub input_peak: AtomicU32,
    /// `f32` bits of the processed output peak.
    pub output_peak: AtomicU32,
    pub input_clipped: AtomicBool,
    pub output_clipped: AtomicBool,
    pub gate_open: AtomicBool,
    /// `f32` bits of the compressor gain reduction in dB.
    pub compressor_db: AtomicU32,
}

impl WorkerCounters {
    pub fn input_peak(&self) -> f32 {
        f32::from_bits(self.input_peak.load(Ordering::Relaxed))
    }

    /// Reads and resets peaks and clip flags (for meters).
    pub fn take_meters(&self) -> crate::chain::Meters {
        crate::chain::Meters {
            input_peak: f32::from_bits(self.input_peak.swap(0, Ordering::Relaxed)),
            output_peak: f32::from_bits(self.output_peak.swap(0, Ordering::Relaxed)),
            input_clipped: self.input_clipped.swap(false, Ordering::Relaxed),
            output_clipped: self.output_clipped.swap(false, Ordering::Relaxed),
            gate_open: self.gate_open.load(Ordering::Relaxed),
            compressor_db: f32::from_bits(self.compressor_db.load(Ordering::Relaxed)),
        }
    }

    fn record(&self, m: crate::chain::Meters) {
        let max = |a: &AtomicU32, v: f32| {
            let mut old = a.load(Ordering::Relaxed);
            while v > f32::from_bits(old) {
                match a.compare_exchange_weak(
                    old,
                    v.to_bits(),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(cur) => old = cur,
                }
            }
        };
        max(&self.input_peak, m.input_peak);
        max(&self.output_peak, m.output_peak);
        if m.input_clipped {
            self.input_clipped.store(true, Ordering::Relaxed);
        }
        if m.output_clipped {
            self.output_clipped.store(true, Ordering::Relaxed);
        }
        self.gate_open.store(m.gate_open, Ordering::Relaxed);
        self.compressor_db
            .store(m.compressor_db.to_bits(), Ordering::Relaxed);
    }
}

/// Flags the UI and hotkeys flip without going through the parameter
/// channel, so they act within one block.
#[derive(Default)]
pub struct WorkerSwitches {
    /// Send the unprocessed microphone.
    pub bypass: AtomicBool,
    /// Play the processed voice on the monitor device too.
    pub monitor: AtomicBool,
    /// Silence the output (push-to-talk released).
    pub mute: AtomicBool,
}

/// Captured blocks in, and a way to hand emptied buffers back to the
/// capture callback so it never allocates.
pub struct WorkerInput {
    pub blocks: Receiver<Vec<f32>>,
    pub recycle: Option<std::sync::mpsc::SyncSender<Vec<f32>>>,
}

/// Where processed audio goes.
pub struct WorkerSinks {
    pub main: HeapProd<f32>,
    pub monitor: Option<HeapProd<f32>>,
}

pub struct ConversionWorker {
    handle: Option<JoinHandle<()>>,
}

impl ConversionWorker {
    /// Spawns the processing thread. It runs until `input`'s sender is
    /// dropped (capture stopped) and then exits. Parameter changes sent on
    /// `params_rx` take effect at the next block.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        input: WorkerInput,
        sinks: WorkerSinks,
        converter: Box<dyn VoiceConverter>,
        params: ChainParams,
        params_rx: Receiver<ChainParams>,
        switches: Arc<WorkerSwitches>,
        config: WorkerConfig,
        counters: Arc<WorkerCounters>,
    ) -> Result<Self> {
        let mut pipeline = Pipeline::new(converter, config, counters, params)?;
        let mut params_rx = Some(params_rx);
        let mut sinks = sinks;

        let handle = thread::Builder::new()
            .name("voxrust-processing".into())
            .spawn(move || {
                while let Ok(mut block) = input.blocks.recv() {
                    if let Some(rx) = params_rx.as_ref() {
                        // Only the newest parameters matter.
                        let mut latest = None;
                        loop {
                            match rx.try_recv() {
                                Ok(p) => latest = Some(p),
                                Err(TryRecvError::Empty) => break,
                                Err(TryRecvError::Disconnected) => {
                                    params_rx = None;
                                    break;
                                }
                            }
                        }
                        if let Some(p) = latest {
                            pipeline.set_params(&p);
                        }
                    }
                    pipeline.set_switches(&switches);
                    pipeline.process_block(&block, &mut sinks.main, sinks.monitor.as_mut());
                    if let Some(recycle) = input.recycle.as_ref() {
                        block.clear();
                        let _ = recycle.try_send(block);
                    }
                }
                tracing::debug!("processing worker stopped");
            })?;

        Ok(Self {
            handle: Some(handle),
        })
    }

    pub fn join(mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ConversionWorker {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// The non-threaded part of the worker, kept separate so it can be tested
/// without audio hardware.
pub(crate) struct Pipeline {
    converter: Box<dyn VoiceConverter>,
    config: WorkerConfig,
    counters: Arc<WorkerCounters>,
    to_model: StreamResampler,
    from_model: StreamResampler,
    to_monitor: Option<StreamResampler>,
    chain: Chain,
    monitor: bool,
    mute: bool,
    /// Push-to-talk gain, ramped linearly over 5 ms so muting doesn't click.
    mute_gain: f32,
    mute_step: f32,
    model_in: Vec<f32>,
    model_out: Vec<f32>,
    processed: Vec<f32>,
    resampled: Vec<f32>,
    monitor_buf: Vec<f32>,
}

impl Pipeline {
    pub(crate) fn new(
        converter: Box<dyn VoiceConverter>,
        config: WorkerConfig,
        counters: Arc<WorkerCounters>,
        params: ChainParams,
    ) -> Result<Self> {
        Ok(Self {
            converter,
            to_model: StreamResampler::new(config.input_rate, config.model_input_rate)?,
            from_model: StreamResampler::new(config.model_output_rate, config.output_rate)?,
            to_monitor: match config.monitor_rate {
                Some(rate) => Some(StreamResampler::new(config.model_output_rate, rate)?),
                None => None,
            },
            chain: Chain::new(config.model_output_rate, params),
            config,
            counters,
            monitor: false,
            mute: false,
            mute_gain: 1.0,
            mute_step: 1.0 / (config.model_output_rate as f32 * 0.005),
            model_in: Vec::new(),
            model_out: Vec::new(),
            processed: Vec::new(),
            resampled: Vec::new(),
            monitor_buf: Vec::new(),
        })
    }

    pub(crate) fn set_params(&mut self, params: &ChainParams) {
        self.chain.set_params(params);
    }

    pub(crate) fn set_switches(&mut self, s: &WorkerSwitches) {
        self.chain.set_bypass(s.bypass.load(Ordering::Relaxed));
        self.monitor = s.monitor.load(Ordering::Relaxed);
        self.mute = s.mute.load(Ordering::Relaxed);
    }

    pub(crate) fn process_block<P>(&mut self, block: &[f32], sink: &mut P, monitor: Option<&mut P>)
    where
        P: Producer<Item = f32> + Observer,
    {
        self.counters.blocks.fetch_add(1, Ordering::Relaxed);

        if let Err(err) = self.to_model.process(block, &mut self.model_in) {
            self.fail(err);
            return;
        }

        let chunk = if self.config.model_chunk == 0 {
            self.model_in.len()
        } else {
            self.config.model_chunk
        };

        let mut monitor = monitor;
        while chunk > 0 && self.model_in.len() >= chunk {
            let started = Instant::now();
            let result = self
                .converter
                .convert(&self.model_in[..chunk], &mut self.model_out);
            self.model_in.drain(..chunk);

            if let Err(err) = result {
                self.fail(err);
                continue;
            }

            self.chain.process(&self.model_out, &mut self.processed);
            self.counters
                .last_inference_us
                .store(started.elapsed().as_micros() as u64, Ordering::Relaxed);
            self.counters.record(self.chain.take_meters());
            self.apply_mute();

            self.resampled.clear();
            if let Err(err) = self
                .from_model
                .process(&self.processed, &mut self.resampled)
            {
                self.fail(err);
                continue;
            }
            Self::emit(
                &self.counters,
                self.config.max_buffered,
                &self.resampled,
                sink,
            );

            if let (Some(resampler), Some(m)) = (self.to_monitor.as_mut(), monitor.as_deref_mut()) {
                self.monitor_buf.clear();
                if self.monitor {
                    if let Err(err) = resampler.process(&self.processed, &mut self.monitor_buf) {
                        self.fail(err);
                        continue;
                    }
                } else {
                    // Keep the monitor stream fed with silence so turning
                    // monitoring on is instant and glitch-free.
                    let n = self.processed.len() * resampler.output_rate() as usize
                        / resampler.input_rate() as usize;
                    self.monitor_buf.resize(n, 0.0);
                }
                Self::emit(
                    &self.counters,
                    self.config.max_buffered,
                    &self.monitor_buf,
                    m,
                );
            }
        }
    }

    fn apply_mute(&mut self) {
        let target = if self.mute { 0.0 } else { 1.0 };
        if self.mute_gain == target {
            if target == 0.0 {
                self.processed.iter_mut().for_each(|s| *s = 0.0);
            }
            return;
        }
        for s in &mut self.processed {
            self.mute_gain = if target > self.mute_gain {
                (self.mute_gain + self.mute_step).min(target)
            } else {
                (self.mute_gain - self.mute_step).max(target)
            };
            *s *= self.mute_gain;
        }
    }

    fn emit<P>(counters: &WorkerCounters, max_buffered: usize, samples: &[f32], sink: &mut P)
    where
        P: Producer<Item = f32> + Observer,
    {
        if sink.occupied_len() + samples.len() > max_buffered {
            counters
                .dropped_samples
                .fetch_add(samples.len() as u64, Ordering::Relaxed);
            return;
        }
        let pushed = sink.push_slice(samples);
        if pushed < samples.len() {
            counters
                .dropped_samples
                .fetch_add((samples.len() - pushed) as u64, Ordering::Relaxed);
        }
    }

    fn fail(&self, err: anyhow::Error) {
        let n = self.counters.errors.fetch_add(1, Ordering::Relaxed);
        // Avoid flooding the log at 100 blocks per second.
        if n < 5 || n.is_multiple_of(500) {
            tracing::error!("voice processing failed: {err:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::PassthroughConverter;
    use ringbuf::{
        traits::{Consumer, Split},
        HeapRb,
    };

    fn config(input: u32, model: u32, output: u32, chunk: usize) -> WorkerConfig {
        WorkerConfig {
            input_rate: input,
            model_input_rate: model,
            model_output_rate: model,
            output_rate: output,
            monitor_rate: None,
            model_chunk: chunk,
            max_buffered: 48_000,
        }
    }

    fn pipeline(cfg: WorkerConfig) -> (Pipeline, Arc<WorkerCounters>) {
        let counters = Arc::new(WorkerCounters::default());
        let p = Pipeline::new(
            Box::new(PassthroughConverter),
            cfg,
            counters.clone(),
            ChainParams::default(),
        )
        .unwrap();
        (p, counters)
    }

    fn drain(cons: &mut ringbuf::HeapCons<f32>) -> Vec<f32> {
        std::iter::from_fn(|| cons.try_pop()).collect()
    }

    struct Gain(f32);
    impl VoiceConverter for Gain {
        fn name(&self) -> String {
            "gain".into()
        }
        fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<()> {
            output.clear();
            output.extend(input.iter().map(|s| s * self.0));
            Ok(())
        }
    }

    #[test]
    fn passthrough_at_same_rate_is_lossless() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(4096).split();
        let (mut p, counters) = pipeline(config(48_000, 48_000, 48_000, 0));
        p.process_block(&[0.25, -0.5, 0.75], &mut prod, None);
        assert_eq!(drain(&mut cons), vec![0.25, -0.5, 0.75]);
        assert_eq!(counters.blocks.load(Ordering::Relaxed), 1);
        let m = counters.take_meters();
        assert_eq!(m.input_peak, 0.75);
        assert_eq!(m.output_peak, 0.75);
        assert_eq!(
            counters.take_meters().input_peak,
            0.0,
            "meters reset when read"
        );
    }

    #[test]
    fn converter_runs_in_fixed_chunks() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(4096).split();
        let counters = Arc::new(WorkerCounters::default());
        let mut p = Pipeline::new(
            Box::new(Gain(2.0)),
            config(16_000, 16_000, 16_000, 4),
            counters,
            ChainParams::default(),
        )
        .unwrap();
        p.process_block(&[0.1; 3], &mut prod, None);
        assert!(cons.try_pop().is_none(), "should wait for a full chunk");
        p.process_block(&[0.1; 3], &mut prod, None);
        let out = drain(&mut cons);
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|&s| (s - 0.2).abs() < 1e-6));
    }

    #[test]
    fn resamples_through_model_rate() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(200_000).split();
        let (mut p, _) = pipeline(WorkerConfig {
            model_input_rate: 16_000,
            model_output_rate: 16_000,
            model_chunk: 320,
            output_rate: 44_100,
            ..config(48_000, 16_000, 44_100, 320)
        });
        for _ in 0..100 {
            p.process_block(&[0.0; 480], &mut prod, None);
        }
        let n = drain(&mut cons).len();
        assert!((40_000..=44_100).contains(&n), "got {n}");
    }

    #[test]
    fn params_switch_between_blocks() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(48_000).split();
        let (mut p, _) = pipeline(config(48_000, 48_000, 48_000, 0));
        let block: Vec<f32> = (0..480).map(|i| (i as f32 * 0.07).sin() * 0.2).collect();

        let mut radio = ChainParams::default();
        radio.effects.radio.enabled = true;
        p.set_params(&radio);
        for _ in 0..5 {
            p.process_block(&block, &mut prod, None);
        }
        let _ = drain(&mut cons);
        p.process_block(&block, &mut prod, None);
        assert_ne!(drain(&mut cons), block, "radio changes the signal");

        p.set_params(&ChainParams::default());
        for _ in 0..5 {
            p.process_block(&block, &mut prod, None);
        }
        let _ = drain(&mut cons);
        p.process_block(&block, &mut prod, None);
        let back = drain(&mut cons);
        let err: f32 = back
            .iter()
            .zip(&block)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "default params are transparent again ({err})");
    }

    #[test]
    fn bypass_and_mute_switches() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(48_000).split();
        let (mut p, _) = pipeline(config(48_000, 48_000, 48_000, 0));
        let loud = ChainParams {
            output_gain_db: 12.0,
            ..ChainParams::default()
        };
        p.set_params(&loud);
        let block = [0.05f32; 480];
        let switches = WorkerSwitches::default();

        switches.bypass.store(true, Ordering::Relaxed);
        p.set_switches(&switches);
        for _ in 0..3 {
            p.process_block(&block, &mut prod, None);
        }
        let out = drain(&mut cons);
        assert!(
            (out.last().unwrap() - 0.05).abs() < 1e-4,
            "bypass sends the raw mic"
        );

        switches.bypass.store(false, Ordering::Relaxed);
        switches.mute.store(true, Ordering::Relaxed);
        p.set_switches(&switches);
        for _ in 0..3 {
            p.process_block(&block, &mut prod, None);
        }
        let out = drain(&mut cons);
        assert_eq!(*out.last().unwrap(), 0.0, "push-to-talk released mutes");
    }

    #[test]
    fn monitor_gets_audio_only_when_enabled() {
        let (mut prod, _cons) = HeapRb::<f32>::new(48_000).split();
        let (mut mprod, mut mcons) = HeapRb::<f32>::new(96_000).split();
        let (mut p, _) = pipeline(WorkerConfig {
            monitor_rate: Some(44_100),
            ..config(48_000, 48_000, 48_000, 0)
        });
        let block = [0.3f32; 480];
        let switches = WorkerSwitches::default();
        p.set_switches(&switches);
        p.process_block(&block, &mut prod, Some(&mut mprod));
        let off = drain(&mut mcons);
        assert!(
            !off.is_empty() && off.iter().all(|&s| s == 0.0),
            "silence keeps the stream fed"
        );

        switches.monitor.store(true, Ordering::Relaxed);
        p.set_switches(&switches);
        for _ in 0..10 {
            p.process_block(&block, &mut prod, Some(&mut mprod));
        }
        let on = drain(&mut mcons);
        assert!(on.iter().any(|&s| s > 0.2), "monitor hears the voice");
    }

    #[test]
    fn drops_when_over_latency_budget() {
        let (mut prod, _cons) = HeapRb::<f32>::new(4096).split();
        let (mut p, counters) = pipeline(WorkerConfig {
            max_buffered: 500,
            ..config(48_000, 48_000, 48_000, 0)
        });
        p.process_block(&[0.0; 480], &mut prod, None);
        p.process_block(&[0.0; 480], &mut prod, None);
        assert_eq!(prod.occupied_len(), 480);
        assert_eq!(counters.dropped_samples.load(Ordering::Relaxed), 480);
    }
}
