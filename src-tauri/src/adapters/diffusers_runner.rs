use std::path::{Path, PathBuf};

const DIFFUSERS_SERVER_PY: &str = include_str!("../../assets/templates/diffusers_server.py");

pub fn ensure_bridge_script(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = data_dir.join("scripts");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed creating scripts dir: {e}"))?;
    let script_path = dir.join("diffusers_server.py");
    std::fs::write(&script_path, DIFFUSERS_SERVER_PY)
        .map_err(|e| format!("Failed writing diffusers_server.py: {e}"))?;
    Ok(script_path)
}
