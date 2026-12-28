import { invoke } from '@tauri-apps/api/core';
import {
  AgentBridgeConfigs,
  AppPaths,
  CompanionSuggestion,
  DetectedTarget,
  DownloadJob,
  HardwareProfile,
  InstallPlan,
  InstalledModel,
  LibraryGgufItem,
  LinkMode,
  LogEvent,
  ManagedVenv,
  OllamaModelItem,
  PrerequisiteStatus,
  Recipe,
  ResolveResult,
  ResolvedModelItem,
  RunningProcessInfo,
  SearchResponse,
  SecretMode,
  Settings,
  SmokeTestResult,
  UpdateCheckResult,
  WhoamiResult,
} from './types';

export const api = {
  getAppPaths: () => invoke<AppPaths>('get_app_paths'),
  getHardwareProfile: () => invoke<HardwareProfile>('get_hardware_profile'),
  getSettings: () => invoke<Settings>('get_settings'),
  saveSettings: (payload: {
    libraryDir: string;
    linkMode: LinkMode;
    maxConcurrentDownloads: number;
    proxyUrl: string;
    hfEndpoint: string;
    hfTokenMode: SecretMode;
    customComfyuiPaths: string[];
    customLmstudioPaths: string[];
    ollamaEndpoint: string;
  }) => invoke<Settings>('save_settings', payload),
  setAndVerifyHfToken: (token: string, mode: SecretMode) =>
    invoke<WhoamiResult>('set_and_verify_hf_token', { token, mode }),
  setAndVerifyCivitaiToken: (token: string, mode: SecretMode) =>
    invoke<WhoamiResult>('set_and_verify_civitai_token', { token, mode }),
  verifySavedHfToken: () => invoke<WhoamiResult>('verify_saved_hf_token'),
  getRecipes: () => invoke<Recipe[]>('get_recipes'),
  detectTargets: () => invoke<DetectedTarget[]>('detect_targets'),
  resolveModelLink: (input: string) => invoke<ResolveResult>('resolve_model_link', { input }),
  searchModels: (payload: {
    query: string;
    sourceFilter: string;
    typeFilter: string;
    tagFilter: string;
    baseModelFilter: string;
    sort: string;
    limit?: number;
  }) => invoke<SearchResponse>('search_models_cmd', payload),
  getCompanionSuggestions: (
    item: ResolvedModelItem,
    selectedPaths: string[],
    targetApp: string,
  ) =>
    invoke<CompanionSuggestion[]>('get_companion_suggestions', {
      item,
      selectedPaths,
      targetApp,
    }),
  buildInstallPlanForModel: (
    item: ResolvedModelItem,
    selectedPaths: string[],
    targetApp: string,
    loraSubfolder?: string,
  ) =>
    invoke<InstallPlan>('build_install_plan_for_model', {
      item,
      selectedPaths,
      targetApp,
      loraSubfolder: loraSubfolder || null,
    }),
  buildInstallPlanForRecipe: (recipeId: string) =>
    invoke<InstallPlan>('build_install_plan_for_recipe', { recipeId }),
  startInstallPlan: (plan: InstallPlan) => invoke<DownloadJob[]>('start_install_plan', { plan }),
  listDownloadJobs: () => invoke<DownloadJob[]>('list_download_jobs'),
  pauseDownloadJob: (jobId: string) => invoke<void>('pause_download_job', { jobId }),
  resumeDownloadJob: (jobId: string) => invoke<void>('resume_download_job', { jobId }),
  clearFinishedDownloads: () => invoke<void>('clear_finished_downloads'),
  deleteDownloadJobs: (jobIds: string[], removeFiles: boolean) =>
    invoke<{ deleted_jobs: number; removed_files: number; errors: string[] }>(
      'delete_download_jobs',
      { jobIds, removeFiles },
    ),
  listInstalledModels: () => invoke<InstalledModel[]>('list_installed_models'),
  deleteInstalledModel: (modelId: string, removeFiles: boolean) =>
    invoke<void>('delete_installed_model', { modelId, removeFiles }),
  openLocalFolder: (path: string) => invoke<void>('open_local_folder', { path }),
  openExternalUrl: (url: string) => invoke<void>('open_external_url', { url }),
  installToolToDir: (tool: string, targetDir: string) =>
    invoke<string>('install_tool_to_dir', { tool, targetDir }),
  checkBasicRequirements: () => invoke<PrerequisiteStatus[]>('check_basic_requirements_cmd'),
  installBasicRequirement: (id: string) => invoke<string>('install_basic_requirement_cmd', { id }),
  checkToolUpdate: (tool: string) => invoke<UpdateCheckResult>('check_tool_update_cmd', { tool }),
  updateTool: (tool: string, targetDir?: string) =>
    invoke<string>('update_tool_cmd', { tool, targetDir: targetDir || null }),
  deleteTool: (tool: string, removeFiles: boolean) =>
    invoke<string>('delete_tool_cmd', { tool, removeFiles }),
  getLogs: () => invoke<LogEvent[]>('get_logs'),
  installComfyuiManager: (rootPath: string) =>
    invoke<string>('install_comfyui_manager_cmd', { rootPath }),
  getComfyuiManagerPipSetting: (rootPath: string) =>
    invoke<{ enabled: boolean; config_path: string }>('get_comfyui_manager_pip_setting', { rootPath }),
  setComfyuiManagerPipSetting: (rootPath: string, enabled: boolean) =>
    invoke<{ enabled: boolean; config_path: string }>('set_comfyui_manager_pip_setting', { rootPath, enabled }),
  checkComfyuiRunningProcesses: (rootPath: string) =>
    invoke<RunningProcessInfo[]>('check_comfyui_running_processes', { rootPath }),
  stopProcesses: (pids: number[]) =>
    invoke<number>('stop_processes_cmd', { pids }),
  upgradeComfyuiPytorch: (rootPath: string) =>
    invoke<string>('upgrade_comfyui_pytorch_cmd', { rootPath }),
  launchComfyui: (rootPath: string, vramFlag: string) =>
    invoke<string>('launch_comfyui_cmd', { rootPath, vramFlag }),
  ollamaListModels: () => invoke<OllamaModelItem[]>('ollama_list_models'),
  ollamaPullModel: (modelTag: string) => invoke<void>('ollama_pull_model_cmd', { modelTag }),
  ollamaImportGguf: (modelTag: string, ggufPath: string, systemPrompt?: string) =>
    invoke<string>('ollama_import_gguf_cmd', { modelTag, ggufPath, systemPrompt }),
  ollamaSmokeTest: (model: string, prompt: string) =>
    invoke<SmokeTestResult>('ollama_smoke_test', { model, prompt }),
  checkUvStatus: () => invoke<{ installed: boolean; path: string }>('check_uv_status'),
  bootstrapUvOnly: () => invoke<string>('bootstrap_uv_only'),
  bootstrapDiffusersRuntime: (profileName: string, packages: string[]) =>
    invoke<ManagedVenv>('bootstrap_diffusers_runtime', { profileName, packages }),
  listManagedVenvs: () => invoke<ManagedVenv[]>('list_managed_venvs'),
  startDiffusersBridge: (
    venvPath: string,
    modelPath: string,
    pipeline: string,
    port: number,
  ) => invoke<string>('start_diffusers_bridge', { venvPath, modelPath, pipeline, port }),
  stopDiffusersBridge: () => invoke<void>('stop_diffusers_bridge'),
  getAgentBridgeConfigs: () => invoke<AgentBridgeConfigs>('get_agent_bridge_configs'),
  listLibraryGgufs: () => invoke<LibraryGgufItem[]>('list_library_ggufs'),
  linkFileToLmstudio: (sourcePath: string, author: string, repoName: string) =>
    invoke<string>('link_file_to_lmstudio', { sourcePath, author, repoName }),
  exportDiagnostics: () => invoke<string>('export_diagnostics'),
};
