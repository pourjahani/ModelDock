use crate::downloader::{build_download_client, send_with_safe_redirects};
use crate::env_manager::{download_and_extract_github_zip, ensure_portable_uv, uv_exe_path};
use crate::types::{HardwareProfile, ManagedVenv};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use tokio::io::AsyncWriteExt;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrerequisiteStatus {
    pub id: String,
    pub name: String,
    pub description: String,
    pub installed: bool,
    pub version: Option<String>,
    pub source: String,
    pub path: Option<String>,
    pub can_install: bool,
    pub action_label: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub tool: String,
    pub display_name: String,
    pub installed: bool,
    pub current_version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub download_url: Option<String>,
    pub message: String,
}

pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let re = regex::Regex::new(r"(\d+)\.(\d+)(?:\.(\d+))?").ok()?;
    let cap = re.captures(raw)?;
    let major = cap[1].parse::<u64>().ok()?;
    let minor = cap[2].parse::<u64>().ok()?;
    let patch = cap.get(3).and_then(|m| m.as_str().parse::<u64>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => {
            let c = current.trim().trim_start_matches('v');
            let l = latest.trim().trim_start_matches('v');
            !c.is_empty() && !l.is_empty() && !c.eq_ignore_ascii_case(l)
        }
    }
}

pub fn extract_pyproject_version(content: &str) -> Option<String> {
    let re = regex::Regex::new(r#"(?m)^\s*version\s*=\s*["']([^"']+)["']"#).ok()?;
    re.captures(content).map(|c| c[1].to_string())
}

pub fn extract_comfyui_local_version(root: &Path) -> Option<String> {
    for cand in [
        root.join("ComfyUI").join("pyproject.toml"),
        root.join("pyproject.toml"),
        root.join("ComfyUI").join("comfyui_version.py"),
        root.join("comfyui_version.py"),
    ] {
        if let Ok(txt) = std::fs::read_to_string(&cand) {
            if let Some(v) = extract_pyproject_version(&txt) {
                return Some(v);
            }
            if let Ok(re) = regex::Regex::new(r#"__version__\s*=\s*["']([^"']+)["']"#) {
                if let Some(cap) = re.captures(&txt) {
                    return Some(cap[1].to_string());
                }
            }
        }
    }
    None
}

fn run_version_cmd(bin: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    if !out.status.success() && out.stdout.is_empty() {
        return None;
    }
    let combined = format!(
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let line = combined.lines().next()?.trim().to_string();
    if line.is_empty() { None } else { Some(line) }
}

pub fn check_basic_requirements(bin_dir: &Path, hw: &HardwareProfile) -> Vec<PrerequisiteStatus> {
    let mut list = Vec::new();

    // 1. Portable uv
    let portable_uv = uv_exe_path(bin_dir);
    let (uv_installed, uv_ver, uv_src, uv_path) = if portable_uv.exists() {
        let v = run_version_cmd(&portable_uv, &["--version"])
            .and_then(|s| parse_semver_tuple(&s).map(|t| format!("{}.{}.{}", t.0, t.1, t.2)));
        (true, v, "ModelDock portable", Some(portable_uv.to_string_lossy().to_string()))
    } else if let Some(sys_uv) = run_version_cmd(Path::new("uv"), &["--version"]) {
        let v = parse_semver_tuple(&sys_uv).map(|t| format!("{}.{}.{}", t.0, t.1, t.2));
        (true, v, "System PATH", None)
    } else {
        (false, None, "Not installed", None)
    };
    list.push(PrerequisiteStatus {
        id: "uv".to_string(),
        name: "uv Package Manager".to_string(),
        description: "Fast portable Python & wheel installer used for isolated venvs and ComfyUI.".to_string(),
        installed: uv_installed,
        version: uv_ver,
        source: uv_src.to_string(),
        path: uv_path,
        can_install: !uv_installed,
        action_label: if uv_installed { "Installed" } else { "Install" }.to_string(),
        note: None,
    });

    // 2. Python 3.12 (system or uv-managed)
    let (py_installed, py_ver, py_src) = if portable_uv.exists() {
        let uv_py = run_version_cmd(&portable_uv, &["python", "list", "--only-installed"]);
        if let Some(txt) = uv_py {
            if txt.contains("3.12") {
                (true, Some("3.12 (uv)".to_string()), "uv managed")
            } else if let Some(sys_py) = run_version_cmd(Path::new("python"), &["--version"]) {
                (true, parse_semver_tuple(&sys_py).map(|t| format!("{}.{}.{}", t.0, t.1, t.2)), "System PATH")
            } else {
                (false, None, "Not installed")
            }
        } else if let Some(sys_py) = run_version_cmd(Path::new("python"), &["--version"]) {
            (true, parse_semver_tuple(&sys_py).map(|t| format!("{}.{}.{}", t.0, t.1, t.2)), "System PATH")
        } else {
            (false, None, "Not installed")
        }
    } else if let Some(sys_py) = run_version_cmd(Path::new("python"), &["--version"]) {
        (true, parse_semver_tuple(&sys_py).map(|t| format!("{}.{}.{}", t.0, t.1, t.2)), "System PATH")
    } else {
        (false, None, "Not installed")
    };
    list.push(PrerequisiteStatus {
        id: "python312".to_string(),
        name: "Python 3.12".to_string(),
        description: "Recommended runtime for PyTorch, Diffusers, ComfyUI, and custom nodes.".to_string(),
        installed: py_installed,
        version: py_ver,
        source: py_src.to_string(),
        path: None,
        can_install: !py_installed || py_src != "uv managed",
        action_label: if py_installed { "Install 3.12" } else { "Install" }.to_string(),
        note: if py_installed && !py_src.contains("uv") {
            Some("System Python detected; optional uv-managed Python 3.12 avoids version conflicts.".to_string())
        } else {
            None
        },
    });

    // 3. Git (system or portable MinGit)
    let portable_git = bin_dir.join("mingit").join("cmd").join("git.exe");
    let (git_installed, git_ver, git_src, git_path) = if portable_git.exists() {
        let v = run_version_cmd(&portable_git, &["--version"])
            .and_then(|s| parse_semver_tuple(&s).map(|t| format!("{}.{}.{}", t.0, t.1, t.2)));
        (true, v, "Portable MinGit", Some(portable_git.to_string_lossy().to_string()))
    } else if let Some(sys_git) = run_version_cmd(Path::new("git"), &["--version"]) {
        let v = parse_semver_tuple(&sys_git).map(|t| format!("{}.{}.{}", t.0, t.1, t.2));
        (true, v, "System PATH", None)
    } else {
        (false, None, "Not installed", None)
    };
    list.push(PrerequisiteStatus {
        id: "git".to_string(),
        name: "Git (Portable MinGit)".to_string(),
        description: "Needed by ComfyUI-Manager and some custom nodes or pip git+ dependencies.".to_string(),
        installed: git_installed,
        version: git_ver,
        source: git_src.to_string(),
        path: git_path,
        can_install: !git_installed,
        action_label: if git_installed { "Installed" } else { "Install" }.to_string(),
        note: None,
    });

    // 4. Visual C++ Redistributable x64
    let vc_dll = PathBuf::from(r"C:\Windows\System32\vcruntime140.dll");
    let vc_dll_1 = PathBuf::from(r"C:\Windows\System32\vcruntime140_1.dll");
    let vc_ok = vc_dll.exists() && vc_dll_1.exists();
    list.push(PrerequisiteStatus {
        id: "vcredist".to_string(),
        name: "VC++ Redistributable (x64)".to_string(),
        description: "Required by PyTorch, ONNX Runtime, llama.cpp, and most compiled AI wheels.".to_string(),
        installed: vc_ok,
        version: if vc_ok { Some("14.x".to_string()) } else { None },
        source: if vc_ok { "Windows System32".to_string() } else { "Missing".to_string() },
        path: if vc_ok { Some(vc_dll.to_string_lossy().to_string()) } else { None },
        can_install: true,
        action_label: if vc_ok { "Repair" } else { "Install" }.to_string(),
        note: Some("Launches official Microsoft vc_redist.x64.exe installer (requires UAC).".to_string()),
    });

    // 5. GPU Driver
    let primary_gpu = hw.gpus.first();
    let gpu_ok = primary_gpu.is_some();
    let gpu_ver = primary_gpu.and_then(|g| g.driver_version.clone());
    list.push(PrerequisiteStatus {
        id: "gpu_driver".to_string(),
        name: if hw.has_cuda {
            "NVIDIA GPU Driver"
        } else if hw.gpus.iter().any(|g| g.vendor.eq_ignore_ascii_case("AMD")) {
            "AMD GPU Driver"
        } else {
            "GPU Driver"
        }
        .to_string(),
        description: "Required for hardware-accelerated inference (CUDA / ROCm).".to_string(),
        installed: gpu_ok,
        version: gpu_ver,
        source: primary_gpu
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "CPU only".to_string()),
        path: None,
        can_install: true,
        action_label: "Driver Page".to_string(),
        note: None,
    });

    // 6. WebView2 Runtime (always present if GUI launched)
    list.push(PrerequisiteStatus {
        id: "webview2".to_string(),
        name: "Microsoft Edge WebView2".to_string(),
        description: "OS desktop web renderer powering ModelDock.exe with zero bundle bloat.".to_string(),
        installed: true,
        version: Some("Active".to_string()),
        source: "Windows OS".to_string(),
        path: None,
        can_install: false,
        action_label: "Ready".to_string(),
        note: None,
    });

    list
}

pub async fn install_basic_requirement<F>(
    id: &str,
    bin_dir: &Path,
    cache_dir: &Path,
    proxy_url: &str,
    mut on_log: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    match id {
        "uv" => {
            let p = ensure_portable_uv(bin_dir, proxy_url, &mut on_log).await?;
            Ok(format!("Installed portable uv.exe at {}", p.display()))
        }
        "python312" => {
            let uv = ensure_portable_uv(bin_dir, proxy_url, &mut on_log).await?;
            on_log("Installing managed Python 3.12 via uv...");
            let mut cmd = tokio::process::Command::new(&uv);
            cmd.args(["python", "install", "3.12"]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let out = cmd
                .output()
                .await
                .map_err(|e| format!("Failed running uv python install: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "uv python install 3.12 failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            on_log("Python 3.12 installed via uv.");
            Ok("Python 3.12 installed cleanly via portable uv.".to_string())
        }
        "git" => {
            let dest = bin_dir.join("mingit");
            if dest.join("cmd").join("git.exe").exists() {
                return Ok(format!("Portable MinGit already installed at {}", dest.display()));
            }
            on_log("Fetching latest Portable MinGit release URL from GitHub...");
            let client = build_download_client(proxy_url, None)?;
            let api_resp = client
                .get("https://api.github.com/repos/git-for-windows/git/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| format!("Failed querying GitHub for MinGit: {e}"))?;
            let v: Value = api_resp
                .json()
                .await
                .map_err(|e| format!("Invalid GitHub JSON for MinGit: {e}"))?;
            let zip_url = v
                .get("assets")
                .and_then(Value::as_array)
                .and_then(|assets| {
                    assets.iter().find_map(|a| {
                        let name = a.get("name").and_then(Value::as_str)?;
                        if name.starts_with("MinGit-") && name.ends_with("-64-bit.zip") && !name.contains("busybox") {
                            a.get("browser_download_url").and_then(Value::as_str).map(String::from)
                        } else {
                            None
                        }
                    })
                })
                .ok_or_else(|| "Could not locate MinGit 64-bit ZIP asset in latest release.".to_string())?;

            download_and_extract_github_zip(&zip_url, &dest, cache_dir, proxy_url, &mut on_log).await?;
            Ok(format!("Portable MinGit installed at {}", dest.display()))
        }
        "vcredist" => {
            let url = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
            on_log("Downloading official Microsoft VC++ Redistributable (x64)...");
            tokio::fs::create_dir_all(cache_dir).await.ok();
            let exe_path = cache_dir.join("vc_redist.x64.exe");
            let client = build_download_client(proxy_url, None)?;
            let resp = send_with_safe_redirects(&client, url, None, None).await?;
            if !resp.status().is_success() {
                return Err(format!("Failed downloading vc_redist.x64.exe: HTTP {}", resp.status().as_u16()));
            }
            let mut out = tokio::fs::File::create(&exe_path)
                .await
                .map_err(|e| format!("Failed creating temp installer: {e}"))?;
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| format!("Download interrupted: {e}"))?;
                out.write_all(&bytes).await.map_err(|e| format!("Write error: {e}"))?;
            }
            out.flush().await.ok();
            drop(out);
            on_log("Launching vc_redist.x64.exe (accept the Windows UAC prompt to finish)...");
            Command::new(&exe_path)
                .spawn()
                .map_err(|e| format!("Failed launching vc_redist.x64.exe: {e}"))?;
            Ok("Launched Microsoft VC++ Redistributable installer.".to_string())
        }
        "gpu_driver" => {
            let url = "https://www.nvidia.com/Download/index.aspx";
            #[cfg(windows)]
            {
                let _ = Command::new("rundll32.exe")
                    .args(["url.dll,FileProtocolHandler", url])
                    .spawn();
            }
            Ok("Opened official NVIDIA driver download page.".to_string())
        }
        other => Err(format!("Unknown prerequisite ID: {other}")),
    }
}

pub async fn check_tool_update(
    tool: &str,
    comfy_root: Option<&Path>,
    ollama_version: Option<&str>,
    bin_dir: &Path,
    proxy_url: &str,
) -> Result<UpdateCheckResult, String> {
    let client = build_download_client(proxy_url, None)?;

    match tool {
        "ollama" => {
            let Some(local_ver) = ollama_version.filter(|s| !s.is_empty()) else {
                return Ok(UpdateCheckResult {
                    tool: "ollama".to_string(),
                    display_name: "Ollama".to_string(),
                    installed: false,
                    current_version: None,
                    latest_version: None,
                    update_available: false,
                    release_url: Some("https://github.com/ollama/ollama/releases/latest".to_string()),
                    download_url: None,
                    message: "Ollama is not installed locally.".to_string(),
                });
            };
            let resp = client
                .get("https://api.github.com/repos/ollama/ollama/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| format!("Failed checking Ollama latest release: {e}"))?;
            let v: Value = resp.json().await.map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
            let tag = v.get("tag_name").and_then(Value::as_str).unwrap_or("").to_string();
            let release_url = v.get("html_url").and_then(Value::as_str).map(String::from);
            let avail = is_newer_version(local_ver, &tag);
            let message = if avail {
                format!("Update available: {local_ver} → {tag}")
            } else {
                format!("No update available — you are on the latest version ({local_ver}).")
            };
            Ok(UpdateCheckResult {
                tool: "ollama".to_string(),
                display_name: "Ollama".to_string(),
                installed: true,
                current_version: Some(local_ver.to_string()),
                latest_version: Some(tag),
                update_available: avail,
                release_url,
                download_url: Some("https://github.com/ollama/ollama/releases/latest/download/ollama-windows-amd64.zip".to_string()),
                message,
            })
        }
        "comfyui" => {
            let Some(root) = comfy_root else {
                return Ok(UpdateCheckResult {
                    tool: "comfyui".to_string(),
                    display_name: "ComfyUI".to_string(),
                    installed: false,
                    current_version: None,
                    latest_version: None,
                    update_available: false,
                    release_url: Some("https://github.com/Comfy-Org/ComfyUI/releases".to_string()),
                    download_url: None,
                    message: "ComfyUI is not installed locally.".to_string(),
                });
            };
            let local_ver = extract_comfyui_local_version(root);
            let resp = client
                .get("https://api.github.com/repos/Comfy-Org/ComfyUI/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| format!("Failed checking ComfyUI latest release: {e}"))?;
            let v: Value = resp.json().await.map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
            let latest_tag = v.get("tag_name").and_then(Value::as_str).unwrap_or("").to_string();
            let release_url = v
                .get("html_url")
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| Some("https://github.com/Comfy-Org/ComfyUI/releases".to_string()));

            if latest_tag.is_empty() {
                return Ok(UpdateCheckResult {
                    tool: "comfyui".to_string(),
                    display_name: "ComfyUI".to_string(),
                    installed: true,
                    current_version: local_ver,
                    latest_version: None,
                    update_available: false,
                    release_url,
                    download_url: None,
                    message: "Could not determine latest ComfyUI release tag.".to_string(),
                });
            }

            let avail = match &local_ver {
                Some(lv) => is_newer_version(lv, &latest_tag),
                None => true,
            };
            let message = if avail {
                format!(
                    "Update available: {} → {}",
                    local_ver.as_deref().unwrap_or("unknown"),
                    latest_tag
                )
            } else {
                format!(
                    "No update available — ComfyUI is on the latest version ({}).",
                    local_ver.as_deref().unwrap_or(&latest_tag)
                )
            };
            Ok(UpdateCheckResult {
                tool: "comfyui".to_string(),
                display_name: "ComfyUI".to_string(),
                installed: true,
                current_version: local_ver,
                latest_version: Some(latest_tag),
                update_available: avail,
                release_url,
                download_url: Some("https://github.com/Comfy-Org/ComfyUI/archive/refs/heads/master.zip".to_string()),
                message,
            })
        }
        "diffusers" => {
            let uv_path = uv_exe_path(bin_dir);
            let local_ver = if uv_path.exists() {
                run_version_cmd(&uv_path, &["--version"])
                    .and_then(|s| parse_semver_tuple(&s).map(|t| format!("{}.{}.{}", t.0, t.1, t.2)))
            } else {
                None
            };
            let resp = client
                .get("https://api.github.com/repos/astral-sh/uv/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| format!("Failed checking uv latest release: {e}"))?;
            let v: Value = resp.json().await.map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
            let latest_tag = v.get("tag_name").and_then(Value::as_str).unwrap_or("").to_string();
            let release_url = v.get("html_url").and_then(Value::as_str).map(String::from);
            let avail = match &local_ver {
                Some(lv) => is_newer_version(lv, &latest_tag),
                None => true,
            };
            let message = if avail {
                format!(
                    "Runtime update available (uv {} → {}) + refreshes diffusers/transformers.",
                    local_ver.as_deref().unwrap_or("missing"),
                    latest_tag
                )
            } else {
                format!("No update available — uv is on the latest version ({}).", local_ver.as_deref().unwrap_or(&latest_tag))
            };
            Ok(UpdateCheckResult {
                tool: "diffusers".to_string(),
                display_name: "Python / Diffusers".to_string(),
                installed: local_ver.is_some(),
                current_version: local_ver,
                latest_version: Some(latest_tag),
                update_available: avail,
                release_url,
                download_url: None,
                message,
            })
        }
        other => Err(format!("Update check not supported for tool '{other}'")),
    }
}

pub fn remove_managed_venv_dirs(venvs: &[ManagedVenv], remove_files: bool) -> Result<usize, String> {
    let mut removed = 0usize;
    if remove_files {
        for v in venvs {
            let p = Path::new(&v.path);
            if p.exists() {
                std::fs::remove_dir_all(p)
                    .map_err(|e| format!("Failed deleting venv {}: {e}", p.display()))?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(is_newer_version("0.40.7", "v0.40.26"));
        assert!(is_newer_version("0.18.0", "0.19.0"));
        assert!(!is_newer_version("v0.40.26", "0.40.26"));
        assert!(!is_newer_version("0.41.0", "v0.40.26"));
    }

    #[test]
    fn parses_pyproject_version() {
        let toml = "[project]\nname = \"comfyui\"\nversion = \"0.18.2\"\n";
        assert_eq!(extract_pyproject_version(toml).as_deref(), Some("0.18.2"));
    }
}
