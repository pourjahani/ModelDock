use crate::hardware::{estimate_vram_gb, evaluate_compatibility};
use crate::resolver::heuristics::infer_precision;
use crate::security::{file_format_label, is_pickle_risk_file};
use crate::types::{
    CustomNodeSpec, HardwareProfile, RepoFileEntry, ResolvedModelItem, WhoamiResult,
};
use reqwest::Client;
use serde_json::Value;

const CIVITAI_API_BASE: &str = "https://civitai.com/api/v1";

pub fn map_civitai_type(raw_type: &str) -> (&'static str, &'static str, &'static str) {
    // Returns (model_kind, pipeline_tag, comfy_subdir)
    match raw_type.to_ascii_lowercase().as_str() {
        "lora" | "locon" | "dora" => ("lora", "lora-adapter", "loras"),
        "checkpoint" => ("checkpoint", "text-to-image", "checkpoints"),
        "vae" => ("vae", "vae", "vae"),
        "controlnet" => ("controlnet", "controlnet", "controlnet"),
        "textualinversion" | "embedding" => ("embedding", "embedding", "embeddings"),
        "upscaler" => ("upscaler", "upscaler", "upscale_models"),
        "workflows" => ("workflow", "workflow", "workflows"),
        _ => ("model", "model", "checkpoints"),
    }
}

pub async fn verify_civitai_token(client: &Client, token: &str) -> WhoamiResult {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some("Civitai API key is empty.".to_string()),
        };
    }

    let url = format!("{CIVITAI_API_BASE}/me");
    match client.get(&url).bearer_auth(trimmed).send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(v) = resp.json::<Value>().await {
                let username = v.get("username").and_then(Value::as_str).map(String::from);
                if username.is_some() {
                    return WhoamiResult {
                        valid: true,
                        username,
                        full_name: v.get("tier").and_then(Value::as_str).map(|t| format!("Tier: {t}")),
                        email_hint: None,
                        error: None,
                    };
                }
            }
            WhoamiResult {
                valid: true,
                username: Some("Civitai User".to_string()),
                full_name: None,
                email_hint: None,
                error: None,
            }
        }
        Ok(resp) => WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some(format!(
                "Civitai rejected API key (HTTP {}). Check your key at civitai.com/user/account.",
                resp.status().as_u16()
            )),
        },
        Err(e) => WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some(format!("Network error reaching Civitai: {e}")),
        },
    }
}

pub async fn fetch_civitai_model(
    client: &Client,
    model_id: u64,
    preferred_version_id: Option<u64>,
    token: Option<&str>,
    hw: &HardwareProfile,
    library_dir: &str,
) -> Result<(String, String, Vec<ResolvedModelItem>), String> {
    let url = format!("{CIVITAI_API_BASE}/models/{model_id}");
    let mut req = client.get(&url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Failed contacting Civitai API: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Civitai returned HTTP {} for model #{model_id}. If private/early-access, add a Civitai API key in Settings.",
            resp.status().as_u16()
        ));
    }
    let data: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid Civitai model JSON: {e}"))?;
    parse_civitai_model_json(&data, preferred_version_id, hw, library_dir)
}

pub async fn fetch_civitai_version(
    client: &Client,
    version_id: u64,
    token: Option<&str>,
    hw: &HardwareProfile,
    library_dir: &str,
) -> Result<(String, String, Vec<ResolvedModelItem>), String> {
    let url = format!("{CIVITAI_API_BASE}/model-versions/{version_id}");
    let mut req = client.get(&url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Failed contacting Civitai API: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Civitai returned HTTP {} for version #{version_id}.",
            resp.status().as_u16()
        ));
    }
    let ver: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid Civitai version JSON: {e}"))?;
    let model_id = ver.get("modelId").and_then(Value::as_u64);
    if let Some(mid) = model_id {
        if let Ok(res) = fetch_civitai_model(client, mid, Some(version_id), token, hw, library_dir).await {
            return Ok(res);
        }
    }
    let fake_model = serde_json::json!({
        "id": model_id.unwrap_or(version_id),
        "name": ver.get("model").and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or("Civitai Model"),
        "type": ver.get("model").and_then(|m| m.get("type")).and_then(Value::as_str).unwrap_or("Checkpoint"),
        "creator": { "username": "civitai" },
        "tags": [],
        "modelVersions": [ver]
    });
    parse_civitai_model_json(&fake_model, Some(version_id), hw, library_dir)
}

pub fn parse_civitai_model_json(
    data: &Value,
    preferred_version_id: Option<u64>,
    hw: &HardwareProfile,
    library_dir: &str,
) -> Result<(String, String, Vec<ResolvedModelItem>), String> {
    let model_id = data.get("id").and_then(Value::as_u64).unwrap_or(0);
    let model_name = data
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Civitai Model")
        .to_string();
    let raw_type = data
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("Checkpoint");
    let (default_kind, default_task, default_subdir) = map_civitai_type(raw_type);
    let creator = data
        .get("creator")
        .and_then(|c| c.get("username"))
        .and_then(Value::as_str)
        .unwrap_or("civitai")
        .to_string();
    let tags: Vec<String> = data
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
        .unwrap_or_default();
    let total_downloads = data
        .get("stats")
        .and_then(|s| s.get("downloadCount"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total_likes = data
        .get("stats")
        .and_then(|s| s.get("thumbsUpCount"))
        .and_then(Value::as_u64)
        .unwrap_or(0);

    let versions = data
        .get("modelVersions")
        .and_then(Value::as_array)
        .ok_or_else(|| "Civitai model has no versions.".to_string())?;

    let mut ordered_versions: Vec<&Value> = versions.iter().collect();
    if let Some(pref_vid) = preferred_version_id {
        ordered_versions.sort_by_key(|v| if v.get("id").and_then(Value::as_u64) == Some(pref_vid) { 0 } else { 1 });
    }

    let mut items = Vec::new();
    for ver in ordered_versions.into_iter().take(20) {
        let vid = ver.get("id").and_then(Value::as_u64).unwrap_or(0);
        let ver_name = ver.get("name").and_then(Value::as_str).unwrap_or("v1").to_string();
        let base_model = ver.get("baseModel").and_then(Value::as_str).map(String::from);
        let trigger_words: Vec<String> = ver
            .get("trainedWords")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().trim_end_matches(',').trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let availability = ver.get("availability").and_then(Value::as_str).unwrap_or("Public");
        let gated = !availability.eq_ignore_ascii_case("Public");
        let ver_downloads = ver
            .get("stats")
            .and_then(|s| s.get("downloadCount"))
            .and_then(Value::as_u64)
            .unwrap_or(total_downloads);
        let ver_likes = ver
            .get("stats")
            .and_then(|s| s.get("thumbsUpCount"))
            .and_then(Value::as_u64)
            .unwrap_or(total_likes);

        let mut files = Vec::new();
        let mut warnings = Vec::new();
        let mut has_gguf = false;
        let mut has_pickle = false;

        if let Some(file_arr) = ver.get("files").and_then(Value::as_array) {
            for f in file_arr {
                let fname = f.get("name").and_then(Value::as_str).unwrap_or("model.safetensors").to_string();
                let ftype = f.get("type").and_then(Value::as_str).unwrap_or("Model");
                let size_kb = f.get("sizeKB").and_then(Value::as_f64).unwrap_or(0.0);
                let size_bytes = (size_kb * 1024.0).round() as u64;
                let sha256 = f
                    .get("hashes")
                    .and_then(|h| h.get("SHA256"))
                    .and_then(Value::as_str)
                    .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .map(|s| s.to_ascii_lowercase());
                let dl_url = f
                    .get("downloadUrl")
                    .and_then(Value::as_str)
                    .or_else(|| ver.get("downloadUrl").and_then(Value::as_str))
                    .map(String::from)
                    .unwrap_or_else(|| format!("https://civitai.com/api/download/models/{vid}"));

                let lower_name = fname.to_ascii_lowercase();
                if lower_name.ends_with(".gguf") {
                    has_gguf = true;
                }
                let pickle_flag = is_pickle_risk_file(&fname)
                    || f.get("pickleScanResult").and_then(Value::as_str) == Some("Danger");
                if pickle_flag {
                    has_pickle = true;
                }

                let is_primary = f.get("primary").and_then(Value::as_bool).unwrap_or(false);
                let subdir = if ftype.eq_ignore_ascii_case("VAE") {
                    "vae"
                } else if lower_name.ends_with(".gguf") {
                    "diffusion_models"
                } else {
                    default_subdir
                };
                let category = if ftype.eq_ignore_ascii_case("Training Data") {
                    "docs"
                } else if subdir == "workflows" || lower_name.ends_with(".json") {
                    "workflow"
                } else {
                    "weights"
                };

                files.push(RepoFileEntry {
                    path: fname.clone(),
                    size_bytes,
                    sha256,
                    download_url: dl_url,
                    format: file_format_label(&fname),
                    is_pickle_risk: pickle_flag,
                    comfy_subdir: Some(subdir.to_string()),
                    category: category.to_string(),
                    selected_by_default: (is_primary || file_arr.len() == 1) && category == "weights",
                    precision_hint: infer_precision(&fname)
                        .or_else(|| f.get("metadata").and_then(|m| m.get("fp")).and_then(Value::as_str).map(|s| s.to_ascii_uppercase())),
                });
            }
        }

        let primary_bytes = files
            .iter()
            .filter(|f| f.selected_by_default)
            .map(|f| f.size_bytes)
            .sum::<u64>()
            .max(files.first().map(|f| f.size_bytes).unwrap_or(0));

        let model_kind = if has_gguf && default_kind != "lora" {
            "gguf_diffusion"
        } else {
            default_kind
        };

        let precision_hint = files.iter().find(|f| f.selected_by_default).and_then(|f| f.precision_hint.clone());
        let est_vram_gb = if model_kind == "lora" || model_kind == "embedding" {
            0.5
        } else {
            estimate_vram_gb(primary_bytes, precision_hint.as_deref())
        };
        let compatibility = evaluate_compatibility(primary_bytes, est_vram_gb, hw, Some(library_dir));

        if gated {
            warnings.push(format!("Civitai availability is '{availability}'. Add a Civitai API key in Settings if download requires authentication."));
        }
        if has_pickle {
            warnings.push("Contains pickle-based format or flagged scan result. Prefer .safetensors files when available.".to_string());
        }

        let mut required_custom_nodes = Vec::new();
        if has_gguf {
            required_custom_nodes.push(CustomNodeSpec {
                name: "ComfyUI-GGUF".to_string(),
                github_url: "https://github.com/molbal/ComfyUI-GGUF".to_string(),
                archive_url: "https://github.com/molbal/ComfyUI-GGUF/archive/refs/heads/main.zip".to_string(),
                install_requirements: true,
            });
        }

        let source_url = format!("https://civitai.com/models/{model_id}?modelVersionId={vid}");
        let mut item_tags = tags.clone();
        if let Some(ref bm) = base_model {
            item_tags.push(bm.clone());
        }

        items.push(ResolvedModelItem {
            id: format!("civitai:{model_id}:{vid}"),
            repo_id: format!("civitai/{model_id}/{vid}"),
            revision: vid.to_string(),
            name: format!("{model_name} — {ver_name}"),
            author: creator.clone(),
            source_url,
            pipeline_tag: default_task.to_string(),
            library_name: format!("civitai-{raw_type}"),
            tags: item_tags,
            license: Some(format!("Civitai ({raw_type})")),
            gated,
            downloads: ver_downloads,
            likes: ver_likes,
            runtime_hint: "comfyui".to_string(),
            precision_hint,
            total_size_bytes: primary_bytes,
            estimated_vram_gb: est_vram_gb,
            compatibility,
            files,
            readme_excerpt: None,
            required_packages: vec![],
            required_custom_nodes,
            suggested_companions: vec![],
            base_model,
            trigger_words,
            model_kind: model_kind.to_string(),
            warnings,
        });
    }

    let subtitle = format!(
        "Civitai {raw_type} by {creator} · {} version(s)",
        items.len()
    );
    Ok((model_name, subtitle, items))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DriveInfo;

    #[test]
    fn parses_civitai_lora_with_trigger_words_and_sha256() {
        let sample = serde_json::json!({
            "id": 264290,
            "name": "Poster Sketch Style",
            "type": "LORA",
            "creator": { "username": "artist" },
            "tags": ["style"],
            "stats": { "downloadCount": 1200, "thumbsUpCount": 80 },
            "modelVersions": [
                {
                    "id": 1558543,
                    "name": "v1.0",
                    "baseModel": "Flux.1 D",
                    "availability": "Public",
                    "trainedWords": ["sketch_style,", "ink outline"],
                    "files": [
                        {
                            "name": "poster_sketch.safetensors",
                            "type": "Model",
                            "primary": true,
                            "sizeKB": 102400.0,
                            "pickleScanResult": "Success",
                            "hashes": { "SHA256": "DF7C757437EF3696E76EE5CC18C063681478639132547B6292B0B4D773814BA5" },
                            "downloadUrl": "https://civitai.com/api/download/models/1558543",
                            "metadata": { "fp": "bf16" }
                        }
                    ]
                }
            ]
        });

        let hw = HardwareProfile {
            machine_id: "pc".into(),
            hostname: "PC".into(),
            os_version: "Win11".into(),
            cpu_brand: "CPU".into(),
            cpu_cores: 8,
            ram_total_gb: 16.0,
            ram_available_gb: 10.0,
            gpus: vec![],
            primary_vram_gb: 8.0,
            has_cuda: true,
            recommended_torch_backend: "cu128".into(),
            recommended_comfy_flag: "--lowvram".into(),
            tier_label: "8 GB".into(),
            drives: vec![DriveInfo {
                name: "J:\\".into(),
                mount_point: "J:\\".into(),
                free_bytes: 50_000_000_000,
                total_bytes: 100_000_000_000,
                free_gb: 50.0,
                total_gb: 100.0,
            }],
        };

        let (title, _sub, items) = parse_civitai_model_json(&sample, None, &hw, "J:\\AI").unwrap();
        assert_eq!(title, "Poster Sketch Style");
        let it = &items[0];
        assert_eq!(it.model_kind, "lora");
        assert_eq!(it.base_model.as_deref(), Some("Flux.1 D"));
        assert_eq!(it.trigger_words, vec!["sketch_style", "ink outline"]);
        assert_eq!(it.files[0].comfy_subdir.as_deref(), Some("loras"));
        assert_eq!(it.files[0].size_bytes, 102400 * 1024);
        assert!(it.files[0].sha256.is_some());
    }
}
