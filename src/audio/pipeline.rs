use std::sync::mpsc::{self, Receiver, SyncSender};

pub const PIPELINE_CAPACITY: usize = 8;

/// Bounded channels keep audio memory usage predictable and prevent an
/// overloaded model worker from growing an unbounded queue.
pub struct AudioPipeline {
    pub input_tx: SyncSender<Vec<f32>>,
    pub input_rx: Receiver<Vec<f32>>,
    pub output_tx: SyncSender<Vec<f32>>,
    pub output_rx: Receiver<Vec<f32>>,
}

impl AudioPipeline {
    pub fn new() -> Self {
        let (input_tx, input_rx) = mpsc::sync_channel(PIPELINE_CAPACITY);
        let (output_tx, output_rx) = mpsc::sync_channel(PIPELINE_CAPACITY);

        Self {
            input_tx,
            input_rx,
            output_tx,
            output_rx,
        }
    }
}
