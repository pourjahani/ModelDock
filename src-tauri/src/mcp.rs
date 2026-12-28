use crate::adapters::{comfyui, lmstudio, ollama};
use crate::db::Database;
use crate::hardware::detect_hardware;
use crate::paths::resolve_app_paths;
use crate::resolver::resolve_link;
use crate::security::decrypt_secret;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;

/// Runs a headless JSON-RPC 2.0 MCP server over stdin/stdout (`ModelDock.exe --mcp`).
pub fn run_mcp_stdio() -> Result<(), String> {
    let paths = resolve_app_paths()?;
    let db = Database::open(Path::new(&paths.db_path))?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Failed creating Tokio runtime: {e}"))?;

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));

        if method == "notifications/initialized" || id.is_none() {
            continue;
        }

        let response = handle_request(&rt, &db, &paths, method, &params);
        let payload = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(err) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": err } }),
        };

        writeln!(out, "{payload}").map_err(|e| format!("MCP write failed: {e}"))?;
        out.flush().ok();
    }

    Ok(())
}

pub fn handle_request(
    rt: &tokio::runtime::Runtime,
    db: &Database,
    paths: &crate::types::AppPaths,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "modeldock",
                "version": "0.1.0"
            }
        })),
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "get_hardware_profile",
                    "description": "Detect this PC's GPU, VRAM, RAM, drives, and recommended PyTorch/ComfyUI flags.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "list_installed_models",
                    "description": "List models managed by ModelDock in the local library.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "list_detected_apps",
                    "description": "Detect installed AI apps (ComfyUI, Ollama, LM Studio) on this PC.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "resolve_model_link",
                    "description": "Inspect a Hugging Face, Civitai, GitHub, Ollama, or direct model URL and check PC compatibility.",
                    "inputSchema": {
                        "type": "object",
                        "properties": { "url": { "type": "string" } },
                        "required": ["url"]
                    }
                },
                {
                    "name": "search_models",
                    "description": "Search Hugging Face and Civitai models, checkpoints, LoRAs, GGUFs, and VAEs by name, type, base model, and tags.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "query": { "type": "string" },
                            "source_filter": { "type": "string" },
                            "type_filter": { "type": "string" },
                            "tag_filter": { "type": "string" },
                            "base_model_filter": { "type": "string" },
                            "sort": { "type": "string" }
                        },
                        "required": ["query"]
                    }
                },
                {
                    "name": "ollama_generate",
                    "description": "Run a prompt against a locally installed Ollama model.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "model": { "type": "string" },
                            "prompt": { "type": "string" }
                        },
                        "required": ["model", "prompt"]
                    }
                }
            ]
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let settings = db.load_settings(&paths.default_library_dir, paths.portable_mode)?;

            let content_val = match name {
                "get_hardware_profile" => serde_json::to_value(detect_hardware()).map_err(|e| e.to_string())?,
                "list_installed_models" => serde_json::to_value(db.list_installed_models()?).map_err(|e| e.to_string())?,
                "list_detected_apps" => {
                    let hw = detect_hardware();
                    let mut targets = comfyui::detect_comfyui_targets(&settings.custom_comfyui_paths, &hw.drives);
                    if let Some(ol) = rt.block_on(ollama::detect_ollama(&settings.ollama_endpoint)) {
                        targets.push(ol);
                    }
                    if let Some(lm) = lmstudio::detect_lmstudio(&settings.custom_lmstudio_paths) {
                        targets.push(lm);
                    }
                    serde_json::to_value(targets).map_err(|e| e.to_string())?
                }
                "resolve_model_link" => {
                    let url = args.get("url").and_then(Value::as_str).ok_or("Missing 'url'")?;
                    let hw = detect_hardware();
                    let tok = settings
                        .hf_token_encrypted
                        .as_deref()
                        .and_then(|s| decrypt_secret(s).ok());
                    let civ_tok = settings
                        .civitai_token_encrypted
                        .as_deref()
                        .and_then(|s| decrypt_secret(s).ok());
                    let res = rt.block_on(resolve_link(
                        url,
                        &settings,
                        tok.as_deref(),
                        civ_tok.as_deref(),
                        &hw,
                        Path::new(&paths.data_dir),
                    ))?;
                    serde_json::to_value(res).map_err(|e| e.to_string())?
                }
                "search_models" => {
                    let query = args.get("query").and_then(Value::as_str).unwrap_or("").to_string();
                    let params = crate::resolver::search::SearchParams {
                        query,
                        source_filter: args.get("source_filter").and_then(Value::as_str).unwrap_or("all").to_string(),
                        type_filter: args.get("type_filter").and_then(Value::as_str).unwrap_or("all").to_string(),
                        tag_filter: args.get("tag_filter").and_then(Value::as_str).unwrap_or("").to_string(),
                        base_model_filter: args.get("base_model_filter").and_then(Value::as_str).unwrap_or("").to_string(),
                        sort: args.get("sort").and_then(Value::as_str).unwrap_or("downloads").to_string(),
                        limit: 12,
                    };
                    let tok = settings
                        .hf_token_encrypted
                        .as_deref()
                        .and_then(|s| decrypt_secret(s).ok());
                    let civ_tok = settings
                        .civitai_token_encrypted
                        .as_deref()
                        .and_then(|s| decrypt_secret(s).ok());
                    let res = rt.block_on(crate::resolver::search::search_models(
                        &params,
                        &settings,
                        tok.as_deref(),
                        civ_tok.as_deref(),
                    ))?;
                    serde_json::to_value(res).map_err(|e| e.to_string())?
                }
                "ollama_generate" => {
                    let model = args.get("model").and_then(Value::as_str).ok_or("Missing 'model'")?;
                    let prompt = args.get("prompt").and_then(Value::as_str).ok_or("Missing 'prompt'")?;
                    let res = rt.block_on(ollama::smoke_test_ollama(&settings.ollama_endpoint, model, prompt))?;
                    serde_json::to_value(res).map_err(|e| e.to_string())?
                }
                other => return Err(format!("Unknown MCP tool: {other}")),
            };

            Ok(json!({
                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&content_val).unwrap_or_default() }]
            }))
        }
        other => Err(format!("Unsupported MCP method: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_tools_list_work() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("test.db")).unwrap();
        let paths = crate::types::AppPaths {
            exe_path: "ModelDock.exe".into(),
            exe_dir: tmp.path().to_string_lossy().to_string(),
            data_dir: tmp.path().to_string_lossy().to_string(),
            db_path: tmp.path().join("test.db").to_string_lossy().to_string(),
            bin_dir: tmp.path().join("bin").to_string_lossy().to_string(),
            venvs_dir: tmp.path().join("venvs").to_string_lossy().to_string(),
            logs_dir: tmp.path().join("logs").to_string_lossy().to_string(),
            cache_dir: tmp.path().join("cache").to_string_lossy().to_string(),
            default_library_dir: tmp.path().join("models").to_string_lossy().to_string(),
            portable_mode: true,
            machine_id: "test".into(),
        };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let init = handle_request(&rt, &db, &paths, "initialize", &json!({})).unwrap();
        assert_eq!(init["serverInfo"]["name"], "modeldock");

        let tools = handle_request(&rt, &db, &paths, "tools/list", &json!({})).unwrap();
        let arr = tools["tools"].as_array().unwrap();
        assert!(arr.iter().any(|t| t["name"] == "get_hardware_profile"));
        assert!(arr.iter().any(|t| t["name"] == "list_installed_models"));
    }
}
