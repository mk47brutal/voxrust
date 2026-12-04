//! Real-time audio pipeline.
//!
//! The audio callback should remain allocation-free and non-blocking.
//! Model inference belongs on a worker thread; the callback exchanges
//! fixed-size PCM blocks through a lock-free ring buffer.

pub mod pipeline;
