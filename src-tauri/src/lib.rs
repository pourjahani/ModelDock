pub mod adapters;
pub mod db;
pub mod downloader;
pub mod env_manager;
pub mod hardware;
pub mod linker;
pub mod mcp;
pub mod paths;
pub mod planner;
pub mod prerequisites;
pub mod resolver;
pub mod security;
pub mod types;

use crate::adapters::{agent_bridge, comfyui, diffusers_runner, lmstudio, ollama};
use crate::db::Database;
use crate::downloader::execute_resumable_download;
use crate::env_manager::{create_isolated_venv, download_and_extract_github_zip, ensure_portable_uv, install_requirements_into_python, is_uv_available};
use crate::hardware::detect_hardware;
use crate::paths::resolve_app_paths;
use crate::planner::{build_plan_from_model, build_plan_from_recipe};
use crate::resolver::huggingface::{build_http_client, verify_hf_token};
use crate::resolver::recipes::load_recipes;
use crate::resolver::resolve_link;
use crate::security::{decrypt_secret, encrypt_secret, redact_secrets};
use crate::types::{
    AppPaths, CompanionSuggestion, DetectedTarget, DownloadJob, HardwareProfile, InstallPlan,
    InstalledModel, LinkMode, LogEvent, ManagedVenv, OllamaModelItem, Recipe, ResolveResult,
    ResolvedModelItem, RunningProcessInfo, SearchResponse, SecretMode, Settings, SmokeTestResult, TargetLinkRecord,
    WhoamiResult,
};
use chrono::Utc;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use tokio::process::Child;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct AppState {
    pub paths: AppPaths,
    pub db: Arc<Database>,
    pub cancel_tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
    pub logs: Arc<Mutex<Vec<LogEvent>>>,
    pub bridge_process: Arc<Mutex<Option<Child>>>,
}

impl AppState {
    fn emit_log(&self, app: &AppHandle, level: &str, msg: &str) {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: level.to_string(),
            message: redact_secrets(msg),
        };
        if let Ok(mut buf) = self.logs.lock() {
            buf.push(entry.clone());
            if buf.len() > 400 {
                let drain_n = buf.len() - 400;
                buf.drain(0..drain_n);
            }
        }
        let _ = app.emit("task://log", entry);
    }

    fn current_settings(&self) -> Result<Settings, String> {
        self.db
            .load_settings(&self.paths.default_library_dir, self.paths.portable_mode)
    }

    fn current_hf_token(&self, settings: &Settings) -> Option<String> {
        settings
            .hf_token_encrypted
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|s| decrypt_secret(s).ok())
            .filter(|s| !s.is_empty())
    }

    fn current_civitai_token(&self, settings: &Settings) -> Option<String> {
        settings
            .civitai_token_encrypted
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|s| decrypt_secret(s).ok())
            .filter(|s| !s.is_empty())
    }
}

fn select_token_for_url<'a>(
    url: &str,
    hf_endpoint: &str,
    hf_token: Option<&'a str>,
    civitai_token: Option<&'a str>,
) -> Option<&'a str> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("civitai.com") {
        civitai_token
    } else if lower.contains("huggingface.co")
        || lower.contains("hf.co")
        || (!hf_endpoint.is_empty() && lower.starts_with(&hf_endpoint.to_ascii_lowercase()))
    {
        hf_token
    } else {
        None
    }
}

#[tauri::command]
fn get_app_paths(state: State<'_, AppState>) -> AppPaths {
    state.paths.clone()
}

#[tauri::command]
fn get_hardware_profile() -> HardwareProfile {
    detect_hardware()
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    let mut s = state.current_settings()?;
    s.hf_token_encrypted = None;
    s.civitai_token_encrypted = None;
    Ok(s)
}

#[tauri::command]
fn save_settings(
    state: State<'_, AppState>,
    library_dir: String,
    link_mode: LinkMode,
    max_concurrent_downloads: usize,
    proxy_url: String,
    hf_endpoint: String,
    hf_token_mode: SecretMode,
    custom_comfyui_paths: Vec<String>,
    custom_lmstudio_paths: Vec<String>,
    ollama_endpoint: String,
) -> Result<Settings, String> {
    let mut s = state.current_settings()?;
    s.library_dir = if library_dir.trim().is_empty() {
        state.paths.default_library_dir.clone()
    } else {
        library_dir.trim().to_string()
    };
    s.link_mode = link_mode;
    s.max_concurrent_downloads = max_concurrent_downloads.clamp(1, 6);
    s.proxy_url = proxy_url.trim().to_string();
    s.hf_endpoint = if hf_endpoint.trim().is_empty() {
        "https://huggingface.co".to_string()
    } else {
        hf_endpoint.trim().to_string()
    };
    s.hf_token_mode = hf_token_mode;
    s.custom_comfyui_paths = custom_comfyui_paths;
    s.custom_lmstudio_paths = custom_lmstudio_paths;
    s.ollama_endpoint = if ollama_endpoint.trim().is_empty() {
        "http://127.0.0.1:11434".to_string()
    } else {
        ollama_endpoint.trim().to_string()
    };
    let _ = std::fs::create_dir_all(&s.library_dir);
    state.db.save_settings(&s)?;
    s.hf_token_encrypted = None;
    s.civitai_token_encrypted = None;
    Ok(s)
}

#[tauri::command]
async fn set_and_verify_hf_token(
    state: State<'_, AppState>,
    app: AppHandle,
    token: String,
    mode: SecretMode,
) -> Result<WhoamiResult, String> {
    let mut s = state.current_settings()?;
    let trimmed = token.trim();
    if trimmed.is_empty() {
        s.hf_token_encrypted = None;
        s.has_hf_token = false;
        state.db.save_settings(&s)?;
        state.emit_log(&app, "info", "Cleared Hugging Face token.");
        return Ok(WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some("Token cleared.".to_string()),
        });
    }

    let client = build_http_client(&s.proxy_url)?;
    let check = verify_hf_token(&client, &s.hf_endpoint, trimmed).await;
    let encrypted = encrypt_secret(trimmed, mode)?;
    s.hf_token_encrypted = Some(encrypted);
    s.hf_token_mode = mode;
    s.has_hf_token = true;
    state.db.save_settings(&s)?;

    if check.valid {
        state.emit_log(
            &app,
            "info",
            &format!("Verified HF token for user '{}'.", check.username.clone().unwrap_or_default()),
        );
    } else {
        state.emit_log(&app, "warn", "Saved HF token, though verification returned non-200.");
    }
    Ok(check)
}

#[tauri::command]
async fn set_and_verify_civitai_token(
    state: State<'_, AppState>,
    app: AppHandle,
    token: String,
    mode: SecretMode,
) -> Result<WhoamiResult, String> {
    let mut s = state.current_settings()?;
    let trimmed = token.trim();
    if trimmed.is_empty() {
        s.civitai_token_encrypted = None;
        s.has_civitai_token = false;
        state.db.save_settings(&s)?;
        state.emit_log(&app, "info", "Cleared Civitai API key.");
        return Ok(WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some("Civitai key cleared.".to_string()),
        });
    }

    let client = build_http_client(&s.proxy_url)?;
    let check = crate::resolver::civitai::verify_civitai_token(&client, trimmed).await;
    let encrypted = encrypt_secret(trimmed, mode)?;
    s.civitai_token_encrypted = Some(encrypted);
    s.hf_token_mode = mode;
    s.has_civitai_token = true;
    state.db.save_settings(&s)?;

    if check.valid {
        state.emit_log(
            &app,
            "info",
            &format!("Verified Civitai key for '{}'.", check.username.clone().unwrap_or_default()),
        );
    } else {
        state.emit_log(&app, "warn", "Saved Civitai key, though verification returned non-200.");
    }
    Ok(check)
}

#[tauri::command]
async fn verify_saved_hf_token(state: State<'_, AppState>) -> Result<WhoamiResult, String> {
    let s = state.current_settings()?;
    let Some(tok) = state.current_hf_token(&s) else {
        return Ok(WhoamiResult {
            valid: false,
            username: None,
            full_name: None,
            email_hint: None,
            error: Some("No Hugging Face token saved yet.".to_string()),
        });
    };
    let client = build_http_client(&s.proxy_url)?;
    Ok(verify_hf_token(&client, &s.hf_endpoint, &tok).await)
}

#[tauri::command]
fn get_recipes(state: State<'_, AppState>) -> Vec<Recipe> {
    let override_path = Path::new(&state.paths.data_dir).join("recipes.json");
    load_recipes(Some(&override_path))
}

#[tauri::command]
async fn detect_targets(state: State<'_, AppState>) -> Result<Vec<DetectedTarget>, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let mut targets = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
    if let Some(ol) = ollama::detect_ollama(&s.ollama_endpoint).await {
        targets.push(ol);
    }
    if let Some(lm) = lmstudio::detect_lmstudio(&s.custom_lmstudio_paths) {
        targets.push(lm);
    }
    Ok(targets)
}

#[tauri::command]
async fn search_models_cmd(
    state: State<'_, AppState>,
    app: AppHandle,
    query: String,
    source_filter: String,
    type_filter: String,
    tag_filter: String,
    base_model_filter: String,
    sort: String,
    limit: Option<usize>,
) -> Result<SearchResponse, String> {
    let s = state.current_settings()?;
    let tok = state.current_hf_token(&s);
    let civ_tok = state.current_civitai_token(&s);
    let params = crate::resolver::search::SearchParams {
        query: query.clone(),
        source_filter,
        type_filter,
        tag_filter,
        base_model_filter,
        sort,
        limit: limit.unwrap_or(18),
    };
    state.emit_log(&app, "info", &format!("Searching models for '{query}'..."));
    let res = crate::resolver::search::search_models(&params, &s, tok.as_deref(), civ_tok.as_deref()).await?;
    state.emit_log(
        &app,
        "info",
        &format!("Found {} results ({} HF, {} Civitai)", res.results.len(), res.hf_count, res.civitai_count),
    );
    Ok(res)
}

#[tauri::command]
async fn resolve_model_link(state: State<'_, AppState>, app: AppHandle, input: String) -> Result<ResolveResult, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let tok = state.current_hf_token(&s);
    let civ_tok = state.current_civitai_token(&s);
    state.emit_log(&app, "info", &format!("Resolving link: {input}"));
    let res = resolve_link(
        &input,
        &s,
        tok.as_deref(),
        civ_tok.as_deref(),
        &hw,
        Path::new(&state.paths.data_dir),
    )
    .await?;
    state.emit_log(&app, "info", &format!("Resolved '{}' ({} items)", res.title, res.items.len()));
    Ok(res)
}

#[tauri::command]
async fn get_companion_suggestions(
    state: State<'_, AppState>,
    item: ResolvedModelItem,
    selected_paths: Vec<String>,
    target_app: String,
) -> Result<Vec<CompanionSuggestion>, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let comfy_targets = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
    let override_path = Path::new(&state.paths.data_dir).join("companions.json");
    Ok(crate::resolver::companions::suggest_companions_for_model(
        &item,
        &selected_paths,
        &target_app,
        comfy_targets.first(),
        &hw,
        &s,
        Some(&override_path),
    ))
}

#[tauri::command]
async fn build_install_plan_for_model(
    state: State<'_, AppState>,
    item: ResolvedModelItem,
    selected_paths: Vec<String>,
    target_app: String,
    lora_subfolder: Option<String>,
) -> Result<InstallPlan, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let comfy_targets = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
    let comfy = comfy_targets.first();
    let lm = lmstudio::detect_lmstudio(&s.custom_lmstudio_paths);
    let override_path = Path::new(&state.paths.data_dir).join("companions.json");
    Ok(build_plan_from_model(
        &item,
        &selected_paths,
        &target_app,
        comfy,
        lm.as_ref(),
        lora_subfolder.as_deref(),
        &s,
        &hw,
        Some(&override_path),
    ))
}

#[tauri::command]
async fn build_install_plan_for_recipe(
    state: State<'_, AppState>,
    recipe_id: String,
) -> Result<InstallPlan, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let tok = state.current_hf_token(&s);
    let override_path = Path::new(&state.paths.data_dir).join("recipes.json");
    let recipes = load_recipes(Some(&override_path));
    let recipe = recipes
        .into_iter()
        .find(|r| r.id == recipe_id)
        .ok_or_else(|| format!("Recipe '{recipe_id}' not found"))?;
    let comfy_targets = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
    build_plan_from_recipe(&recipe, comfy_targets.first(), &s, tok.as_deref(), &hw).await
}

#[tauri::command]
async fn start_install_plan(
    state: State<'_, AppState>,
    app: AppHandle,
    plan: InstallPlan,
) -> Result<Vec<DownloadJob>, String> {
    let s = state.current_settings()?;
    let tok = state.current_hf_token(&s);
    let civ_tok = state.current_civitai_token(&s);
    let cache_dir_bg = state.paths.cache_dir.clone();
    let hf_endpoint_bg = s.hf_endpoint.clone();
    state.db.save_plan(&plan, "running")?;
    state.emit_log(&app, "info", &format!("Starting install plan: {}", plan.title));

    // Install missing ComfyUI custom nodes (HTTPS ZIP — no Git required)
    if plan.target_app == "comfyui" {
        for node in &plan.custom_nodes {
            if node.already_installed || node.dest_dir.is_empty() {
                continue;
            }
            let dest = Path::new(&node.dest_dir).to_path_buf();
            let cache = Path::new(&state.paths.cache_dir).to_path_buf();
            let bin = Path::new(&state.paths.bin_dir).to_path_buf();
            let proxy = s.proxy_url.clone();
            let node_name = node.name.clone();
            let archive_url = node.archive_url.clone();
            let install_reqs = node.install_requirements;
            let comfy_root = plan.target_path.clone();

            let app_c = app.clone();
            let logs = state.logs.clone();
            let emit = move |msg: &str| {
                let entry = LogEvent {
                    timestamp: Utc::now().format("%H:%M:%S").to_string(),
                    level: "info".to_string(),
                    message: redact_secrets(msg),
                };
                if let Ok(mut b) = logs.lock() {
                    b.push(entry.clone());
                }
                let _ = app_c.emit("task://log", entry);
            };
            emit(&format!("Installing custom node '{node_name}'..."));
            if let Err(e) = download_and_extract_github_zip(&archive_url, &dest, &cache, &proxy, emit).await {
                state.emit_log(&app, "error", &format!("Custom node '{node_name}' failed: {e}"));
            } else if install_reqs {
                let req_file = dest.join("requirements.txt");
                if req_file.exists() {
                    if let Some(root) = comfy_root {
                        let py = Path::new(&root).join("python_embeded").join("python.exe");
                        if py.exists() {
                            let app_c2 = app.clone();
                            let logs2 = state.logs.clone();
                            let _ = install_requirements_into_python(&bin, &py, &req_file, &proxy, move |m| {
                                let entry = LogEvent {
                                    timestamp: Utc::now().format("%H:%M:%S").to_string(),
                                    level: "info".to_string(),
                                    message: redact_secrets(m),
                                };
                                if let Ok(mut b) = logs2.lock() {
                                    b.push(entry.clone());
                                }
                                let _ = app_c2.emit("task://log", entry);
                            })
                            .await;
                        }
                    }
                }
            }
        }
    }

    // Create download jobs for non-skipped files
    let now = Utc::now().to_rfc3339();
    let mut created_jobs = Vec::new();
    for f in &plan.files {
        if f.skip_download {
            state.emit_log(&app, "info", &format!("Reused existing asset: {}", f.file_name));
            continue;
        }
        let job = DownloadJob {
            id: Uuid::new_v4().to_string(),
            plan_id: plan.id.clone(),
            file_name: f.file_name.clone(),
            repo_id: f.repo_id.clone(),
            url: f.download_url.clone(),
            canonical_dest: f.canonical_dest.clone(),
            link_dest: f.link_dest.clone(),
            link_mode: plan.link_mode,
            expected_size: f.size_bytes,
            expected_sha256: f.sha256.clone(),
            downloaded_bytes: 0,
            speed_bps: 0,
            status: "queued".to_string(),
            sha_status: "pending".to_string(),
            error: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        state.db.upsert_download_job(&job)?;
        created_jobs.push(job);
    }

    // Register model in Installed Library immediately so it appears while downloading/pending
    // and remains accessible even if some optional/unnecessary files fail or are skipped.
    let model_id = Uuid::new_v4().to_string();
    let total_bytes: u64 = plan.files.iter().map(|f| f.size_bytes).sum();
    let install_dir = common_model_root(&plan.files, &plan.repo_id, &s.library_dir);
    if !install_dir.is_empty() {
        let _ = std::fs::create_dir_all(&install_dir);
    }
    let initial_status = if created_jobs.is_empty() {
        "installed".to_string()
    } else {
        "downloading".to_string()
    };
    let initial_model = InstalledModel {
        id: model_id.clone(),
        source_url: plan.source_url.clone(),
        repo_id: plan.repo_id.clone(),
        revision: plan.revision.clone(),
        display_name: plan.title.clone(),
        task_type: plan.task_type.clone(),
        runtime: plan.target_app.clone(),
        variant: plan
            .files
            .first()
            .map(|f| f.format.clone())
            .unwrap_or_else(|| "file".to_string()),
        license: plan.license_url.clone(),
        install_dir: install_dir.clone(),
        total_bytes,
        sha256_verified: initial_status == "installed" && plan.files.iter().any(|f| f.sha256.is_some()),
        installed_at: now.clone(),
        base_model: plan.base_model.clone(),
        trigger_words: plan.trigger_words.clone(),
        status: initial_status,
        contents_summary: Vec::new(),
        content_items: Vec::new(),
        links: vec![],
    };
    let _ = state.db.upsert_installed_model(&initial_model);
    for f in &plan.files {
        if let Some(ref link_dst) = f.link_dest {
            let _ = state.db.add_target_link(&TargetLinkRecord {
                id: Uuid::new_v4().to_string(),
                model_id: model_id.clone(),
                target_app: plan.target_app.clone(),
                dest_path: link_dst.clone(),
                link_mode: format!("{:?}", plan.link_mode).to_ascii_lowercase(),
            });
        }
    }
    let _ = app.emit("library://updated", initial_model.clone());

    // Spawn bounded background download workers
    let db = state.db.clone();
    let cancels = state.cancel_tokens.clone();
    let logs = state.logs.clone();
    let app_bg = app.clone();
    let proxy_bg = s.proxy_url.clone();
    let sem = Arc::new(tokio::sync::Semaphore::new(s.max_concurrent_downloads.max(1)));
    let jobs_bg = created_jobs.clone();
    let plan_bg = plan.clone();

    tokio::spawn(async move {
        let mut handles = Vec::new();
        for mut job in jobs_bg {
            let token_cancel = CancellationToken::new();
            if let Ok(mut map) = cancels.lock() {
                map.insert(job.id.clone(), token_cancel.clone());
            }
            let permit_sem = sem.clone();
            let db_j = db.clone();
            let app_j = app_bg.clone();
            let logs_j = logs.clone();
            let tok_j = tok.clone();
            let civ_tok_j = civ_tok.clone();
            let hf_ep_j = hf_endpoint_bg.clone();
            let proxy_j = proxy_bg.clone();
            let cancels_j = cancels.clone();
            let plan_id_j = plan_bg.id.clone();

            handles.push(tokio::spawn(async move {
                let _permit = permit_sem.acquire().await.ok();
                let auth_tok = select_token_for_url(
                    &job.url,
                    &hf_ep_j,
                    tok_j.as_deref(),
                    civ_tok_j.as_deref(),
                );
                let res = execute_resumable_download(
                    &mut job,
                    &proxy_j,
                    auth_tok,
                    token_cancel,
                    |updated| {
                        let _ = db_j.upsert_download_job(updated);
                        let _ = app_j.emit("download://progress", updated.clone());
                    },
                )
                .await;

                if let Ok(mut map) = cancels_j.lock() {
                    map.remove(&job.id);
                }

                match res {
                    Ok(outcome) => {
                        let msg = format!(
                            "Completed {} ({}, link: {})",
                            job.file_name,
                            outcome.sha_status,
                            outcome.link_mode_used.as_deref().unwrap_or("library-only")
                        );
                        let entry = LogEvent {
                            timestamp: Utc::now().format("%H:%M:%S").to_string(),
                            level: "info".to_string(),
                            message: msg,
                        };
                        if let Ok(mut b) = logs_j.lock() { b.push(entry.clone()); }
                        let _ = app_j.emit("task://log", entry);
                        let _ = app_j.emit("download://progress", job.clone());
                        let _ = plan_id_j;
                        0u8
                    }
                    Err(e) if e == "PAUSED" => {
                        let _ = db_j.upsert_download_job(&job);
                        let _ = app_j.emit("download://progress", job.clone());
                        1u8
                    }
                    Err(e) => {
                        job.status = "failed".to_string();
                        job.speed_bps = 0;
                        job.error = Some(redact_secrets(&e));
                        job.updated_at = Utc::now().to_rfc3339();
                        let _ = db_j.upsert_download_job(&job);
                        let _ = app_j.emit("download://progress", job.clone());
                        let entry = LogEvent {
                            timestamp: Utc::now().format("%H:%M:%S").to_string(),
                            level: "error".to_string(),
                            message: format!("{}: {}", job.file_name, redact_secrets(&e)),
                        };
                        if let Ok(mut b) = logs_j.lock() { b.push(entry.clone()); }
                        let _ = app_j.emit("task://log", entry);
                        2u8
                    }
                }
            }));
        }

        let mut all_ok = true;
        let mut any_ok = false;
        let mut any_paused = false;
        for h in handles {
            match h.await {
                Ok(0) => {
                    any_ok = true;
                }
                Ok(1) => {
                    all_ok = false;
                    any_paused = true;
                }
                _ => {
                    all_ok = false;
                }
            }
        }

        if all_ok && !plan_bg.files.is_empty() {
            // Auto-import downloaded GGUF into Ollama via generated Modelfile when target is Ollama
            if plan_bg.target_app == "ollama" {
                if let Some(gguf_file) = plan_bg
                    .files
                    .iter()
                    .find(|f| f.file_name.to_ascii_lowercase().ends_with(".gguf"))
                {
                    let tag = plan_bg
                        .ollama_model_tag
                        .clone()
                        .unwrap_or_else(|| crate::paths::sanitize_id(&gguf_file.file_name.replace(".gguf", "")));
                    let entry = LogEvent {
                        timestamp: Utc::now().format("%H:%M:%S").to_string(),
                        level: "info".to_string(),
                        message: format!("Importing {} into Ollama as '{tag}'...", gguf_file.file_name),
                    };
                    if let Ok(mut b) = logs.lock() { b.push(entry.clone()); }
                    let _ = app_bg.emit("task://log", entry);

                    match ollama::import_gguf_to_ollama(
                        &tag,
                        &gguf_file.canonical_dest,
                        None,
                        Path::new(&cache_dir_bg),
                    )
                    .await
                    {
                        Ok(msg) => {
                            let ok_entry = LogEvent {
                                timestamp: Utc::now().format("%H:%M:%S").to_string(),
                                level: "info".to_string(),
                                message: msg,
                            };
                            if let Ok(mut b) = logs.lock() { b.push(ok_entry.clone()); }
                            let _ = app_bg.emit("task://log", ok_entry);
                        }
                        Err(e) => {
                            let err_entry = LogEvent {
                                timestamp: Utc::now().format("%H:%M:%S").to_string(),
                                level: "error".to_string(),
                                message: format!("Ollama auto-import failed: {e}"),
                            };
                            if let Ok(mut b) = logs.lock() { b.push(err_entry.clone()); }
                            let _ = app_bg.emit("task://log", err_entry);
                        }
                    }
                }
            }
        }

        let final_status = if all_ok {
            "installed"
        } else if any_ok {
            if any_paused { "pending" } else { "partial" }
        } else if any_paused {
            "pending"
        } else {
            "failed"
        };

        let mut updated_model = initial_model.clone();
        updated_model.status = final_status.to_string();
        updated_model.sha256_verified = all_ok && plan_bg.files.iter().any(|f| f.sha256.is_some());
        let _ = db.upsert_installed_model(&updated_model);
        let _ = db.save_plan(
            &plan_bg,
            if all_ok { "completed" } else { final_status },
        );
        let _ = app_bg.emit("library://updated", updated_model);
    });

    Ok(created_jobs)
}

fn common_model_root(files: &[crate::types::PlanFileItem], repo_id: &str, library_dir: &str) -> String {
    let preferred: Vec<&crate::types::PlanFileItem> = files
        .iter()
        .filter(|f| !repo_id.is_empty() && f.repo_id.eq_ignore_ascii_case(repo_id))
        .collect();
    let pool: Vec<&crate::types::PlanFileItem> = if preferred.is_empty() {
        files.iter().collect()
    } else {
        preferred
    };
    let mut common: Option<Vec<std::ffi::OsString>> = None;
    for f in &pool {
        if let Some(parent) = Path::new(&f.canonical_dest).parent() {
            let comps: Vec<std::ffi::OsString> = parent
                .components()
                .map(|c| c.as_os_str().to_os_string())
                .collect();
            common = Some(match common {
                None => comps,
                Some(prev) => prev
                    .into_iter()
                    .zip(comps.into_iter())
                    .take_while(|(a, b)| a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()))
                    .map(|(a, _)| a)
                    .collect(),
            });
        }
    }
    if let Some(parts) = common {
        if parts.len() >= 2 {
            let mut pb = std::path::PathBuf::new();
            for p in parts {
                pb.push(p);
            }
            return pb.to_string_lossy().to_string();
        }
    }
    let safe_repo = repo_id.replace('/', "__").replace('\\', "__");
    if !safe_repo.is_empty() && !library_dir.trim().is_empty() {
        Path::new(library_dir)
            .join(safe_repo)
            .to_string_lossy()
            .to_string()
    } else {
        files
            .first()
            .and_then(|f| Path::new(&f.canonical_dest).parent())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

#[tauri::command]
fn list_download_jobs(state: State<'_, AppState>) -> Result<Vec<DownloadJob>, String> {
    state.db.list_download_jobs()
}

#[tauri::command]
fn pause_download_job(state: State<'_, AppState>, app: AppHandle, job_id: String) -> Result<(), String> {
    if let Ok(map) = state.cancel_tokens.lock() {
        if let Some(tok) = map.get(&job_id) {
            tok.cancel();
        }
    }
    if let Ok(jobs) = state.db.list_download_jobs() {
        if let Some(mut job) = jobs.into_iter().find(|j| j.id == job_id) {
            job.status = "paused".to_string();
            job.error = None;
            job.speed_bps = 0;
            job.updated_at = Utc::now().to_rfc3339();
            let _ = state.db.upsert_download_job(&job);
            let _ = app.emit("download://progress", job);
        }
    }
    Ok(())
}

#[tauri::command]
async fn resume_download_job(
    state: State<'_, AppState>,
    app: AppHandle,
    job_id: String,
) -> Result<(), String> {
    let jobs = state.db.list_download_jobs()?;
    let Some(mut job) = jobs.into_iter().find(|j| j.id == job_id) else {
        return Err("Download job not found".to_string());
    };
    let s = state.current_settings()?;
    let tok = state.current_hf_token(&s);
    let civ_tok = state.current_civitai_token(&s);
    job.status = "downloading".to_string();
    job.error = None;
    job.updated_at = Utc::now().to_rfc3339();
    let _ = state.db.upsert_download_job(&job);
    let _ = app.emit("download://progress", job.clone());
    let cancel = CancellationToken::new();
    if let Ok(mut map) = state.cancel_tokens.lock() {
        map.insert(job.id.clone(), cancel.clone());
    }

    let db = state.db.clone();
    let app_c = app.clone();
    let cancels = state.cancel_tokens.clone();
    tokio::spawn(async move {
        let auth_tok = select_token_for_url(&job.url, &s.hf_endpoint, tok.as_deref(), civ_tok.as_deref());
        let res = execute_resumable_download(&mut job, &s.proxy_url, auth_tok, cancel, |u| {
            let _ = db.upsert_download_job(u);
            let _ = app_c.emit("download://progress", u.clone());
        })
        .await;
        if let Ok(mut map) = cancels.lock() {
            map.remove(&job.id);
        }
        if let Err(e) = res {
            if e != "PAUSED" {
                job.status = "failed".to_string();
                job.error = Some(redact_secrets(&e));
                let _ = db.upsert_download_job(&job);
                let _ = app_c.emit("download://progress", job.clone());
            }
        }
    });
    Ok(())
}

#[tauri::command]
fn clear_finished_downloads(state: State<'_, AppState>) -> Result<(), String> {
    state.db.clear_finished_downloads()
}

#[tauri::command]
async fn delete_download_jobs(
    state: State<'_, AppState>,
    app: AppHandle,
    job_ids: Vec<String>,
    remove_files: bool,
) -> Result<serde_json::Value, String> {
    if job_ids.is_empty() {
        return Ok(serde_json::json!({
            "deleted_jobs": 0,
            "removed_files": 0,
            "errors": []
        }));
    }

    // Cancel any active downloads matching the selected IDs first
    let mut cancelled_any = false;
    if let Ok(mut map) = state.cancel_tokens.lock() {
        for id in &job_ids {
            if let Some(tok) = map.remove(id) {
                tok.cancel();
                cancelled_any = true;
            }
        }
    }
    if cancelled_any {
        tokio::time::sleep(std::time::Duration::from_millis(160)).await;
    }

    let removed_jobs = state.db.delete_download_jobs(&job_ids)?;
    let lib_root = Path::new(&state.current_settings()?.library_dir).to_path_buf();
    let mut removed_files = 0usize;
    let mut errors = Vec::<String>::new();

    if remove_files {
        for job in &removed_jobs {
            // 1. Delete canonical file + .part temp file (only if it is a file)
            for candidate in [
                job.canonical_dest.clone(),
                format!("{}.part", job.canonical_dest),
            ] {
                #[cfg(windows)]
                let norm = candidate.replace('/', "\\");
                #[cfg(not(windows))]
                let norm = candidate.replace('\\', "/");
                let p = Path::new(&norm);
                if p.is_file() {
                    match std::fs::remove_file(p) {
                        Ok(_) => removed_files += 1,
                        Err(e) => errors.push(format!("{}: {e}", p.display())),
                    }
                }
            }

            // 2. Delete linked target file (hardlink/symlink/copy) if recorded
            if let Some(ref link_dst) = job.link_dest {
                #[cfg(windows)]
                let norm = link_dst.replace('/', "\\");
                #[cfg(not(windows))]
                let norm = link_dst.replace('\\', "/");
                let lp = Path::new(&norm);
                if lp.is_file() {
                    match std::fs::remove_file(lp) {
                        Ok(_) => removed_files += 1,
                        Err(e) => errors.push(format!("{}: {e}", lp.display())),
                    }
                }
            }

            // 3. Clean up empty parent directories inside library_dir safely
            #[cfg(windows)]
            let norm_canon = job.canonical_dest.replace('/', "\\");
            #[cfg(not(windows))]
            let norm_canon = job.canonical_dest.replace('\\', "/");
            let mut cur = Path::new(&norm_canon).parent().map(|p| p.to_path_buf());
            while let Some(dir) = cur {
                if !dir.starts_with(&lib_root) || dir == lib_root {
                    break;
                }
                if std::fs::remove_dir(&dir).is_ok() {
                    cur = dir.parent().map(|p| p.to_path_buf());
                } else {
                    break;
                }
            }
        }
    }

    let deleted_count = removed_jobs.len();
    state.emit_log(
        &app,
        "info",
        &if remove_files {
            format!("Deleted {deleted_count} task(s) and removed {removed_files} file(s).")
        } else {
            format!("Removed {deleted_count} task entry(s) (files kept on disk).")
        },
    );

    Ok(serde_json::json!({
        "deleted_jobs": deleted_count,
        "removed_files": removed_files,
        "errors": errors,
    }))
}

#[tauri::command]
fn list_installed_models(state: State<'_, AppState>) -> Result<Vec<InstalledModel>, String> {
    state.db.list_installed_models()
}

#[tauri::command]
fn delete_installed_model(
    state: State<'_, AppState>,
    model_id: String,
    remove_files: bool,
) -> Result<(), String> {
    if let Some(model) = state.db.delete_installed_model(&model_id)? {
        if remove_files {
            for link in &model.links {
                let p = Path::new(&link.dest_path);
                if p.exists() {
                    let _ = std::fs::remove_file(p);
                }
            }
            let dir = Path::new(&model.install_dir);
            if dir.exists() && dir.starts_with(Path::new(&state.current_settings()?.library_dir)) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn check_basic_requirements_cmd(state: State<'_, AppState>) -> Vec<prerequisites::PrerequisiteStatus> {
    let hw = detect_hardware();
    prerequisites::check_basic_requirements(Path::new(&state.paths.bin_dir), &hw)
}

#[tauri::command]
async fn install_basic_requirement_cmd(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> Result<String, String> {
    let s = state.current_settings()?;
    let logs = state.logs.clone();
    let app_c = app.clone();
    prerequisites::install_basic_requirement(
        &id,
        Path::new(&state.paths.bin_dir),
        Path::new(&state.paths.cache_dir),
        &s.proxy_url,
        move |m| {
            let entry = LogEvent {
                timestamp: Utc::now().format("%H:%M:%S").to_string(),
                level: "info".to_string(),
                message: redact_secrets(m),
            };
            if let Ok(mut b) = logs.lock() {
                b.push(entry.clone());
            }
            let _ = app_c.emit("task://log", entry);
        },
    )
    .await
}

#[tauri::command]
async fn check_tool_update_cmd(
    state: State<'_, AppState>,
    tool: String,
) -> Result<prerequisites::UpdateCheckResult, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let comfy_list = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
    let comfy_root = comfy_list.first().map(|t| Path::new(&t.root_path).to_path_buf());
    let ollama_target = ollama::detect_ollama(&s.ollama_endpoint).await;
    let ollama_ver = ollama_target.and_then(|t| t.version);

    prerequisites::check_tool_update(
        &tool,
        comfy_root.as_deref(),
        ollama_ver.as_deref(),
        Path::new(&state.paths.bin_dir),
        &s.proxy_url,
    )
    .await
}

#[tauri::command]
async fn update_tool_cmd(
    state: State<'_, AppState>,
    app: AppHandle,
    tool: String,
    target_dir: Option<String>,
) -> Result<String, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let logs = state.logs.clone();
    let app_c = app.clone();
    let emit = move |m: &str| {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: redact_secrets(m),
        };
        if let Ok(mut b) = logs.lock() {
            b.push(entry.clone());
        }
        let _ = app_c.emit("task://log", entry);
    };

    match tool.to_ascii_lowercase().as_str() {
        "comfyui" => {
            let root = if let Some(d) = target_dir.filter(|x| !x.trim().is_empty()) {
                Path::new(&d).to_path_buf()
            } else {
                let list = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
                list.first()
                    .map(|t| Path::new(&t.root_path).to_path_buf())
                    .ok_or_else(|| "ComfyUI directory not found.".to_string())?
            };
            crate::env_manager::install_comfyui_in_dir(
                Path::new(&state.paths.bin_dir),
                Path::new(&state.paths.cache_dir),
                &root,
                &hw,
                &s.proxy_url,
                emit,
            )
            .await?;
            Ok(format!("Updated ComfyUI at {}", root.display()))
        }
        "ollama" => {
            let exe = ollama::find_ollama_exe();
            let is_system_installer = exe
                .as_ref()
                .map(|p| p.to_string_lossy().to_ascii_lowercase().contains("\\programs\\ollama\\"))
                .unwrap_or(false);
            if is_system_installer && target_dir.as_deref().unwrap_or("").trim().is_empty() {
                let _ = open_external_url("https://ollama.com/download/windows".to_string());
                return Ok("Opened official Ollama Windows installer page (your existing Ollama is a system install).".to_string());
            }
            let dir = target_dir
                .filter(|x| !x.trim().is_empty())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| Path::new(&state.paths.bin_dir).join("Ollama"));
            let installed = crate::env_manager::install_ollama_portable_in_dir(
                Path::new(&state.paths.cache_dir),
                &dir,
                &hw,
                &s.proxy_url,
                emit,
            )
            .await?;
            Ok(format!("Updated Ollama portable at {}", installed.display()))
        }
        "diffusers" => {
            let uv_path = crate::env_manager::uv_exe_path(Path::new(&state.paths.bin_dir));
            if uv_path.exists() {
                let _ = std::fs::remove_file(&uv_path);
            }
            let new_uv = crate::env_manager::ensure_portable_uv(
                Path::new(&state.paths.bin_dir),
                &s.proxy_url,
                emit,
            )
            .await?;
            Ok(format!("Updated portable uv runtime at {}", new_uv.display()))
        }
        other => Err(format!("Update not supported for '{other}'")),
    }
}

#[tauri::command]
fn delete_tool_cmd(
    state: State<'_, AppState>,
    app: AppHandle,
    tool: String,
    remove_files: bool,
) -> Result<String, String> {
    let mut s = state.current_settings()?;
    let hw = detect_hardware();

    match tool.to_ascii_lowercase().as_str() {
        "comfyui" => {
            let list = comfyui::detect_comfyui_targets(&s.custom_comfyui_paths, &hw.drives);
            let target_path = list.first().map(|t| t.root_path.clone());
            s.custom_comfyui_paths.clear();
            state.db.save_settings(&s)?;
            if remove_files {
                if let Some(p) = target_path {
                    let path = Path::new(&p);
                    if path.exists() {
                        std::fs::remove_dir_all(path)
                            .map_err(|e| format!("Failed deleting ComfyUI folder {}: {e}", path.display()))?;
                    }
                    state.emit_log(&app, "info", &format!("Deleted ComfyUI folder: {p}"));
                    return Ok(format!("Deleted ComfyUI from {p}"));
                }
            }
            state.emit_log(&app, "info", "Unregistered ComfyUI path from ModelDock (files kept).");
            Ok("Removed ComfyUI from ModelDock list (files kept on disk).".to_string())
        }
        "ollama" => {
            let portable_dir = Path::new(&state.paths.bin_dir).join("Ollama");
            if remove_files && portable_dir.exists() {
                std::fs::remove_dir_all(&portable_dir)
                    .map_err(|e| format!("Failed removing portable Ollama: {e}"))?;
                state.emit_log(&app, "info", "Deleted portable Ollama folder.");
                return Ok("Deleted portable Ollama folder.".to_string());
            }
            if remove_files {
                #[cfg(windows)]
                {
                    let _ = std::process::Command::new("rundll32.exe")
                        .args(["url.dll,FileProtocolHandler", "ms-settings:appsfeatures"])
                        .spawn();
                }
                return Ok("Ollama is a Windows system install — opened Apps & Features so you can uninstall it safely.".to_string());
            }
            Ok("No portable Ollama entry removed.".to_string())
        }
        "diffusers" => {
            let venvs = state.db.list_managed_venvs()?;
            let count = venvs.len();
            prerequisites::remove_managed_venv_dirs(&venvs, remove_files)?;
            for v in &venvs {
                let _ = state.db.delete_managed_venv(&v.id);
            }
            state.emit_log(&app, "info", &format!("Removed {count} managed Diffusers venv(s) (remove_files={remove_files})."));
            Ok(if remove_files {
                format!("Deleted {count} managed Diffusers venv(s) from disk.")
            } else {
                format!("Unregistered {count} managed Diffusers venv(s) (files kept on disk).")
            })
        }
        other => Err(format!("Delete not supported for '{other}'")),
    }
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("Only http:// and https:// URLs can be opened externally.".to_string());
    }

    #[cfg(windows)]
    {
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .spawn()
            .map_err(|e| format!("Failed opening URL in browser: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed opening URL: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed opening URL: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
async fn install_tool_to_dir(
    state: State<'_, AppState>,
    app: AppHandle,
    tool: String,
    target_dir: String,
) -> Result<String, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let dir = Path::new(target_dir.trim()).to_path_buf();
    if target_dir.trim().is_empty() {
        return Err("Target directory cannot be empty.".to_string());
    }

    let logs = state.logs.clone();
    let app_c = app.clone();
    let emit = move |m: &str| {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: redact_secrets(m),
        };
        if let Ok(mut b) = logs.lock() {
            b.push(entry.clone());
        }
        let _ = app_c.emit("task://log", entry);
    };

    match tool.to_ascii_lowercase().as_str() {
        "comfyui" => {
            let installed_path = crate::env_manager::install_comfyui_in_dir(
                Path::new(&state.paths.bin_dir),
                Path::new(&state.paths.cache_dir),
                &dir,
                &hw,
                &s.proxy_url,
                emit,
            )
            .await?;
            let path_str = installed_path.to_string_lossy().to_string();
            let mut next = s;
            if !next.custom_comfyui_paths.iter().any(|p| p.eq_ignore_ascii_case(&path_str)) {
                next.custom_comfyui_paths.push(path_str.clone());
                state.db.save_settings(&next)?;
            }
            Ok(format!("ComfyUI installed at {path_str}"))
        }
        "ollama" => {
            let installed_path = crate::env_manager::install_ollama_portable_in_dir(
                Path::new(&state.paths.cache_dir),
                &dir,
                &hw,
                &s.proxy_url,
                emit,
            )
            .await?;
            Ok(format!("Ollama portable installed at {}", installed_path.display()))
        }
        "diffusers" => {
            let profile = format!("diffusers-{}", hw.recommended_torch_backend);
            let pkgs = vec![
                "https://github.com/huggingface/diffusers/archive/refs/heads/main.zip".to_string(),
                "transformers>=5.18.0".to_string(),
                "accelerate".to_string(),
                "safetensors".to_string(),
                "pillow".to_string(),
                "opencv-python-headless".to_string(),
                "fastapi".to_string(),
                "uvicorn".to_string(),
            ];
            let venv = create_isolated_venv(
                Path::new(&state.paths.bin_dir),
                &dir,
                &profile,
                "3.12",
                &pkgs,
                &hw,
                &s.proxy_url,
                emit,
            )
            .await?;
            state.db.upsert_managed_venv(&venv)?;
            Ok(format!("Diffusers venv installed at {}", venv.path))
        }
        "lmstudio" => {
            let mut next = s;
            let models_dir = dir.join("models");
            let _ = std::fs::create_dir_all(&models_dir);
            let ms = models_dir.to_string_lossy().to_string();
            if !next.custom_lmstudio_paths.iter().any(|p| p.eq_ignore_ascii_case(&ms)) {
                next.custom_lmstudio_paths.push(ms.clone());
                state.db.save_settings(&next)?;
            }
            let _ = open_external_url("https://lmstudio.ai/download".to_string());
            Ok(format!("Configured LM Studio folder ({ms}) and opened download page."))
        }
        "mcp" => {
            std::fs::create_dir_all(&dir).map_err(|e| format!("Failed creating dir: {e}"))?;
            let cfg = agent_bridge::build_mcp_config_snippet(&state.paths.exe_path);
            let out_file = dir.join("modeldock-mcp.json");
            std::fs::write(&out_file, cfg).map_err(|e| format!("Failed writing MCP config: {e}"))?;
            Ok(format!("Exported MCP config to {}", out_file.display()))
        }
        other => Err(format!("Unsupported tool installer: {other}")),
    }
}

#[tauri::command]
fn open_local_folder(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Folder path is empty.".to_string());
    }
    #[cfg(windows)]
    let normalized = trimmed.replace('/', "\\");
    #[cfg(not(windows))]
    let normalized = trimmed.replace('\\', "/");

    let mut target = std::path::PathBuf::from(&normalized);
    if target.is_file() {
        if let Some(parent) = target.parent() {
            target = parent.to_path_buf();
        }
    }
    // If leaf folder was moved/removed, walk up one level to nearest existing directory
    if !target.exists() {
        if let Some(parent) = target.parent().filter(|p| p.exists()) {
            target = parent.to_path_buf();
        } else {
            return Err(format!("Folder does not exist: {}", target.display()));
        }
    }

    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("Failed opening Explorer for {}: {e}", target.display()))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("Failed opening Finder: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("Failed opening folder: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
fn get_logs(state: State<'_, AppState>) -> Vec<LogEvent> {
    state.logs.lock().map(|l| l.clone()).unwrap_or_default()
}

#[tauri::command]
async fn install_comfyui_manager_cmd(
    state: State<'_, AppState>,
    app: AppHandle,
    root_path: String,
) -> Result<String, String> {
    let trimmed = root_path.trim();
    if trimmed.is_empty() {
        return Err("ComfyUI path cannot be empty.".to_string());
    }
    let s = state.current_settings()?;
    let root = Path::new(trimmed);
    let already_exists = comfyui::comfyui_manager_dir(root)
        .map(|d| d.exists())
        .unwrap_or(false);

    let logs = state.logs.clone();
    let app_c = app.clone();
    let emit = move |m: &str| {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: redact_secrets(m),
        };
        if let Ok(mut b) = logs.lock() {
            b.push(entry.clone());
        }
        let _ = app_c.emit("task://log", entry);
    };

    let dest = crate::env_manager::install_comfyui_manager(
        Path::new(&state.paths.bin_dir),
        Path::new(&state.paths.cache_dir),
        root,
        &s.proxy_url,
        emit,
    )
    .await?;

    let verb = if already_exists { "updated" } else { "installed" };
    Ok(format!(
        "ComfyUI-Manager {verb} at {}. Restart ComfyUI to load it.",
        dest.display()
    ))
}

#[tauri::command]
fn get_comfyui_manager_pip_setting(root_path: String) -> Result<serde_json::Value, String> {
    let trimmed = root_path.trim();
    if trimmed.is_empty() {
        return Err("ComfyUI path cannot be empty.".to_string());
    }
    let (enabled, config_path) = comfyui::read_manager_pip_install(Path::new(trimmed))?;
    Ok(serde_json::json!({
        "enabled": enabled,
        "config_path": config_path,
    }))
}

#[tauri::command]
fn set_comfyui_manager_pip_setting(
    state: State<'_, AppState>,
    app: AppHandle,
    root_path: String,
    enabled: bool,
) -> Result<serde_json::Value, String> {
    let trimmed = root_path.trim();
    if trimmed.is_empty() {
        return Err("ComfyUI path cannot be empty.".to_string());
    }
    let (val, config_path) = comfyui::write_manager_pip_install(Path::new(trimmed), enabled)?;
    state.emit_log(
        &app,
        "info",
        &format!(
            "Set ComfyUI-Manager allow_pip_install = {} in {config_path}. Restart ComfyUI to apply.",
            if val { "True" } else { "False" }
        ),
    );
    Ok(serde_json::json!({
        "enabled": val,
        "config_path": config_path,
    }))
}

#[tauri::command]
fn check_comfyui_running_processes(root_path: String) -> Result<Vec<RunningProcessInfo>, String> {
    let trimmed = root_path.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    Ok(comfyui::find_processes_using_path(Path::new(trimmed)))
}

#[tauri::command]
fn stop_processes_cmd(state: State<'_, AppState>, app: AppHandle, pids: Vec<u32>) -> Result<usize, String> {
    let count = comfyui::stop_processes(&pids)?;
    state.emit_log(&app, "info", &format!("Stopped {count} process(es) by user permission."));
    Ok(count)
}

#[tauri::command]
async fn upgrade_comfyui_pytorch_cmd(
    state: State<'_, AppState>,
    app: AppHandle,
    root_path: String,
) -> Result<String, String> {
    let trimmed = root_path.trim();
    if trimmed.is_empty() {
        return Err("ComfyUI path cannot be empty.".to_string());
    }
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let logs = state.logs.clone();
    let app_c = app.clone();
    let emit = move |m: &str| {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: redact_secrets(m),
        };
        if let Ok(mut b) = logs.lock() {
            b.push(entry.clone());
        }
        let _ = app_c.emit("task://log", entry);
    };

    crate::env_manager::upgrade_comfyui_pytorch(
        Path::new(&state.paths.bin_dir),
        Path::new(trimmed),
        &hw,
        &s.proxy_url,
        emit,
    )
    .await
}

#[tauri::command]
fn launch_comfyui_cmd(state: State<'_, AppState>, root_path: String, vram_flag: String) -> Result<String, String> {
    let _ = &state;
    comfyui::launch_comfyui(Path::new(&root_path), &vram_flag)
}

#[tauri::command]
async fn ollama_list_models(state: State<'_, AppState>) -> Result<Vec<OllamaModelItem>, String> {
    let s = state.current_settings()?;
    ollama::list_ollama_models(&s.ollama_endpoint).await
}

#[tauri::command]
async fn ollama_pull_model_cmd(state: State<'_, AppState>, app: AppHandle, model_tag: String) -> Result<(), String> {
    let s = state.current_settings()?;
    let logs = state.logs.clone();
    let app_c = app.clone();
    ollama::pull_ollama_model(&s.ollama_endpoint, &model_tag, move |msg| {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: msg.to_string(),
        };
        if let Ok(mut b) = logs.lock() { b.push(entry.clone()); }
        let _ = app_c.emit("task://log", entry);
    })
    .await
}

#[tauri::command]
async fn ollama_import_gguf_cmd(
    state: State<'_, AppState>,
    model_tag: String,
    gguf_path: String,
    system_prompt: Option<String>,
) -> Result<String, String> {
    ollama::import_gguf_to_ollama(
        &model_tag,
        &gguf_path,
        system_prompt.as_deref(),
        Path::new(&state.paths.cache_dir),
    )
    .await
}

#[tauri::command]
async fn ollama_smoke_test(
    state: State<'_, AppState>,
    model: String,
    prompt: String,
) -> Result<SmokeTestResult, String> {
    let s = state.current_settings()?;
    ollama::smoke_test_ollama(&s.ollama_endpoint, &model, &prompt).await
}

#[tauri::command]
fn check_uv_status(state: State<'_, AppState>) -> serde_json::Value {
    let bin = Path::new(&state.paths.bin_dir);
    serde_json::json!({
        "installed": is_uv_available(bin),
        "path": crate::env_manager::uv_exe_path(bin).to_string_lossy().to_string(),
    })
}

#[tauri::command]
async fn bootstrap_diffusers_runtime(
    state: State<'_, AppState>,
    app: AppHandle,
    profile_name: String,
    packages: Vec<String>,
) -> Result<ManagedVenv, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let logs = state.logs.clone();
    let app_c = app.clone();
    let venv = create_isolated_venv(
        Path::new(&state.paths.bin_dir),
        Path::new(&state.paths.venvs_dir),
        &profile_name,
        "3.12",
        &packages,
        &hw,
        &s.proxy_url,
        move |m| {
            let entry = LogEvent {
                timestamp: Utc::now().format("%H:%M:%S").to_string(),
                level: "info".to_string(),
                message: redact_secrets(m),
            };
            if let Ok(mut b) = logs.lock() { b.push(entry.clone()); }
            let _ = app_c.emit("task://log", entry);
        },
    )
    .await?;
    state.db.upsert_managed_venv(&venv)?;
    Ok(venv)
}

#[tauri::command]
async fn bootstrap_uv_only(state: State<'_, AppState>, app: AppHandle) -> Result<String, String> {
    let s = state.current_settings()?;
    let logs = state.logs.clone();
    let app_c = app.clone();
    let p = ensure_portable_uv(Path::new(&state.paths.bin_dir), &s.proxy_url, move |m| {
        let entry = LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: redact_secrets(m),
        };
        if let Ok(mut b) = logs.lock() { b.push(entry.clone()); }
        let _ = app_c.emit("task://log", entry);
    })
    .await?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
fn list_managed_venvs(state: State<'_, AppState>) -> Result<Vec<ManagedVenv>, String> {
    state.db.list_managed_venvs()
}

#[tauri::command]
async fn start_diffusers_bridge(
    state: State<'_, AppState>,
    app: AppHandle,
    venv_path: String,
    model_path: String,
    pipeline: String,
    port: u16,
) -> Result<String, String> {
    let script = diffusers_runner::ensure_bridge_script(Path::new(&state.paths.data_dir))?;
    let py = Path::new(&venv_path).join("Scripts").join("python.exe");
    if !py.exists() {
        return Err(format!("Python not found in venv: {}", py.display()));
    }
    let mut cmd = tokio::process::Command::new(&py);
    cmd.arg(&script)
        .arg("--model")
        .arg(&model_path)
        .arg("--pipeline")
        .arg(&pipeline)
        .arg("--port")
        .arg(port.to_string());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed starting diffusers bridge: {e}"))?;
    if let Ok(mut slot) = state.bridge_process.lock() {
        if let Some(mut old) = slot.take() {
            let _ = old.start_kill();
        }
        *slot = Some(child);
    }
    state.emit_log(&app, "info", &format!("Started Diffusers bridge on http://127.0.0.1:{port}"));
    Ok(format!("http://127.0.0.1:{port}"))
}

#[tauri::command]
fn stop_diffusers_bridge(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut slot) = state.bridge_process.lock() {
        if let Some(mut child) = slot.take() {
            let _ = child.start_kill();
        }
    }
    Ok(())
}

#[tauri::command]
fn list_library_ggufs(state: State<'_, AppState>) -> Result<Vec<serde_json::Value>, String> {
    let s = state.current_settings()?;
    let root = Path::new(&s.library_dir);
    let mut out = Vec::new();
    fn walk(dir: &Path, acc: &mut Vec<serde_json::Value>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, acc);
                } else if p.extension().and_then(|x| x.to_str()).map(|x| x.eq_ignore_ascii_case("gguf")).unwrap_or(false) {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    let name = e.file_name().to_string_lossy().to_string();
                    acc.push(serde_json::json!({
                        "name": name,
                        "path": p.to_string_lossy().to_string(),
                        "size_bytes": size,
                    }));
                }
            }
        }
    }
    if root.exists() {
        walk(root, &mut out);
    }
    Ok(out)
}

#[tauri::command]
fn link_file_to_lmstudio(
    state: State<'_, AppState>,
    source_path: String,
    author: String,
    repo_name: String,
) -> Result<String, String> {
    let s = state.current_settings()?;
    let lm = lmstudio::detect_lmstudio(&s.custom_lmstudio_paths)
        .ok_or_else(|| "LM Studio models folder not configured. Set it first in Apps & Agents -> LM Studio.".to_string())?;
    let (dest, mode) = lmstudio::link_gguf_to_lmstudio(
        Path::new(&lm.root_path),
        Path::new(&source_path),
        &author,
        &repo_name,
        s.link_mode,
    )?;
    Ok(format!("Linked via {mode} -> {dest}"))
}

#[tauri::command]
fn get_agent_bridge_configs(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let s = state.current_settings()?;
    let models = state.db.list_installed_models()?;
    Ok(serde_json::json!({
        "mcp_config": agent_bridge::build_mcp_config_snippet(&state.paths.exe_path),
        "openai_python": agent_bridge::build_openai_python_snippet(&s.ollama_endpoint, "gemma4:12b"),
        "diffusers_curl": agent_bridge::build_diffusers_curl_snippet(7865),
        "manifest": agent_bridge::build_registry_manifest(&models, &s.ollama_endpoint, &state.paths.exe_path),
    }))
}

#[tauri::command]
fn export_diagnostics(state: State<'_, AppState>) -> Result<String, String> {
    let s = state.current_settings()?;
    let hw = detect_hardware();
    let logs = state.logs.lock().map(|l| l.clone()).unwrap_or_default();
    let bundle = serde_json::json!({
        "timestamp": Utc::now().to_rfc3339(),
        "portable_mode": state.paths.portable_mode,
        "exe_dir": state.paths.exe_dir,
        "library_dir": s.library_dir,
        "has_hf_token": s.has_hf_token,
        "hf_endpoint": s.hf_endpoint,
        "hardware": hw,
        "recent_logs": logs,
    });
    let file_name = format!("diagnostics-{}.json", Utc::now().format("%Y%m%d-%H%M%S"));
    let out_path = Path::new(&state.paths.logs_dir).join(file_name);
    let text = redact_secrets(&serde_json::to_string_pretty(&bundle).unwrap_or_default());
    std::fs::write(&out_path, text).map_err(|e| format!("Failed writing diagnostics: {e}"))?;
    Ok(out_path.to_string_lossy().to_string())
}

pub fn run_gui() {
    let paths = match resolve_app_paths() {
        Ok(p) => p,
        Err(e) => {
            show_native_error("ModelDock Startup Error", &e);
            return;
        }
    };
    let db = match Database::open(Path::new(&paths.db_path)) {
        Ok(d) => Arc::new(d),
        Err(e) => {
            show_native_error("ModelDock Database Error", &e);
            return;
        }
    };

    let hw = detect_hardware();
    let initial_logs = vec![
        LogEvent {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            level: "info".to_string(),
            message: format!(
                "ModelDock started ({}) — GPU: {}, {:.1} GB VRAM",
                if paths.portable_mode { "Portable Mode" } else { "LocalAppData Fallback" },
                hw.gpus.first().map(|g| g.name.as_str()).unwrap_or("CPU Only"),
                hw.primary_vram_gb
            ),
        },
    ];

    let state = AppState {
        paths,
        db,
        cancel_tokens: Arc::new(Mutex::new(HashMap::new())),
        logs: Arc::new(Mutex::new(initial_logs)),
        bridge_process: Arc::new(Mutex::new(None)),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_app_paths,
            get_hardware_profile,
            get_settings,
            save_settings,
            set_and_verify_hf_token,
            set_and_verify_civitai_token,
            verify_saved_hf_token,
            get_recipes,
            detect_targets,
            resolve_model_link,
            search_models_cmd,
            get_companion_suggestions,
            build_install_plan_for_model,
            build_install_plan_for_recipe,
            start_install_plan,
            list_download_jobs,
            pause_download_job,
            resume_download_job,
            clear_finished_downloads,
            delete_download_jobs,
            list_installed_models,
            delete_installed_model,
            open_local_folder,
            open_external_url,
            install_tool_to_dir,
            check_basic_requirements_cmd,
            install_basic_requirement_cmd,
            check_tool_update_cmd,
            update_tool_cmd,
            delete_tool_cmd,
            get_logs,
            install_comfyui_manager_cmd,
            get_comfyui_manager_pip_setting,
            set_comfyui_manager_pip_setting,
            check_comfyui_running_processes,
            stop_processes_cmd,
            upgrade_comfyui_pytorch_cmd,
            launch_comfyui_cmd,
            ollama_list_models,
            ollama_pull_model_cmd,
            ollama_import_gguf_cmd,
            ollama_smoke_test,
            check_uv_status,
            bootstrap_uv_only,
            bootstrap_diffusers_runtime,
            list_managed_venvs,
            start_diffusers_bridge,
            stop_diffusers_bridge,
            get_agent_bridge_configs,
            list_library_ggufs,
            link_file_to_lmstudio,
            export_diagnostics,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                use tauri::Manager;
                let state = window.state::<AppState>();
                if let Ok(mut slot) = state.bridge_process.lock() {
                    if let Some(mut child) = slot.take() {
                        let _ = child.start_kill();
                    }
                };
            }
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| {
            show_native_error(
                "ModelDock Error",
                &format!("Failed to start window (ensure Microsoft Edge WebView2 Runtime is installed):\n\n{e}"),
            );
        });
}

#[cfg(windows)]
pub fn show_native_error(title: &str, message: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let t: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let m: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(m.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
pub fn show_native_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
}
