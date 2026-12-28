use crate::types::{DetectedTarget, DriveInfo, RunningProcessInfo};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0000_0010;
#[cfg(windows)]
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

pub fn detect_comfyui_targets(custom_paths: &[String], drives: &[DriveInfo]) -> Vec<DetectedTarget> {
    let mut candidates: Vec<PathBuf> = custom_paths.iter().map(PathBuf::from).collect();

    for d in drives {
        let base = PathBuf::from(&d.mount_point);
        candidates.push(base.join("ComfyUI_windows_portable"));
        candidates.push(base.join("ComfyUI"));
        candidates.push(base.join("AI").join("ComfyUI_windows_portable"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("ComfyUI"));
        candidates.push(home.join("ComfyUI_windows_portable"));
    }
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("ComfyUI"));
    }

    let mut found = Vec::new();
    let mut seen = Vec::<String>::new();

    for cand in candidates {
        if !cand.exists() {
            continue;
        }
        let app_dir = resolve_comfy_app_dir(&cand);
        let Some(models_dir) = app_dir.as_ref().map(|d| d.join("models")).filter(|p| p.exists()) else {
            continue;
        };
        let norm = cand.to_string_lossy().to_ascii_lowercase();
        if seen.contains(&norm) {
            continue;
        }
        seen.push(norm);

        let app_root = app_dir.unwrap();
        let custom_nodes = list_dir_names(&app_root.join("custom_nodes"), &["__pycache__"]);
        let mut reusable = Vec::new();
        let mut models_summary = Vec::new();

        for sub in ["checkpoints", "diffusion_models", "unet", "text_encoders", "vae", "loras"] {
            let entries = list_dir_names(&models_dir.join(sub), &[]);
            let filtered: Vec<String> = entries
                .into_iter()
                .filter(|n| !n.starts_with("put_"))
                .collect();
            if !filtered.is_empty() {
                models_summary.push(format!("{sub}: {}", filtered.join(", ")));
                for item in filtered {
                    reusable.push(format!("{sub}/{item}"));
                }
            }
        }

        let is_portable = cand.join("python_embeded").join("python.exe").exists();
        let mut details = Vec::new();
        if is_portable {
            details.push("Portable build with embedded Python".to_string());
        } else {
            details.push("Standard ComfyUI directory".to_string());
        }

        found.push(DetectedTarget {
            adapter_id: "comfyui".to_string(),
            name: if is_portable { "ComfyUI Portable" } else { "ComfyUI" }.to_string(),
            root_path: cand.to_string_lossy().to_string(),
            version: None,
            healthy: true,
            details,
            existing_custom_nodes: custom_nodes,
            existing_models_summary: models_summary,
            reusable_assets: reusable,
        });
    }

    found
}

pub fn resolve_comfy_app_dir(root: &Path) -> Option<PathBuf> {
    if root.join("ComfyUI").join("models").exists() {
        Some(root.join("ComfyUI"))
    } else if root.join("models").exists() {
        Some(root.to_path_buf())
    } else {
        None
    }
}

pub fn comfy_dest_for_subdir(root: &Path, subdir: &str, file_name: &str) -> PathBuf {
    let app_dir = resolve_comfy_app_dir(root).unwrap_or_else(|| root.to_path_buf());
    if subdir == "workflows" {
        app_dir.join("user").join("default").join("workflows").join(file_name)
    } else {
        app_dir.join("models").join(subdir).join(file_name)
    }
}

pub fn find_matching_existing_asset(target: &DetectedTarget, match_terms: &[String]) -> Option<String> {
    if match_terms.is_empty() {
        return None;
    }
    for asset in &target.reusable_assets {
        let lower = asset.to_ascii_lowercase();
        if match_terms.iter().any(|t| !t.is_empty() && lower.contains(&t.to_ascii_lowercase())) {
            return Some(asset.clone());
        }
    }
    None
}

pub fn has_custom_node(target: &DetectedTarget, node_name: &str) -> bool {
    target
        .existing_custom_nodes
        .iter()
        .any(|n| n.eq_ignore_ascii_case(node_name))
}

pub fn comfyui_manager_dir(root: &Path) -> Option<PathBuf> {
    resolve_comfy_app_dir(root).map(|app_dir| app_dir.join("custom_nodes").join("ComfyUI-Manager"))
}

pub fn comfyui_manager_config_path(root: &Path) -> Option<PathBuf> {
    let app_dir = resolve_comfy_app_dir(root)?;
    let v3_path = app_dir.join("user").join("__manager").join("config.ini");
    if v3_path.exists() {
        return Some(v3_path);
    }
    let legacy_path = app_dir
        .join("user")
        .join("default")
        .join("ComfyUI-Manager")
        .join("config.ini");
    if legacy_path.exists() {
        return Some(legacy_path);
    }
    Some(v3_path)
}

pub fn parse_allow_pip_install(content: &str) -> bool {
    let mut in_default = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_default = line[1..line.len() - 1].trim().eq_ignore_ascii_case("default");
            continue;
        }
        if in_default {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim().eq_ignore_ascii_case("allow_pip_install") {
                    let val = v.trim().to_ascii_lowercase();
                    return matches!(val.as_str(), "true" | "1" | "yes");
                }
            }
        }
    }
    false
}

pub fn set_allow_pip_install_in_ini(content: &str, enabled: bool) -> String {
    let target_val = if enabled { "True" } else { "False" };
    let eol = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = if content.is_empty() {
        Vec::new()
    } else {
        content.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect()
    };

    let mut default_start: Option<usize> = None;
    let mut default_end: usize = lines.len();
    let mut in_default = false;

    for (i, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_default {
                default_end = i;
                break;
            }
            if trimmed[1..trimmed.len() - 1].trim().eq_ignore_ascii_case("default") {
                in_default = true;
                default_start = Some(i);
            }
            continue;
        }
        if in_default {
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim().eq_ignore_ascii_case("allow_pip_install") {
                    lines[i] = format!("allow_pip_install = {target_val}");
                    let mut out = lines.join(eol);
                    if content.ends_with('\n') && !out.ends_with('\n') {
                        out.push_str(eol);
                    }
                    return out;
                }
            }
        }
    }

    if let Some(_start) = default_start {
        // Insert right before the next section (or trailing blank lines)
        let mut insert_at = default_end;
        while insert_at > _start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, format!("allow_pip_install = {target_val}"));
        let mut out = lines.join(eol);
        if content.ends_with('\n') && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out
    } else {
        let mut out = content.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&format!("[default]{eol}allow_pip_install = {target_val}{eol}"));
        out
    }
}

pub fn read_manager_pip_install(root: &Path) -> Result<(bool, String), String> {
    let cfg = comfyui_manager_config_path(root)
        .ok_or_else(|| format!("ComfyUI directory not found under {}", root.display()))?;
    let enabled = if cfg.exists() {
        let content = fs::read_to_string(&cfg)
            .map_err(|e| format!("Failed reading {}: {e}", cfg.display()))?;
        parse_allow_pip_install(&content)
    } else {
        false
    };
    Ok((enabled, cfg.to_string_lossy().to_string()))
}

pub fn write_manager_pip_install(root: &Path, enabled: bool) -> Result<(bool, String), String> {
    let cfg = comfyui_manager_config_path(root)
        .ok_or_else(|| format!("ComfyUI directory not found under {}", root.display()))?;
    if let Some(parent) = cfg.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    let existing = if cfg.exists() {
        fs::read_to_string(&cfg)
            .map_err(|e| format!("Failed reading {}: {e}", cfg.display()))?
    } else {
        String::new()
    };
    let updated = set_allow_pip_install_in_ini(&existing, enabled);
    fs::write(&cfg, updated)
        .map_err(|e| format!("Failed writing {}: {e}", cfg.display()))?;
    Ok((enabled, cfg.to_string_lossy().to_string()))
}

pub fn find_comfy_python(root: &Path, app_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        root.join("python_embeded").join("python.exe"),
        root.join(".venv").join("Scripts").join("python.exe"),
        app_dir.join(".venv").join("Scripts").join("python.exe"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn normalize_root_prefix(root: &Path) -> String {
    let s = root
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let trimmed = s.trim_end_matches('\\');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\\")
    }
}

fn matches_process_using_root(
    pid: u32,
    name: &str,
    exe_path: &str,
    command_line: &str,
    root_prefix: &str,
    self_pid: u32,
) -> bool {
    if pid == 0 || pid == self_pid || root_prefix.is_empty() {
        return false;
    }
    let exe_norm = exe_path.replace('/', "\\").to_ascii_lowercase();
    if exe_norm.starts_with(root_prefix) {
        return true;
    }
    let lower_name = name.to_ascii_lowercase();
    let is_runtime = matches!(
        lower_name.as_str(),
        "python.exe" | "pythonw.exe" | "cmd.exe" | "uv.exe" | "pwsh.exe" | "powershell.exe"
    );
    if !is_runtime {
        return false;
    }
    let cmd_norm = command_line.replace('/', "\\").to_ascii_lowercase();
    cmd_norm.contains(root_prefix)
}

#[cfg(windows)]
pub fn find_processes_using_path(target_root: &Path) -> Vec<RunningProcessInfo> {
    let root_prefix = normalize_root_prefix(target_root);
    if root_prefix.is_empty() {
        return Vec::new();
    }
    let self_pid = std::process::id();
    let script = "Get-CimInstance Win32_Process | Select-Object ProcessId,Name,ExecutablePath,CommandLine | ConvertTo-Json -Compress";
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", script]);
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return Vec::new();
    };
    let rows: Vec<serde_json::Value> = match val {
        serde_json::Value::Array(arr) => arr,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => return Vec::new(),
    };

    let mut out = Vec::new();
    for row in rows {
        let pid = row.get("ProcessId").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let name = row.get("Name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let exe = row.get("ExecutablePath").and_then(|v| v.as_str()).unwrap_or("");
        let cmdline = row.get("CommandLine").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if matches_process_using_root(pid, &name, exe, &cmdline, &root_prefix, self_pid) {
            out.push(RunningProcessInfo {
                pid,
                name,
                command_line: cmdline,
            });
        }
    }
    out.sort_by_key(|p| p.pid);
    out
}

#[cfg(not(windows))]
pub fn find_processes_using_path(_target_root: &Path) -> Vec<RunningProcessInfo> {
    Vec::new()
}

#[cfg(windows)]
pub fn stop_processes(pids: &[u32]) -> Result<usize, String> {
    let self_pid = std::process::id();
    let mut stopped = 0usize;
    for &pid in pids {
        if pid == 0 || pid == self_pid {
            continue;
        }
        let mut cmd = Command::new("taskkill");
        cmd.args(["/F", "/T", "/PID", &pid.to_string()]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let status = cmd
            .output()
            .map_err(|e| format!("Failed stopping PID {pid}: {e}"))?;
        if status.status.success() {
            stopped += 1;
        }
    }
    Ok(stopped)
}

#[cfg(not(windows))]
pub fn stop_processes(_pids: &[u32]) -> Result<usize, String> {
    Ok(0)
}

pub fn launch_comfyui(root: &Path, vram_flag: &str) -> Result<String, String> {
    let embedded_py = root.join("python_embeded").join("python.exe");
    let venv_py = root.join(".venv").join("Scripts").join("python.exe");
    let app_dir = resolve_comfy_app_dir(root).ok_or_else(|| "ComfyUI directory not found".to_string())?;
    let main_py = app_dir.join("main.py");

    if embedded_py.exists() && main_py.exists() {
        let mut cmd = Command::new(&embedded_py);
        cmd.arg("-s")
            .arg(&main_py)
            .arg("--windows-standalone-build");
        if !vram_flag.trim().is_empty() {
            cmd.arg(vram_flag.trim());
        }
        cmd.current_dir(root);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NEW_CONSOLE);
        cmd.spawn()
            .map_err(|e| format!("Failed launching ComfyUI: {e}"))?;
        return Ok(format!("Launched ComfyUI with {vram_flag}"));
    }

    if venv_py.exists() && main_py.exists() {
        let mut cmd = Command::new(&venv_py);
        cmd.arg(&main_py);
        if !vram_flag.trim().is_empty() {
            cmd.arg(vram_flag.trim());
        }
        cmd.current_dir(app_dir);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NEW_CONSOLE);
        cmd.spawn()
            .map_err(|e| format!("Failed launching ComfyUI (.venv): {e}"))?;
        return Ok(format!("Launched ComfyUI (.venv) with {vram_flag}"));
    }

    let bat = root.join("run_nvidia_gpu.bat");
    if bat.exists() {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", &bat.to_string_lossy()]);
        cmd.current_dir(root);
        cmd.spawn()
            .map_err(|e| format!("Failed launching run_nvidia_gpu.bat: {e}"))?;
        return Ok("Launched ComfyUI via run_nvidia_gpu.bat".to_string());
    }

    Err("Could not find python_embeded/python.exe, .venv/Scripts/python.exe, or run_nvidia_gpu.bat".to_string())
}

fn list_dir_names(dir: &Path, ignore: &[&str]) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".example") {
            continue;
        }
        if ignore.iter().any(|i| i.eq_ignore_ascii_case(&name)) {
            continue;
        }
        names.push(name);
    }
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_manager_dir_and_python_for_portable_and_venv() {
        let base = std::env::temp_dir().join(format!("modeldock_comfy_test_{}", uuid::Uuid::new_v4()));
        let portable_app = base.join("portable").join("ComfyUI");
        fs::create_dir_all(portable_app.join("models")).unwrap();
        let portable_py = base.join("portable").join("python_embeded").join("python.exe");
        fs::create_dir_all(portable_py.parent().unwrap()).unwrap();
        fs::write(&portable_py, b"").unwrap();

        assert_eq!(
            comfyui_manager_dir(&base.join("portable")),
            Some(portable_app.join("custom_nodes").join("ComfyUI-Manager"))
        );
        assert_eq!(
            find_comfy_python(&base.join("portable"), &portable_app),
            Some(portable_py)
        );

        let venv_root = base.join("venv_install");
        fs::create_dir_all(venv_root.join("models")).unwrap();
        let venv_py = venv_root.join(".venv").join("Scripts").join("python.exe");
        fs::create_dir_all(venv_py.parent().unwrap()).unwrap();
        fs::write(&venv_py, b"").unwrap();

        assert_eq!(
            comfyui_manager_dir(&venv_root),
            Some(venv_root.join("custom_nodes").join("ComfyUI-Manager"))
        );
        assert_eq!(find_comfy_python(&venv_root, &venv_root), Some(venv_py));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn matches_only_exact_root_prefix_and_excludes_self() {
        let prefix = normalize_root_prefix(Path::new(r"J:\ComfyUI"));
        assert_eq!(prefix, r"j:\comfyui\");
        assert!(matches_process_using_root(
            4200,
            "python.exe",
            r"J:\ComfyUI\.venv\Scripts\python.exe",
            r"J:\ComfyUI\.venv\Scripts\python.exe main.py",
            &prefix,
            999,
        ));
        assert!(matches_process_using_root(
            4201,
            "python.exe",
            r"C:\Python312\python.exe",
            r"python.exe J:\ComfyUI\main.py --lowvram",
            &prefix,
            999,
        ));
        assert!(!matches_process_using_root(
            4202,
            "python.exe",
            r"J:\ComfyUI_windows_portable\python_embeded\python.exe",
            r"J:\ComfyUI_windows_portable\ComfyUI\main.py",
            &prefix,
            999,
        ));
        assert!(!matches_process_using_root(
            999,
            "python.exe",
            r"J:\ComfyUI\.venv\Scripts\python.exe",
            r"J:\ComfyUI\.venv\Scripts\python.exe main.py",
            &prefix,
            999,
        ));
        assert!(!matches_process_using_root(
            4203,
            "Code.exe",
            r"C:\Program Files\VSCode\Code.exe",
            r"Code.exe J:\ComfyUI\main.py",
            &prefix,
            999,
        ));
    }

    #[test]
    fn parses_and_updates_manager_allow_pip_install_ini() {
        let sample = "[default]\r\nsecurity_level = normal\r\nallow_pip_install = False\r\n[other]\r\nflag = 1\r\n";
        assert!(!parse_allow_pip_install(sample));
        let enabled = set_allow_pip_install_in_ini(sample, true);
        assert!(parse_allow_pip_install(&enabled));
        assert!(enabled.contains("allow_pip_install = True"));
        assert!(enabled.contains("[other]\r\nflag = 1"));

        let missing_key = "[default]\nsecurity_level = normal\n\n[other]\nflag = 1\n";
        let inserted = set_allow_pip_install_in_ini(missing_key, true);
        assert!(parse_allow_pip_install(&inserted));
        assert!(inserted.contains("allow_pip_install = True"));
        assert!(inserted.contains("[other]\nflag = 1"));

        let empty_updated = set_allow_pip_install_in_ini("", true);
        assert!(parse_allow_pip_install(&empty_updated));
    }
}
