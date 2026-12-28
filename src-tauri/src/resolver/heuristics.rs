use crate::types::CustomNodeSpec;
use std::path::Path;

pub fn infer_comfy_subdir(rel_path: &str) -> Option<String> {
    let norm = rel_path.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    let file_name = Path::new(&norm)
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    for dir in [
        "diffusion_models",
        "text_encoders",
        "checkpoints",
        "loras",
        "vae",
        "clip_vision",
        "clip",
        "controlnet",
        "upscale_models",
        "audio_encoders",
        "embeddings",
        "unet",
    ] {
        if lower.starts_with(&format!("{dir}/")) {
            return Some(dir.to_string());
        }
    }

    if file_name.ends_with(".json") && lower.contains("workflow") {
        return Some("workflows".to_string());
    }
    if !(file_name.ends_with(".safetensors")
        || file_name.ends_with(".gguf")
        || file_name.ends_with(".ckpt")
        || file_name.ends_with(".pt")
        || file_name.ends_with(".pth")
        || file_name.ends_with(".bin")
        || file_name.ends_with(".onnx"))
    {
        return None;
    }

    if file_name.contains("vae") || file_name.contains("taesd") {
        Some("vae".to_string())
    } else if file_name.contains("lora") || file_name.contains("lycoris") {
        Some("loras".to_string())
    } else if file_name.contains("qwen3vl")
        || file_name.contains("t5xxl")
        || file_name.contains("umt5")
        || file_name.contains("t5")
        || file_name.contains("clip")
        || file_name.contains("text_encoder")
        || file_name.contains("text-encoder")
        || file_name.contains("siglip")
        || file_name.contains("llava")
    {
        if file_name.contains("vision") || file_name.contains("siglip") {
            Some("clip_vision".to_string())
        } else {
            Some("text_encoders".to_string())
        }
    } else if file_name.contains("controlnet") || file_name.contains("control_") {
        Some("controlnet".to_string())
    } else if file_name.contains("upscale") || file_name.contains("esrgan") || file_name.contains("4x") {
        Some("upscale_models".to_string())
    } else if file_name.ends_with(".gguf") {
        Some("diffusion_models".to_string())
    } else if lower.contains("diffusion") || lower.contains("dit") || lower.contains("ideogram") {
        Some("diffusion_models".to_string())
    } else {
        Some("checkpoints".to_string())
    }
}

pub fn infer_precision(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    for (pat, label) in [
        ("q2_k", "Q2_K"),
        ("q3_k_s", "Q3_K_S"),
        ("q3_k_m", "Q3_K_M"),
        ("q4_k_m", "Q4_K_M"),
        ("q4_k_s", "Q4_K_S"),
        ("q4_0", "Q4_0"),
        ("q5_k_m", "Q5_K_M"),
        ("q5_k_s", "Q5_K_S"),
        ("q6_k", "Q6_K"),
        ("q8_0", "Q8_0"),
        ("w4a8", "W4A8"),
        ("w6a8", "W6A8"),
        ("nf4", "NF4"),
        ("int8", "INT8"),
        ("fp8", "FP8"),
        ("bf16", "BF16"),
        ("fp16", "FP16"),
    ] {
        if lower.contains(pat) {
            return Some(label.to_string());
        }
    }
    None
}

pub fn infer_file_category(rel_path: &str) -> String {
    let lower = rel_path.to_ascii_lowercase();
    if lower.ends_with(".md") || lower.contains("license") || lower == ".gitattributes" {
        "docs".to_string()
    } else if lower.ends_with(".json") && lower.contains("workflow") {
        "workflow".to_string()
    } else if lower.ends_with(".gguf")
        || lower.ends_with(".safetensors")
        || lower.ends_with(".ckpt")
        || lower.ends_with(".onnx")
        || lower.ends_with(".pt")
        || lower.ends_with(".pth")
        || lower.ends_with(".bin")
    {
        "weights".to_string()
    } else {
        "config".to_string()
    }
}

pub fn infer_model_kind(
    repo_id: &str,
    pipeline_tag: &str,
    tags: &[String],
    file_names: &[String],
) -> String {
    let lower_repo = repo_id.to_ascii_lowercase();
    let lower_pipe = pipeline_tag.to_ascii_lowercase();
    let has_gguf = file_names.iter().any(|f| f.to_ascii_lowercase().ends_with(".gguf"));
    let is_diffusion_hint = lower_repo.contains("ideogram")
        || lower_repo.contains("flux")
        || lower_repo.contains("sdxl")
        || lower_repo.contains("sd3")
        || lower_repo.contains("wan2")
        || lower_repo.contains("wan-")
        || lower_repo.contains("ltx")
        || lower_pipe.contains("image")
        || lower_pipe.contains("video")
        || tags.iter().any(|t| {
            matches!(
                t.to_ascii_lowercase().as_str(),
                "text-to-image" | "image-to-image" | "image-editing" | "comfyui" | "text-to-video"
            )
        });
    let is_llm_hint = tags.iter().any(|t| {
        matches!(
            t.to_ascii_lowercase().as_str(),
            "text-generation" | "conversational" | "llama" | "qwen" | "mistral" | "deepseek" | "gemma" | "phi"
        )
    }) || lower_repo.contains("instruct")
        || lower_repo.contains("chat")
        || lower_repo.contains("llama")
        || lower_repo.contains("deepseek")
        || lower_repo.contains("qwen2")
        || lower_repo.contains("qwen3")
        || lower_repo.contains("gemma")
        || lower_repo.contains("mistral")
        || lower_repo.contains("coder");

    let has_lora_tag = tags.iter().any(|t| {
        matches!(t.to_ascii_lowercase().as_str(), "lora" | "peft" | "lycoris" | "dora" | "locon")
    }) || lower_repo.contains("-lora")
        || lower_repo.contains("_lora")
        || lower_repo.ends_with("lora")
        || (file_names.iter().any(|f| f.to_ascii_lowercase().contains("lora"))
            && !file_names.iter().any(|f| {
                let l = f.to_ascii_lowercase();
                l.starts_with("diffusion_models/") || l.starts_with("checkpoints/")
            }));

    let has_text_encoder_hint = lower_repo.contains("text_encoder")
        || lower_repo.contains("text-encoder")
        || lower_repo.contains("t5xxl")
        || lower_repo.contains("umt5")
        || lower_repo.contains("clip_l")
        || lower_repo.contains("clip_g")
        || lower_repo.contains("flux_text")
        || lower_repo.contains("flux-text")
        || tags.iter().any(|t| {
            matches!(t.to_ascii_lowercase().as_str(), "text-encoder" | "text_encoder" | "clip")
        });

    if has_lora_tag {
        "lora".to_string()
    } else if has_text_encoder_hint && !is_diffusion_hint_strict(&lower_repo) {
        "text_encoder".to_string()
    } else if has_gguf && is_llm_hint && !is_diffusion_hint {
        "gguf_llm".to_string()
    } else if has_gguf {
        "gguf_diffusion".to_string()
    } else if lower_pipe == "vae" || (lower_repo.contains("vae") && !is_diffusion_hint) {
        "vae".to_string()
    } else if lower_repo.contains("controlnet") {
        "controlnet".to_string()
    } else if is_diffusion_hint {
        "diffusion_model".to_string()
    } else if is_llm_hint {
        "llm".to_string()
    } else {
        "model".to_string()
    }
}

fn is_diffusion_hint_strict(lower_repo: &str) -> bool {
    (lower_repo.contains("ideogram") && !lower_repo.contains("prompt-enhancer"))
        || (lower_repo.contains("flux") && !lower_repo.contains("text_encoder") && !lower_repo.contains("text-encoder"))
        || lower_repo.contains("sdxl")
        || lower_repo.contains("sd3.5")
}

pub fn infer_runtime_hint(
    repo_id: &str,
    library_name: &str,
    tags: &[String],
    file_names: &[String],
) -> String {
    let lower_repo = repo_id.to_ascii_lowercase();
    let lower_lib = library_name.to_ascii_lowercase();
    let has_gguf = file_names.iter().any(|f| f.to_ascii_lowercase().ends_with(".gguf"));
    let has_comfy_tag = tags.iter().any(|t| t.eq_ignore_ascii_case("comfyui"))
        || lower_repo.contains("comfy");
    let kind = infer_model_kind(repo_id, "", tags, file_names);

    if kind == "lora" || kind == "text_encoder" || has_comfy_tag || lower_lib == "diffusion-single-file" {
        "comfyui".to_string()
    } else if kind == "gguf_llm" || (has_gguf && kind == "llm") {
        "ollama".to_string()
    } else if has_gguf {
        "comfyui".to_string()
    } else if lower_lib == "diffusers" || tags.iter().any(|t| t == "diffusers") {
        "diffusers".to_string()
    } else if file_names.iter().any(|f| f.to_ascii_lowercase().ends_with(".onnx")) {
        "onnx".to_string()
    } else if kind == "llm" {
        "ollama".to_string()
    } else {
        "library".to_string()
    }
}

pub fn infer_required_packages_and_nodes(
    repo_id: &str,
    library_name: &str,
    tags: &[String],
    file_names: &[String],
) -> (Vec<String>, Vec<CustomNodeSpec>) {
    let mut pkgs = Vec::new();
    let mut nodes = Vec::new();
    let lower_repo = repo_id.to_ascii_lowercase();
    let has_gguf = file_names.iter().any(|f| f.to_ascii_lowercase().ends_with(".gguf"));
    let needs_ideogram46_diffusers = tags
        .iter()
        .any(|t| t.eq_ignore_ascii_case("diffusers:Ideogram46Pipeline"));

    if has_gguf && (lower_repo.contains("ideogram") || lower_repo.contains("flux") || lower_repo.contains("sd")) {
        nodes.push(CustomNodeSpec {
            name: "ComfyUI-GGUF".to_string(),
            github_url: "https://github.com/molbal/ComfyUI-GGUF".to_string(),
            archive_url: "https://github.com/molbal/ComfyUI-GGUF/archive/refs/heads/main.zip".to_string(),
            install_requirements: true,
        });
    }

    if needs_ideogram46_diffusers {
        pkgs.extend([
            "https://github.com/huggingface/diffusers/archive/refs/heads/main.zip".to_string(),
            "transformers>=5.18.0".to_string(),
            "accelerate".to_string(),
            "safetensors".to_string(),
            "pillow".to_string(),
            "opencv-python-headless".to_string(),
            "fastapi".to_string(),
            "uvicorn".to_string(),
        ]);
    } else if library_name.eq_ignore_ascii_case("diffusers") {
        pkgs.extend([
            "diffusers".to_string(),
            "transformers".to_string(),
            "accelerate".to_string(),
            "safetensors".to_string(),
            "pillow".to_string(),
            "fastapi".to_string(),
            "uvicorn".to_string(),
        ]);
    }

    (pkgs, nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_comfy_subdirs_correctly() {
        assert_eq!(infer_comfy_subdir("diffusion_models/ideogram_4.6_int8_convrot.safetensors").as_deref(), Some("diffusion_models"));
        assert_eq!(infer_comfy_subdir("text_encoders/qwen3vl_8b_int8_convrot.safetensors").as_deref(), Some("text_encoders"));
        assert_eq!(infer_comfy_subdir("vae/flux2-vae.safetensors").as_deref(), Some("vae"));
        assert_eq!(infer_comfy_subdir("ideogram-4.6-dev-Q4_K_M.gguf").as_deref(), Some("diffusion_models"));
        assert_eq!(infer_comfy_subdir("Ideogram 4.6 dev (Workflow).json").as_deref(), Some("workflows"));
        assert_eq!(infer_comfy_subdir("README.md"), None);
    }

    #[test]
    fn detects_precision_hints() {
        assert_eq!(infer_precision("ideogram-4.6-dev-Q4_K_M.gguf").as_deref(), Some("Q4_K_M"));
        assert_eq!(infer_precision("ideogram_4.6_int8_convrot.safetensors").as_deref(), Some("INT8"));
        assert_eq!(infer_precision("Ideogram-4.6-dev-fp8").as_deref(), Some("FP8"));
    }
}
