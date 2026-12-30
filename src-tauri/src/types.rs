use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPaths {
    pub exe_path: String,
    pub exe_dir: String,
    pub data_dir: String,
    pub db_path: String,
    pub bin_dir: String,
    pub venvs_dir: String,
    pub logs_dir: String,
    pub cache_dir: String,
    pub default_library_dir: String,
    pub portable_mode: bool,
    pub machine_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub library_dir: String,
    pub link_mode: LinkMode,
    pub max_concurrent_downloads: usize,
    pub proxy_url: String,
    pub hf_endpoint: String,
    pub hf_token_encrypted: Option<String>,
    pub hf_token_mode: SecretMode,
    pub has_hf_token: bool,
    #[serde(default)]
    pub civitai_token_encrypted: Option<String>,
    #[serde(default)]
    pub has_civitai_token: bool,
    pub custom_comfyui_paths: Vec<String>,
    pub custom_lmstudio_paths: Vec<String>,
    pub ollama_endpoint: String,
    pub portable_mode: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            library_dir: String::new(),
            link_mode: LinkMode::Hardlink,
            max_concurrent_downloads: 2,
            proxy_url: String::new(),
            hf_endpoint: "https://huggingface.co".to_string(),
            hf_token_encrypted: None,
            hf_token_mode: SecretMode::Dpapi,
            has_hf_token: false,
            civitai_token_encrypted: None,
            has_civitai_token: false,
            custom_comfyui_paths: Vec::new(),
            custom_lmstudio_paths: Vec::new(),
            ollama_endpoint: "http://127.0.0.1:11434".to_string(),
            portable_mode: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkMode {
    Hardlink,
    Symlink,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretMode {
    Dpapi,
    PlainPortable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: String,
    pub vram_total_mb: u64,
    pub vram_free_mb: Option<u64>,
    pub driver_version: Option<String>,
    pub cuda_version: Option<String>,
    pub compute_cap: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveInfo {
    pub name: String,
    pub mount_point: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub free_gb: f64,
    pub total_gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub machine_id: String,
    pub hostname: String,
    pub os_version: String,
    pub cpu_brand: String,
    pub cpu_cores: usize,
    pub ram_total_gb: f64,
    pub ram_available_gb: f64,
    pub gpus: Vec<GpuInfo>,
    pub primary_vram_gb: f64,
    pub has_cuda: bool,
    pub recommended_torch_backend: String,
    pub recommended_comfy_flag: String,
    pub tier_label: String,
    pub drives: Vec<DriveInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitVerdict {
    FitsGpu,
    TightOffload,
    ExceedsVram,
    CpuOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatibilityReport {
    pub estimated_vram_gb: f64,
    pub download_gb: f64,
    pub required_disk_gb: f64,
    pub target_drive: Option<String>,
    pub target_drive_free_gb: Option<f64>,
    pub disk_sufficient: bool,
    pub verdict: FitVerdict,
    pub verdict_label: String,
    pub recommended_flags: Vec<String>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    HfOrg,
    HfCollection,
    HfModel,
    HfFile,
    GitHubRepo,
    OllamaRef,
    CivitaiModel,
    CivitaiVersion,
    DirectUrl,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoFileEntry {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub download_url: String,
    pub format: String,
    pub is_pickle_risk: bool,
    pub comfy_subdir: Option<String>,
    pub category: String,
    pub selected_by_default: bool,
    pub precision_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanionSuggestion {
    pub id: String,
    pub role: String,
    pub requirement: String,
    pub name: String,
    pub reason: String,
    pub source_type: String,
    pub repo_id: Option<String>,
    pub rel_path: Option<String>,
    pub file_name: Option<String>,
    pub download_url: Option<String>,
    pub github_url: Option<String>,
    pub archive_url: Option<String>,
    pub comfy_subdir: Option<String>,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub gated: bool,
    pub license_url: Option<String>,
    pub already_installed: bool,
    pub reused_path: Option<String>,
    pub selected_by_default: bool,
    pub enabled: bool,
    pub canonical_dest: Option<String>,
    pub link_dest: Option<String>,
    pub format: String,
    pub is_pickle_risk: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedModelItem {
    pub id: String,
    pub repo_id: String,
    pub revision: String,
    pub name: String,
    pub author: String,
    pub source_url: String,
    pub pipeline_tag: String,
    pub library_name: String,
    pub tags: Vec<String>,
    pub license: Option<String>,
    pub gated: bool,
    pub downloads: u64,
    pub likes: u64,
    pub runtime_hint: String,
    pub precision_hint: Option<String>,
    pub total_size_bytes: u64,
    pub estimated_vram_gb: f64,
    pub compatibility: CompatibilityReport,
    pub files: Vec<RepoFileEntry>,
    pub readme_excerpt: Option<String>,
    pub required_packages: Vec<String>,
    pub required_custom_nodes: Vec<CustomNodeSpec>,
    pub suggested_companions: Vec<CompanionSuggestion>,
    #[serde(default)]
    pub base_model: Option<String>,
    #[serde(default)]
    pub trigger_words: Vec<String>,
    #[serde(default)]
    pub model_kind: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomNodeSpec {
    pub name: String,
    pub github_url: String,
    pub archive_url: String,
    pub install_requirements: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveResult {
    pub input: String,
    pub kind: SourceKind,
    pub title: String,
    pub subtitle: String,
    pub source_url: String,
    pub gated_any: bool,
    pub items: Vec<ResolvedModelItem>,
    pub matching_recipes: Vec<Recipe>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeFileSlot {
    pub role: String,
    pub repo_id: String,
    pub file_path: String,
    pub comfy_subdir: String,
    pub size_hint_gb: f64,
    pub optional: bool,
    pub reuse_match_terms: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub title: String,
    pub description: String,
    pub tasks: Vec<String>,
    pub target_app: String,
    pub min_vram_gb: f64,
    pub recommended_max_vram_gb: Option<f64>,
    pub source_org: Option<String>,
    pub source_repo: String,
    pub gated: bool,
    pub license_url: Option<String>,
    pub notes: Vec<String>,
    pub file_slots: Vec<RecipeFileSlot>,
    pub custom_nodes: Vec<CustomNodeSpec>,
    pub python_packages: Vec<String>,
    pub workflow_template_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanFileItem {
    pub repo_id: String,
    pub rel_path: String,
    pub file_name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub canonical_dest: String,
    pub link_dest: Option<String>,
    pub comfy_subdir: Option<String>,
    pub format: String,
    pub is_pickle_risk: bool,
    pub reused_existing_path: Option<String>,
    pub skip_download: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanCustomNodeItem {
    pub name: String,
    pub github_url: String,
    pub archive_url: String,
    pub dest_dir: String,
    pub already_installed: bool,
    pub install_requirements: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallPlan {
    pub id: String,
    pub title: String,
    pub source_url: String,
    pub repo_id: String,
    pub revision: String,
    pub task_type: String,
    pub target_app: String,
    pub target_path: Option<String>,
    pub link_mode: LinkMode,
    pub gated: bool,
    pub license_url: Option<String>,
    pub total_download_bytes: u64,
    pub reused_bytes: u64,
    pub compatibility: CompatibilityReport,
    pub files: Vec<PlanFileItem>,
    pub custom_nodes: Vec<PlanCustomNodeItem>,
    pub python_packages: Vec<String>,
    pub workflow_files: Vec<String>,
    pub venv_profile: Option<String>,
    pub ollama_model_tag: Option<String>,
    #[serde(default)]
    pub base_model: Option<String>,
    #[serde(default)]
    pub trigger_words: Vec<String>,
    #[serde(default)]
    pub lora_subfolder: Option<String>,
    pub suggested_companions: Vec<CompanionSuggestion>,
    pub warnings: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub plan_id: String,
    pub file_name: String,
    pub repo_id: String,
    pub url: String,
    pub canonical_dest: String,
    pub link_dest: Option<String>,
    pub link_mode: LinkMode,
    pub expected_size: u64,
    pub expected_sha256: Option<String>,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub status: String,
    pub sha_status: String,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetLinkRecord {
    pub id: String,
    pub model_id: String,
    pub target_app: String,
    pub dest_path: String,
    pub link_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelContentItem {
    pub name: String,
    pub role: String,
    pub rel_path: String,
    pub folder_path: String,
    pub size_bytes: u64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModel {
    pub id: String,
    pub source_url: String,
    pub repo_id: String,
    pub revision: String,
    pub display_name: String,
    pub task_type: String,
    pub runtime: String,
    pub variant: String,
    pub license: Option<String>,
    pub install_dir: String,
    pub total_bytes: u64,
    pub sha256_verified: bool,
    pub installed_at: String,
    #[serde(default)]
    pub base_model: Option<String>,
    #[serde(default)]
    pub trigger_words: Vec<String>,
    #[serde(default = "default_installed_status")]
    pub status: String,
    #[serde(default)]
    pub contents_summary: Vec<String>,
    #[serde(default)]
    pub content_items: Vec<ModelContentItem>,
    pub links: Vec<TargetLinkRecord>,
}

fn default_installed_status() -> String {
    "installed".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedTarget {
    pub adapter_id: String,
    pub name: String,
    pub root_path: String,
    pub version: Option<String>,
    pub healthy: bool,
    pub details: Vec<String>,
    pub existing_custom_nodes: Vec<String>,
    pub existing_models_summary: Vec<String>,
    pub reusable_assets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedVenv {
    pub id: String,
    pub name: String,
    pub python_version: String,
    pub torch_backend: String,
    pub path: String,
    pub packages: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmokeTestResult {
    pub ok: bool,
    pub model: String,
    pub output: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhoamiResult {
    pub valid: bool,
    pub username: Option<String>,
    pub full_name: Option<String>,
    pub email_hint: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OllamaModelItem {
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEvent {
    pub timestamp: String,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub id: String,
    pub source: String,
    pub title: String,
    pub subtitle: String,
    pub url: String,
    pub model_kind: String,
    pub task_tag: String,
    pub base_model: Option<String>,
    pub tags: Vec<String>,
    pub downloads: u64,
    pub likes: u64,
    pub gated: bool,
    pub size_hint_bytes: Option<u64>,
    #[serde(default)]
    pub size_label: Option<String>,
    #[serde(default)]
    pub image_urls: Vec<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub source_filter: String,
    pub type_filter: String,
    pub tag_filter: Option<String>,
    pub base_model_filter: Option<String>,
    pub results: Vec<SearchResultItem>,
    pub hf_count: usize,
    pub civitai_count: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningProcessInfo {
    pub pid: u32,
    pub name: String,
    pub command_line: String,
}
