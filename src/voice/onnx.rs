use anyhow::{anyhow, Context, Result};
use ort::{
    environment::Environment,
    session::{builder::GraphOptimizationLevel, Session},
};
use std::path::{Path, PathBuf};

/// Creates the ONNX Runtime environment.
///
/// VoxRust loads ONNX Runtime at run time (`ort`'s `load-dynamic` feature),
/// so builds need no native download. The library is looked up in order:
/// 1. `dylib`, when given;
/// 2. the `ORT_DYLIB_PATH` environment variable;
/// 3. `onnxruntime.dll` (or `.so`/`.dylib`) next to the executable;
/// 4. the system library search path.
pub fn create_environment(dylib: Option<&Path>) -> Result<Environment> {
    let explicit = dylib
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("ORT_DYLIB_PATH").map(PathBuf::from))
        .or_else(bundled_runtime_path);

    let builder = match explicit {
        Some(path) => ort::init_from(&path)
            .map_err(|e| anyhow!("failed to load ONNX Runtime from {}: {e}", path.display()))?,
        None => ort::init(),
    };

    builder
        .with_name("voxrust")
        .build()
        .map_err(|e| anyhow!("failed to create ONNX Runtime environment: {e}"))
}

fn bundled_runtime_path() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    };
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.is_file().then_some(path)
}

/// Loaded ONNX graph used by the model adapters.
pub struct OnnxVoiceModel {
    pub path: PathBuf,
    pub session: Session,
}

impl OnnxVoiceModel {
    pub fn load(path: impl AsRef<Path>, environment: &Environment) -> Result<Self> {
        let path = path.as_ref().to_path_buf();

        if !path.is_file() {
            anyhow::bail!("ONNX model does not exist: {}", path.display());
        }

        let session = Session::builder(environment)
            .context("failed to create ONNX session builder")?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| anyhow!("failed to configure ONNX optimization: {e}"))?
            .with_intra_threads(1)
            .map_err(|e| anyhow!("failed to configure ONNX worker threads: {e}"))?
            .commit_from_file(&path)
            .with_context(|| format!("failed to load ONNX model: {}", path.display()))?;

        Ok(Self { path, session })
    }

    pub fn input_names(&self) -> Vec<String> {
        self.session
            .inputs()
            .iter()
            .map(|i| i.name().to_string())
            .collect()
    }

    pub fn output_names(&self) -> Vec<String> {
        self.session
            .outputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect()
    }
}
