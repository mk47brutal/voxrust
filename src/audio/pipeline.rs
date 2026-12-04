use ringbuf::HeapRb;

/// A bounded PCM transport used between the real-time audio callback
/// and the conversion worker.
pub struct AudioRing {
    pub input: HeapRb<f32>,
    pub output: HeapRb<f32>,
}

impl AudioRing {
    pub fn new(capacity_samples: usize) -> Self {
        Self {
            input: HeapRb::new(capacity_samples),
            output: HeapRb::new(capacity_samples),
        }
    }
}
