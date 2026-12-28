use crate::downloader::{build_download_client, send_with_safe_redirects};
use crate::security::extract_zip_safe;
use crate::types::{ManagedVenv, HardwareProfile};
use chrono::Utc;
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use uuid::Uuid;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Official astral-sh/uv Windows x64 portable zip URL.
const UV_WINDOWS_ZIP_URL: &str =
    "https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip";

/// Official Comfy-Org/ComfyUI-Manager archive URL (main branch).
pub const COMFYUI_MANAGER_ZIP_URL: &str =
    "https://github.com/Comfy-Org/ComfyUI-Manager/archive/refs/heads/main.zip";

/// Official Comfy-Org/ComfyUI git repository and archive URLs.
pub const COMFYUI_GIT_URL: &str = "https://github.com/Comfy-Org/ComfyUI.git";
pub const COMFYUI_ZIP_URL: &str =
    "https://github.com/Comfy-Org/ComfyUI/archive/refs/heads/master.zip";

pub fn find_git_exe(bin_dir: &Path) -> Option<PathBuf> {
    let portable_git = bin_dir.join("mingit").join("cmd").join("git.exe");
    if portable_git.exists() {
        return Some(portable_git);
    }
    let mut cmd = std::process::Command::new("git");
    cmd.arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if cmd.status().map(|s| s.success()).unwrap_or(false) {
        Some(PathBuf::from("git"))
    } else {
        None
    }
}

fn is_dir_empty_or_missing(dir: &Path) -> bool {
    if !dir.exists() {
        return true;
    }
    std::fs::read_dir(dir)
        .map(|mut rd| rd.next().is_none())
        .unwrap_or(false)
}

fn build_git_args(proxy_url: &str, rest: &[&str]) -> Vec<String> {
    let mut args = Vec::new();
    let trimmed = proxy_url.trim();
    if !trimmed.is_empty() {
        args.push("-c".to_string());
        args.push(format!("http.proxy={trimmed}"));
    }
    for r in rest {
        args.push((*r).to_string());
    }
    args
}

async fn run_git<F>(
    git_exe: &Path,
    proxy_url: &str,
    rest: &[&str],
    on_log: &mut F,
) -> Result<(), String>
where
    F: FnMut(&str),
{
    let args = build_git_args(proxy_url, rest);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_cmd_streaming(git_exe, &refs, on_log).await
}

async fn attach_comfyui_git_metadata<F>(
    git_exe: &Path,
    install_root: &Path,
    proxy_url: &str,
    on_log: &mut F,
) -> Result<(), String>
where
    F: FnMut(&str),
{
    let root_str = install_root.to_string_lossy().to_string();
    on_log(&format!("Initializing Git metadata in {root_str}..."));
    run_git(git_exe, proxy_url, &["-C", &root_str, "init"], on_log).await?;

    let mut check_remote = std::process::Command::new(git_exe);
    check_remote
        .args(["-C", &root_str, "remote", "get-url", "origin"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        check_remote.creation_flags(CREATE_NO_WINDOW);
    }
    if !check_remote.status().map(|s| s.success()).unwrap_or(false) {
        run_git(
            git_exe,
            proxy_url,
            &["-C", &root_str, "remote", "add", "origin", COMFYUI_GIT_URL],
            on_log,
        )
        .await?;
    }

    run_git(
        git_exe,
        proxy_url,
        &["-C", &root_str, "fetch", "--depth", "1", "origin", "master"],
        on_log,
    )
    .await?;
    run_git(
        git_exe,
        proxy_url,
        &["-C", &root_str, "reset", "--mixed", "origin/master"],
        on_log,
    )
    .await?;
    run_git(git_exe, proxy_url, &["-C", &root_str, "branch", "-M", "master"], on_log).await?;
    let _ = run_git(
        git_exe,
        proxy_url,
        &[
            "-C",
            &root_str,
            "branch",
            "--set-upstream-to=origin/master",
            "master",
        ],
        on_log,
    )
    .await;
    Ok(())
}

pub fn uv_exe_path(bin_dir: &Path) -> PathBuf {
    bin_dir.join("uv.exe")
}

pub fn is_uv_available(bin_dir: &Path) -> bool {
    uv_exe_path(bin_dir).exists()
}

pub async fn ensure_portable_uv<F>(
    bin_dir: &Path,
    proxy_url: &str,
    mut on_log: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&str),
{
    let target = uv_exe_path(bin_dir);
    if target.exists() {
        on_log(&format!("Portable uv.exe already present at {}", target.display()));
        return Ok(target);
    }

    tokio::fs::create_dir_all(bin_dir)
        .await
        .map_err(|e| format!("Failed creating bin dir: {e}"))?;

    on_log("Downloading portable uv.exe (Windows x64)...");
    let client = build_download_client(proxy_url, None)?;
    let resp = send_with_safe_redirects(&client, UV_WINDOWS_ZIP_URL, None, None).await?;
    if !resp.status().is_success() {
        return Err(format!("Failed downloading uv archive: HTTP {}", resp.status().as_u16()));
    }

    let tmp_zip = bin_dir.join("uv-download.zip");
    let mut out = tokio::fs::File::create(&tmp_zip)
        .await
        .map_err(|e| format!("Failed creating temp uv zip: {e}"))?;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("uv download interrupted: {e}"))?;
        out.write_all(&bytes)
            .await
            .map_err(|e| format!("uv zip write error: {e}"))?;
    }
    out.flush().await.ok();
    drop(out);

    let extract_dir = bin_dir.join("uv-extract");
    let zip_clone = tmp_zip.clone();
    let extract_clone = extract_dir.clone();
    let extracted = tokio::task::spawn_blocking(move || extract_zip_safe(&zip_clone, &extract_clone, false))
        .await
        .map_err(|e| format!("Extract join error: {e}"))??;

    let found_uv = extracted
        .into_iter()
        .find(|p| p.file_name().map(|n| n.eq_ignore_ascii_case("uv.exe")).unwrap_or(false))
        .ok_or_else(|| "uv.exe not found inside downloaded archive".to_string())?;

    tokio::fs::copy(&found_uv, &target)
        .await
        .map_err(|e| format!("Failed placing uv.exe: {e}"))?;
    let _ = tokio::fs::remove_file(&tmp_zip).await;
    let _ = tokio::fs::remove_dir_all(&extract_dir).await;

    on_log(&format!("Bootstrapped portable uv.exe at {}", target.display()));
    Ok(target)
}

pub fn torch_index_url(backend: &str) -> &'static str {
    match backend {
        "cu130" => "https://download.pytorch.org/whl/cu130",
        "cu128" => "https://download.pytorch.org/whl/cu128",
        "cu124" => "https://download.pytorch.org/whl/cu124",
        _ => "https://download.pytorch.org/whl/cpu",
    }
}

pub async fn create_isolated_venv<F>(
    bin_dir: &Path,
    venvs_dir: &Path,
    profile_name: &str,
    python_version: &str,
    packages: &[String],
    hw: &HardwareProfile,
    proxy_url: &str,
    mut on_log: F,
) -> Result<ManagedVenv, String>
where
    F: FnMut(&str),
{
    let uv = ensure_portable_uv(bin_dir, proxy_url, &mut on_log).await?;
    let safe_name = crate::paths::sanitize_id(profile_name);
    let venv_path = venvs_dir.join(&safe_name);
    let venv_python = venv_path.join("Scripts").join("python.exe");

    tokio::fs::create_dir_all(venvs_dir)
        .await
        .map_err(|e| format!("Failed creating venvs dir: {e}"))?;

    if !venv_python.exists() {
        on_log(&format!("Creating isolated venv '{safe_name}' (Python {python_version})..."));
        run_cmd_streaming(
            &uv,
            &[
                "venv",
                "--python",
                python_version,
                &venv_path.to_string_lossy(),
            ],
            &mut on_log,
        )
        .await?;
    }

    let backend = &hw.recommended_torch_backend;
    let torch_index = torch_index_url(backend);

    on_log(&format!("Installing PyTorch ({backend}) into '{safe_name}'..."));
    run_cmd_streaming(
        &uv,
        &[
            "pip",
            "install",
            "--python",
            &venv_python.to_string_lossy(),
            "--index-url",
            torch_index,
            "torch",
            "torchvision",
            "torchaudio",
        ],
        &mut on_log,
    )
    .await?;

    if !packages.is_empty() {
        on_log(&format!("Installing {} packages into '{safe_name}'...", packages.len()));
        let mut args = vec![
            "pip".to_string(),
            "install".to_string(),
            "--python".to_string(),
            venv_python.to_string_lossy().to_string(),
        ];
        for pkg in packages {
            args.push(pkg.clone());
        }
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_cmd_streaming(&uv, &arg_refs, &mut on_log).await?;
    }

    on_log(&format!("Isolated environment '{safe_name}' is ready."));

    Ok(ManagedVenv {
        id: Uuid::new_v4().to_string(),
        name: safe_name,
        python_version: python_version.to_string(),
        torch_backend: backend.clone(),
        path: venv_path.to_string_lossy().to_string(),
        packages: packages.to_vec(),
        created_at: Utc::now().to_rfc3339(),
    })
}

pub async fn install_comfyui_in_dir<F>(
    bin_dir: &Path,
    cache_dir: &Path,
    target_parent_dir: &Path,
    hw: &HardwareProfile,
    proxy_url: &str,
    mut on_log: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&str),
{
    let install_root = if target_parent_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase().contains("comfyui"))
        .unwrap_or(false)
    {
        target_parent_dir.to_path_buf()
    } else {
        target_parent_dir.join("ComfyUI")
    };

    on_log(&format!("Installing ComfyUI into {}...", install_root.display()));
    let git_exe = find_git_exe(bin_dir);
    let is_git_repo = install_root.join(".git").exists();
    let empty_or_new = is_dir_empty_or_missing(&install_root);

    if let Some(ref git) = git_exe {
        if empty_or_new {
            if let Some(parent) = install_root.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let root_str = install_root.to_string_lossy().to_string();
            on_log(&format!("Cloning ComfyUI with Git ({})...", git.display()));
            if let Err(e) = run_git(
                git,
                proxy_url,
                &[
                    "clone",
                    "--depth",
                    "1",
                    "--branch",
                    "master",
                    COMFYUI_GIT_URL,
                    &root_str,
                ],
                &mut on_log,
            )
            .await
            {
                on_log(&format!(
                    "Git clone failed ({e}); falling back to ZIP archive..."
                ));
                download_and_extract_github_zip(
                    COMFYUI_ZIP_URL,
                    &install_root,
                    cache_dir,
                    proxy_url,
                    &mut on_log,
                )
                .await?;
            }
        } else if is_git_repo {
            let root_str = install_root.to_string_lossy().to_string();
            on_log("Updating existing ComfyUI git repo (git pull --ff-only)...");
            if let Err(e) = run_git(
                git,
                proxy_url,
                &["-C", &root_str, "pull", "--ff-only", "origin", "master"],
                &mut on_log,
            )
            .await
            {
                on_log(&format!(
                    "Git fast-forward pull skipped ({e}); continuing with existing files."
                ));
            }
        } else {
            download_and_extract_github_zip(
                COMFYUI_ZIP_URL,
                &install_root,
                cache_dir,
                proxy_url,
                &mut on_log,
            )
            .await?;
            if let Err(e) =
                attach_comfyui_git_metadata(git, &install_root, proxy_url, &mut on_log).await
            {
                on_log(&format!(
                    "Skipped attaching Git metadata ({e}). ComfyUI files are installed."
                ));
            }
        }
    } else {
        on_log("Git not found (install Portable MinGit under Basic Requirements for ComfyUI-Manager update support); downloading ZIP archive...");
        download_and_extract_github_zip(
            COMFYUI_ZIP_URL,
            &install_root,
            cache_dir,
            proxy_url,
            &mut on_log,
        )
        .await?;
    }

    for sub in [
        "models/checkpoints",
        "models/diffusion_models",
        "models/text_encoders",
        "models/vae",
        "models/loras",
        "models/controlnet",
        "models/embeddings",
        "custom_nodes",
        "user/default/workflows",
    ] {
        let _ = tokio::fs::create_dir_all(install_root.join(sub)).await;
    }

    let uv = ensure_portable_uv(bin_dir, proxy_url, &mut on_log).await?;
    let venv_path = install_root.join(".venv");
    let venv_python = venv_path.join("Scripts").join("python.exe");
    if !venv_python.exists() {
        on_log("Creating ComfyUI Python 3.12 virtual environment...");
        run_cmd_streaming(&uv, &["venv", "--python", "3.12", &venv_path.to_string_lossy()], &mut on_log).await?;
    }

    let backend = &hw.recommended_torch_backend;
    let torch_index = torch_index_url(backend);
    on_log(&format!("Installing PyTorch ({backend}) into ComfyUI .venv..."));
    run_cmd_streaming(
        &uv,
        &[
            "pip",
            "install",
            "--python",
            &venv_python.to_string_lossy(),
            "--index-url",
            torch_index,
            "torch",
            "torchvision",
            "torchaudio",
        ],
        &mut on_log,
    )
    .await?;

    let req_file = install_root.join("requirements.txt");
    if req_file.exists() {
        on_log("Installing ComfyUI requirements.txt...");
        run_cmd_streaming(
            &uv,
            &[
                "pip",
                "install",
                "--python",
                &venv_python.to_string_lossy(),
                "-r",
                &req_file.to_string_lossy(),
            ],
            &mut on_log,
        )
        .await?;
    }

    let bat_content = format!(
        "@echo off\r\ncd /d \"%~dp0\"\r\n\".venv\\Scripts\\python.exe\" main.py {}\r\npause\r\n",
        hw.recommended_comfy_flag
    );
    let _ = tokio::fs::write(install_root.join("run_nvidia_gpu.bat"), bat_content).await;
    on_log(&format!("ComfyUI installed cleanly at {}", install_root.display()));
    Ok(install_root)
}

pub async fn install_ollama_portable_in_dir<F>(
    cache_dir: &Path,
    target_parent_dir: &Path,
    hw: &HardwareProfile,
    proxy_url: &str,
    mut on_log: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&str),
{
    let install_root = if target_parent_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase().contains("ollama"))
        .unwrap_or(false)
    {
        target_parent_dir.to_path_buf()
    } else {
        target_parent_dir.join("Ollama")
    };

    let is_amd = hw.gpus.iter().any(|g| g.vendor.eq_ignore_ascii_case("AMD"));
    let url = if is_amd {
        "https://github.com/ollama/ollama/releases/latest/download/ollama-windows-amd64-rocm.zip"
    } else {
        "https://github.com/ollama/ollama/releases/latest/download/ollama-windows-amd64.zip"
    };

    on_log(&format!("Downloading official Ollama Windows portable ZIP into {}...", install_root.display()));
    download_and_extract_github_zip(url, &install_root, cache_dir, proxy_url, &mut on_log).await?;
    on_log(&format!("Ollama portable installed at {}", install_root.display()));
    Ok(install_root)
}

pub async fn install_comfyui_manager<F>(
    bin_dir: &Path,
    cache_dir: &Path,
    comfy_root: &Path,
    proxy_url: &str,
    mut on_log: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&str),
{
    let app_dir = crate::adapters::comfyui::resolve_comfy_app_dir(comfy_root)
        .ok_or_else(|| format!("ComfyUI directory not found under {}", comfy_root.display()))?;
    let custom_nodes_dir = app_dir.join("custom_nodes");
    let dest_dir = custom_nodes_dir.join("ComfyUI-Manager");
    let updating = dest_dir.exists();

    tokio::fs::create_dir_all(&custom_nodes_dir)
        .await
        .map_err(|e| format!("Failed creating custom_nodes dir: {e}"))?;

    on_log(&format!(
        "{} ComfyUI-Manager into {}...",
        if updating { "Updating" } else { "Installing" },
        dest_dir.display()
    ));

    download_and_extract_github_zip(
        COMFYUI_MANAGER_ZIP_URL,
        &dest_dir,
        cache_dir,
        proxy_url,
        &mut on_log,
    )
    .await?;

    let req_file = dest_dir.join("requirements.txt");
    if req_file.exists() {
        if let Some(py_exe) = crate::adapters::comfyui::find_comfy_python(comfy_root, &app_dir) {
            install_requirements_into_python(bin_dir, &py_exe, &req_file, proxy_url, &mut on_log)
                .await?;
        } else {
            on_log(
                "No embedded or .venv Python found; skipped pip requirements install. Install custom_nodes/ComfyUI-Manager/requirements.txt in your ComfyUI Python environment.",
            );
        }
    }

    on_log(&format!(
        "ComfyUI-Manager {} at {}. Restart ComfyUI to load it.",
        if updating { "updated" } else { "installed" },
        dest_dir.display()
    ));
    Ok(dest_dir)
}

pub async fn upgrade_comfyui_pytorch<F>(
    bin_dir: &Path,
    comfy_root: &Path,
    hw: &HardwareProfile,
    proxy_url: &str,
    mut on_log: F,
) -> Result<String, String>
where
    F: FnMut(&str),
{
    let app_dir = crate::adapters::comfyui::resolve_comfy_app_dir(comfy_root)
        .ok_or_else(|| format!("ComfyUI directory not found under {}", comfy_root.display()))?;
    let py_exe = crate::adapters::comfyui::find_comfy_python(comfy_root, &app_dir)
        .ok_or_else(|| format!("No embedded or .venv Python found under {}", comfy_root.display()))?;
    let backend = &hw.recommended_torch_backend;
    let torch_index = torch_index_url(backend);
    let uv = ensure_portable_uv(bin_dir, proxy_url, &mut on_log).await?;

    on_log(&format!(
        "Upgrading PyTorch in {} to {backend} ({torch_index})...",
        py_exe.display()
    ));
    let mut saw_access_denied = false;
    let res = run_cmd_streaming(
        &uv,
        &[
            "pip",
            "install",
            "--python",
            &py_exe.to_string_lossy(),
            "--upgrade",
            "--index-url",
            torch_index,
            "--reinstall-package",
            "torch",
            "--reinstall-package",
            "torchvision",
            "--reinstall-package",
            "torchaudio",
            "torch",
            "torchvision",
            "torchaudio",
        ],
        &mut |line| {
            let lower = line.to_ascii_lowercase();
            if lower.contains("access is denied") || lower.contains("os error 5") {
                saw_access_denied = true;
            }
            on_log(line);
        },
    )
    .await;
    if let Err(e) = res {
        if saw_access_denied {
            return Err(format!(
                "Access is denied (os error 5): a file inside {} is locked by a running process (likely ComfyUI). Close or stop ComfyUI and try again. ({e})",
                comfy_root.display()
            ));
        }
        return Err(e);
    }

    on_log(&format!(
        "PyTorch upgraded to {backend}. Restart ComfyUI to use the new CUDA build."
    ));
    Ok(format!(
        "PyTorch upgraded to {backend} in {}. Restart ComfyUI.",
        py_exe.display()
    ))
}

pub async fn install_requirements_into_python<F>(
    bin_dir: &Path,
    python_exe: &Path,
    requirements_file: &Path,
    proxy_url: &str,
    mut on_log: F,
) -> Result<(), String>
where
    F: FnMut(&str),
{
    let uv = ensure_portable_uv(bin_dir, proxy_url, &mut on_log).await?;
    on_log(&format!(
        "Installing requirements from {} into {}...",
        requirements_file.display(),
        python_exe.display()
    ));
    run_cmd_streaming(
        &uv,
        &[
            "pip",
            "install",
            "--python",
            &python_exe.to_string_lossy(),
            "-r",
            &requirements_file.to_string_lossy(),
        ],
        &mut on_log,
    )
    .await
}

pub async fn download_and_extract_github_zip<F>(
    archive_url: &str,
    dest_dir: &Path,
    cache_dir: &Path,
    proxy_url: &str,
    mut on_log: F,
) -> Result<(), String>
where
    F: FnMut(&str),
{
    on_log(&format!("Downloading archive: {archive_url}"));
    let client = build_download_client(proxy_url, None)?;
    let resp = send_with_safe_redirects(&client, archive_url, None, None).await?;
    if !resp.status().is_success() {
        return Err(format!("Failed downloading archive: HTTP {}", resp.status().as_u16()));
    }

    tokio::fs::create_dir_all(cache_dir).await.ok();
    let tmp_zip = cache_dir.join(format!("gh_{}.zip", Uuid::new_v4()));
    let mut out = tokio::fs::File::create(&tmp_zip)
        .await
        .map_err(|e| format!("Failed creating temp zip: {e}"))?;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Archive stream error: {e}"))?;
        out.write_all(&bytes)
            .await
            .map_err(|e| format!("Archive write error: {e}"))?;
    }
    out.flush().await.ok();
    drop(out);

    let z = tmp_zip.clone();
    let d = dest_dir.to_path_buf();
    on_log(&format!("Extracting safely into {}...", dest_dir.display()));
    tokio::task::spawn_blocking(move || extract_zip_safe(&z, &d, true))
        .await
        .map_err(|e| format!("Zip task join error: {e}"))??;
    let _ = tokio::fs::remove_file(&tmp_zip).await;
    Ok(())
}

async fn run_cmd_streaming<F>(program: &Path, args: &[&str], on_log: &mut F) -> Result<(), String>
where
    F: FnMut(&str),
{
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed launching {}: {e}", program.display()))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    if let Some(out) = stdout {
        let tx1 = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx1.send(line);
            }
        });
    }
    if let Some(err) = stderr {
        let tx2 = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx2.send(line);
            }
        });
    }
    drop(tx);

    while let Some(line) = rx.recv().await {
        on_log(&crate::security::redact_secrets(&line));
    }

    let status = child
        .wait()
        .await
        .map_err(|e| format!("Failed waiting on process: {e}"))?;
    if !status.success() {
        return Err(format!(
            "Command {} exited with status {}",
            program.display(),
            status
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_git_args_with_optional_proxy() {
        assert_eq!(
            build_git_args("", &["clone", "--depth", "1"]),
            vec!["clone", "--depth", "1"]
        );
        assert_eq!(
            build_git_args("http://127.0.0.1:10808", &["clone", "url"]),
            vec!["-c", "http.proxy=http://127.0.0.1:10808", "clone", "url"]
        );
    }

    #[test]
    fn prefers_portable_mingit_and_detects_empty_dir() {
        let base = std::env::temp_dir().join(format!("modeldock_git_test_{}", Uuid::new_v4()));
        assert!(is_dir_empty_or_missing(&base));
        std::fs::create_dir_all(&base).unwrap();
        assert!(is_dir_empty_or_missing(&base));

        let mingit = base.join("mingit").join("cmd").join("git.exe");
        std::fs::create_dir_all(mingit.parent().unwrap()).unwrap();
        std::fs::write(&mingit, b"").unwrap();
        assert!(!is_dir_empty_or_missing(&base));
        assert_eq!(find_git_exe(&base), Some(mingit));

        let _ = std::fs::remove_dir_all(&base);
    }
}
