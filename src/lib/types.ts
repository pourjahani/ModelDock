export type LinkMode = 'hardlink' | 'symlink' | 'copy';
export type SecretMode = 'dpapi' | 'plain_portable';
export type FitVerdict = 'fits_gpu' | 'tight_offload' | 'exceeds_vram' | 'cpu_only';

export interface AppPaths {
  exe_path: string;
  exe_dir: string;
  data_dir: string;
  db_path: string;
  bin_dir: string;
  venvs_dir: string;
  logs_dir: string;
  cache_dir: string;
  default_library_dir: string;
  portable_mode: boolean;
  machine_id: string;
}

export interface Settings {
  library_dir: string;
  link_mode: LinkMode;
  max_concurrent_downloads: number;
  proxy_url: string;
  hf_endpoint: string;
  hf_token_mode: SecretMode;
  has_hf_token: boolean;
  has_civitai_token: boolean;
  custom_comfyui_paths: string[];
  custom_lmstudio_paths: string[];
  ollama_endpoint: string;
  portable_mode: boolean;
}

export interface GpuInfo {
  name: string;
  vendor: string;
  vram_total_mb: number;
  vram_free_mb: number | null;
  driver_version: string | null;
  cuda_version: string | null;
  compute_cap: string | null;
  source: string;
}

export interface DriveInfo {
  name: string;
  mount_point: string;
  free_bytes: number;
  total_bytes: number;
  free_gb: number;
  total_gb: number;
}

export interface HardwareProfile {
  machine_id: string;
  hostname: string;
  os_version: string;
  cpu_brand: string;
  cpu_cores: number;
  ram_total_gb: number;
  ram_available_gb: number;
  gpus: GpuInfo[];
  primary_vram_gb: number;
  has_cuda: boolean;
  recommended_torch_backend: string;
  recommended_comfy_flag: string;
  tier_label: string;
  drives: DriveInfo[];
}

export interface CompatibilityReport {
  estimated_vram_gb: number;
  download_gb: number;
  required_disk_gb: number;
  target_drive: string | null;
  target_drive_free_gb: number | null;
  disk_sufficient: boolean;
  verdict: FitVerdict;
  verdict_label: string;
  recommended_flags: string[];
  reasons: string[];
}

export interface RepoFileEntry {
  path: string;
  size_bytes: number;
  sha256: string | null;
  download_url: string;
  format: string;
  is_pickle_risk: boolean;
  comfy_subdir: string | null;
  category: string;
  selected_by_default: boolean;
  precision_hint: string | null;
}

export interface CustomNodeSpec {
  name: string;
  github_url: string;
  archive_url: string;
  install_requirements: boolean;
}

export interface CompanionSuggestion {
  id: string;
  role: string;
  requirement: string;
  name: string;
  reason: string;
  source_type: string;
  repo_id: string | null;
  rel_path: string | null;
  file_name: string | null;
  download_url: string | null;
  github_url: string | null;
  archive_url: string | null;
  comfy_subdir: string | null;
  size_bytes: number;
  sha256: string | null;
  gated: boolean;
  license_url: string | null;
  already_installed: boolean;
  reused_path: string | null;
  selected_by_default: boolean;
  enabled: boolean;
  canonical_dest: string | null;
  link_dest: string | null;
  format: string;
  is_pickle_risk: boolean;
}

export interface ResolvedModelItem {
  id: string;
  repo_id: string;
  revision: string;
  name: string;
  author: string;
  source_url: string;
  pipeline_tag: string;
  library_name: string;
  tags: string[];
  license: string | null;
  gated: boolean;
  downloads: number;
  likes: number;
  runtime_hint: string;
  precision_hint: string | null;
  total_size_bytes: number;
  estimated_vram_gb: number;
  compatibility: CompatibilityReport;
  files: RepoFileEntry[];
  readme_excerpt: string | null;
  required_packages: string[];
  required_custom_nodes: CustomNodeSpec[];
  suggested_companions: CompanionSuggestion[];
  base_model: string | null;
  trigger_words: string[];
  model_kind: string;
  warnings: string[];
}

export interface RecipeFileSlot {
  role: string;
  repo_id: string;
  file_path: string;
  comfy_subdir: string;
  size_hint_gb: number;
  optional: boolean;
  reuse_match_terms: string[];
}

export interface Recipe {
  id: string;
  title: string;
  description: string;
  tasks: string[];
  target_app: string;
  min_vram_gb: number;
  recommended_max_vram_gb: number | null;
  source_org: string | null;
  source_repo: string;
  gated: boolean;
  license_url: string | null;
  notes: string[];
  file_slots: RecipeFileSlot[];
  custom_nodes: CustomNodeSpec[];
  python_packages: string[];
  workflow_template_id: string | null;
}

export interface ResolveResult {
  input: string;
  kind: string;
  title: string;
  subtitle: string;
  source_url: string;
  gated_any: boolean;
  items: ResolvedModelItem[];
  matching_recipes: Recipe[];
  notes: string[];
}

export interface PlanFileItem {
  repo_id: string;
  rel_path: string;
  file_name: string;
  download_url: string;
  size_bytes: number;
  sha256: string | null;
  canonical_dest: string;
  link_dest: string | null;
  comfy_subdir: string | null;
  format: string;
  is_pickle_risk: boolean;
  reused_existing_path: string | null;
  skip_download: boolean;
}

export interface PlanCustomNodeItem {
  name: string;
  github_url: string;
  archive_url: string;
  dest_dir: string;
  already_installed: boolean;
  install_requirements: boolean;
}

export interface InstallPlan {
  id: string;
  title: string;
  source_url: string;
  repo_id: string;
  revision: string;
  task_type: string;
  target_app: string;
  target_path: string | null;
  link_mode: LinkMode;
  gated: boolean;
  license_url: string | null;
  total_download_bytes: number;
  reused_bytes: number;
  compatibility: CompatibilityReport;
  files: PlanFileItem[];
  custom_nodes: PlanCustomNodeItem[];
  python_packages: string[];
  workflow_files: string[];
  venv_profile: string | null;
  ollama_model_tag: string | null;
  base_model: string | null;
  trigger_words: string[];
  lora_subfolder: string | null;
  suggested_companions: CompanionSuggestion[];
  warnings: string[];
  created_at: string;
}

export interface DownloadJob {
  id: string;
  plan_id: string;
  file_name: string;
  repo_id: string;
  url: string;
  canonical_dest: string;
  link_dest: string | null;
  link_mode: LinkMode;
  expected_size: number;
  expected_sha256: string | null;
  downloaded_bytes: number;
  speed_bps: number;
  status: string;
  sha_status: string;
  error: string | null;
  created_at: string;
  updated_at: string;
}

export interface TargetLinkRecord {
  id: string;
  model_id: string;
  target_app: string;
  dest_path: string;
  link_mode: string;
}

export interface ModelContentItem {
  name: string;
  role: string;
  rel_path: string;
  folder_path: string;
  size_bytes: number;
  status: string;
}

export interface InstalledModel {
  id: string;
  source_url: string;
  repo_id: string;
  revision: string;
  display_name: string;
  task_type: string;
  runtime: string;
  variant: string;
  license: string | null;
  install_dir: string;
  total_bytes: number;
  sha256_verified: boolean;
  installed_at: string;
  base_model: string | null;
  trigger_words: string[];
  status: string;
  contents_summary: string[];
  content_items: ModelContentItem[];
  links: TargetLinkRecord[];
}

export interface DetectedTarget {
  adapter_id: string;
  name: string;
  root_path: string;
  version: string | null;
  healthy: boolean;
  details: string[];
  existing_custom_nodes: string[];
  existing_models_summary: string[];
  reusable_assets: string[];
}

export interface ManagedVenv {
  id: string;
  name: string;
  python_version: string;
  torch_backend: string;
  path: string;
  packages: string[];
  created_at: string;
}

export interface SmokeTestResult {
  ok: boolean;
  model: string;
  output: string;
  elapsed_ms: number;
}

export interface WhoamiResult {
  valid: boolean;
  username: string | null;
  full_name: string | null;
  email_hint: string | null;
  error: string | null;
}

export interface OllamaModelItem {
  name: string;
  size_bytes: number;
  modified_at: string;
  digest: string;
}

export interface LogEvent {
  timestamp: string;
  level: string;
  message: string;
}

export interface LibraryGgufItem {
  name: string;
  path: string;
  size_bytes: number;
}

export interface AgentBridgeConfigs {
  mcp_config: string;
  openai_python: string;
  diffusers_curl: string;
  manifest: Record<string, unknown>;
}

export interface SearchResultItem {
  id: string;
  source: string;
  title: string;
  subtitle: string;
  url: string;
  model_kind: string;
  task_tag: string;
  base_model: string | null;
  tags: string[];
  downloads: number;
  likes: number;
  gated: boolean;
  size_hint_bytes: number | null;
  size_label: string | null;
  image_urls: string[];
  updated_at: string | null;
}

export interface SearchResponse {
  query: string;
  source_filter: string;
  type_filter: string;
  tag_filter: string | null;
  base_model_filter: string | null;
  results: SearchResultItem[];
  hf_count: number;
  civitai_count: number;
  warnings: string[];
}

export interface PrerequisiteStatus {
  id: string;
  name: string;
  description: string;
  installed: boolean;
  version: string | null;
  source: string;
  path: string | null;
  can_install: boolean;
  action_label: string;
  note: string | null;
}

export interface UpdateCheckResult {
  tool: string;
  display_name: string;
  installed: boolean;
  current_version: string | null;
  latest_version: string | null;
  update_available: boolean;
  release_url: string | null;
  download_url: string | null;
  message: string;
}

export interface RunningProcessInfo {
  pid: number;
  name: string;
  command_line: string;
}
