use crate::audio::StreamResampler;
use crate::voice::{VoiceConverter, VoiceEffect, VoiceSettings};
use anyhow::Result;
use ringbuf::{
    traits::{Observer, Producer},
    HeapProd,
};
use std::sync::{
    atomic::{AtomicU32, AtomicU64, Ordering},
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
    /// Rate the converter produces.
    pub model_output_rate: u32,
    /// Rate of the playback device.
    pub output_rate: u32,
    /// Samples (at `model_input_rate`) per converter call. 0 converts every
    /// block as soon as it arrives.
    pub model_chunk: usize,
    /// Upper bound on samples waiting for playback. Blocks that would exceed
    /// it are dropped so latency recovers after a stall.
    pub max_buffered: usize,
}

/// Counters written by the worker and read by the UI.
#[derive(Default)]
pub struct WorkerCounters {
    pub blocks: AtomicU64,
    pub dropped_samples: AtomicU64,
    pub errors: AtomicU64,
    pub last_inference_us: AtomicU64,
    /// Peak absolute input level of the last block, stored as `f32` bits.
    pub input_peak: AtomicU32,
}

impl WorkerCounters {
    pub fn input_peak(&self) -> f32 {
        f32::from_bits(self.input_peak.load(Ordering::Relaxed))
    }
}

pub struct ConversionWorker {
    handle: Option<JoinHandle<()>>,
}

impl ConversionWorker {
    /// Spawns the inference thread. It runs until `input`'s sender is dropped
    /// (capture stopped) and then exits. Voice changes sent on `voice_rx`
    /// take effect at the next block.
    pub fn start(
        input: Receiver<Vec<f32>>,
        sink: HeapProd<f32>,
        converter: Box<dyn VoiceConverter>,
        voice: Option<VoiceSettings>,
        voice_rx: Receiver<Option<VoiceSettings>>,
        config: WorkerConfig,
        counters: Arc<WorkerCounters>,
    ) -> Result<Self> {
        let mut pipeline = Pipeline::new(converter, config, counters)?;
        pipeline.set_voice(voice);
        pipeline.skip_fade();
        let mut voice_rx = Some(voice_rx);
        let mut sink = sink;

        let handle = thread::Builder::new()
            .name("voxrust-inference".into())
            .spawn(move || {
                while let Ok(block) = input.recv() {
                    if let Some(rx) = voice_rx.as_ref() {
                        loop {
                            match rx.try_recv() {
                                Ok(voice) => pipeline.set_voice(voice),
                                Err(TryRecvError::Empty) => break,
                                Err(TryRecvError::Disconnected) => {
                                    voice_rx = None;
                                    break;
                                }
                            }
                        }
                    }
                    pipeline.process_block(&block, &mut sink);
                }
                tracing::debug!("conversion worker stopped");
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
    /// Built-in voice, applied to the converter's output at its rate.
    effect: Option<VoiceEffect>,
    effect_out: Vec<f32>,
    /// The previous voice, faded out over `fade_len` samples after a switch
    /// so changing voices does not click.
    fading: Option<VoiceEffect>,
    fade_pos: usize,
    fade_len: usize,
    fade_out: Vec<f32>,
    model_in: Vec<f32>,
    model_out: Vec<f32>,
    resampled: Vec<f32>,
}

impl Pipeline {
    pub(crate) fn new(
        converter: Box<dyn VoiceConverter>,
        config: WorkerConfig,
        counters: Arc<WorkerCounters>,
    ) -> Result<Self> {
        Ok(Self {
            converter,
            to_model: StreamResampler::new(config.input_rate, config.model_input_rate)?,
            from_model: StreamResampler::new(config.model_output_rate, config.output_rate)?,
            config,
            counters,
            effect: None,
            effect_out: Vec::new(),
            fading: None,
            fade_pos: usize::MAX,
            fade_len: (config.model_output_rate as usize * 40) / 1000,
            fade_out: Vec::new(),
            model_in: Vec::new(),
            model_out: Vec::new(),
            resampled: Vec::new(),
        })
    }

    /// Replaces the built-in voice. `None` (or a neutral setting) disables it.
    pub(crate) fn set_voice(&mut self, voice: Option<VoiceSettings>) {
        let next = voice
            .filter(|v| !v.is_neutral())
            .map(|v| VoiceEffect::new(v, self.config.model_output_rate));
        // Crossfade from whatever was playing (a voice, or the dry signal).
        self.fading = std::mem::replace(&mut self.effect, next);
        self.fade_pos = 0;
        if self.fading.is_none() && self.effect.is_none() {
            self.fade_pos = self.fade_len;
        }
        tracing::info!(?voice, "voice changed");
    }

    /// Starts the current voice at full level (used when a session begins).
    pub(crate) fn skip_fade(&mut self) {
        self.fading = None;
        self.fade_pos = usize::MAX;
    }

    /// Runs the current voice (and the fading previous one) over `input`.
    fn apply_voice(&mut self) {
        let input = &self.model_out;
        match self.effect.as_mut() {
            Some(effect) => effect.process(input, &mut self.effect_out),
            None => {
                self.effect_out.clear();
                self.effect_out.extend_from_slice(input);
            }
        }
        if self.fade_pos >= self.fade_len {
            self.fading = None;
            return;
        }
        match self.fading.as_mut() {
            Some(old) => old.process(input, &mut self.fade_out),
            None => {
                self.fade_out.clear();
                self.fade_out.extend_from_slice(input);
            }
        }
        for (new, old) in self.effect_out.iter_mut().zip(&self.fade_out) {
            // Linear: old and new are often correlated (same voice, small
            // change), where an equal-power curve would bump the level.
            let t = (self.fade_pos as f32 / self.fade_len as f32).min(1.0);
            *new = *new * t + old * (1.0 - t);
            self.fade_pos += 1;
        }
    }

    pub(crate) fn process_block<P>(&mut self, block: &[f32], sink: &mut P)
    where
        P: Producer<Item = f32> + Observer,
    {
        let peak = block.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        self.counters
            .input_peak
            .store(peak.to_bits(), Ordering::Relaxed);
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

        while chunk > 0 && self.model_in.len() >= chunk {
            let started = Instant::now();
            let result = self
                .converter
                .convert(&self.model_in[..chunk], &mut self.model_out);
            self.counters
                .last_inference_us
                .store(started.elapsed().as_micros() as u64, Ordering::Relaxed);
            self.model_in.drain(..chunk);

            if let Err(err) = result {
                self.fail(err);
                continue;
            }

            self.apply_voice();
            let converted = &self.effect_out;

            self.resampled.clear();
            if let Err(err) = self.from_model.process(converted, &mut self.resampled) {
                self.fail(err);
                continue;
            }

            self.emit(sink);
        }
    }

    fn emit<P>(&mut self, sink: &mut P)
    where
        P: Producer<Item = f32> + Observer,
    {
        let samples = &self.resampled;
        if sink.occupied_len() + samples.len() > self.config.max_buffered {
            self.counters
                .dropped_samples
                .fetch_add(samples.len() as u64, Ordering::Relaxed);
            return;
        }
        let pushed = sink.push_slice(samples);
        if pushed < samples.len() {
            self.counters
                .dropped_samples
                .fetch_add((samples.len() - pushed) as u64, Ordering::Relaxed);
        }
    }

    fn fail(&self, err: anyhow::Error) {
        let n = self.counters.errors.fetch_add(1, Ordering::Relaxed);
        // Avoid flooding the log at 100 blocks per second.
        if n < 5 || n.is_multiple_of(500) {
            tracing::error!("voice conversion failed: {err:#}");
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
            model_chunk: chunk,
            max_buffered: 48_000,
        }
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
        let counters = Arc::new(WorkerCounters::default());
        let mut p = Pipeline::new(
            Box::new(PassthroughConverter),
            config(48_000, 48_000, 48_000, 0),
            counters.clone(),
        )
        .unwrap();

        p.process_block(&[0.25, -0.5, 0.75], &mut prod);
        let out: Vec<f32> = std::iter::from_fn(|| cons.try_pop()).collect();
        assert_eq!(out, vec![0.25, -0.5, 0.75]);
        assert_eq!(counters.blocks.load(Ordering::Relaxed), 1);
        assert_eq!(counters.input_peak(), 0.75);
    }

    #[test]
    fn converter_runs_in_fixed_chunks() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(4096).split();
        let counters = Arc::new(WorkerCounters::default());
        let mut p = Pipeline::new(
            Box::new(Gain(2.0)),
            config(16_000, 16_000, 16_000, 4),
            counters,
        )
        .unwrap();

        p.process_block(&[0.1; 3], &mut prod);
        assert!(cons.try_pop().is_none(), "should wait for a full chunk");
        p.process_block(&[0.1; 3], &mut prod);
        let out: Vec<f32> = std::iter::from_fn(|| cons.try_pop()).collect();
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|&s| (s - 0.2).abs() < 1e-6));
    }

    #[test]
    fn resamples_through_model_rate() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(200_000).split();
        let counters = Arc::new(WorkerCounters::default());
        let mut p = Pipeline::new(
            Box::new(PassthroughConverter),
            config(48_000, 16_000, 44_100, 320),
            counters,
        )
        .unwrap();

        for _ in 0..100 {
            p.process_block(&[0.0; 480], &mut prod);
        }
        let n = std::iter::from_fn(|| cons.try_pop()).count();
        // One second in -> roughly one second out at 44.1 kHz, minus filter delay.
        assert!((40_000..=44_100).contains(&n), "got {n}");
    }

    #[test]
    fn voice_can_be_switched_between_blocks() {
        use crate::voice::VoicePreset;
        let (mut prod, mut cons) = HeapRb::<f32>::new(48_000).split();
        let counters = Arc::new(WorkerCounters::default());
        let mut p = Pipeline::new(
            Box::new(PassthroughConverter),
            config(48_000, 48_000, 48_000, 0),
            counters,
        )
        .unwrap();
        let block = [0.3f32; 480];

        p.process_block(&block, &mut prod);
        let plain: Vec<f32> = std::iter::from_fn(|| cons.try_pop()).collect();
        assert_eq!(plain, block);

        p.set_voice(Some(VoiceSettings::new(VoicePreset::Radio)));
        p.process_block(&block, &mut prod);
        let radio: Vec<f32> = std::iter::from_fn(|| cons.try_pop()).collect();
        assert_eq!(radio.len(), block.len());
        assert_ne!(radio, block, "radio should change the signal");

        p.set_voice(Some(VoiceSettings::new(VoicePreset::Natural)));
        // The switch crossfades over 40 ms (4 blocks), then is a bypass.
        for _ in 0..5 {
            p.process_block(&block, &mut prod);
        }
        let _ = std::iter::from_fn(|| cons.try_pop()).count();
        p.process_block(&block, &mut prod);
        let back: Vec<f32> = std::iter::from_fn(|| cons.try_pop()).collect();
        assert_eq!(back, block, "neutral voice is a bypass");
    }

    #[test]
    fn switching_voices_mid_stream_does_not_jump() {
        use crate::voice::VoicePreset;
        let (mut prod, mut cons) = HeapRb::<f32>::new(480_000).split();
        let counters = Arc::new(WorkerCounters::default());
        let mut p = Pipeline::new(
            Box::new(PassthroughConverter),
            config(48_000, 48_000, 48_000, 0),
            counters,
        )
        .unwrap();
        p.set_voice(Some(VoiceSettings::new(VoicePreset::Cave)));
        p.skip_fade();
        let tone: Vec<f32> = (0..480).map(|i| (i as f32 * 0.0628).sin() * 0.4).collect(); // 480 Hz
        let mut out = Vec::new();
        for i in 0..40 {
            if i == 20 {
                p.set_voice(Some(VoiceSettings::new(VoicePreset::Radio)));
            }
            p.process_block(&tone, &mut prod);
            out.extend(std::iter::from_fn(|| cons.try_pop()));
        }
        // The steepest step around the switch stays within what the steady
        // signals themselves produce.
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let steady = step(&out[480 * 10..480 * 19]).max(step(&out[480 * 30..480 * 39]));
        let around = step(&out[480 * 19..480 * 26]);
        assert!(
            around <= steady * 1.5,
            "switch step {around} vs steady {steady}"
        );
    }

    #[test]
    fn drops_when_over_latency_budget() {
        let (mut prod, _cons) = HeapRb::<f32>::new(4096).split();
        let counters = Arc::new(WorkerCounters::default());
        let mut cfg = config(48_000, 48_000, 48_000, 0);
        cfg.max_buffered = 500;
        let mut p = Pipeline::new(Box::new(PassthroughConverter), cfg, counters.clone()).unwrap();

        p.process_block(&[0.0; 480], &mut prod);
        p.process_block(&[0.0; 480], &mut prod);
        assert_eq!(prod.occupied_len(), 480);
        assert_eq!(counters.dropped_samples.load(Ordering::Relaxed), 480);
    }
}
