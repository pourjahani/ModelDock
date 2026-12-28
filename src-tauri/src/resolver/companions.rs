use crate::adapters::comfyui::{comfy_dest_for_subdir, find_matching_existing_asset, has_custom_node, resolve_comfy_app_dir};
use crate::paths::safe_filename;
use crate::resolver::huggingface::normalize_hf_endpoint;
use crate::security::{file_format_label, is_pickle_risk_file};
use crate::types::{CompanionSuggestion, DetectedTarget, HardwareProfile, ResolvedModelItem, Settings};
use serde::Deserialize;
use std::path::Path;

const EMBEDDED_COMPANIONS_JSON: &str = include_str!("../../assets/companions.json");

#[derive(Debug, Deserialize)]
struct CompanionRuleItem {
    role: String,
    requirement: String,
    name: String,
    reason: String,
    repo_id: String,
    rel_path: String,
    comfy_subdir: String,
    size_bytes: u64,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    gated: bool,
    #[serde(default)]
    license_url: Option<String>,
    #[serde(default)]
    reuse_match_terms: Vec<String>,
    #[serde(default)]
    min_vram_gb: Option<f64>,
    #[serde(default)]
    max_vram_gb: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct CompanionFamilyRule {
    id: String,
    match_terms: Vec<String>,
    #[serde(default)]
    requires_diffusion_model: bool,
    items: Vec<CompanionRuleItem>,
}

fn load_rules(override_path: Option<&Path>) -> Vec<CompanionFamilyRule> {
    if let Some(p) = override_path {
        if p.exists() {
            if let Ok(raw) = std::fs::read_to_string(p) {
                if let Ok(parsed) = serde_json::from_str::<Vec<CompanionFamilyRule>>(&raw) {
                    return parsed;
                }
            }
        }
    }
    serde_json::from_str::<Vec<CompanionFamilyRule>>(EMBEDDED_COMPANIONS_JSON).unwrap_or_default()
}

fn encode_rel_path(rel_path: &str) -> String {
    rel_path
        .split('/')
        .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

fn role_label_for_subdir(subdir: &str) -> &'static str {
    match subdir {
        "vae" => "VAE",
        "text_encoders" => "Text Encoder",
        "clip" | "clip_vision" => "CLIP",
        "loras" => "LoRA",
        "controlnet" => "ControlNet",
        "workflows" => "Workflow",
        _ => "Companion",
    }
}

fn matches_role_covered(selected_subdirs: &[String], role: &str) -> bool {
    let r = role.to_ascii_lowercase();
    selected_subdirs.iter().any(|s| match r.as_str() {
        "vae" => s == "vae",
        "text encoder" => s == "text_encoders" || s == "clip",
        "clip" => s == "clip" || s == "text_encoders",
        "workflow" => s == "workflows",
        _ => false,
    })
}

fn matches_file_already_selected(selected_paths: &[String], repo_id: &str, item_repo: &str, rel_path: &str, file_name: &str) -> bool {
    let fn_lower = file_name.to_ascii_lowercase();
    selected_paths.iter().any(|p| {
        if repo_id.eq_ignore_ascii_case(item_repo) && p.eq_ignore_ascii_case(rel_path) {
            return true;
        }
        Path::new(p)
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase() == fn_lower)
            .unwrap_or(false)
    })
}

/// Suggests missing VAEs, CLIP/Text Encoders, LoRAs, Workflows, and Custom Nodes for any model.
/// Checks both same-repo sibling files and the extensible `companions.json` knowledge base,
/// deduplicating against already-installed ComfyUI assets so nothing is downloaded twice.
pub fn suggest_companions_for_model(
    item: &ResolvedModelItem,
    selected_paths: &[String],
    target_app: &str,
    detected_comfy: Option<&DetectedTarget>,
    hw: &HardwareProfile,
    settings: &Settings,
    override_rules_path: Option<&Path>,
) -> Vec<CompanionSuggestion> {
    if target_app == "ollama" || target_app == "lmstudio" || item.runtime_hint == "ollama" {
        return Vec::new();
    }

    let is_lora_item = item.model_kind == "lora"
        || item.pipeline_tag.eq_ignore_ascii_case("lora-adapter")
        || item.tags.iter().any(|t| t.eq_ignore_ascii_case("lora") || t.eq_ignore_ascii_case("lycoris"));

    let is_text_encoder_item = item.model_kind == "text_encoder"
        || (!item.files.is_empty()
            && item.files.iter().filter(|f| f.selected_by_default).all(|f| {
                matches!(f.comfy_subdir.as_deref(), Some("text_encoders") | Some("clip") | Some("clip_vision"))
            }));
    if is_text_encoder_item {
        return Vec::new();
    }

    let endpoint = normalize_hf_endpoint(&settings.hf_endpoint);
    let lib_root = Path::new(&settings.library_dir);
    let comfy_root = detected_comfy.map(|t| Path::new(&t.root_path));
    let mut suggestions = Vec::new();
    let mut seen_keys = Vec::<String>::new();

    fn push_unique(
        suggestions: &mut Vec<CompanionSuggestion>,
        seen_keys: &mut Vec<String>,
        s: CompanionSuggestion,
    ) {
        let key = format!(
            "{}:{}:{}",
            s.role.to_ascii_lowercase(),
            s.repo_id.as_deref().unwrap_or("").to_ascii_lowercase(),
            s.file_name.as_deref().unwrap_or(&s.name).to_ascii_lowercase()
        );
        if !seen_keys.contains(&key) {
            seen_keys.push(key);
            suggestions.push(s);
        }
    }

    let effective_selected: Vec<String> = if selected_paths.is_empty() {
        item.files
            .iter()
            .filter(|f| f.selected_by_default)
            .map(|f| f.path.clone())
            .collect()
    } else {
        selected_paths.to_vec()
    };

    let selected_subdirs: Vec<String> = item
        .files
        .iter()
        .filter(|f| effective_selected.iter().any(|p| p == &f.path))
        .filter_map(|f| f.comfy_subdir.clone())
        .collect();

    let has_gguf_selected = effective_selected
        .iter()
        .any(|p| p.to_ascii_lowercase().ends_with(".gguf"))
        || item.files.iter().any(|f| f.path.to_ascii_lowercase().ends_with(".gguf"));

    let has_standalone_diffusion = !is_lora_item
        && (selected_subdirs
            .iter()
            .any(|s| s == "diffusion_models" || s == "unet")
            || item.files.iter().any(|f| {
                matches!(f.comfy_subdir.as_deref(), Some("diffusion_models") | Some("unet"))
            })
            || has_gguf_selected);

    // Pass 1: Unselected companion sibling files in the same repository (text_encoders, vae, clip, loras, workflows).
    for f in &item.files {
        if effective_selected.iter().any(|p| p == &f.path) {
            continue;
        }
        let Some(subdir) = f.comfy_subdir.as_deref() else {
            continue;
        };
        if !matches!(subdir, "vae" | "text_encoders" | "clip" | "clip_vision" | "loras" | "workflows") {
            continue;
        }

        let role = role_label_for_subdir(subdir);
        let lower_name = f.path.to_ascii_lowercase();
        let file_name = safe_filename(
            Path::new(&f.path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| f.path.clone())
                .as_str(),
        );

        // Pick VRAM-friendly text encoder as required/default when both bf16 and int8/fp8 exist.
        let is_bf16_te = subdir == "text_encoders" && lower_name.contains("bf16");
        let is_quant_te = subdir == "text_encoders"
            && (lower_name.contains("int8") || lower_name.contains("fp8") || lower_name.contains("gguf"));
        let sibling_has_quant_te = item.files.iter().any(|sf| {
            let sp = sf.path.to_ascii_lowercase();
            sf.comfy_subdir.as_deref() == Some("text_encoders")
                && (sp.contains("int8") || sp.contains("fp8") || sp.contains("gguf"))
        });

        let (requirement, default_checked, reason) = if subdir == "vae" {
            ("required", true, "Found companion VAE in the same repository.")
        } else if subdir == "text_encoders" || subdir == "clip" || subdir == "clip_vision" {
            if is_bf16_te && sibling_has_quant_te && hw.primary_vram_gb <= 16.0 {
                ("optional", false, "Full BF16 text encoder (INT8/FP8 variant is recommended for <= 16 GB VRAM).")
            } else if is_quant_te && hw.primary_vram_gb > 16.0 {
                ("optional", false, "Quantized text encoder (BF16 variant is available for > 16 GB VRAM).")
            } else {
                ("required", true, "Found companion text encoder / CLIP in the same repository.")
            }
        } else if subdir == "workflows" {
            ("recommended", true, "Ready-to-open ComfyUI workflow JSON bundled in this repository.")
        } else {
            ("optional", false, "Optional LoRA adapter bundled in this repository.")
        };

        let reuse_terms = vec![file_name.replace(".safetensors", "").replace(".gguf", "")];
        let reused = detected_comfy.and_then(|t| find_matching_existing_asset(t, &reuse_terms));
        let already = reused.is_some();

        let canonical_dest = lib_root
            .join(item.repo_id.replace('/', "__"))
            .join(&f.path)
            .to_string_lossy()
            .to_string();
        let link_dest = comfy_root.map(|r| {
            comfy_dest_for_subdir(r, subdir, &file_name)
                .to_string_lossy()
                .to_string()
        });

        push_unique(&mut suggestions, &mut seen_keys, CompanionSuggestion {
            id: format!("sib-{}", crate::paths::sanitize_id(&f.path)),
            role: role.to_string(),
            requirement: requirement.to_string(),
            name: file_name.clone(),
            reason: reason.to_string(),
            source_type: "sibling".to_string(),
            repo_id: Some(item.repo_id.clone()),
            rel_path: Some(f.path.clone()),
            file_name: Some(file_name),
            download_url: Some(f.download_url.clone()),
            github_url: None,
            archive_url: None,
            comfy_subdir: Some(subdir.to_string()),
            size_bytes: f.size_bytes,
            sha256: f.sha256.clone(),
            gated: item.gated,
            license_url: Some(item.source_url.clone()),
            already_installed: already,
            reused_path: reused,
            selected_by_default: default_checked && !already,
            enabled: default_checked && !already,
            canonical_dest: Some(canonical_dest),
            link_dest,
            format: f.format.clone(),
            is_pickle_risk: f.is_pickle_risk,
        });
    }

    // For LoRA items, show an informative base-model hint instead of prompting to download full encoders/VAEs.
    if is_lora_item {
        if let Some(ref bm) = item.base_model {
            push_unique(
                &mut suggestions,
                &mut seen_keys,
                CompanionSuggestion {
                    id: format!("lora-base-{}", crate::paths::sanitize_id(bm)),
                    role: "Base Model".to_string(),
                    requirement: "recommended".to_string(),
                    name: format!("Requires base model: {bm}"),
                    reason: "LoRA adapters run on top of a matching base model checkpoint/diffusion model in ComfyUI. Install or verify you already have one for this base architecture.".to_string(),
                    source_type: "lora_base_hint".to_string(),
                    repo_id: None,
                    rel_path: None,
                    file_name: None,
                    download_url: None,
                    github_url: None,
                    archive_url: None,
                    comfy_subdir: Some("checkpoints".to_string()),
                    size_bytes: 0,
                    sha256: None,
                    gated: false,
                    license_url: Some(item.source_url.clone()),
                    already_installed: false,
                    reused_path: None,
                    selected_by_default: false,
                    enabled: false,
                    canonical_dest: None,
                    link_dest: None,
                    format: "advisory".to_string(),
                    is_pickle_risk: false,
                },
            );
        }
    }

    // Pass 2: Model family rules from companions.json (e.g. Ideogram 4.6, FLUX, SD 3.5, Wan 2.x, SDXL).
    let match_blob = format!(
        "{} {} {} {}",
        item.repo_id,
        item.name,
        item.tags.join(" "),
        effective_selected.join(" ")
    )
    .to_ascii_lowercase();

    let rules = load_rules(override_rules_path);
    let mut matched_family = false;
    for rule in rules {
        if rule.requires_diffusion_model && is_lora_item {
            continue;
        }
        let hit = rule
            .match_terms
            .iter()
            .any(|term| match_blob.contains(&term.to_ascii_lowercase()));
        if !hit {
            continue;
        }
        matched_family = true;

        for ci in rule.items {
            if let Some(min_v) = ci.min_vram_gb {
                if hw.primary_vram_gb < min_v {
                    continue;
                }
            }
            if let Some(max_v) = ci.max_vram_gb {
                if hw.primary_vram_gb > max_v {
                    continue;
                }
            }

            let file_name = safe_filename(
                Path::new(&ci.rel_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| ci.rel_path.clone())
                    .as_str(),
            );

            // Skip if user already selected this exact file in the repo.
            if matches_file_already_selected(&effective_selected, &item.repo_id, &ci.repo_id, &ci.rel_path, &file_name) {
                continue;
            }
            // Skip if a same-repo sibling already suggests this exact file name.
            if suggestions.iter().any(|s| {
                s.file_name
                    .as_deref()
                    .map(|n| n.eq_ignore_ascii_case(&file_name))
                    .unwrap_or(false)
            }) {
                continue;
            }

            let mut terms = ci.reuse_match_terms.clone();
            terms.push(file_name.replace(".safetensors", "").replace(".gguf", ""));
            let reused = detected_comfy.and_then(|t| find_matching_existing_asset(t, &terms));
            let already = reused.is_some();

            let default_checked = !already && matches!(ci.requirement.as_str(), "required" | "recommended");
            let download_url = format!("{endpoint}/{}/resolve/main/{}", ci.repo_id, encode_rel_path(&ci.rel_path));
            let canonical_dest = lib_root
                .join(ci.repo_id.replace('/', "__"))
                .join(&ci.rel_path)
                .to_string_lossy()
                .to_string();
            let link_dest = comfy_root.map(|r| {
                comfy_dest_for_subdir(r, &ci.comfy_subdir, &file_name)
                    .to_string_lossy()
                    .to_string()
            });

            push_unique(&mut suggestions, &mut seen_keys, CompanionSuggestion {
                id: format!("fam-{}-{}", rule.id, crate::paths::sanitize_id(&file_name)),
                role: ci.role,
                requirement: ci.requirement,
                name: ci.name,
                reason: ci.reason,
                source_type: "family_rule".to_string(),
                repo_id: Some(ci.repo_id.clone()),
                rel_path: Some(ci.rel_path.clone()),
                file_name: Some(file_name),
                download_url: Some(download_url),
                github_url: None,
                archive_url: None,
                comfy_subdir: Some(ci.comfy_subdir),
                size_bytes: ci.size_bytes,
                sha256: ci.sha256,
                gated: ci.gated,
                license_url: ci.license_url.or_else(|| Some(format!("{endpoint}/{}", ci.repo_id))),
                already_installed: already,
                reused_path: reused,
                selected_by_default: default_checked,
                enabled: default_checked,
                canonical_dest: Some(canonical_dest),
                link_dest,
                format: file_format_label(&ci.rel_path),
                is_pickle_risk: is_pickle_risk_file(&ci.rel_path),
            });
        }
    }

    // Pass 3: Custom node suggestion for GGUF diffusion models.
    if target_app == "comfyui" && has_gguf_selected {
        let already = detected_comfy
            .map(|t| has_custom_node(t, "ComfyUI-GGUF"))
            .unwrap_or(false);
        let dest = comfy_root.map(|r| {
            resolve_comfy_app_dir(r)
                .unwrap_or_else(|| r.to_path_buf())
                .join("custom_nodes")
                .join("ComfyUI-GGUF")
                .to_string_lossy()
                .to_string()
        });
        push_unique(&mut suggestions, &mut seen_keys, CompanionSuggestion {
            id: "node-comfyui-gguf".to_string(),
            role: "Custom Node".to_string(),
            requirement: "required".to_string(),
            name: "ComfyUI-GGUF".to_string(),
            reason: "Required loader node for running quantized .gguf diffusion models in ComfyUI.".to_string(),
            source_type: "generic_heuristic".to_string(),
            repo_id: None,
            rel_path: None,
            file_name: None,
            download_url: None,
            github_url: Some("https://github.com/molbal/ComfyUI-GGUF".to_string()),
            archive_url: Some("https://github.com/molbal/ComfyUI-GGUF/archive/refs/heads/main.zip".to_string()),
            comfy_subdir: None,
            size_bytes: 0,
            sha256: None,
            gated: false,
            license_url: None,
            already_installed: already,
            reused_path: if already { Some("custom_nodes/ComfyUI-GGUF".to_string()) } else { None },
            selected_by_default: !already,
            enabled: !already,
            canonical_dest: None,
            link_dest: dest,
            format: "github-zip".to_string(),
            is_pickle_risk: false,
        });
    }

    // Pass 4: Generic advisory for unknown standalone diffusion models lacking VAE or Text Encoder.
    if target_app == "comfyui" && has_standalone_diffusion && !matched_family {
        let te_covered = matches_role_covered(&selected_subdirs, "text encoder")
            || suggestions.iter().any(|s| s.role == "Text Encoder" || s.role == "CLIP");
        let vae_covered = matches_role_covered(&selected_subdirs, "vae")
            || suggestions.iter().any(|s| s.role == "VAE");

        if !te_covered {
            push_unique(&mut suggestions, &mut seen_keys, CompanionSuggestion {
                id: "adv-text-encoder".to_string(),
                role: "Text Encoder".to_string(),
                requirement: "required".to_string(),
                name: "Missing Text Encoder / CLIP (check model card)".to_string(),
                reason: "Standalone diffusion models require a matching CLIP or text encoder (e.g. T5-XXL, Qwen3-VL, UMT5). Verify which one this model expects in its README.".to_string(),
                source_type: "generic_heuristic".to_string(),
                repo_id: None,
                rel_path: None,
                file_name: None,
                download_url: None,
                github_url: None,
                archive_url: None,
                comfy_subdir: Some("text_encoders".to_string()),
                size_bytes: 0,
                sha256: None,
                gated: false,
                license_url: Some(item.source_url.clone()),
                already_installed: false,
                reused_path: None,
                selected_by_default: false,
                enabled: false,
                canonical_dest: None,
                link_dest: None,
                format: "advisory".to_string(),
                is_pickle_risk: false,
            });
        }
        if !vae_covered {
            push_unique(&mut suggestions, &mut seen_keys, CompanionSuggestion {
                id: "adv-vae".to_string(),
                role: "VAE".to_string(),
                requirement: "required".to_string(),
                name: "Missing VAE (check model card)".to_string(),
                reason: "Standalone diffusion models require a compatible VAE to decode images/video. Check the model README or reuse an installed VAE in ComfyUI/models/vae/.".to_string(),
                source_type: "generic_heuristic".to_string(),
                repo_id: None,
                rel_path: None,
                file_name: None,
                download_url: None,
                github_url: None,
                archive_url: None,
                comfy_subdir: Some("vae".to_string()),
                size_bytes: 0,
                sha256: None,
                gated: false,
                license_url: Some(item.source_url.clone()),
                already_installed: false,
                reused_path: None,
                selected_by_default: false,
                enabled: false,
                canonical_dest: None,
                link_dest: None,
                format: "advisory".to_string(),
                is_pickle_risk: false,
            });
        }
    }

    suggestions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::evaluate_compatibility;
    use crate::types::{DriveInfo, RepoFileEntry};

    fn test_hw(vram_gb: f64) -> HardwareProfile {
        HardwareProfile {
            machine_id: "pc".into(),
            hostname: "PC".into(),
            os_version: "Win11".into(),
            cpu_brand: "CPU".into(),
            cpu_cores: 8,
            ram_total_gb: 32.0,
            ram_available_gb: 24.0,
            gpus: vec![],
            primary_vram_gb: vram_gb,
            has_cuda: true,
            recommended_torch_backend: "cu128".into(),
            recommended_comfy_flag: "--lowvram".into(),
            tier_label: "test".into(),
            drives: vec![DriveInfo {
                name: "J:\\".into(),
                mount_point: "J:\\".into(),
                free_bytes: 50_000_000_000,
                total_bytes: 100_000_000_000,
                free_gb: 50.0,
                total_gb: 100.0,
            }],
        }
    }

    fn test_comfy() -> DetectedTarget {
        DetectedTarget {
            adapter_id: "comfyui".into(),
            name: "ComfyUI".into(),
            root_path: "J:\\ComfyUI_windows_portable".into(),
            version: None,
            healthy: true,
            details: vec![],
            existing_custom_nodes: vec!["ComfyUI-GGUF".into()],
            existing_models_summary: vec![],
            reusable_assets: vec!["vae/flux2".into()],
        }
    }

    #[test]
    fn ideogram_gguf_suggests_int8_encoder_and_reuses_vae_and_node() {
        let hw = test_hw(8.0);
        let settings = Settings { library_dir: "J:\\AI".into(), ..Settings::default() };
        let item = ResolvedModelItem {
            id: "realrebelai/Ideogram-4.6-Dev_GGUFs".into(),
            repo_id: "realrebelai/Ideogram-4.6-Dev_GGUFs".into(),
            revision: "main".into(),
            name: "Ideogram-4.6-Dev_GGUFs".into(),
            author: "realrebelai".into(),
            source_url: "https://huggingface.co/realrebelai/Ideogram-4.6-Dev_GGUFs".into(),
            pipeline_tag: "image-to-image".into(),
            library_name: "".into(),
            tags: vec![],
            license: None,
            gated: false,
            downloads: 0,
            likes: 0,
            runtime_hint: "comfyui".into(),
            precision_hint: None,
            total_size_bytes: 8_113_567_456,
            estimated_vram_gb: 9.0,
            compatibility: evaluate_compatibility(8_113_567_456, 9.0, &hw, Some("J:\\AI")),
            files: vec![RepoFileEntry {
                path: "ideogram-4.6-dev-Q4_K_M.gguf".into(),
                size_bytes: 8_113_567_456,
                sha256: None,
                download_url: "https://example.com/q4.gguf".into(),
                format: "gguf".into(),
                is_pickle_risk: false,
                comfy_subdir: Some("diffusion_models".into()),
                category: "weights".into(),
                selected_by_default: true,
                precision_hint: Some("Q4_K_M".into()),
            }],
            readme_excerpt: None,
            required_packages: vec![],
            required_custom_nodes: vec![],
            suggested_companions: vec![],
            base_model: None,
            trigger_words: vec![],
            model_kind: "gguf_diffusion".into(),
            warnings: vec![],
        };

        let sugg = suggest_companions_for_model(
            &item,
            &["ideogram-4.6-dev-Q4_K_M.gguf".into()],
            "comfyui",
            Some(&test_comfy()),
            &hw,
            &settings,
            None,
        );

        let te = sugg.iter().find(|s| s.role == "Text Encoder").expect("should suggest Qwen3-VL encoder");
        assert!(te.file_name.as_deref().unwrap().contains("int8"));
        assert!(te.gated);
        assert!(te.enabled);

        let vae = sugg.iter().find(|s| s.role == "VAE").expect("should detect flux2 VAE");
        assert!(vae.already_installed);
        assert!(!vae.enabled);

        let node = sugg.iter().find(|s| s.role == "Custom Node").expect("should detect ComfyUI-GGUF");
        assert!(node.already_installed);
    }

    #[test]
    fn flux_switches_t5_precision_by_vram() {
        let settings = Settings { library_dir: "J:\\AI".into(), ..Settings::default() };
        let base_item = |hw: &HardwareProfile| ResolvedModelItem {
            id: "city96/FLUX.1-dev-gguf".into(),
            repo_id: "city96/FLUX.1-dev-gguf".into(),
            revision: "main".into(),
            name: "FLUX.1-dev-gguf".into(),
            author: "city96".into(),
            source_url: "https://huggingface.co/city96/FLUX.1-dev-gguf".into(),
            pipeline_tag: "text-to-image".into(),
            library_name: "".into(),
            tags: vec![],
            license: None,
            gated: false,
            downloads: 0,
            likes: 0,
            runtime_hint: "comfyui".into(),
            precision_hint: None,
            total_size_bytes: 6_000_000_000,
            estimated_vram_gb: 7.5,
            compatibility: evaluate_compatibility(6_000_000_000, 7.5, hw, Some("J:\\AI")),
            files: vec![],
            readme_excerpt: None,
            required_packages: vec![],
            required_custom_nodes: vec![],
            suggested_companions: vec![],
            base_model: None,
            trigger_words: vec![],
            model_kind: "gguf_diffusion".into(),
            warnings: vec![],
        };

        let hw8 = test_hw(8.0);
        let s8 = suggest_companions_for_model(&base_item(&hw8), &[], "comfyui", None, &hw8, &settings, None);
        assert!(s8.iter().any(|x| x.file_name.as_deref() == Some("t5xxl_fp8_e4m3fn.safetensors")));
        assert!(s8.iter().any(|x| x.file_name.as_deref() == Some("clip_l.safetensors")));
        assert!(s8.iter().any(|x| x.file_name.as_deref() == Some("ae.safetensors")));

        let hw24 = test_hw(24.0);
        let s24 = suggest_companions_for_model(&base_item(&hw24), &[], "comfyui", None, &hw24, &settings, None);
        assert!(s24.iter().any(|x| x.file_name.as_deref() == Some("t5xxl_fp16.safetensors")));
    }

    #[test]
    fn suggests_unselected_same_repo_siblings() {
        let hw = test_hw(8.0);
        let settings = Settings { library_dir: "J:\\AI".into(), ..Settings::default() };
        let item = ResolvedModelItem {
            id: "org/my-dit".into(),
            repo_id: "org/my-dit".into(),
            revision: "main".into(),
            name: "my-dit".into(),
            author: "org".into(),
            source_url: "https://huggingface.co/org/my-dit".into(),
            pipeline_tag: "text-to-image".into(),
            library_name: "".into(),
            tags: vec![],
            license: None,
            gated: false,
            downloads: 0,
            likes: 0,
            runtime_hint: "comfyui".into(),
            precision_hint: None,
            total_size_bytes: 9_000_000_000,
            estimated_vram_gb: 10.0,
            compatibility: evaluate_compatibility(9_000_000_000, 10.0, &hw, Some("J:\\AI")),
            files: vec![
                RepoFileEntry {
                    path: "diffusion_models/my_dit.safetensors".into(),
                    size_bytes: 9_000_000_000,
                    sha256: None,
                    download_url: "https://example.com/dit.safetensors".into(),
                    format: "safetensors".into(),
                    is_pickle_risk: false,
                    comfy_subdir: Some("diffusion_models".into()),
                    category: "weights".into(),
                    selected_by_default: true,
                    precision_hint: None,
                },
                RepoFileEntry {
                    path: "vae/custom_vae.safetensors".into(),
                    size_bytes: 335_000_000,
                    sha256: None,
                    download_url: "https://example.com/vae.safetensors".into(),
                    format: "safetensors".into(),
                    is_pickle_risk: false,
                    comfy_subdir: Some("vae".into()),
                    category: "weights".into(),
                    selected_by_default: true,
                    precision_hint: None,
                },
            ],
            readme_excerpt: None,
            required_packages: vec![],
            required_custom_nodes: vec![],
            suggested_companions: vec![],
            base_model: None,
            trigger_words: vec![],
            model_kind: "diffusion_model".into(),
            warnings: vec![],
        };

        let s = suggest_companions_for_model(
            &item,
            &["diffusion_models/my_dit.safetensors".into()],
            "comfyui",
            None,
            &hw,
            &settings,
            None,
        );
        let vae = s.iter().find(|x| x.file_name.as_deref() == Some("custom_vae.safetensors")).expect("sibling VAE");
        assert_eq!(vae.source_type, "sibling");
        assert_eq!(vae.requirement, "required");
    }

    #[test]
    fn lora_does_not_prompt_for_full_flux_encoders_and_vae() {
        let hw = test_hw(8.0);
        let settings = Settings { library_dir: "J:\\AI".into(), ..Settings::default() };
        let item = ResolvedModelItem {
            id: "civitai:1:2".into(),
            repo_id: "civitai/1/2".into(),
            revision: "2".into(),
            name: "Flux Poster LoRA".into(),
            author: "artist".into(),
            source_url: "https://civitai.com/models/1".into(),
            pipeline_tag: "lora-adapter".into(),
            library_name: "civitai-LORA".into(),
            tags: vec!["Flux.1 D".into(), "lora".into()],
            license: None,
            gated: false,
            downloads: 0,
            likes: 0,
            runtime_hint: "comfyui".into(),
            precision_hint: None,
            total_size_bytes: 120_000_000,
            estimated_vram_gb: 0.5,
            compatibility: evaluate_compatibility(120_000_000, 0.5, &hw, Some("J:\\AI")),
            files: vec![],
            readme_excerpt: None,
            required_packages: vec![],
            required_custom_nodes: vec![],
            suggested_companions: vec![],
            base_model: Some("Flux.1 D".into()),
            trigger_words: vec!["poster_style".into()],
            model_kind: "lora".into(),
            warnings: vec![],
        };

        let s = suggest_companions_for_model(&item, &[], "comfyui", None, &hw, &settings, None);
        assert!(!s.iter().any(|x| x.role == "Text Encoder" || x.role == "CLIP"));
        assert!(s.iter().any(|x| x.role == "Base Model"));
    }
}
