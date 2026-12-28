pub mod civitai;
pub mod companions;
pub mod heuristics;
pub mod huggingface;
pub mod recipes;
pub mod search;

use crate::hardware::evaluate_compatibility;
use crate::resolver::huggingface::{build_http_client, fetch_org_models, fetch_repo_detail, normalize_hf_endpoint};
use crate::resolver::recipes::{load_recipes, match_recipes};
use crate::security::{file_format_label, is_pickle_risk_file};
use crate::types::{
    CustomNodeSpec, HardwareProfile, RepoFileEntry, ResolveResult, ResolvedModelItem, Settings,
    SourceKind,
};
use std::path::Path;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInput {
    HfOrg { org: String },
    HfCollection { org: String, slug: String },
    HfModel { repo_id: String, revision: String },
    HfFile { repo_id: String, revision: String, file_path: String },
    GitHubRepo { owner: String, repo: String, branch: String },
    OllamaRef { tag: String },
    CivitaiModel { model_id: u64, version_id: Option<u64> },
    CivitaiVersion { version_id: u64 },
    DirectUrl { url: String, file_name: String },
    Unknown,
}

pub fn parse_user_input(raw: &str) -> ParsedInput {
    let input = raw.trim();
    if input.is_empty() {
        return ParsedInput::Unknown;
    }

    if let Some(tag) = input.strip_prefix("ollama://") {
        let cleaned = tag.trim().trim_start_matches('/').to_string();
        if !cleaned.is_empty() {
            return ParsedInput::OllamaRef { tag: cleaned };
        }
    }

    if let Some(rest) = input.strip_prefix("civitai:") {
        if let Ok(mid) = rest.trim().parse::<u64>() {
            return ParsedInput::CivitaiModel {
                model_id: mid,
                version_id: None,
            };
        }
    }

    if let Ok(parsed) = Url::parse(input) {
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        let segs: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();

        if host == "huggingface.co" || host == "www.huggingface.co" || host == "hf.co" {
            if segs.is_empty() {
                return ParsedInput::Unknown;
            }
            if segs[0] == "collections" && segs.len() >= 3 {
                return ParsedInput::HfCollection {
                    org: segs[1].to_string(),
                    slug: segs[2].to_string(),
                };
            }
            if segs.len() == 1 {
                return ParsedInput::HfOrg {
                    org: segs[0].to_string(),
                };
            }
            let repo_id = format!("{}/{}", segs[0], segs[1]);
            if segs.len() >= 4 && segs[2] == "tree" {
                return ParsedInput::HfModel {
                    repo_id,
                    revision: segs[3].to_string(),
                };
            }
            if segs.len() >= 5 && (segs[2] == "blob" || segs[2] == "resolve") {
                return ParsedInput::HfFile {
                    repo_id,
                    revision: segs[3].to_string(),
                    file_path: segs[4..].join("/"),
                };
            }
            return ParsedInput::HfModel {
                repo_id,
                revision: "main".to_string(),
            };
        }

        if host == "github.com" || host == "www.github.com" {
            if segs.len() >= 2 {
                let repo = segs[1].trim_end_matches(".git").to_string();
                let branch = if segs.len() >= 4 && segs[2] == "tree" {
                    segs[3].to_string()
                } else {
                    "main".to_string()
                };
                return ParsedInput::GitHubRepo {
                    owner: segs[0].to_string(),
                    repo,
                    branch,
                };
            }
        }

        if host == "civitai.com" || host == "www.civitai.com" {
            if segs.len() >= 2 && segs[0] == "models" {
                if let Ok(model_id) = segs[1].parse::<u64>() {
                    let version_id = parsed
                        .query_pairs()
                        .find(|(k, _)| k.eq_ignore_ascii_case("modelVersionId"))
                        .and_then(|(_, v)| v.parse::<u64>().ok());
                    return ParsedInput::CivitaiModel { model_id, version_id };
                }
            }
            if segs.len() >= 4 && segs[0] == "api" && segs[1] == "download" && segs[2] == "models" {
                if let Ok(version_id) = segs[3].parse::<u64>() {
                    return ParsedInput::CivitaiVersion { version_id };
                }
            }
        }

        if host == "ollama.com" || host == "www.ollama.com" {
            if segs.len() >= 2 && segs[0] == "library" {
                return ParsedInput::OllamaRef {
                    tag: segs[1].to_string(),
                };
            }
        }

        if parsed.scheme() == "http" || parsed.scheme() == "https" {
            let file_name = segs.last().copied().unwrap_or("model.bin").to_string();
            return ParsedInput::DirectUrl {
                url: input.to_string(),
                file_name,
            };
        }
    }

    // Bare "org/repo" shorthand for Hugging Face
    if !input.contains(' ') && input.split('/').count() == 2 && !input.contains(':') {
        let parts: Vec<&str> = input.split('/').collect();
        if !parts[0].is_empty() && !parts[1].is_empty() {
            return ParsedInput::HfModel {
                repo_id: input.to_string(),
                revision: "main".to_string(),
            };
        }
    }

    ParsedInput::Unknown
}

pub fn is_probably_url_or_ref(raw: &str) -> bool {
    !matches!(parse_user_input(raw), ParsedInput::Unknown)
}

pub async fn resolve_link(
    raw_input: &str,
    settings: &Settings,
    token: Option<&str>,
    civitai_token: Option<&str>,
    hw: &HardwareProfile,
    data_dir: &Path,
) -> Result<ResolveResult, String> {
    let parsed = parse_user_input(raw_input);
    let override_recipes = data_dir.join("recipes.json");
    let override_companions = data_dir.join("companions.json");
    let recipes = load_recipes(Some(&override_recipes));
    let detected_comfy_list =
        crate::adapters::comfyui::detect_comfyui_targets(&settings.custom_comfyui_paths, &hw.drives);
    let detected_comfy = detected_comfy_list.first();
    let client = build_http_client(&settings.proxy_url)?;
    let endpoint = normalize_hf_endpoint(&settings.hf_endpoint);

    let mut result = match parsed {
        ParsedInput::HfOrg { org } => {
            let items = fetch_org_models(&client, &endpoint, &org, token, hw, &settings.library_dir).await?;
            let gated_any = items.iter().any(|i| i.gated);
            let matching_recipes = match_recipes(&recipes, &org);
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::HfOrg,
                title: org.clone(),
                subtitle: format!("Hugging Face Organization · {} repositories", items.len()),
                source_url: format!("{endpoint}/{org}"),
                gated_any,
                items,
                matching_recipes,
                notes: if gated_any {
                    vec!["One or more repositories in this organization are gated. Accept their licenses on Hugging Face and add your token in Settings before downloading.".to_string()]
                } else {
                    vec![]
                },
            })
        }
        ParsedInput::HfModel { repo_id, revision } => {
            let item = fetch_repo_detail(&client, &endpoint, &repo_id, &revision, token, hw, &settings.library_dir, true).await?;
            let gated_any = item.gated;
            let matching_recipes = match_recipes(&recipes, &repo_id);
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::HfModel,
                title: repo_id.clone(),
                subtitle: format!("{} · {} files", item.pipeline_tag, item.files.len()),
                source_url: item.source_url.clone(),
                gated_any,
                items: vec![item],
                matching_recipes,
                notes: vec![],
            })
        }
        ParsedInput::HfFile {
            repo_id,
            revision,
            file_path,
        } => {
            let mut item = fetch_repo_detail(&client, &endpoint, &repo_id, &revision, token, hw, &settings.library_dir, false).await?;
            for f in &mut item.files {
                f.selected_by_default = f.path == file_path;
            }
            let gated_any = item.gated;
            let matching_recipes = match_recipes(&recipes, &repo_id);
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::HfFile,
                title: file_path.clone(),
                subtitle: format!("File from {repo_id}"),
                source_url: format!("{endpoint}/{repo_id}/blob/{revision}/{file_path}"),
                gated_any,
                items: vec![item],
                matching_recipes,
                notes: vec![],
            })
        }
        ParsedInput::HfCollection { org, slug } => {
            let url = format!("{endpoint}/api/collections/{org}/{slug}");
            let mut req = client.get(&url);
            if let Some(t) = token.filter(|s| !s.is_empty()) {
                req = req.bearer_auth(t);
            }
            let resp = req.send().await.map_err(|e| format!("Collection fetch error: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Could not fetch collection ({org}/{slug}): HTTP {}", resp.status().as_u16()));
            }
            let v: serde_json::Value = resp.json().await.map_err(|e| format!("Invalid collection JSON: {e}"))?;
            let mut items = Vec::new();
            if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
                for entry in arr.iter().take(15) {
                    if entry.get("type").and_then(|x| x.as_str()) == Some("model") {
                        if let Some(id) = entry.get("id").and_then(|x| x.as_str()) {
                            if let Ok(model) = fetch_repo_detail(&client, &endpoint, id, "main", token, hw, &settings.library_dir, false).await {
                                items.push(model);
                            }
                        }
                    }
                }
            }
            let gated_any = items.iter().any(|i| i.gated);
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::HfCollection,
                title: v.get("title").and_then(|x| x.as_str()).unwrap_or(&slug).to_string(),
                subtitle: format!("Hugging Face Collection · {} models", items.len()),
                source_url: raw_input.to_string(),
                gated_any,
                items,
                matching_recipes: match_recipes(&recipes, &org),
                notes: vec![],
            })
        }
        ParsedInput::GitHubRepo { owner, repo, branch } => {
            let is_comfy_node = repo.to_ascii_lowercase().contains("comfy");
            let archive_url = format!("https://github.com/{owner}/{repo}/archive/refs/heads/{branch}.zip");
            let repo_url = format!("https://github.com/{owner}/{repo}");
            let compat = evaluate_compatibility(0, 0.5, hw, Some(&settings.library_dir));
            let node = CustomNodeSpec {
                name: repo.clone(),
                github_url: repo_url.clone(),
                archive_url: archive_url.clone(),
                install_requirements: true,
            };
            let item = ResolvedModelItem {
                id: format!("{owner}/{repo}"),
                repo_id: format!("{owner}/{repo}"),
                revision: branch,
                name: repo.clone(),
                author: owner,
                source_url: repo_url.clone(),
                pipeline_tag: if is_comfy_node { "comfyui-custom-node" } else { "github-repo" }.to_string(),
                library_name: "github".to_string(),
                tags: vec!["github".to_string()],
                license: None,
                gated: false,
                downloads: 0,
                likes: 0,
                runtime_hint: if is_comfy_node { "comfyui" } else { "diffusers" }.to_string(),
                precision_hint: None,
                total_size_bytes: 0,
                estimated_vram_gb: 0.5,
                compatibility: compat,
                files: vec![],
                readme_excerpt: Some("Downloads repository as HTTPS ZIP archive and checks Zip-Slip safety — no Git installation required.".to_string()),
                required_packages: vec![],
                required_custom_nodes: if is_comfy_node { vec![node] } else { vec![] },
                suggested_companions: vec![],
                base_model: None,
                trigger_words: vec![],
                model_kind: if is_comfy_node { "custom_node" } else { "repo" }.to_string(),
                warnings: vec!["Review custom node source repository and Python requirements before installing executable code.".to_string()],
            };
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::GitHubRepo,
                title: repo,
                subtitle: if is_comfy_node { "ComfyUI Custom Node (ZIP)" } else { "GitHub Repository" }.to_string(),
                source_url: repo_url,
                gated_any: false,
                items: vec![item],
                matching_recipes: vec![],
                notes: vec!["Installed via HTTPS ZIP archive without requiring Git on the target PC.".to_string()],
            })
        }
        ParsedInput::OllamaRef { tag } => {
            let compat = evaluate_compatibility(0, 4.0, hw, Some(&settings.library_dir));
            let item = ResolvedModelItem {
                id: format!("ollama:{tag}"),
                repo_id: tag.clone(),
                revision: "latest".to_string(),
                name: tag.clone(),
                author: "ollama".to_string(),
                source_url: format!("https://ollama.com/library/{}", tag.split(':').next().unwrap_or(&tag)),
                pipeline_tag: "text-generation".to_string(),
                library_name: "ollama".to_string(),
                tags: vec!["ollama".to_string()],
                license: None,
                gated: false,
                downloads: 0,
                likes: 0,
                runtime_hint: "ollama".to_string(),
                precision_hint: None,
                total_size_bytes: 0,
                estimated_vram_gb: 4.0,
                compatibility: compat,
                files: vec![],
                readme_excerpt: Some(format!("Ollama registry reference '{tag}'. Pull directly in Apps & Agents -> Ollama.")),
                required_packages: vec![],
                required_custom_nodes: vec![],
                suggested_companions: vec![],
                base_model: None,
                trigger_words: vec![],
                model_kind: "llm".to_string(),
                warnings: vec![],
            };
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::OllamaRef,
                title: tag,
                subtitle: "Ollama Registry Model".to_string(),
                source_url: item.source_url.clone(),
                gated_any: false,
                items: vec![item],
                matching_recipes: vec![],
                notes: vec!["Pull via local Ollama API (http://127.0.0.1:11434/api/pull).".to_string()],
            })
        }
        ParsedInput::CivitaiModel { model_id, version_id } => {
            let (title, subtitle, items) = civitai::fetch_civitai_model(
                &client,
                model_id,
                version_id,
                civitai_token,
                hw,
                &settings.library_dir,
            )
            .await?;
            let gated_any = items.iter().any(|i| i.gated);
            let source_url = match version_id {
                Some(vid) => format!("https://civitai.com/models/{model_id}?modelVersionId={vid}"),
                None => format!("https://civitai.com/models/{model_id}"),
            };
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::CivitaiModel,
                title,
                subtitle,
                source_url,
                gated_any,
                items,
                matching_recipes: vec![],
                notes: vec![],
            })
        }
        ParsedInput::CivitaiVersion { version_id } => {
            let (title, subtitle, items) = civitai::fetch_civitai_version(
                &client,
                version_id,
                civitai_token,
                hw,
                &settings.library_dir,
            )
            .await?;
            let gated_any = items.iter().any(|i| i.gated);
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::CivitaiVersion,
                title,
                subtitle,
                source_url: format!("https://civitai.com/api/download/models/{version_id}"),
                gated_any,
                items,
                matching_recipes: vec![],
                notes: vec![],
            })
        }
        ParsedInput::DirectUrl { url, file_name } => {
            let mut size_bytes = 0u64;
            if let Ok(resp) = client.head(&url).send().await {
                if let Some(len) = resp.headers().get(reqwest::header::CONTENT_LENGTH) {
                    size_bytes = len.to_str().ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
            }
            let format = file_format_label(&file_name);
            let is_pickle = is_pickle_risk_file(&file_name);
            let comfy_subdir = heuristics::infer_comfy_subdir(&file_name);
            let precision = heuristics::infer_precision(&file_name);
            let est_vram = crate::hardware::estimate_vram_gb(size_bytes, precision.as_deref());
            let compat = evaluate_compatibility(size_bytes, est_vram, hw, Some(&settings.library_dir));

            let item = ResolvedModelItem {
                id: file_name.clone(),
                repo_id: "direct-url".to_string(),
                revision: "direct".to_string(),
                name: file_name.clone(),
                author: "external".to_string(),
                source_url: url.clone(),
                pipeline_tag: "direct-file".to_string(),
                library_name: format.clone(),
                tags: vec!["direct".to_string()],
                license: None,
                gated: false,
                downloads: 0,
                likes: 0,
                runtime_hint: "comfyui".to_string(),
                precision_hint: precision.clone(),
                total_size_bytes: size_bytes,
                estimated_vram_gb: est_vram,
                compatibility: compat,
                files: vec![RepoFileEntry {
                    path: file_name.clone(),
                    size_bytes,
                    sha256: None,
                    download_url: url.clone(),
                    format,
                    is_pickle_risk: is_pickle,
                    comfy_subdir,
                    category: "weights".to_string(),
                    selected_by_default: true,
                    precision_hint: precision,
                }],
                readme_excerpt: None,
                required_packages: vec![],
                required_custom_nodes: vec![],
                suggested_companions: vec![],
                base_model: None,
                trigger_words: vec![],
                model_kind: if file_name.to_ascii_lowercase().ends_with(".gguf") {
                    "gguf_diffusion"
                } else if file_name.to_ascii_lowercase().contains("lora") {
                    "lora"
                } else {
                    "model"
                }
                .to_string(),
                warnings: if is_pickle {
                    vec!["Direct file is a pickle-based format (.pt/.pth/.ckpt/.bin). Verify source trust.".to_string()]
                } else {
                    vec![]
                },
            };
            Ok(ResolveResult {
                input: raw_input.to_string(),
                kind: SourceKind::DirectUrl,
                title: file_name,
                subtitle: "Direct HTTPS Download".to_string(),
                source_url: url,
                gated_any: false,
                items: vec![item],
                matching_recipes: vec![],
                notes: vec![],
            })
        }
        ParsedInput::Unknown => Err("Unrecognized link. Paste a Hugging Face org/model/collection URL, org/repo shorthand, GitHub repo URL, ollama://tag, or direct HTTPS model URL.".to_string()),
    }?;

    for item in &mut result.items {
        let selected: Vec<String> = item
            .files
            .iter()
            .filter(|f| f.selected_by_default)
            .map(|f| f.path.clone())
            .collect();
        item.suggested_companions = companions::suggest_companions_for_model(
            item,
            &selected,
            &item.runtime_hint,
            detected_comfy,
            hw,
            settings,
            Some(&override_companions),
        );
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_links() {
        assert_eq!(
            parse_user_input("https://huggingface.co/ideogram-ai"),
            ParsedInput::HfOrg { org: "ideogram-ai".into() }
        );
        assert_eq!(
            parse_user_input("https://huggingface.co/ideogram-ai/Ideogram-4.6-dev-Comfy"),
            ParsedInput::HfModel {
                repo_id: "ideogram-ai/Ideogram-4.6-dev-Comfy".into(),
                revision: "main".into(),
            }
        );
        assert_eq!(
            parse_user_input("realrebelai/Ideogram-4.6-Dev_GGUFs"),
            ParsedInput::HfModel {
                repo_id: "realrebelai/Ideogram-4.6-Dev_GGUFs".into(),
                revision: "main".into(),
            }
        );
        assert_eq!(
            parse_user_input("https://github.com/molbal/ComfyUI-GGUF"),
            ParsedInput::GitHubRepo {
                owner: "molbal".into(),
                repo: "ComfyUI-GGUF".into(),
                branch: "main".into(),
            }
        );
        assert_eq!(
            parse_user_input("ollama://qwen3:8b"),
            ParsedInput::OllamaRef { tag: "qwen3:8b".into() }
        );
        assert!(matches!(
            parse_user_input("https://example.com/weights/model.safetensors"),
            ParsedInput::DirectUrl { .. }
        ));
        assert_eq!(
            parse_user_input("https://civitai.com/models/264290/not-artists-styles?modelVersionId=1558543"),
            ParsedInput::CivitaiModel { model_id: 264290, version_id: Some(1558543) }
        );
        assert_eq!(
            parse_user_input("https://civitai.com/api/download/models/1558543"),
            ParsedInput::CivitaiVersion { version_id: 1558543 }
        );
        assert_eq!(parse_user_input("not a valid link"), ParsedInput::Unknown);
    }
}
