use crate::hardware::{estimate_vram_gb, evaluate_compatibility};
use crate::resolver::heuristics::{
    infer_comfy_subdir, infer_file_category, infer_model_kind, infer_precision,
    infer_required_packages_and_nodes, infer_runtime_hint,
};
use crate::security::{file_format_label, is_pickle_risk_file};
use crate::types::{HardwareProfile, RepoFileEntry, ResolvedModelItem, WhoamiResult};
use reqwest::Client;
use serde_json::Value;

pub fn normalize_hf_endpoint(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        "https://huggingface.co".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn build_http_client(proxy_url: &str) -> Result<Client, String> {
    let mut builder = Client::builder()
        .user_agent("ModelDock/0.1.0 (portable-desktop-installer)")
        .timeout(std::time::Duration::from_secs(45));

    let proxy = proxy_url.trim();
    if !proxy.is_empty() {
        let p = reqwest::Proxy::all(proxy).map_err(|e| format!("Invalid proxy URL '{proxy}': {e}"))?;
        builder = builder.proxy(p);
    }
    builder
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_gated(val: Option<&Value>) -> bool {
    match val {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
        _ => false,
    }
}

pub async fn verify_hf_token(client: &Client, endpoint: &str, token: &str) -> WhoamiResult {
    if token.trim().is_empty() {
        return WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some("Token is empty.".to_string()),
        };
    }

    let url = format!("{}/api/whoami-v2", normalize_hf_endpoint(endpoint));
    match client.get(&url).bearer_auth(token.trim()).send().await {
        Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
            Ok(v) => WhoamiResult {
                valid: true,
                username: v.get("name").and_then(Value::as_str).map(String::from),
                full_name: v.get("fullname").and_then(Value::as_str).map(String::from),
                email_hint: v.get("email").and_then(Value::as_str).map(|e| {
                    let parts: Vec<&str> = e.split('@').collect();
                    if parts.len() == 2 && parts[0].len() > 2 {
                        format!("{}***@{}", &parts[0][..2], parts[1])
                    } else {
                        "***".to_string()
                    }
                }),
                error: None,
            },
            Err(e) => WhoamiResult {
                valid: false,
                username: None,
                full_name: None,
                email_hint: None,
                error: Some(format!("Failed reading whoami response: {e}")),
            },
        },
        Ok(resp) => WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some(format!("Hugging Face rejected token (HTTP {}).", resp.status().as_u16())),
        },
        Err(e) => WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some(format!("Network error reaching Hugging Face: {e}")),
        },
    }
}

pub async fn fetch_org_models(
    client: &Client,
    endpoint: &str,
    org: &str,
    token: Option<&str>,
    hw: &HardwareProfile,
    library_dir: &str,
) -> Result<Vec<ResolvedModelItem>, String> {
    let base = normalize_hf_endpoint(endpoint);
    let url = format!("{base}/api/models?author={org}&limit=40&sort=downloads&direction=-1");
    let mut req = client.get(&url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Failed contacting Hugging Face API for org '{org}': {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Hugging Face returned HTTP {} for org '{org}'", resp.status().as_u16()));
    }
    let arr: Vec<Value> = resp
        .json()
        .await
        .map_err(|e| format!("Failed parsing org repo list: {e}"))?;

    let mut items = Vec::new();
    for entry in arr.into_iter().take(20) {
        let Some(repo_id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        match fetch_repo_detail(client, &base, repo_id, "main", token, hw, library_dir, false).await {
            Ok(item) => items.push(item),
            Err(_) => {
                let tags: Vec<String> = entry
                    .get("tags")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_default();
                let pipeline_tag = entry
                    .get("pipeline_tag")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let library_name = entry
                    .get("library_name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let downloads = entry.get("downloads").and_then(Value::as_u64).unwrap_or(0);
                let likes = entry.get("likes").and_then(Value::as_u64).unwrap_or(0);
                let gated = parse_gated(entry.get("gated"));
                let precision_hint = infer_precision(repo_id);
                let compat = evaluate_compatibility(0, 0.0, hw, Some(library_dir));
                items.push(ResolvedModelItem {
                    id: repo_id.to_string(),
                    repo_id: repo_id.to_string(),
                    revision: "main".to_string(),
                    name: repo_id.split('/').last().unwrap_or(repo_id).to_string(),
                    author: org.to_string(),
                    source_url: format!("{base}/{repo_id}"),
                    pipeline_tag,
                    library_name: library_name.clone(),
                    tags,
                    license: None,
                    gated,
                    downloads,
                    likes,
                    runtime_hint: infer_runtime_hint(repo_id, &library_name, &[], &[]),
                    precision_hint,
                    total_size_bytes: 0,
                    estimated_vram_gb: 0.0,
                    compatibility: compat,
                    files: Vec::new(),
                    readme_excerpt: None,
                    required_packages: Vec::new(),
                    required_custom_nodes: Vec::new(),
                    suggested_companions: Vec::new(),
                    base_model: None,
                    trigger_words: Vec::new(),
                    model_kind: "model".to_string(),
                    warnings: vec!["Could not fetch detailed file sizes for this repository.".to_string()],
                });
            }
        }
    }

    Ok(items)
}

pub async fn fetch_repo_detail(
    client: &Client,
    endpoint: &str,
    repo_id: &str,
    revision: &str,
    token: Option<&str>,
    hw: &HardwareProfile,
    library_dir: &str,
    fetch_readme: bool,
) -> Result<ResolvedModelItem, String> {
    let base = normalize_hf_endpoint(endpoint);
    let rev = if revision.trim().is_empty() { "main" } else { revision.trim() };

    let info_url = format!("{base}/api/models/{repo_id}");
    let mut info_req = client.get(&info_url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        info_req = info_req.bearer_auth(tok);
    }
    let info_resp = info_req
        .send()
        .await
        .map_err(|e| format!("Failed fetching model info for {repo_id}: {e}"))?;
    if !info_resp.status().is_success() {
        return Err(format!(
            "Hugging Face returned HTTP {} for {repo_id}",
            info_resp.status().as_u16()
        ));
    }
    let info: Value = info_resp
        .json()
        .await
        .map_err(|e| format!("Invalid model info JSON for {repo_id}: {e}"))?;

    let tree_url = format!("{base}/api/models/{repo_id}/tree/{rev}?recursive=true");
    let mut tree_req = client.get(&tree_url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        tree_req = tree_req.bearer_auth(tok);
    }
    let tree_entries: Vec<Value> = match tree_req.send().await {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
        _ => Vec::new(),
    };

    let tags: Vec<String> = info
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    let pipeline_tag = info
        .get("pipeline_tag")
        .and_then(Value::as_str)
        .unwrap_or_else(|| {
            if tags.iter().any(|t| t == "text-to-image") {
                "text-to-image"
            } else if tags.iter().any(|t| t == "image-to-image") {
                "image-to-image"
            } else if tags.iter().any(|t| t == "text-generation") {
                "text-generation"
            } else {
                "model"
            }
        })
        .to_string();
    let library_name = info
        .get("library_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let gated = parse_gated(info.get("gated"));
    let downloads = info.get("downloads").and_then(Value::as_u64).unwrap_or(0);
    let likes = info.get("likes").and_then(Value::as_u64).unwrap_or(0);
    let author = info
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or_else(|| repo_id.split('/').next().unwrap_or(""))
        .to_string();
    let license = info
        .get("cardData")
        .and_then(|c| {
            c.get("license_name")
                .and_then(Value::as_str)
                .or_else(|| c.get("license").and_then(Value::as_str))
        })
        .map(String::from);

    let mut files = Vec::new();
    let mut warnings = Vec::new();
    let mut has_pickle = false;

    for node in tree_entries {
        if node.get("type").and_then(Value::as_str) != Some("file") {
            continue;
        }
        let Some(path) = node.get("path").and_then(Value::as_str) else {
            continue;
        };
        if path == ".gitattributes" {
            continue;
        }
        let size_bytes = node
            .get("lfs")
            .and_then(|l| l.get("size"))
            .and_then(Value::as_u64)
            .or_else(|| node.get("size").and_then(Value::as_u64))
            .unwrap_or(0);
        let sha256 = node
            .get("lfs")
            .and_then(|l| l.get("oid"))
            .and_then(Value::as_str)
            .filter(|s| is_valid_sha256_hex(s))
            .map(String::from);
        let category = infer_file_category(path);
        let format = file_format_label(path);
        let is_pickle_risk = is_pickle_risk_file(path);
        if is_pickle_risk {
            has_pickle = true;
        }
        let comfy_subdir = infer_comfy_subdir(path);
        let precision_hint = infer_precision(path);
        let encoded_path = path
            .split('/')
            .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
            .collect::<Vec<_>>()
            .join("/");
        let download_url = format!("{base}/{repo_id}/resolve/{rev}/{encoded_path}");
        let selected_by_default = category == "weights" || category == "workflow";

        files.push(RepoFileEntry {
            path: path.to_string(),
            size_bytes,
            sha256,
            download_url,
            format,
            is_pickle_risk,
            comfy_subdir,
            category,
            selected_by_default,
            precision_hint,
        });
    }

    let file_names: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
    let total_size_bytes: u64 = files
        .iter()
        .filter(|f| f.category == "weights")
        .map(|f| f.size_bytes)
        .sum();
    let fallback_size = info.get("usedStorage").and_then(Value::as_u64).unwrap_or(0);
    let effective_size = if total_size_bytes > 0 {
        total_size_bytes
    } else {
        fallback_size
    };

    let precision_hint = infer_precision(repo_id);
    let model_kind = infer_model_kind(repo_id, &pipeline_tag, &tags, &file_names);
    let runtime_hint = infer_runtime_hint(repo_id, &library_name, &tags, &file_names);
    let base_model = info
        .get("cardData")
        .and_then(|c| c.get("base_model"))
        .and_then(|v| {
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_array().and_then(|a| a.first()).and_then(Value::as_str).map(String::from))
        });
    let (required_packages, required_custom_nodes) =
        infer_required_packages_and_nodes(repo_id, &library_name, &tags, &file_names);

    // Estimate VRAM accurately: prefer the smallest primary diffusion/unet/checkpoint weight
    // (ignoring VAEs, LoRAs, and embeddings) so repos bundling optional LoRAs aren't misread as <1 GB models.
    let single_weight_bytes = if files.iter().filter(|f| f.category == "weights").count() > 2
        && (runtime_hint == "comfyui" || runtime_hint == "ollama")
    {
        let primary_candidates: Vec<u64> = files
            .iter()
            .filter(|f| {
                f.category == "weights"
                    && matches!(
                        f.comfy_subdir.as_deref(),
                        Some("diffusion_models") | Some("unet") | Some("checkpoints")
                    )
            })
            .map(|f| f.size_bytes)
            .collect();
        if let Some(min_primary) = primary_candidates.into_iter().min() {
            min_primary
        } else {
            files
                .iter()
                .filter(|f| {
                    let p = f.path.to_ascii_lowercase();
                    f.category == "weights"
                        && !p.contains("vae")
                        && !p.contains("lora")
                        && !p.contains("embedding")
                })
                .map(|f| f.size_bytes)
                .min()
                .unwrap_or(effective_size)
        }
    } else {
        effective_size
    };

    let estimated_vram_gb = estimate_vram_gb(single_weight_bytes, precision_hint.as_deref());
    let compatibility = evaluate_compatibility(single_weight_bytes, estimated_vram_gb, hw, Some(library_dir));

    if gated {
        warnings.push("Gated repository: accept the license on Hugging Face and configure your HF token in Settings before downloading.".to_string());
    }
    if has_pickle {
        warnings.push("Contains pickle-based files (.pt/.pth/.ckpt/.bin). Prefer .safetensors or .gguf when available.".to_string());
    }

    let readme_excerpt = if fetch_readme {
        let raw_url = format!("{base}/{repo_id}/raw/{rev}/README.md");
        let mut r_req = client.get(&raw_url);
        if let Some(tok) = token.filter(|s| !s.is_empty()) {
            r_req = r_req.bearer_auth(tok);
        }
        match r_req.send().await {
            Ok(r) if r.status().is_success() => r
                .text()
                .await
                .ok()
                .map(|t| t.chars().take(1200).collect::<String>()),
            _ => None,
        }
    } else {
        None
    };

    Ok(ResolvedModelItem {
        id: repo_id.to_string(),
        repo_id: repo_id.to_string(),
        revision: rev.to_string(),
        name: repo_id.split('/').last().unwrap_or(repo_id).to_string(),
        author,
        source_url: format!("{base}/{repo_id}"),
        pipeline_tag,
        library_name,
        tags,
        license,
        gated,
        downloads,
        likes,
        runtime_hint,
        precision_hint,
        total_size_bytes: effective_size,
        estimated_vram_gb,
        compatibility,
        files,
        readme_excerpt,
        required_packages,
        required_custom_nodes,
        suggested_companions: Vec::new(),
        base_model,
        trigger_words: Vec::new(),
        model_kind,
        warnings,
    })
}
