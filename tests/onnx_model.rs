//! Runs a real ONNX model through the converter.
//!
//! Needs an ONNX Runtime library, so it only runs when `ORT_DYLIB_PATH`
//! points at one (for example `onnxruntime.dll` from the official release).

use std::path::Path;
use voxrust::voice::{create_environment, OnnxMonoConverter, VoiceConverter};

#[test]
fn half_gain_model_converts_audio() {
    let Some(dylib) = std::env::var_os("ORT_DYLIB_PATH") else {
        eprintln!("skipping: ORT_DYLIB_PATH not set");
        return;
    };

    let env = create_environment(Some(Path::new(&dylib))).expect("load ONNX Runtime");
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/half_gain.onnx");
    let mut converter = OnnxMonoConverter::load(&model, &env).expect("load model");
    assert_eq!(converter.name(), "ONNX: half_gain");

    let input: Vec<f32> = (0..320).map(|i| (i as f32 / 320.0) - 0.5).collect();
    let mut output = Vec::new();
    converter.convert(&input, &mut output).expect("inference");

    assert_eq!(output.len(), input.len());
    for (i, o) in input.iter().zip(&output) {
        assert!((i * 0.5 - o).abs() < 1e-6);
    }
}
