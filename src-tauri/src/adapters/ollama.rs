use crate::types::{DetectedTarget, OllamaModelItem, SmokeTestResult};
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::Value;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub async fn detect_ollama(endpoint: &str) -> Option<DetectedTarget> {
    let base = endpoint.trim().trim_end_matches('/');
    let client = Client::builder().timeout(Duration::from_secs(3)).build().ok()?;

    let version_api = client
        .get(format!("{base}/api/version"))
        .send()
        .await
        .ok()
        .and_then(|r| if r.status().is_success() { Some(r) } else { None });

    let (api_running, version) = if let Some(resp) = version_api {
        let v = resp.json::<Value>().await.ok();
        (true, v.and_then(|x| x.get("version").and_then(Value::as_str).map(String::from)))
    } else {
        (false, cli_ollama_version())
    };

    let cli_installed = version.is_some() || find_ollama_exe().is_some();
    if !api_running && !cli_installed {
        return None;
    }

    let mut models_summary = Vec::new();
    if api_running {
        if let Ok(models) = list_ollama_models(base).await {
            for m in models {
                models_summary.push(format!("{} ({:.1} GB)", m.name, m.size_bytes as f64 / 1_073_741_824.0));
            }
        }
    } else {
        // Offline inspection of manifests folder
        if let Some(home) = dirs::home_dir() {
            let manifests = home.join(".ollama").join("models").join("manifests");
            if manifests.exists() {
                models_summary = scan_ollama_manifests(&manifests);
            }
        }
    }

    let mut details = vec![format!("Endpoint: {base}")];
    if api_running {
        details.push("API server running".to_string());
    } else {
        details.push("CLI installed (server not currently running)".to_string());
    }

    Some(DetectedTarget {
        adapter_id: "ollama".to_string(),
        name: "Ollama".to_string(),
        root_path: find_ollama_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| base.to_string()),
        version,
        healthy: api_running,
        details,
        existing_custom_nodes: vec![],
        existing_models_summary: models_summary,
        reusable_assets: vec![],
    })
}

pub fn find_ollama_exe() -> Option<std::path::PathBuf> {
    if let Some(local) = dirs::data_local_dir() {
        let p = local.join("Programs").join("Ollama").join("ollama.exe");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn cli_ollama_version() -> Option<String> {
    let mut cmd = Command::new(find_ollama_exe().unwrap_or_else(|| "ollama".into()));
    cmd.arg("--version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let txt = format!(
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let re = regex::Regex::new(r"([0-9]+\.[0-9]+\.[0-9]+)").ok()?;
    re.captures(&txt).map(|c| c[1].to_string())
}

fn scan_ollama_manifests(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(dir: &Path, base: &Path, acc: &mut Vec<String>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk(&p, base, acc);
                } else if let Ok(rel) = p.strip_prefix(base) {
                    let s = rel.to_string_lossy().replace('\\', "/");
                    let parts: Vec<&str> = s.split('/').collect();
                    if parts.len() >= 4 {
                        acc.push(format!("{}:{}", parts[parts.len() - 2], parts[parts.len() - 1]));
                    }
                }
            }
        }
    }
    walk(root, root, &mut out);
    out.sort();
    out
}

pub async fn list_ollama_models(endpoint: &str) -> Result<Vec<OllamaModelItem>, String> {
    let base = endpoint.trim().trim_end_matches('/');
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("{e}"))?;
    let resp = client
        .get(format!("{base}/api/tags"))
        .send()
        .await
        .map_err(|e| format!("Ollama unreachable at {base}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama returned HTTP {}", resp.status().as_u16()));
    }
    let v: Value = resp.json().await.map_err(|e| format!("Invalid JSON: {e}"))?;
    let mut items = Vec::new();
    if let Some(arr) = v.get("models").and_then(Value::as_array) {
        for m in arr {
            items.push(OllamaModelItem {
                name: m.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                size_bytes: m.get("size").and_then(Value::as_u64).unwrap_or(0),
                modified_at: m.get("modified_at").and_then(Value::as_str).unwrap_or("").to_string(),
                digest: m.get("digest").and_then(Value::as_str).unwrap_or("").chars().take(12).collect(),
            });
        }
    }
    Ok(items)
}

pub async fn pull_ollama_model<F>(endpoint: &str, model_tag: &str, mut on_log: F) -> Result<(), String>
where
    F: FnMut(&str),
{
    let base = endpoint.trim().trim_end_matches('/');
    let client = Client::builder()
        .timeout(Duration::from_secs(3600))
        .build()
        .map_err(|e| format!("{e}"))?;

    on_log(&format!("Requesting Ollama pull for '{model_tag}'..."));
    let resp = client
        .post(format!("{base}/api/pull"))
        .json(&serde_json::json!({ "name": model_tag, "stream": true }))
        .send()
        .await
        .map_err(|e| format!("Failed connecting to Ollama: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama pull returned HTTP {}", resp.status().as_u16()));
    }

    let mut stream = resp.bytes_stream();
    let mut buf = String::new();
    let mut last_status = String::new();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Ollama stream error: {e}"))?;
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(idx) = buf.find('\n') {
            let line = buf[..idx].trim().to_string();
            buf = buf[idx + 1..].to_string();
            if line.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if let Some(err) = v.get("error").and_then(Value::as_str) {
                    return Err(format!("Ollama error: {err}"));
                }
                let status = v.get("status").and_then(Value::as_str).unwrap_or("");
                let total = v.get("total").and_then(Value::as_u64).unwrap_or(0);
                let completed = v.get("completed").and_then(Value::as_u64).unwrap_or(0);
                if total > 0 {
                    let pct = (completed * 100) / total;
                    let msg = format!("{status} ({pct}%)");
                    if msg != last_status {
                        on_log(&msg);
                        last_status = msg;
                    }
                } else if !status.is_empty() && status != last_status {
                    on_log(status);
                    last_status = status.to_string();
                }
            }
        }
    }
    on_log(&format!("Ollama pull finished: {model_tag}"));
    Ok(())
}

pub fn generate_modelfile(gguf_path: &str, system_prompt: Option<&str>, temperature: Option<f64>) -> String {
    let mut out = format!("FROM {}\n", gguf_path.replace('\\', "/"));
    if let Some(t) = temperature {
        out.push_str(&format!("PARAMETER temperature {t:.2}\n"));
    }
    if let Some(sys) = system_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("SYSTEM \"\"\"{sys}\"\"\"\n"));
    }
    out
}

pub async fn import_gguf_to_ollama(
    model_tag: &str,
    gguf_path: &str,
    system_prompt: Option<&str>,
    cache_dir: &Path,
) -> Result<String, String> {
    let src = Path::new(gguf_path);
    if !src.exists() {
        return Err(format!("GGUF file not found: {gguf_path}"));
    }
    tokio::fs::create_dir_all(cache_dir).await.ok();
    let mf_path = cache_dir.join(format!("Modelfile.{}", crate::paths::sanitize_id(model_tag)));
    let content = generate_modelfile(gguf_path, system_prompt, Some(0.7));
    tokio::fs::write(&mf_path, content)
        .await
        .map_err(|e| format!("Failed writing Modelfile: {e}"))?;

    let exe = find_ollama_exe().unwrap_or_else(|| "ollama".into());
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(["create", model_tag, "-f", &mf_path.to_string_lossy()]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Failed running ollama create: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "ollama create failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(format!("Imported '{model_tag}' into Ollama from {gguf_path}"))
}

pub async fn smoke_test_ollama(endpoint: &str, model: &str, prompt: &str) -> Result<SmokeTestResult, String> {
    let base = endpoint.trim().trim_end_matches('/');
    let started = Instant::now();
    let client = Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| format!("{e}"))?;
    let resp = client
        .post(format!("{base}/api/generate"))
        .json(&serde_json::json!({
            "model": model,
            "prompt": prompt,
            "stream": false
        }))
        .send()
        .await
        .map_err(|e| format!("Ollama generate failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Ollama returned HTTP {}", resp.status().as_u16()));
    }
    let v: Value = resp.json().await.map_err(|e| format!("Invalid response JSON: {e}"))?;
    let text = v.get("response").and_then(Value::as_str).unwrap_or("").to_string();
    Ok(SmokeTestResult {
        ok: !text.is_empty(),
        model: model.to_string(),
        output: text,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_modelfile() {
        let mf = generate_modelfile("J:\\models\\qwen.gguf", Some("You are concise."), Some(0.5));
        assert!(mf.contains("FROM J:/models/qwen.gguf"));
        assert!(mf.contains("PARAMETER temperature 0.50"));
        assert!(mf.contains("SYSTEM \"\"\"You are concise.\"\"\""));
    }
}
