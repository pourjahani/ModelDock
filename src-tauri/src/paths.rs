use crate::types::AppPaths;
use std::fs;
use std::path::{Path, PathBuf};

pub fn resolve_app_paths() -> Result<AppPaths, String> {
    let exe_path = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {e}"))?;
    let exe_dir = exe_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let exe_dir_str = exe_dir.to_string_lossy().to_lowercase();
    let in_protected_dir = exe_dir_str.contains("\\program files\\")
        || exe_dir_str.contains("\\program files (x86)\\")
        || exe_dir_str.contains("\\windows\\");

    let sidecar_dir = exe_dir.join("ModelDock-data");
    let portable_marker = exe_dir.join("portable.marker").exists();

    let (data_dir, portable_mode) = if portable_marker || (!in_protected_dir && is_dir_writable(&exe_dir)) {
        (sidecar_dir, true)
    } else {
        let local = dirs::data_local_dir()
            .unwrap_or_else(|| exe_dir.clone())
            .join("ModelDock");
        (local, false)
    };

    let bin_dir = data_dir.join("bin");
    let venvs_dir = data_dir.join("venvs");
    let logs_dir = data_dir.join("logs");
    let cache_dir = data_dir.join("cache");
    let default_library_dir = data_dir.join("models");

    for dir in [&data_dir, &bin_dir, &venvs_dir, &logs_dir, &cache_dir, &default_library_dir] {
        fs::create_dir_all(dir)
            .map_err(|e| format!("Failed creating directory {}: {e}", dir.display()))?;
    }

    let db_path = data_dir.join("catalog.db");
    let hostname = sysinfo::System::host_name().unwrap_or_else(|| "windows-pc".to_string());
    let machine_id = sanitize_id(&hostname);

    Ok(AppPaths {
        exe_path: exe_path.to_string_lossy().to_string(),
        exe_dir: exe_dir.to_string_lossy().to_string(),
        data_dir: data_dir.to_string_lossy().to_string(),
        db_path: db_path.to_string_lossy().to_string(),
        bin_dir: bin_dir.to_string_lossy().to_string(),
        venvs_dir: venvs_dir.to_string_lossy().to_string(),
        logs_dir: logs_dir.to_string_lossy().to_string(),
        cache_dir: cache_dir.to_string_lossy().to_string(),
        default_library_dir: default_library_dir.to_string_lossy().to_string(),
        portable_mode,
        machine_id,
    })
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".modeldock_write_test_{}", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn sanitize_id(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

pub fn safe_filename(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect()
}

pub fn drive_prefix(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        Some(format!("{}:\\", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}
