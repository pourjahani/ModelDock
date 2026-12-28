use crate::adapters::comfyui::{comfy_dest_for_subdir, find_matching_existing_asset, has_custom_node};
use crate::hardware::{estimate_vram_gb, evaluate_compatibility};
use crate::paths::safe_filename;
use crate::resolver::huggingface::{fetch_repo_detail, normalize_hf_endpoint, build_http_client};
use crate::security::{file_format_label, is_pickle_risk_file};
use crate::types::{
    DetectedTarget, HardwareProfile, InstallPlan, PlanCustomNodeItem, PlanFileItem, Recipe,
    ResolvedModelItem, Settings,
};
use chrono::Utc;
use std::path::Path;
use uuid::Uuid;

pub fn build_plan_from_model(
    item: &ResolvedModelItem,
    selected_paths: &[String],
    target_app: &str,
    detected_comfy: Option<&DetectedTarget>,
    detected_lmstudio: Option<&DetectedTarget>,
    lora_subfolder: Option<&str>,
    settings: &Settings,
    hw: &HardwareProfile,
    override_companions_path: Option<&Path>,
) -> InstallPlan {
    let lib_root = Path::new(&settings.library_dir);
    let safe_repo = item.repo_id.replace('/', "__");
    let model_lib_dir = lib_root.join(&safe_repo);
    let comfy_root = detected_comfy.map(|t| Path::new(&t.root_path));

    let mut files = Vec::new();
    let mut total_download_bytes = 0u64;
    let mut reused_bytes = 0u64;
    let mut workflow_files = Vec::new();
    let mut warnings = item.warnings.clone();

    let chosen_files: Vec<_> = if selected_paths.is_empty() {
        item.files.iter().filter(|f| f.selected_by_default).collect()
    } else {
        item.files
            .iter()
            .filter(|f| selected_paths.iter().any(|p| p == &f.path))
            .collect()
    };

    for f in chosen_files {
        let raw_name = Path::new(&f.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| f.path.clone());
        let file_name = safe_filename(&raw_name);
        let mut canonical_path = model_lib_dir.clone();
        for seg in f.path.split('/') {
            if !seg.is_empty() {
                canonical_path.push(seg);
            }
        }
        let canonical_dest = canonical_path.to_string_lossy().to_string();

        let (link_dest, reused_existing_path) = if target_app == "comfyui" {
            if let Some(root) = comfy_root {
                let mut subdir = f.comfy_subdir.as_deref().unwrap_or("checkpoints").to_string();
                if subdir == "workflows" {
                    workflow_files.push(file_name.clone());
                }
                if subdir == "loras" {
                    if let Some(sub) = lora_subfolder.map(str::trim).filter(|s| !s.is_empty()) {
                        let clean_sub = crate::paths::safe_filename(sub);
                        subdir = format!("loras/{clean_sub}");
                    }
                }
                let dest = comfy_dest_for_subdir(root, &subdir, &file_name)
                    .to_string_lossy()
                    .to_string();
                let reused = detected_comfy
                    .and_then(|t| find_matching_existing_asset(t, &[file_name.clone()]));
                (Some(dest), reused)
            } else {
                (None, None)
            }
        } else if target_app == "lmstudio" && file_name.to_ascii_lowercase().ends_with(".gguf") {
            let lm_dest = detected_lmstudio.map(|lm| {
                let author = crate::paths::safe_filename(&item.author);
                let repo = crate::paths::safe_filename(&item.name);
                Path::new(&lm.root_path)
                    .join(author)
                    .join(repo)
                    .join(&file_name)
                    .to_string_lossy()
                    .to_string()
            });
            (lm_dest, None)
        } else {
            (None, None)
        };

        let skip_download = reused_existing_path.is_some();
        if skip_download {
            reused_bytes += f.size_bytes;
        } else {
            total_download_bytes += f.size_bytes;
        }

        files.push(PlanFileItem {
            repo_id: item.repo_id.clone(),
            rel_path: f.path.clone(),
            file_name,
            download_url: f.download_url.clone(),
            size_bytes: f.size_bytes,
            sha256: f.sha256.clone(),
            canonical_dest,
            link_dest,
            comfy_subdir: f.comfy_subdir.clone(),
            format: f.format.clone(),
            is_pickle_risk: f.is_pickle_risk,
            reused_existing_path,
            skip_download,
        });
    }

    let custom_nodes = if target_app == "comfyui" {
        item.required_custom_nodes
            .iter()
            .map(|n| {
                let already = detected_comfy.map(|t| has_custom_node(t, &n.name)).unwrap_or(false);
                let dest_dir = comfy_root
                    .map(|r| {
                        crate::adapters::comfyui::resolve_comfy_app_dir(r)
                            .unwrap_or_else(|| r.to_path_buf())
                            .join("custom_nodes")
                            .join(&n.name)
                            .to_string_lossy()
                            .to_string()
                    })
                    .unwrap_or_default();
                PlanCustomNodeItem {
                    name: n.name.clone(),
                    github_url: n.github_url.clone(),
                    archive_url: n.archive_url.clone(),
                    dest_dir,
                    already_installed: already,
                    install_requirements: n.install_requirements,
                }
            })
            .collect()
    } else {
        vec![]
    };

    let est_vram = estimate_vram_gb(
        total_download_bytes.max(item.total_size_bytes),
        item.precision_hint.as_deref(),
    );
    let compatibility = evaluate_compatibility(total_download_bytes, est_vram, hw, Some(&settings.library_dir));

    if !compatibility.disk_sufficient {
        warnings.push("Insufficient recommended disk space on the Library drive.".to_string());
    }

    let venv_profile = if target_app == "diffusers" {
        Some(format!("diffusers-{}", hw.recommended_torch_backend))
    } else {
        None
    };

    let ollama_model_tag = if target_app == "ollama" {
        Some(crate::paths::sanitize_id(&item.name))
    } else {
        None
    };

    let suggested_companions = crate::resolver::companions::suggest_companions_for_model(
        item,
        selected_paths,
        target_app,
        detected_comfy,
        hw,
        settings,
        override_companions_path,
    );

    if suggested_companions.iter().any(|s| s.requirement == "required" && !s.already_installed && s.download_url.is_none()) {
        warnings.push("One or more required companion files (Text Encoder / VAE) could not be auto-linked for this architecture. Check the model README before generating.".to_string());
    }

    InstallPlan {
        id: Uuid::new_v4().to_string(),
        title: format!("{} → {}", item.name, target_app),
        source_url: item.source_url.clone(),
        repo_id: item.repo_id.clone(),
        revision: item.revision.clone(),
        task_type: item.pipeline_tag.clone(),
        target_app: target_app.to_string(),
        target_path: detected_comfy.map(|t| t.root_path.clone()),
        link_mode: settings.link_mode,
        gated: item.gated,
        license_url: Some(item.source_url.clone()),
        total_download_bytes,
        reused_bytes,
        compatibility,
        files,
        custom_nodes,
        python_packages: if target_app == "diffusers" {
            item.required_packages.clone()
        } else {
            vec![]
        },
        workflow_files,
        venv_profile,
        ollama_model_tag,
        base_model: item.base_model.clone(),
        trigger_words: item.trigger_words.clone(),
        lora_subfolder: lora_subfolder.map(str::trim).filter(|s| !s.is_empty()).map(String::from),
        suggested_companions,
        warnings,
        created_at: Utc::now().to_rfc3339(),
    }
}

pub async fn build_plan_from_recipe(
    recipe: &Recipe,
    detected_comfy: Option<&DetectedTarget>,
    settings: &Settings,
    token: Option<&str>,
    hw: &HardwareProfile,
) -> Result<InstallPlan, String> {
    let client = build_http_client(&settings.proxy_url)?;
    let endpoint = normalize_hf_endpoint(&settings.hf_endpoint);
    let lib_root = Path::new(&settings.library_dir);
    let comfy_root = detected_comfy.map(|t| Path::new(&t.root_path));

    let mut files = Vec::new();
    let mut total_download_bytes = 0u64;
    let mut reused_bytes = 0u64;
    let mut workflow_files = Vec::new();
    let mut warnings = recipe.notes.clone();
    let mut any_gated = recipe.gated;

    // Cache repo detail lookups
    let mut repo_cache = std::collections::HashMap::<String, ResolvedModelItem>::new();
    for slot in &recipe.file_slots {
        if !repo_cache.contains_key(&slot.repo_id) {
            if let Ok(detail) = fetch_repo_detail(
                &client,
                &endpoint,
                &slot.repo_id,
                "main",
                token,
                hw,
                &settings.library_dir,
                false,
            )
            .await
            {
                if detail.gated {
                    any_gated = true;
                }
                repo_cache.insert(slot.repo_id.clone(), detail);
            }
        }
    }

    for slot in &recipe.file_slots {
        let reused = detected_comfy
            .and_then(|t| find_matching_existing_asset(t, &slot.reuse_match_terms));
        let repo_file = repo_cache
            .get(&slot.repo_id)
            .and_then(|r| r.files.iter().find(|f| f.path == slot.file_path));

        let size_bytes = repo_file
            .map(|f| f.size_bytes)
            .unwrap_or((slot.size_hint_gb * 1_073_741_824.0) as u64);
        let sha256 = repo_file.and_then(|f| f.sha256.clone());

        let encoded_path = slot
            .file_path
            .split('/')
            .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
            .collect::<Vec<_>>()
            .join("/");
        let download_url = repo_file
            .map(|f| f.download_url.clone())
            .unwrap_or_else(|| format!("{endpoint}/{}/resolve/main/{encoded_path}", slot.repo_id));

        let raw_name = Path::new(&slot.file_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| slot.file_path.clone());
        let file_name = safe_filename(&raw_name);
        if slot.comfy_subdir == "workflows" {
            workflow_files.push(file_name.clone());
        }

        let mut canonical_path = lib_root.join(slot.repo_id.replace('/', "__"));
        for seg in slot.file_path.split('/') {
            if !seg.is_empty() {
                canonical_path.push(seg);
            }
        }
        let canonical_dest = canonical_path.to_string_lossy().to_string();
        let link_dest = comfy_root
            .map(|r| comfy_dest_for_subdir(r, &slot.comfy_subdir, &file_name).to_string_lossy().to_string());

        let skip_download = reused.is_some();
        if skip_download {
            reused_bytes += size_bytes;
        } else {
            total_download_bytes += size_bytes;
        }

        files.push(PlanFileItem {
            repo_id: slot.repo_id.clone(),
            rel_path: slot.file_path.clone(),
            file_name,
            download_url,
            size_bytes,
            sha256,
            canonical_dest,
            link_dest,
            comfy_subdir: Some(slot.comfy_subdir.clone()),
            format: file_format_label(&slot.file_path),
            is_pickle_risk: is_pickle_risk_file(&slot.file_path),
            reused_existing_path: reused,
            skip_download,
        });
    }

    let custom_nodes = recipe
        .custom_nodes
        .iter()
        .map(|n| {
            let already = detected_comfy.map(|t| has_custom_node(t, &n.name)).unwrap_or(false);
            let dest_dir = comfy_root
                .map(|r| {
                    crate::adapters::comfyui::resolve_comfy_app_dir(r)
                        .unwrap_or_else(|| r.to_path_buf())
                        .join("custom_nodes")
                        .join(&n.name)
                        .to_string_lossy()
                        .to_string()
                })
                .unwrap_or_default();
            PlanCustomNodeItem {
                name: n.name.clone(),
                github_url: n.github_url.clone(),
                archive_url: n.archive_url.clone(),
                dest_dir,
                already_installed: already,
                install_requirements: n.install_requirements,
            }
        })
        .collect();

    let primary_bytes = files
        .iter()
        .filter(|f| f.comfy_subdir.as_deref() == Some("diffusion_models"))
        .map(|f| f.size_bytes)
        .sum::<u64>();
    let est_vram = estimate_vram_gb(primary_bytes.max(total_download_bytes / 2), None);
    let compatibility = evaluate_compatibility(total_download_bytes, est_vram, hw, Some(&settings.library_dir));

    if any_gated {
        warnings.insert(0, "One or more companion files come from a gated Hugging Face repository. Accept the license and add your HF token in Settings.".to_string());
    }

    Ok(InstallPlan {
        id: Uuid::new_v4().to_string(),
        title: recipe.title.clone(),
        source_url: format!("{endpoint}/{}", recipe.source_repo),
        repo_id: recipe.source_repo.clone(),
        revision: "main".to_string(),
        task_type: recipe.tasks.join(" · "),
        target_app: recipe.target_app.clone(),
        target_path: detected_comfy.map(|t| t.root_path.clone()),
        link_mode: settings.link_mode,
        gated: any_gated,
        license_url: recipe.license_url.clone(),
        total_download_bytes,
        reused_bytes,
        compatibility,
        files,
        custom_nodes,
        python_packages: recipe.python_packages.clone(),
        workflow_files,
        venv_profile: if recipe.target_app == "diffusers" {
            Some(format!("diffusers-{}", hw.recommended_torch_backend))
        } else {
            None
        },
        ollama_model_tag: None,
        base_model: None,
        trigger_words: Vec::new(),
        lora_subfolder: None,
        suggested_companions: Vec::new(),
        warnings,
        created_at: Utc::now().to_rfc3339(),
    })
}
