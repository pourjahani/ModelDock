use crate::types::InstalledModel;
use serde_json::{json, Value};

pub fn build_mcp_config_snippet(exe_path: &str) -> String {
    let config = json!({
        "mcpServers": {
            "modeldock": {
                "command": exe_path,
                "args": ["--mcp"]
            }
        }
    });
    serde_json::to_string_pretty(&config).unwrap_or_default()
}

pub fn build_openai_python_snippet(ollama_endpoint: &str, model_name: &str) -> String {
    let base = format!("{}/v1", ollama_endpoint.trim().trim_end_matches('/'));
    format!(
        "from openai import OpenAI\n\nclient = OpenAI(base_url=\"{base}\", api_key=\"local\")\nresp = client.chat.completions.create(\n    model=\"{model_name}\",\n    messages=[{{\"role\": \"user\", \"content\": \"Hello from ModelDock\"}}],\n)\nprint(resp.choices[0].message.content)"
    )
}

pub fn build_diffusers_curl_snippet(port: u16) -> String {
    format!(
        "curl -X POST http://127.0.0.1:{port}/v1/images/generations ^\n  -H \"Content-Type: application/json\" ^\n  -d \"{{\\\"prompt\\\": \\\"A minimalist poster reading MODELDOCK\\\", \\\"size\\\": \\\"1024x1024\\\", \\\"num_inference_steps\\\": 12}}\""
    )
}

pub fn build_registry_manifest(models: &[InstalledModel], ollama_endpoint: &str, exe_path: &str) -> Value {
    json!({
        "generator": "ModelDock",
        "version": "0.1.0",
        "mcp_command": [exe_path, "--mcp"],
        "ollama_openai_base_url": format!("{}/v1", ollama_endpoint.trim().trim_end_matches('/')),
        "diffusers_bridge_base_url": "http://127.0.0.1:7865/v1",
        "installed_models": models,
    })
}
