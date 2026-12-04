use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ModelInfo {
    pub name: String,
    pub path: PathBuf,
}

pub fn discover_models(dir: impl AsRef<Path>) -> Result<Vec<ModelInfo>> {
    let dir = dir.as_ref();
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut models = Vec::new();
    for entry in std::fs::read_dir(dir).context("failed to read model directory")? {
        let entry = entry?;
        let path = entry.path();

        if path.extension().and_then(|e| e.to_str()) == Some("onnx") {
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("Unnamed model")
                .to_string();

            models.push(ModelInfo { name, path });
        }
    }

    models.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(models)
}
