use crate::voice::{PassthroughConverter, VoiceConverter};
use std::sync::mpsc::{Receiver, SyncSender};
use std::thread::{self, JoinHandle};

pub struct ConversionWorker {
    handle: Option<JoinHandle<()>>,
}

impl ConversionWorker {
    pub fn start(
        input: Receiver<Vec<f32>>,
        output: SyncSender<Vec<f32>>,
    ) -> Self {
        let handle = thread::Builder::new()
            .name("voxrust-inference".into())
            .spawn(move || {
                let mut converter = PassthroughConverter;

                while let Ok(block) = input.recv() {
                    let mut converted = Vec::with_capacity(block.len());
                    if let Err(err) = converter.convert(&block, &mut converted) {
                        tracing::error!("voice conversion failed: {err}");
                        continue;
                    }

                    if output.send(converted).is_err() {
                        break;
                    }
                }
            })
            .expect("failed to start voice conversion worker");

        Self { handle: Some(handle) }
    }

    pub fn join(mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
