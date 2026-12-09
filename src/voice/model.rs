use anyhow::{Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub name: String,
    pub path: PathBuf,
}

/// Lists `.onnx` files in `dir`, sorted by name. A missing directory is not
/// an error: it simply has no models yet.
pub fn discover_models(dir: impl AsRef<Path>) -> Result<Vec<ModelInfo>> {
    let dir = dir.as_ref();
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut models = Vec::new();
    for entry in std::fs::read_dir(dir).context("failed to read model directory")? {
        let path = entry?.path();
        let is_onnx = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("onnx"));

        if is_onnx && path.is_file() {
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("Unnamed model")
                .to_string();
            models.push(ModelInfo { name, path });
        }
    }

    models.sort_by_key(|m| m.name.to_lowercase());
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_onnx_files_sorted() {
        let dir = std::env::temp_dir().join(format!("voxrust-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["b.onnx", "A.ONNX", "notes.txt"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let names: Vec<_> = discover_models(&dir)
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, vec!["A", "b"]);
    }

    #[test]
    fn missing_dir_is_empty() {
        assert!(discover_models("/definitely/not/here").unwrap().is_empty());
    }
}
