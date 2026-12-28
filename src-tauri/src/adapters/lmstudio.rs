use crate::linker::attach_file;
use crate::paths::safe_filename;
use crate::types::{DetectedTarget, LinkMode};
use std::path::{Path, PathBuf};

pub fn detect_lmstudio(custom_paths: &[String]) -> Option<DetectedTarget> {
    let mut candidates: Vec<PathBuf> = custom_paths.iter().map(PathBuf::from).collect();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".lmstudio").join("models"));
        candidates.push(home.join(".cache").join("lm-studio").join("models"));
    }

    for path in candidates {
        if path.exists() {
            let mut summary = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&path) {
                for e in rd.flatten().take(12) {
                    summary.push(e.file_name().to_string_lossy().to_string());
                }
            }
            return Some(DetectedTarget {
                adapter_id: "lmstudio".to_string(),
                name: "LM Studio".to_string(),
                root_path: path.to_string_lossy().to_string(),
                version: None,
                healthy: true,
                details: vec!["GGUF model folder detected".to_string()],
                existing_custom_nodes: vec![],
                existing_models_summary: summary,
                reusable_assets: vec![],
            });
        }
    }
    None
}

pub fn link_gguf_to_lmstudio(
    lmstudio_models_root: &Path,
    src_gguf: &Path,
    author: &str,
    repo_name: &str,
    mode: LinkMode,
) -> Result<(String, String), String> {
    let file_name = src_gguf
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "Invalid GGUF file path".to_string())?;
    let dest = lmstudio_models_root
        .join(safe_filename(author))
        .join(safe_filename(repo_name))
        .join(safe_filename(&file_name));
    let mode_used = attach_file(src_gguf, &dest, mode)?;
    Ok((dest.to_string_lossy().to_string(), mode_used))
}

