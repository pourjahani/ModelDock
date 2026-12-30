use crate::resolver::civitai::map_civitai_type;
use crate::resolver::heuristics::infer_model_kind;
use crate::resolver::huggingface::{build_http_client, normalize_hf_endpoint};
use crate::types::{SearchResponse, SearchResultItem, Settings};
use reqwest::Client;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct SearchParams {
    pub query: String,
    pub source_filter: String, // "all" | "huggingface" | "civitai"
    pub type_filter: String,   // "all" | "checkpoint" | "lora" | "safetensors" | "gguf" | "gguf_llm" | "gguf_diffusion" | "vae" | "controlnet" | "embedding" | "llm" | "workflow"
    pub tag_filter: String,    // comma-separated tags
    pub base_model_filter: String,
    pub sort: String,          // "downloads" | "likes" | "newest"
    pub limit: usize,
}

pub async fn search_models(
    params: &SearchParams,
    settings: &Settings,
    hf_token: Option<&str>,
    civitai_token: Option<&str>,
) -> Result<SearchResponse, String> {
    let client = build_http_client(&settings.proxy_url)?;
    let endpoint = normalize_hf_endpoint(&settings.hf_endpoint);
    let per_source = params.limit.clamp(6, 40);

    let want_hf = params.source_filter == "all" || params.source_filter == "huggingface";
    let want_civitai = (params.source_filter == "all" || params.source_filter == "civitai")
        && !matches!(params.type_filter.as_str(), "gguf_llm" | "llm" | "text_encoder");

    let hf_fut = async {
        if want_hf {
            search_huggingface(&client, &endpoint, params, hf_token, per_source).await
        } else {
            Ok(Vec::new())
        }
    };
    let civ_fut = async {
        if want_civitai {
            search_civitai(&client, params, civitai_token, per_source).await
        } else {
            Ok(Vec::new())
        }
    };

    let (hf_res, civ_res) = tokio::join!(hf_fut, civ_fut);

    let mut warnings = Vec::new();
    let hf_items = match hf_res {
        Ok(list) => list,
        Err(e) => {
            warnings.push(format!("Hugging Face search warning: {e}"));
            Vec::new()
        }
    };
    let civ_items = match civ_res {
        Ok(list) => list,
        Err(e) => {
            warnings.push(format!("Civitai search warning: {e}"));
            Vec::new()
        }
    };

    let hf_count = hf_items.len();
    let civitai_count = civ_items.len();

    let mut results = Vec::with_capacity(hf_count + civitai_count);
    results.extend(hf_items);
    results.extend(civ_items);

    // Final sort across both sources
    match params.sort.as_str() {
        "likes" => results.sort_by(|a, b| b.likes.cmp(&a.likes).then(b.downloads.cmp(&a.downloads))),
        "newest" => results.sort_by(|a, b| {
            b.updated_at
                .as_deref()
                .unwrap_or("")
                .cmp(a.updated_at.as_deref().unwrap_or(""))
        }),
        _ => results.sort_by(|a, b| b.downloads.cmp(&a.downloads)),
    }

    Ok(SearchResponse {
        query: params.query.clone(),
        source_filter: params.source_filter.clone(),
        type_filter: params.type_filter.clone(),
        tag_filter: Some(params.tag_filter.trim().to_string()).filter(|s| !s.is_empty()),
        base_model_filter: Some(params.base_model_filter.trim().to_string()).filter(|s| !s.is_empty() && s != "all"),
        results,
        hf_count,
        civitai_count,
        warnings,
    })
}

pub fn split_tags(raw: &str) -> Vec<String> {
    raw.split([',', ';'])
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

pub fn build_hf_search_url(endpoint: &str, params: &SearchParams, limit: usize) -> String {
    let mut url = reqwest::Url::parse(&format!("{endpoint}/api/models")).unwrap();
    {
        let mut qp = url.query_pairs_mut();
        let q = params.query.trim();
        if !q.is_empty() {
            qp.append_pair("search", q);
        } else if params.type_filter == "text_encoder" {
            qp.append_pair("search", "text_encoder");
        }

        let sort_key = match params.sort.as_str() {
            "likes" => "likes",
            "newest" => "lastModified",
            _ => "downloads",
        };
        qp.append_pair("sort", sort_key);
        qp.append_pair("direction", "-1");
        qp.append_pair("limit", &limit.to_string());

        match params.type_filter.as_str() {
            "safetensors" => {
                qp.append_pair("filter", "safetensors");
            }
            "gguf" | "gguf_diffusion" => {
                qp.append_pair("filter", "gguf");
            }
            "gguf_llm" => {
                qp.append_pair("filter", "gguf");
                qp.append_pair("pipeline_tag", "text-generation");
            }
            "lora" => {
                qp.append_pair("filter", "lora");
            }
            "vae" => {
                qp.append_pair("filter", "vae");
            }
            "text_encoder" => {
                // Combine loosely with search term (HF mixes `text-encoder` and `text_encoder` naming)
                if params.query.trim().is_empty() {
                    qp.append_pair("filter", "text-encoder");
                }
            }
            "controlnet" => {
                qp.append_pair("filter", "controlnet");
            }
            "embedding" => {
                qp.append_pair("filter", "textual-inversion");
            }
            "checkpoint" => {
                qp.append_pair("pipeline_tag", "text-to-image");
            }
            "llm" => {
                qp.append_pair("pipeline_tag", "text-generation");
            }
            _ => {}
        }

        for tag in split_tags(&params.tag_filter) {
            qp.append_pair("filter", &tag);
        }

        // Request lightweight metadata for approximate model sizes/ranges & sample preview images (zero extra API calls)
        for field in [
            "cardData",
            "gguf",
            "safetensors",
            "siblings",
            "tags",
            "downloads",
            "likes",
            "pipeline_tag",
            "lastModified",
            "gated",
        ] {
            qp.append_pair("expand[]", field);
        }
    }
    url.to_string()
}

pub fn build_civitai_search_url(params: &SearchParams, limit: usize) -> String {
    let mut url = reqwest::Url::parse("https://civitai.com/api/v1/models").unwrap();
    {
        let mut qp = url.query_pairs_mut();
        let q = params.query.trim();
        if !q.is_empty() {
            qp.append_pair("query", q);
        }
        qp.append_pair("limit", &limit.to_string());
        qp.append_pair("nsfw", "false");

        let sort_key = match params.sort.as_str() {
            "likes" => "Highest Rated",
            "newest" => "Newest",
            _ => "Most Downloaded",
        };
        qp.append_pair("sort", sort_key);

        match params.type_filter.as_str() {
            "checkpoint" => {
                qp.append_pair("types", "Checkpoint");
            }
            "lora" => {
                qp.append_pair("types", "LORA");
                qp.append_pair("types", "LoCon");
                qp.append_pair("types", "DoRA");
            }
            "vae" => {
                qp.append_pair("types", "VAE");
            }
            "controlnet" => {
                qp.append_pair("types", "Controlnet");
            }
            "embedding" => {
                qp.append_pair("types", "TextualInversion");
            }
            "workflow" => {
                qp.append_pair("types", "Workflows");
            }
            _ => {}
        }

        let tags = split_tags(&params.tag_filter);
        if let Some(first_tag) = tags.first() {
            qp.append_pair("tag", first_tag);
        }

        let bm = params.base_model_filter.trim();
        if !bm.is_empty() && !bm.eq_ignore_ascii_case("all") {
            qp.append_pair("baseModels", bm);
        }
    }
    url.to_string()
}

async fn search_huggingface(
    client: &Client,
    endpoint: &str,
    params: &SearchParams,
    token: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchResultItem>, String> {
    let url = build_hf_search_url(endpoint, params, limit);
    let mut req = client.get(&url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req.send().await.map_err(|e| format!("{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let arr: Vec<Value> = resp.json().await.map_err(|e| format!("{e}"))?;
    Ok(parse_hf_search_json(&arr, endpoint, params))
}

pub fn parse_hf_search_json(arr: &[Value], endpoint: &str, params: &SearchParams) -> Vec<SearchResultItem> {
    let bm_filter = params.base_model_filter.trim().to_ascii_lowercase();
    let use_bm = !bm_filter.is_empty() && bm_filter != "all";

    let mut out = Vec::new();
    for entry in arr {
        let Some(repo_id) = entry.get("id").and_then(Value::as_str) else {
            continue;
        };
        let tags: Vec<String> = entry
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        let pipeline_tag = entry
            .get("pipeline_tag")
            .and_then(Value::as_str)
            .unwrap_or("model")
            .to_string();
        let downloads = entry.get("downloads").and_then(Value::as_u64).unwrap_or(0);
        let likes = entry.get("likes").and_then(Value::as_u64).unwrap_or(0);
        let gated = match entry.get("gated") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => !s.is_empty() && !s.eq_ignore_ascii_case("false"),
            _ => false,
        };
        let updated_at = entry
            .get("lastModified")
            .or_else(|| entry.get("createdAt"))
            .and_then(Value::as_str)
            .map(String::from);

        let base_model = tags.iter().find_map(|t| {
            t.strip_prefix("base_model:")
                .filter(|r| !r.starts_with("quantized:") && !r.starts_with("adapter:") && !r.starts_with("finetune:"))
                .map(String::from)
        });

        let fake_files = if tags.iter().any(|t| t.eq_ignore_ascii_case("gguf")) || repo_id.to_ascii_lowercase().contains("gguf") {
            vec!["model.gguf".to_string()]
        } else {
            Vec::new()
        };
        let model_kind = infer_model_kind(repo_id, &pipeline_tag, &tags, &fake_files);

        // Refine client-side when user asked specifically for gguf_diffusion vs gguf_llm or lora
        if params.type_filter == "gguf_diffusion" && model_kind != "gguf_diffusion" {
            continue;
        }
        if params.type_filter == "gguf_llm" && model_kind != "gguf_llm" {
            continue;
        }
        if params.type_filter == "lora" && model_kind == "gguf_llm" {
            continue;
        }
        if params.type_filter == "safetensors" {
            let has_st = entry.get("safetensors").is_some()
                || tags.iter().any(|t| t.eq_ignore_ascii_case("safetensors"))
                || entry
                    .get("siblings")
                    .and_then(Value::as_array)
                    .map(|sibs| {
                        sibs.iter().any(|s| {
                            s.get("rfilename")
                                .and_then(Value::as_str)
                                .map(|n| n.to_ascii_lowercase().ends_with(".safetensors"))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);
            if !has_st {
                continue;
            }
        }
        if params.type_filter == "text_encoder" {
            let blob = format!("{} {} {}", repo_id, tags.join(" "), pipeline_tag).to_ascii_lowercase();
            let is_te = model_kind == "text_encoder"
                || blob.contains("text_encoder")
                || blob.contains("text-encoder")
                || blob.contains("t5xxl")
                || blob.contains("umt5")
                || blob.contains("clip_l")
                || blob.contains("clip_g")
                || blob.contains("qwen3vl");
            if !is_te {
                continue;
            }
        }

        if use_bm {
            let haystack = format!(
                "{} {} {}",
                repo_id,
                base_model.as_deref().unwrap_or(""),
                tags.join(" ")
            )
            .to_ascii_lowercase();
            let bm_short = bm_filter.split_whitespace().next().unwrap_or(&bm_filter);
            if !haystack.contains(bm_short) {
                continue;
            }
        }

        let visible_tags: Vec<String> = tags
            .iter()
            .filter(|t| !t.starts_with("region:") && !t.starts_with("dataset:") && !t.starts_with("base_model:"))
            .take(6)
            .cloned()
            .collect();

        let (size_hint_bytes, size_label) = estimate_hf_size(entry, repo_id, &tags);
        let image_urls = extract_hf_image_urls(entry, repo_id);

        let (author, name) = match repo_id.split_once('/') {
            Some((a, n)) => (a.to_string(), n.to_string()),
            None => ("huggingface".to_string(), repo_id.to_string()),
        };

        out.push(SearchResultItem {
            id: format!("hf:{repo_id}"),
            source: "huggingface".to_string(),
            title: name,
            subtitle: author,
            url: format!("{endpoint}/{repo_id}"),
            model_kind,
            task_tag: pipeline_tag,
            base_model,
            tags: visible_tags,
            downloads,
            likes,
            gated,
            size_hint_bytes,
            size_label,
            image_urls,
            updated_at,
        });
    }
    out
}

async fn search_civitai(
    client: &Client,
    params: &SearchParams,
    token: Option<&str>,
    limit: usize,
) -> Result<Vec<SearchResultItem>, String> {
    let url = build_civitai_search_url(params, limit);
    let mut req = client.get(&url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req.send().await.map_err(|e| format!("{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let data: Value = resp.json().await.map_err(|e| format!("{e}"))?;
    Ok(parse_civitai_search_json(&data, params))
}

pub fn parse_civitai_search_json(data: &Value, params: &SearchParams) -> Vec<SearchResultItem> {
    let extra_tags = split_tags(&params.tag_filter);
    let Some(items) = data.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for m in items {
        let model_id = m.get("id").and_then(Value::as_u64).unwrap_or(0);
        if model_id == 0 {
            continue;
        }
        let name = m.get("name").and_then(Value::as_str).unwrap_or("Model").to_string();
        let raw_type = m.get("type").and_then(Value::as_str).unwrap_or("Checkpoint");
        let (kind, task_tag, _) = map_civitai_type(raw_type);
        let creator = m
            .get("creator")
            .and_then(|c| c.get("username"))
            .and_then(Value::as_str)
            .unwrap_or("civitai")
            .to_string();
        let tags: Vec<String> = m
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();

        // Filter extra comma-separated tags locally when more than 1 tag was provided
        if extra_tags.len() > 1 {
            let tag_blob = format!("{} {}", name, tags.join(" ")).to_ascii_lowercase();
            if !extra_tags.iter().skip(1).all(|t| tag_blob.contains(t)) {
                continue;
            }
        }

        let downloads = m
            .get("stats")
            .and_then(|s| s.get("downloadCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let likes = m
            .get("stats")
            .and_then(|s| s.get("thumbsUpCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let availability = m.get("availability").and_then(Value::as_str).unwrap_or("Public");
        let gated = !availability.eq_ignore_ascii_case("Public");

        let base_model = m
            .get("modelVersions")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|v| v.get("baseModel"))
            .and_then(Value::as_str)
            .map(String::from)
            .or_else(|| {
                m.get("baseModels")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .map(String::from)
            });

        let all_versions = m.get("modelVersions").and_then(Value::as_array);

        if params.type_filter == "safetensors" {
            let has_st = all_versions
                .map(|vers| {
                    vers.iter().any(|v| {
                        v.get("files")
                            .and_then(Value::as_array)
                            .map(|files| {
                                files.iter().any(|f| {
                                    let fmt = f
                                        .get("metadata")
                                        .and_then(|md| md.get("format"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("");
                                    let fname = f.get("name").and_then(Value::as_str).unwrap_or("");
                                    fmt.eq_ignore_ascii_case("SafeTensor")
                                        || fname.to_ascii_lowercase().ends_with(".safetensors")
                                })
                            })
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            if !has_st {
                continue;
            }
        }

        let size_hint_bytes = all_versions
            .and_then(|vers| vers.first())
            .and_then(|v| v.get("files"))
            .and_then(Value::as_array)
            .and_then(|files| {
                files
                    .iter()
                    .find(|f| f.get("primary").and_then(Value::as_bool) == Some(true))
                    .or_else(|| files.first())
                    .and_then(|f| f.get("sizeKB"))
                    .and_then(Value::as_f64)
                    .map(|kb| (kb * 1024.0).round() as u64)
            });

        // Compute size range across ALL versions & non-training files when a model has multiple versions
        let size_label = all_versions.and_then(|vers| {
            let mut sizes = Vec::new();
            for v in vers {
                let Some(files) = v.get("files").and_then(Value::as_array) else {
                    continue;
                };
                for f in files {
                    let ftype = f.get("type").and_then(Value::as_str).unwrap_or("Model");
                    if ftype.eq_ignore_ascii_case("Training Data") || ftype.eq_ignore_ascii_case("Config") {
                        continue;
                    }
                    if let Some(kb) = f.get("sizeKB").and_then(Value::as_f64) {
                        let b = (kb * 1024.0).round() as u64;
                        if b > 100_000 {
                            sizes.push(b);
                        }
                    }
                }
            }
            if sizes.is_empty() {
                None
            } else {
                let min_b = *sizes.iter().min().unwrap();
                let max_b = *sizes.iter().max().unwrap();
                if max_b > min_b + (min_b / 10) && sizes.len() > 1 {
                    Some(format!("~{} – {}", fmt_approx_bytes(min_b), fmt_approx_bytes(max_b)))
                } else {
                    Some(format!("~{}", fmt_approx_bytes(size_hint_bytes.unwrap_or(max_b))))
                }
            }
        });

        let image_urls = extract_civitai_image_urls(m);

        let updated_at = m
            .get("modelVersions")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|v| v.get("publishedAt"))
            .and_then(Value::as_str)
            .map(String::from);

        out.push(SearchResultItem {
            id: format!("civitai:{model_id}"),
            source: "civitai".to_string(),
            title: name,
            subtitle: creator,
            url: format!("https://civitai.com/models/{model_id}"),
            model_kind: kind.to_string(),
            task_tag: task_tag.to_string(),
            base_model,
            tags: tags.into_iter().take(6).collect(),
            downloads,
            likes,
            gated,
            size_hint_bytes,
            size_label,
            image_urls,
            updated_at,
        });
    }
    out
}

fn fmt_approx_bytes(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1_073_741_824.0 {
        format!("{:.1} GB", b / 1_073_741_824.0)
    } else if b >= 1_048_576.0 {
        let mb = b / 1_048_576.0;
        if mb >= 100.0 {
            format!("{:.0} MB", mb)
        } else {
            format!("{:.1} MB", mb)
        }
    } else {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    }
}

fn is_image_url(u: &str) -> bool {
    let lower = u.split('?').next().unwrap_or(u).to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
}

fn extract_hf_image_urls(entry: &Value, repo_id: &str) -> Vec<String> {
    let mut urls = Vec::new();
    if let Some(cd) = entry.get("cardData") {
        if let Some(thumb) = cd.get("thumbnail").and_then(Value::as_str) {
            if thumb.starts_with("http") && is_image_url(thumb) {
                urls.push(thumb.to_string());
            }
        }
        if let Some(widgets) = cd.get("widget").and_then(Value::as_array) {
            for w in widgets {
                if let Some(u) = w
                    .get("output")
                    .and_then(|o| o.get("url"))
                    .and_then(Value::as_str)
                {
                    if u.starts_with("http") && is_image_url(u) && !urls.contains(&u.to_string()) {
                        urls.push(u.to_string());
                    }
                }
                if urls.len() >= 8 {
                    break;
                }
            }
        }
    }
    if urls.is_empty() && repo_id.contains('/') {
        urls.push(format!(
            "https://cdn-thumbnails.huggingface.co/social-thumbnails/models/{repo_id}.png"
        ));
    }
    urls
}

fn extract_civitai_image_urls(model: &Value) -> Vec<String> {
    let mut urls = Vec::new();
    let Some(versions) = model.get("modelVersions").and_then(Value::as_array) else {
        return urls;
    };
    for ver in versions.iter().take(2) {
        let Some(imgs) = ver.get("images").and_then(Value::as_array) else {
            continue;
        };
        for img in imgs {
            let is_img = img
                .get("type")
                .and_then(Value::as_str)
                .map(|t| t.eq_ignore_ascii_case("image"))
                .unwrap_or(true);
            let nsfw_lvl = img.get("nsfwLevel").and_then(Value::as_u64).unwrap_or(1);
            if !is_img || nsfw_lvl > 2 {
                continue;
            }
            if let Some(raw_url) = img.get("url").and_then(Value::as_str) {
                let thumb = raw_url.replace("/original=true/", "/width=450/");
                if thumb.starts_with("http") && !urls.contains(&thumb) {
                    urls.push(thumb);
                }
            }
            if urls.len() >= 8 {
                return urls;
            }
        }
        if !urls.is_empty() {
            return urls;
        }
    }
    urls
}

fn quant_bytes_per_param(filename: &str) -> Option<f64> {
    let lower = filename.to_ascii_lowercase();
    if lower.contains("iq1") {
        Some(0.24)
    } else if lower.contains("iq2") || lower.contains("q2_k") || lower.contains("q2_0") {
        Some(0.38)
    } else if lower.contains("iq3") || lower.contains("q3_k") || lower.contains("q3_0") {
        Some(0.49)
    } else if lower.contains("iq4") || lower.contains("q4_k_s") || lower.contains("q4_0") || lower.contains("nf4") || lower.contains("w4a8") {
        Some(0.60)
    } else if lower.contains("q4_k_m") || lower.contains("q4_k") || lower.contains("q4_1") {
        Some(0.66)
    } else if lower.contains("q5_k") || lower.contains("q5_0") {
        Some(0.76)
    } else if lower.contains("q6_k") || lower.contains("w6a8") {
        Some(0.86)
    } else if lower.contains("q8_0") || lower.contains("q8_k") {
        Some(1.08)
    } else if lower.contains("fp8") || lower.contains("int8") || lower.contains("f8_") {
        Some(1.05)
    } else if lower.contains("bf16") || lower.contains("fp16") || lower.contains("f16") {
        Some(2.05)
    } else if lower.contains("fp32") || lower.contains("f32") {
        Some(4.05)
    } else {
        None
    }
}

fn format_size_range_opt(min_b: u64, max_b: u64, est_suffix: bool) -> String {
    let suf = if est_suffix { " (est.)" } else { "" };
    if max_b > min_b + (min_b / 10) {
        format!("~{} – {}{suf}", fmt_approx_bytes(min_b), fmt_approx_bytes(max_b))
    } else {
        format!("~{}{suf}", fmt_approx_bytes(max_b))
    }
}

fn estimate_hf_size(entry: &Value, repo_id: &str, tags: &[String]) -> (Option<u64>, Option<String>) {
    let lower_repo = repo_id.to_ascii_lowercase();
    let base_bpp = if lower_repo.contains("nf4") || lower_repo.contains("q4") || tags.iter().any(|t| t == "4-bit") {
        0.60
    } else if lower_repo.contains("fp8") || lower_repo.contains("int8") || tags.iter().any(|t| t == "8-bit") {
        1.05
    } else if lower_repo.contains("gguf") {
        0.65
    } else {
        2.0
    };

    // Determine parameter count from HF metadata or repo name
    static PARAM_RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let param_count: Option<f64> = entry
        .get("gguf")
        .and_then(|g| g.get("total"))
        .and_then(Value::as_u64)
        .filter(|&p| p > 0)
        .map(|p| p as f64)
        .or_else(|| {
            entry
                .get("safetensors")
                .and_then(|s| s.get("total"))
                .and_then(Value::as_u64)
                .filter(|&p| p > 0)
                .map(|p| p as f64)
        })
        .or_else(|| {
            let re = PARAM_RE.get_or_init(|| regex::Regex::new(r"(?i)(?:^|[-_\s])(\d+(?:\.\d+)?)b(?:$|[-_\s])").unwrap());
            re.captures(repo_id).and_then(|cap| {
                cap[1].parse::<f64>().ok().filter(|&b| b > 0.1 && b <= 1000.0).map(|b| b * 1_000_000_000.0)
            })
        });

    let gguf_file_size = entry
        .get("gguf")
        .and_then(|g| g.get("totalFileSize"))
        .and_then(Value::as_u64)
        .filter(|&b| b > 0);

    // Inspect weight filenames in siblings to detect multiple quant/precision variants
    let mut weight_count = 0usize;
    let mut detected_bpps = Vec::new();
    if let Some(siblings) = entry.get("siblings").and_then(Value::as_array) {
        for s in siblings {
            let Some(rf) = s.get("rfilename").and_then(Value::as_str) else {
                continue;
            };
            let lr = rf.to_ascii_lowercase();
            let is_weight = lr.ends_with(".gguf") || lr.ends_with(".safetensors") || lr.ends_with(".bin") || lr.ends_with(".ckpt");
            if !is_weight || lr.contains("vae") || lr.contains("lora") || lr.contains("mmproj") {
                continue;
            }
            weight_count += 1;
            if let Some(bpp) = quant_bytes_per_param(&lr) {
                detected_bpps.push(bpp);
            }
        }
    }

    // 1. If we know parameter count AND multiple precision variants exist in siblings, show exact tier range!
    if let Some(params) = param_count {
        if detected_bpps.len() >= 2 {
            let min_bpp = detected_bpps.iter().copied().fold(f64::INFINITY, f64::min);
            let max_bpp = detected_bpps.iter().copied().fold(0.0_f64, f64::max);
            let mut min_b = (params * min_bpp).round() as u64;
            if let Some(g_sz) = gguf_file_size {
                if g_sz < min_b {
                    min_b = g_sz;
                }
            }
            let max_b = (params * max_bpp).round() as u64;
            return (Some(min_b), Some(format_size_range_opt(min_b, max_b, true)));
        }
    }

    // 2. Multi-file GGUF repo without detected quant names -> show realistic range from GGUF file/param count
    if let Some(g_sz) = gguf_file_size {
        if weight_count >= 2 {
            let est_max = param_count
                .map(|p| (p * 1.08).round() as u64)
                .unwrap_or_else(|| ((g_sz as f64) * 2.2).round() as u64)
                .max(g_sz);
            return (Some(g_sz), Some(format_size_range_opt(g_sz, est_max, true)));
        }
        return (Some(g_sz), Some(format!("~{}", fmt_approx_bytes(g_sz))));
    }

    // 3. Single or fallback parameter-count estimate
    if let Some(params) = param_count {
        if weight_count >= 2 && lower_repo.contains("gguf") {
            let min_b = (params * 0.40).round() as u64;
            let max_b = (params * 1.08).round() as u64;
            return (Some(min_b), Some(format_size_range_opt(min_b, max_b, true)));
        }
        let est = (params * base_bpp).round() as u64;
        return (Some(est), Some(format!("~{} (est.)", fmt_approx_bytes(est))));
    }

    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_hf_and_civitai_search_urls_with_filters_and_tags() {
        let params = SearchParams {
            query: "ideogram".into(),
            source_filter: "all".into(),
            type_filter: "gguf".into(),
            tag_filter: "comfyui, image-to-image".into(),
            base_model_filter: "Flux.1 D".into(),
            sort: "downloads".into(),
            limit: 12,
        };
        let hf_url = build_hf_search_url("https://huggingface.co", &params, 12);
        assert!(hf_url.contains("search=ideogram"));
        assert!(hf_url.contains("filter=gguf"));
        assert!(hf_url.contains("filter=comfyui"));
        assert!(hf_url.contains("filter=image-to-image"));

        let civ_params = SearchParams {
            type_filter: "lora".into(),
            ..params
        };
        let civ_url = build_civitai_search_url(&civ_params, 12);
        assert!(civ_url.contains("query=ideogram"));
        assert!(civ_url.contains("types=LORA"));
        assert!(civ_url.contains("tag=comfyui"));
        assert!(civ_url.contains("baseModels=Flux.1"));
    }

    #[test]
    fn parses_hf_search_results_and_infers_gguf_diffusion() {
        let sample = vec![serde_json::json!({
            "id": "Abiray/Ideogram-4.6-dev-GGUF",
            "likes": 80,
            "downloads": 87656,
            "pipeline_tag": "text-to-image",
            "tags": ["comfyui", "gguf", "ideogram", "base_model:ideogram-ai/Ideogram-4.6-dev", "region:us"]
        })];
        let params = SearchParams {
            query: "ideogram".into(),
            source_filter: "huggingface".into(),
            type_filter: "gguf_diffusion".into(),
            tag_filter: "".into(),
            base_model_filter: "".into(),
            sort: "downloads".into(),
            limit: 10,
        };
        let parsed = parse_hf_search_json(&sample, "https://huggingface.co", &params);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].model_kind, "gguf_diffusion");
        assert_eq!(parsed[0].base_model.as_deref(), Some("ideogram-ai/Ideogram-4.6-dev"));
        assert!(!parsed[0].tags.iter().any(|t| t.starts_with("region:")));
    }

    #[test]
    fn parses_civitai_search_results_with_extra_tag_filtering() {
        let sample = serde_json::json!({
            "items": [
                {
                    "id": 721852,
                    "name": "Movie Poster - CE",
                    "type": "LORA",
                    "availability": "Public",
                    "creator": { "username": "maker" },
                    "tags": ["poster", "style", "typography"],
                    "stats": { "downloadCount": 5000, "thumbsUpCount": 300 },
                    "modelVersions": [{
                        "baseModel": "Flux.1 D",
                        "publishedAt": "2026-10-01T00:00:00Z",
                        "files": [{ "primary": true, "sizeKB": 12288.0 }]
                    }]
                }
            ]
        });
        let params = SearchParams {
            query: "poster".into(),
            source_filter: "civitai".into(),
            type_filter: "lora".into(),
            tag_filter: "style, typography".into(),
            base_model_filter: "".into(),
            sort: "downloads".into(),
            limit: 10,
        };
        let parsed = parse_civitai_search_json(&sample, &params);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].model_kind, "lora");
        assert_eq!(parsed[0].base_model.as_deref(), Some("Flux.1 D"));
        assert_eq!(parsed[0].size_hint_bytes, Some(12288 * 1024));
        assert!(parsed[0].size_label.as_deref().unwrap().contains("12.0 MB"));
    }

    #[test]
    fn extracts_hf_widget_images_and_gguf_size() {
        let sample = vec![serde_json::json!({
            "id": "Abiray/Ideogram-4.6-dev-GGUF",
            "likes": 80,
            "downloads": 87656,
            "pipeline_tag": "text-to-image",
            "tags": ["gguf"],
            "gguf": { "totalFileSize": 3620802944u64, "total": 9281661568u64 },
            "cardData": {
                "widget": [
                    { "text": "a", "output": { "url": "https://huggingface.co/Abiray/Ideogram-4.6-dev-GGUF/resolve/main/assets/01.png" } },
                    { "text": "b", "output": { "url": "https://huggingface.co/Abiray/Ideogram-4.6-dev-GGUF/resolve/main/assets/02.png" } }
                ]
            }
        })];
        let params = SearchParams {
            query: "ideogram".into(),
            source_filter: "huggingface".into(),
            type_filter: "all".into(),
            tag_filter: "".into(),
            base_model_filter: "".into(),
            sort: "downloads".into(),
            limit: 10,
        };
        let parsed = parse_hf_search_json(&sample, "https://huggingface.co", &params);
        assert_eq!(parsed[0].image_urls.len(), 2);
        assert!(parsed[0].size_label.as_deref().unwrap().contains("3.4 GB"));
    }

    #[test]
    fn computes_size_ranges_for_multi_version_hf_and_civitai() {
        let hf_sample = vec![serde_json::json!({
            "id": "realrebelai/Ideogram-4.6-Dev_GGUFs",
            "downloads": 20000,
            "likes": 40,
            "pipeline_tag": "image-to-image",
            "tags": ["gguf"],
            "gguf": { "total": 9281661568u64, "totalFileSize": 5316032224u64 },
            "siblings": [
                { "rfilename": "ideogram-4.6-dev-Q2_K.gguf" },
                { "rfilename": "ideogram-4.6-dev-Q4_K_M.gguf" },
                { "rfilename": "ideogram-4.6-dev-Q8_0.gguf" }
            ]
        })];
        let p_hf = SearchParams {
            query: "ideogram".into(),
            source_filter: "huggingface".into(),
            type_filter: "all".into(),
            tag_filter: "".into(),
            base_model_filter: "".into(),
            sort: "downloads".into(),
            limit: 10,
        };
        let hf_res = parse_hf_search_json(&hf_sample, "https://huggingface.co", &p_hf);
        let hf_lbl = hf_res[0].size_label.as_deref().unwrap();
        assert!(hf_lbl.contains('–'), "Expected range in '{hf_lbl}'");

        let civ_sample = serde_json::json!({
            "items": [{
                "id": 99,
                "name": "Multi Version LoRA",
                "type": "LORA",
                "availability": "Public",
                "creator": { "username": "u" },
                "tags": ["style"],
                "stats": { "downloadCount": 100, "thumbsUpCount": 10 },
                "modelVersions": [
                    { "baseModel": "Pony", "files": [{ "primary": true, "type": "Model", "sizeKB": 56000.0 }] },
                    { "baseModel": "Pony", "files": [{ "primary": true, "type": "Model", "sizeKB": 223000.0 }] }
                ]
            }]
        });
        let p_civ = SearchParams { source_filter: "civitai".into(), ..p_hf };
        let civ_res = parse_civitai_search_json(&civ_sample, &p_civ);
        let civ_lbl = civ_res[0].size_label.as_deref().unwrap();
        assert!(civ_lbl.contains("54.7 MB") && civ_lbl.contains("218 MB"), "Got '{civ_lbl}'");
    }

    #[test]
    fn finds_and_classifies_text_encoders() {
        let sample = vec![
            serde_json::json!({
                "id": "comfyanonymous/flux_text_encoders",
                "downloads": 900000,
                "likes": 500,
                "pipeline_tag": "feature-extraction",
                "tags": ["safetensors", "text-encoder", "comfyui"],
                "siblings": [
                    { "rfilename": "clip_l.safetensors" },
                    { "rfilename": "t5xxl_fp8_e4m3fn.safetensors" }
                ]
            }),
            serde_json::json!({
                "id": "someone/unrelated-model",
                "downloads": 1000,
                "likes": 5,
                "pipeline_tag": "text-to-image",
                "tags": ["safetensors"]
            }),
        ];
        let p = SearchParams {
            query: "".into(),
            source_filter: "huggingface".into(),
            type_filter: "text_encoder".into(),
            tag_filter: "".into(),
            base_model_filter: "".into(),
            sort: "downloads".into(),
            limit: 10,
        };
        let res = parse_hf_search_json(&sample, "https://huggingface.co", &p);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].model_kind, "text_encoder");
    }

    #[test]
    fn filters_safetensors_on_hf_and_civitai() {
        let p_hf = SearchParams {
            query: "".into(),
            source_filter: "huggingface".into(),
            type_filter: "safetensors".into(),
            tag_filter: "".into(),
            base_model_filter: "".into(),
            sort: "downloads".into(),
            limit: 10,
        };
        let hf_url = build_hf_search_url("https://huggingface.co", &p_hf, 10);
        assert!(hf_url.contains("filter=safetensors"), "Expected filter=safetensors in {hf_url}");

        let hf_sample = vec![
            serde_json::json!({
                "id": "org/st-model",
                "downloads": 500,
                "likes": 10,
                "pipeline_tag": "text-to-image",
                "tags": ["diffusers"],
                "siblings": [{ "rfilename": "model.safetensors" }]
            }),
            serde_json::json!({
                "id": "org/gguf-only",
                "downloads": 600,
                "likes": 12,
                "pipeline_tag": "text-generation",
                "tags": ["gguf"],
                "siblings": [{ "rfilename": "model-Q4_K_M.gguf" }]
            }),
        ];
        let hf_res = parse_hf_search_json(&hf_sample, "https://huggingface.co", &p_hf);
        assert_eq!(hf_res.len(), 1);
        assert_eq!(hf_res[0].id, "hf:org/st-model");

        let civ_sample = serde_json::json!({
            "items": [
                {
                    "id": 1,
                    "name": "SafeTensor Model",
                    "type": "Checkpoint",
                    "availability": "Public",
                    "creator": { "username": "u1" },
                    "tags": [],
                    "stats": { "downloadCount": 100, "thumbsUpCount": 5 },
                    "modelVersions": [{
                        "baseModel": "SDXL 1.0",
                        "files": [{ "name": "model.safetensors", "metadata": { "format": "SafeTensor" }, "sizeKB": 6500000.0 }]
                    }]
                },
                {
                    "id": 2,
                    "name": "Pickle Only Model",
                    "type": "Checkpoint",
                    "availability": "Public",
                    "creator": { "username": "u2" },
                    "tags": [],
                    "stats": { "downloadCount": 200, "thumbsUpCount": 9 },
                    "modelVersions": [{
                        "baseModel": "SD 1.5",
                        "files": [{ "name": "model.ckpt", "metadata": { "format": "PickleTensor" }, "sizeKB": 4000000.0 }]
                    }]
                }
            ]
        });
        let p_civ = SearchParams { source_filter: "civitai".into(), ..p_hf };
        let civ_res = parse_civitai_search_json(&civ_sample, &p_civ);
        assert_eq!(civ_res.len(), 1);
        assert_eq!(civ_res[0].id, "civitai:1");
    }
}
