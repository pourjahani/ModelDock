import { Fragment, useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { SquaresFour } from '@phosphor-icons/react/dist/csr/SquaresFour';
import { MagnifyingGlass } from '@phosphor-icons/react/dist/csr/MagnifyingGlass';
import { DownloadSimple } from '@phosphor-icons/react/dist/csr/DownloadSimple';
import { Books } from '@phosphor-icons/react/dist/csr/Books';
import { HardDrives } from '@phosphor-icons/react/dist/csr/HardDrives';
import { GearSix } from '@phosphor-icons/react/dist/csr/GearSix';
import { LinkSimple } from '@phosphor-icons/react/dist/csr/LinkSimple';
import { ArrowSquareOut } from '@phosphor-icons/react/dist/csr/ArrowSquareOut';
import { FolderOpen } from '@phosphor-icons/react/dist/csr/FolderOpen';
import { Play } from '@phosphor-icons/react/dist/csr/Play';
import { Stop } from '@phosphor-icons/react/dist/csr/Stop';
import { Pause } from '@phosphor-icons/react/dist/csr/Pause';
import { Trash } from '@phosphor-icons/react/dist/csr/Trash';
import { Copy } from '@phosphor-icons/react/dist/csr/Copy';
import { Check } from '@phosphor-icons/react/dist/csr/Check';
import { ArrowsClockwise } from '@phosphor-icons/react/dist/csr/ArrowsClockwise';
import { ShieldCheck } from '@phosphor-icons/react/dist/csr/ShieldCheck';
import { Warning } from '@phosphor-icons/react/dist/csr/Warning';
import { CaretDown } from '@phosphor-icons/react/dist/csr/CaretDown';
import { CaretRight } from '@phosphor-icons/react/dist/csr/CaretRight';
import { CaretUp } from '@phosphor-icons/react/dist/csr/CaretUp';
import { api } from './lib/ipc';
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
} from './lib/types';
import { formatBytes, formatEta, formatSpeed, statusBadgeClass, verdictBadgeClass } from './lib/format';
import { InstallPlanModal } from './components/InstallPlanModal';
import { SearchThumbnailConveyor } from './components/SearchThumbnailConveyor';

type ViewKey = 'overview' | 'discover' | 'downloads' | 'library' | 'apps' | 'settings';
type AppTab = 'comfyui' | 'ollama' | 'diffusers' | 'lmstudio' | 'agents';

export default function App() {
  const [view, setView] = useState<ViewKey>('overview');
  const [appTab, setAppTab] = useState<AppTab>('comfyui');
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const [theme, setTheme] = useState<'dark' | 'light'>(() => {
    try {
      return localStorage.getItem('modeldock-theme') === 'light' ? 'light' : 'dark';
    } catch {
      return 'dark';
    }
  });

  const [paths, setPaths] = useState<AppPaths | null>(null);
  const [hw, setHw] = useState<HardwareProfile | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [recipes, setRecipes] = useState<Recipe[]>([]);
  const [targets, setTargets] = useState<DetectedTarget[]>([]);
  const [jobs, setJobs] = useState<DownloadJob[]>([]);
  const [library, setLibrary] = useState<InstalledModel[]>([]);
  const [logs, setLogs] = useState<LogEvent[]>([]);
  const [logOpen, setLogOpen] = useState(true);
  const [selectedJobIds, setSelectedJobIds] = useState<string[]>([]);
  const [expandedModelIds, setExpandedModelIds] = useState<string[]>([]);
  const [deleteConfirmIds, setDeleteConfirmIds] = useState<string[] | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [installingTool, setInstallingTool] = useState<string | null>(null);
  const [installingManager, setInstallingManager] = useState(false);
  const [upgradingTorch, setUpgradingTorch] = useState(false);
  const [managerPipEnabled, setManagerPipEnabled] = useState(false);
  const [managerPipPath, setManagerPipPath] = useState('');
  const [savingManagerPip, setSavingManagerPip] = useState(false);
  const [basicReqs, setBasicReqs] = useState<PrerequisiteStatus[]>([]);
  const [installingReq, setInstallingReq] = useState<string | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState<string | null>(null);
  const [updateModal, setUpdateModal] = useState<UpdateCheckResult | null>(null);
  const [deleteToolModal, setDeleteToolModal] = useState<{ tool: string; label: string; detail: string } | null>(null);
  const [stopProcModal, setStopProcModal] = useState<{
    actionLabel: string;
    rootPath: string;
    reason: string;
    processes: RunningProcessInfo[];
    onContinue: () => Promise<void>;
  } | null>(null);
  const [stoppingProcs, setStoppingProcs] = useState(false);
  const [uvStatus, setUvStatus] = useState<{ installed: boolean; path: string }>({ installed: false, path: '' });
  const [venvs, setVenvs] = useState<ManagedVenv[]>([]);
  const [bridgeCfg, setBridgeCfg] = useState<AgentBridgeConfigs | null>(null);
  const [ollamaModels, setOllamaModels] = useState<OllamaModelItem[]>([]);

  // Discover & Search state
  const [linkInput, setLinkInput] = useState('https://huggingface.co/ideogram-ai');
  const [resolving, setResolving] = useState(false);
  const [resolveErr, setResolveErr] = useState<string | null>(null);
  const [resolved, setResolved] = useState<ResolveResult | null>(null);
  const [selectedItem, setSelectedItem] = useState<ResolvedModelItem | null>(null);
  const [selectedFiles, setSelectedFiles] = useState<string[]>([]);
  const [targetApp, setTargetApp] = useState<string>('comfyui');
  const [loraSubfolder, setLoraSubfolder] = useState<string>('');
  const [liveCompanions, setLiveCompanions] = useState<CompanionSuggestion[]>([]);
  const [libraryGgufs, setLibraryGgufs] = useState<LibraryGgufItem[]>([]);
  const [searchResp, setSearchResp] = useState<SearchResponse | null>(null);
  const [searching, setSearching] = useState(false);
  const [searchSource, setSearchSource] = useState('all');
  const [searchType, setSearchType] = useState('all');
  const [searchTags, setSearchTags] = useState('');
  const [searchBase, setSearchBase] = useState('all');
  const [searchSort, setSearchSort] = useState('downloads');

  // Plan modal
  const [plan, setPlan] = useState<InstallPlan | null>(null);
  const [planBusy, setPlanBusy] = useState(false);

  // Settings form state
  const [tokenDraft, setTokenDraft] = useState('');
  const [whoami, setWhoami] = useState<WhoamiResult | null>(null);
  const [verifyingToken, setVerifyingToken] = useState(false);
  const [civitaiDraft, setCivitaiDraft] = useState('');
  const [civitaiWhoami, setCivitaiWhoami] = useState<WhoamiResult | null>(null);
  const [verifyingCivitai, setVerifyingCivitai] = useState(false);

  // Ollama controls
  const [pullTag, setPullTag] = useState('');
  const [ggufTag, setGgufTag] = useState('');
  const [ggufPath, setGgufPath] = useState('');
  const [smokeModel, setSmokeModel] = useState('');
  const [smokePrompt, setSmokePrompt] = useState('Reply briefly and confirm which model you are.');
  const [smokeResult, setSmokeResult] = useState<SmokeTestResult | null>(null);
  const [ollamaBusy, setOllamaBusy] = useState(false);

  // Diffusers bridge controls
  const [bridgeModelPath, setBridgeModelPath] = useState('');
  const [bridgePipeline, setBridgePipeline] = useState('ideogram46');
  const [bridgeRunningUrl, setBridgeRunningUrl] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const linkInputRef = useRef<HTMLInputElement>(null);

  const notify = (msg: string) => {
    setToastMsg(msg);
    window.setTimeout(() => setToastMsg((prev) => (prev === msg ? null : prev)), 3200);
  };

  const refreshAll = async () => {
    try {
      const [p, h, s, r, t, j, l, lg, uv, vs, bc, gg, br] = await Promise.all([
        api.getAppPaths(),
        api.getHardwareProfile(),
        api.getSettings(),
        api.getRecipes(),
        api.detectTargets(),
        api.listDownloadJobs(),
        api.listInstalledModels(),
        api.getLogs(),
        api.checkUvStatus(),
        api.listManagedVenvs(),
        api.getAgentBridgeConfigs(),
        api.listLibraryGgufs(),
        api.checkBasicRequirements(),
      ]);
      setPaths(p);
      setHw(h);
      setSettings(s);
      setRecipes(r);
      setTargets(t);
      setJobs(j);
      setLibrary(l);
      setLogs(lg);
      setUvStatus(uv);
      setVenvs(vs);
      setBridgeCfg(bc);
      setLibraryGgufs(gg);
      setBasicReqs(br);
      try {
        const om = await api.ollamaListModels();
        setOllamaModels(om);
        if (om.length > 0 && !smokeModel) setSmokeModel(om[0].name);
      } catch {
        setOllamaModels([]);
      }
    } catch (e) {
      notify(`Init error: ${String(e)}`);
    }
  };

  useEffect(() => {
    if (theme === 'light') {
      document.documentElement.setAttribute('data-theme', 'light');
    } else {
      document.documentElement.removeAttribute('data-theme');
    }
    try {
      localStorage.setItem('modeldock-theme', theme);
    } catch {
      // ignore storage errors
    }
  }, [theme]);

  useEffect(() => {
    void refreshAll();

    const unsubs: Array<() => void> = [];
    void listen<DownloadJob>('download://progress', (ev) => {
      setJobs((prev) => {
        const idx = prev.findIndex((j) => j.id === ev.payload.id);
        if (idx === -1) return [ev.payload, ...prev];
        const next = [...prev];
        next[idx] = ev.payload;
        return next;
      });
    }).then((fn) => unsubs.push(fn));

    void listen<LogEvent>('task://log', (ev) => {
      setLogs((prev) => [...prev.slice(-399), ev.payload]);
    }).then((fn) => unsubs.push(fn));

    void listen<InstalledModel>('library://updated', (ev) => {
      void api.listInstalledModels().then(setLibrary);
      void api.listLibraryGgufs().then(setLibraryGgufs);
      void api.getAgentBridgeConfigs().then(setBridgeCfg);
      const st = ev.payload?.status || 'installed';
      const name = ev.payload?.display_name || 'Model';
      if (st === 'installed') {
        notify(`Installed in Library: ${name}`);
      } else if (st === 'partial') {
        notify(`Partially downloaded (some files incomplete): ${name}`);
      } else if (st === 'downloading' || st === 'pending') {
        notify(`Added to Library (${st}): ${name}`);
      }
    }).then((fn) => unsubs.push(fn));

    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'l') {
        e.preventDefault();
        setView('discover');
        setTimeout(() => linkInputRef.current?.focus(), 40);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'd') {
        e.preventDefault();
        setView('downloads');
      } else if (e.key === 'Escape') {
        setPlan(null);
        setDeleteConfirmIds(null);
        setUpdateModal(null);
        setDeleteToolModal(null);
        setStopProcModal(null);
      }
    };
    window.addEventListener('keydown', onKey);

    return () => {
      window.removeEventListener('keydown', onKey);
      unsubs.forEach((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (view === 'library') {
      void api.listInstalledModels().then(setLibrary);
    }
  }, [view]);

  useEffect(() => {
    if (!selectedItem) {
      setLiveCompanions([]);
      return;
    }
    let cancelled = false;
    void api
      .getCompanionSuggestions(selectedItem, selectedFiles, targetApp)
      .then((list) => {
        if (!cancelled) setLiveCompanions(list);
      })
      .catch(() => {
        if (!cancelled) setLiveCompanions(selectedItem.suggested_companions || []);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedItem, selectedFiles, targetApp]);

  const looksLikeUrlOrRef = (raw: string): boolean => {
    const s = raw.trim();
    if (!s) return false;
    if (/^(https?:\/\/|ollama:\/\/|civitai:)/i.test(s)) return true;
    if (!s.includes(' ') && !s.includes(':') && s.split('/').length === 2) {
      const [a, b] = s.split('/');
      return Boolean(a && b);
    }
    return false;
  };

  const formatCount = (n: number): string => {
    if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
    if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`;
    return String(n);
  };

  const handleSearch = async (overrides?: {
    query?: string;
    sourceFilter?: string;
    typeFilter?: string;
    tagFilter?: string;
    baseModelFilter?: string;
    sort?: string;
  }) => {
    const q = (overrides?.query ?? (looksLikeUrlOrRef(linkInput) ? '' : linkInput)).trim();
    const sf = overrides?.sourceFilter ?? searchSource;
    const tf = overrides?.typeFilter ?? searchType;
    const tg = overrides?.tagFilter ?? searchTags;
    const bm = overrides?.baseModelFilter ?? searchBase;
    const st = overrides?.sort ?? searchSort;
    setView('discover');
    setSearching(true);
    setResolveErr(null);
    setResolved(null);
    setSelectedItem(null);
    try {
      const res = await api.searchModels({
        query: q,
        sourceFilter: sf,
        typeFilter: tf,
        tagFilter: tg,
        baseModelFilter: bm,
        sort: st,
        limit: 18,
      });
      setSearchResp(res);
      notify(`Found ${res.results.length} models (${res.hf_count} HF, ${res.civitai_count} Civitai)`);
    } catch (e) {
      setResolveErr(String(e));
      setSearchResp(null);
    } finally {
      setSearching(false);
    }
  };

  const handleSubmitDiscoverInput = (overrideInput?: string) => {
    const raw = (overrideInput ?? linkInput).trim();
    if (!raw && !searchTags.trim() && searchType === 'all') return;
    if (looksLikeUrlOrRef(raw)) {
      void handleResolve(raw);
    } else {
      setLinkInput(raw);
      void handleSearch({ query: raw });
    }
  };

  const handleResolve = async (overrideUrl?: string) => {
    const query = (overrideUrl ?? linkInput).trim();
    if (!query) return;
    setLinkInput(query);
    setView('discover');
    setResolving(true);
    setResolveErr(null);
    try {
      const res = await api.resolveModelLink(query);
      setResolved(res);
      const first = res.items[0] || null;
      setSelectedItem(first);
      if (first) {
        setSelectedFiles(first.files.filter((f) => f.selected_by_default).map((f) => f.path));
        if (first.runtime_hint === 'diffusers' || first.runtime_hint === 'ollama') {
          setTargetApp(first.runtime_hint);
        } else {
          setTargetApp('comfyui');
        }
      }
      notify(`Resolved ${res.title} (${res.items.length} item${res.items.length === 1 ? '' : 's'})`);
    } catch (e) {
      setResolveErr(String(e));
      setResolved(null);
      setSelectedItem(null);
    } finally {
      setResolving(false);
    }
  };

  const handleReviewRecipe = async (recipeId: string) => {
    setPlanBusy(true);
    try {
      const p = await api.buildInstallPlanForRecipe(recipeId);
      setPlan(p);
    } catch (e) {
      notify(`Could not build recipe plan: ${String(e)}`);
    } finally {
      setPlanBusy(false);
    }
  };

  const handleReviewModel = async (item: ResolvedModelItem) => {
    const pathsToUse =
      selectedItem?.id === item.id && selectedFiles.length > 0
        ? selectedFiles
        : item.files.filter((f) => f.selected_by_default).map((f) => f.path);
    setPlanBusy(true);
    try {
      const p = await api.buildInstallPlanForModel(
        item,
        pathsToUse,
        targetApp,
        item.model_kind === 'lora' ? loraSubfolder : undefined,
      );
      setPlan(p);
    } catch (e) {
      notify(`Plan error: ${String(e)}`);
    } finally {
      setPlanBusy(false);
    }
  };

  const handleConfirmPlan = async (approved: InstallPlan) => {
    setPlanBusy(true);
    try {
      const created = await api.startInstallPlan(approved);
      setJobs((prev) => [...created, ...prev]);
      setPlan(null);
      setView('downloads');
      notify(`Started ${created.length} download task(s)`);
    } catch (e) {
      notify(`Install failed: ${String(e)}`);
    } finally {
      setPlanBusy(false);
    }
  };

  const handleSaveSettings = async (next: Settings) => {
    try {
      const saved = await api.saveSettings({
        libraryDir: next.library_dir,
        linkMode: next.link_mode,
        maxConcurrentDownloads: next.max_concurrent_downloads,
        proxyUrl: next.proxy_url,
        hfEndpoint: next.hf_endpoint,
        hfTokenMode: next.hf_token_mode,
        customComfyuiPaths: next.custom_comfyui_paths,
        customLmstudioPaths: next.custom_lmstudio_paths,
        ollamaEndpoint: next.ollama_endpoint,
      });
      setSettings(saved);
      notify('Settings saved');
      const [t, h] = await Promise.all([api.detectTargets(), api.getHardwareProfile()]);
      setTargets(t);
      setHw(h);
    } catch (e) {
      notify(`Save failed: ${String(e)}`);
    }
  };

  const handleBrowseFolder = async (onPick: (dir: string) => void) => {
    const picked = await openDialog({ directory: true, multiple: false });
    if (typeof picked === 'string') onPick(picked);
  };

  const handleSaveToken = async () => {
    if (!settings) return;
    setVerifyingToken(true);
    try {
      const res = await api.setAndVerifyHfToken(tokenDraft, settings.hf_token_mode);
      setWhoami(res);
      setTokenDraft('');
      setSettings(await api.getSettings());
      notify(res.valid ? `Verified token for ${res.username}` : res.error || 'Token saved');
    } catch (e) {
      notify(`Token error: ${String(e)}`);
    } finally {
      setVerifyingToken(false);
    }
  };

  const handleSaveCivitaiToken = async () => {
    if (!settings) return;
    setVerifyingCivitai(true);
    try {
      const res = await api.setAndVerifyCivitaiToken(civitaiDraft, settings.hf_token_mode);
      setCivitaiWhoami(res);
      setCivitaiDraft('');
      setSettings(await api.getSettings());
      notify(res.valid ? `Verified Civitai key for ${res.username}` : res.error || 'Civitai key saved');
    } catch (e) {
      notify(`Civitai key error: ${String(e)}`);
    } finally {
      setVerifyingCivitai(false);
    }
  };

  const handleBrowseFile = async (ext: string, onPick: (path: string) => void) => {
    const picked = await openDialog({
      multiple: false,
      directory: false,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    if (typeof picked === 'string') onPick(picked);
  };

  const copyToClipboard = (key: string, text: string) => {
    navigator.clipboard.writeText(text).catch(() => {});
    setCopiedKey(key);
    notify('Copied to clipboard');
    setTimeout(() => setCopiedKey(null), 1800);
  };

  const toggleJobSelection = (id: string) => {
    setSelectedJobIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const handleDeleteJobs = async (ids: string[], removeFiles: boolean) => {
    if (ids.length === 0) return;
    setDeleteBusy(true);
    try {
      const res = await api.deleteDownloadJobs(ids, removeFiles);
      const updated = await api.listDownloadJobs();
      setJobs(updated);
      setSelectedJobIds((prev) => prev.filter((id) => updated.some((j) => j.id === id)));
      setDeleteConfirmIds(null);
      if (removeFiles) {
        const errNote = res.errors.length > 0 ? ` (${res.errors.length} file error)` : '';
        notify(`Deleted ${res.deleted_jobs} task(s), removed ${res.removed_files} file(s)${errNote}`);
        void api.listLibraryGgufs().then(setLibraryGgufs);
      } else {
        notify(`Removed ${res.deleted_jobs} task entry(s) — files kept on disk`);
      }
    } catch (e) {
      notify(`Delete failed: ${String(e)}`);
    } finally {
      setDeleteBusy(false);
    }
  };

  const handleCheckUpdate = async (tool: 'comfyui' | 'ollama' | 'diffusers') => {
    setCheckingUpdate(tool);
    try {
      const res = await api.checkToolUpdate(tool);
      setUpdateModal(res);
      if (!res.update_available) {
        notify(res.message);
      }
    } catch (e) {
      notify(`Update check failed: ${String(e)}`);
    } finally {
      setCheckingUpdate(null);
    }
  };

  const runWithProcessPermission = async (
    rootPath: string,
    actionLabel: string,
    onContinue: () => Promise<void>,
  ) => {
    try {
      const procs = await api.checkComfyuiRunningProcesses(rootPath);
      if (procs.length > 0) {
        setStopProcModal({
          actionLabel,
          rootPath,
          reason: `The following process(es) are using files inside ${rootPath}. Stopping them lets the operation finish without Access Denied (os error 5).`,
          processes: procs,
          onContinue,
        });
        return;
      }
    } catch {
      // Proceed normally if process inspection fails.
    }
    await onContinue();
  };

  const handleConfirmStopAndContinue = async () => {
    if (!stopProcModal) return;
    const modal = stopProcModal;
    setStoppingProcs(true);
    try {
      const pids = modal.processes.map((p) => p.pid);
      const count = await api.stopProcesses(pids);
      notify(`Stopped ${count} process(es). Continuing ${modal.actionLabel}...`);
      setStopProcModal(null);
      await new Promise((r) => setTimeout(r, 800));
      await modal.onContinue();
    } catch (e) {
      notify(`Failed stopping process(es): ${String(e)}`);
    } finally {
      setStoppingProcs(false);
    }
  };

  const handleApplyUpdate = async (tool: string) => {
    setUpdateModal(null);
    const runUpdate = async () => {
      setInstallingTool(tool);
      if (tool === 'comfyui' || tool === 'ollama' || tool === 'diffusers') {
        setView('downloads');
        setLogOpen(true);
      }
      notify(`Updating ${tool}...`);
      try {
        const msg = await api.updateTool(tool);
        notify(msg);
        await refreshAll();
      } catch (e) {
        notify(`Update failed: ${String(e)}`);
      } finally {
        setInstallingTool(null);
      }
    };
    if (tool === 'comfyui' && comfyTarget) {
      await runWithProcessPermission(comfyTarget.root_path, 'ComfyUI update', runUpdate);
      return;
    }
    await runUpdate();
  };

  const handleDeleteTool = async (tool: string, removeFiles: boolean) => {
    setDeleteBusy(true);
    try {
      const msg = await api.deleteTool(tool, removeFiles);
      notify(msg);
      setDeleteToolModal(null);
      await refreshAll();
    } catch (e) {
      notify(`Delete failed: ${String(e)}`);
    } finally {
      setDeleteBusy(false);
    }
  };

  const handleInstallBasicReq = async (req: PrerequisiteStatus) => {
    setInstallingReq(req.id);
    if (req.id !== 'gpu_driver') {
      setView('downloads');
      setLogOpen(true);
    }
    notify(`Installing ${req.name}...`);
    try {
      const msg = await api.installBasicRequirement(req.id);
      notify(msg);
      const [br, uv] = await Promise.all([api.checkBasicRequirements(), api.checkUvStatus()]);
      setBasicReqs(br);
      setUvStatus(uv);
    } catch (e) {
      notify(`${req.name} failed: ${String(e)}`);
    } finally {
      setInstallingReq(null);
    }
  };

  const handleInstallTool = async (tool: 'comfyui' | 'ollama' | 'diffusers' | 'lmstudio' | 'mcp', label: string) => {
    const picked = await openDialog({
      directory: true,
      multiple: false,
      title: `Choose directory to install ${label}`,
    });
    if (typeof picked !== 'string' || !picked.trim()) return;
    setInstallingTool(tool);
    if (tool === 'comfyui' || tool === 'ollama' || tool === 'diffusers') {
      setView('downloads');
      setLogOpen(true);
    }
    notify(`Installing ${label} into ${picked}...`);
    try {
      const msg = await api.installToolToDir(tool, picked);
      notify(msg);
      const [t, vs, s] = await Promise.all([
        api.detectTargets(),
        api.listManagedVenvs(),
        api.getSettings(),
      ]);
      setTargets(t);
      setVenvs(vs);
      setSettings(s);
    } catch (e) {
      notify(`${label} install failed: ${String(e)}`);
    } finally {
      setInstallingTool(null);
    }
  };

  const activeDlCount = jobs.filter((j) =>
    ['downloading', 'queued', 'verifying'].includes(j.status),
  ).length;
  const comfyTarget = targets.find((t) => t.adapter_id === 'comfyui') || null;
  const hasComfyManager = Boolean(
    comfyTarget?.existing_custom_nodes.some(
      (n) => n.toLowerCase() === 'comfyui-manager',
    ),
  );
  const hasMisnamedComfyManager = Boolean(
    !hasComfyManager &&
      comfyTarget?.existing_custom_nodes.some(
        (n) => n.toLowerCase() === 'comfyui-manager-main',
      ),
  );
  useEffect(() => {
    if (!comfyTarget) {
      setManagerPipEnabled(false);
      setManagerPipPath('');
      return;
    }
    void api
      .getComfyuiManagerPipSetting(comfyTarget.root_path)
      .then((res) => {
        setManagerPipEnabled(res.enabled);
        setManagerPipPath(res.config_path);
      })
      .catch(() => {
        setManagerPipEnabled(false);
        setManagerPipPath('');
      });
  }, [comfyTarget?.root_path, hasComfyManager]);
  const handleToggleManagerPip = async (next: boolean) => {
    if (!comfyTarget) return;
    setSavingManagerPip(true);
    try {
      const res = await api.setComfyuiManagerPipSetting(comfyTarget.root_path, next);
      setManagerPipEnabled(res.enabled);
      setManagerPipPath(res.config_path);
      notify(
        `ComfyUI-Manager allow_pip_install = ${res.enabled ? 'True' : 'False'}. Restart ComfyUI to apply.`,
      );
    } catch (e) {
      notify(`Failed updating Manager config.ini: ${String(e)}`);
    } finally {
      setSavingManagerPip(false);
    }
  };
  const handleInstallComfyManager = async () => {
    if (!comfyTarget) return;
    setInstallingManager(true);
    setView('downloads');
    setLogOpen(true);
    notify(
      hasComfyManager
        ? 'Updating ComfyUI-Manager...'
        : 'Installing ComfyUI-Manager...',
    );
    try {
      const msg = await api.installComfyuiManager(comfyTarget.root_path);
      notify(msg);
      const t = await api.detectTargets();
      setTargets(t);
    } catch (e) {
      notify(`ComfyUI-Manager install failed: ${String(e)}`);
    } finally {
      setInstallingManager(false);
    }
  };
  const handleUpgradeComfyTorch = async () => {
    if (!comfyTarget) return;
    const targetBackend = hw?.recommended_torch_backend || 'cu130';
    const rootPath = comfyTarget.root_path;
    const runUpgrade = async () => {
      setUpgradingTorch(true);
      setView('downloads');
      setLogOpen(true);
      notify(`Upgrading ComfyUI PyTorch to ${targetBackend}...`);
      try {
        const msg = await api.upgradeComfyuiPytorch(rootPath);
        notify(msg);
      } catch (e) {
        const errText = String(e);
        if (/access is denied|os error 5/i.test(errText)) {
          try {
            const procs = await api.checkComfyuiRunningProcesses(rootPath);
            if (procs.length > 0) {
              setStopProcModal({
                actionLabel: `PyTorch (${targetBackend}) upgrade`,
                rootPath,
                reason: `PyTorch hit Access Denied (os error 5) because files inside ${rootPath} are locked. Stop these process(es) and retry?`,
                processes: procs,
                onContinue: runUpgrade,
              });
              notify('Waiting for your permission to stop running ComfyUI process(es)...');
              return;
            }
          } catch {
            // Fall through to normal error toast.
          }
        }
        notify(`PyTorch upgrade failed: ${errText}`);
      } finally {
        setUpgradingTorch(false);
      }
    };
    await runWithProcessPermission(rootPath, `PyTorch (${targetBackend}) upgrade`, runUpgrade);
  };
  const ollamaTarget = targets.find((t) => t.adapter_id === 'ollama') || null;
  const lmTarget = targets.find((t) => t.adapter_id === 'lmstudio') || null;
  const primaryGpu = hw?.gpus[0] || null;
  const libDrive = hw?.drives.find((d) =>
    settings?.library_dir?.toUpperCase().startsWith(d.name.slice(0, 2).toUpperCase()),
  );

  return (
    <div className="h-full flex flex-col md:flex-row overflow-hidden" style={{ background: 'var(--bg-canvas)' }}>
      {/* Sidebar */}
      <aside
        className="md:w-[232px] shrink-0 flex flex-col justify-between p-3 gap-3 border-b md:border-b-0 md:border-r"
        style={{ background: 'var(--bg-sidebar)', borderColor: 'var(--border-hairline)' }}
      >
        <div className="space-y-4">
          {/* Brand Header */}
          <div className="flex items-center justify-between px-1.5 pt-0.5">
            <div className="flex items-center gap-2">
              <svg width="20" height="20" viewBox="0 0 20 20" fill="none">
                <rect width="20" height="20" rx="5" fill="var(--cta-bg)" />
                <path d="M10 5V12.5" stroke="var(--cta-text)" strokeWidth="1.8" strokeLinecap="round" />
                <path d="M6.8 9.8L10 13L13.2 9.8" stroke="var(--cta-text)" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
                <path d="M6.2 15.2H13.8" stroke="var(--cta-text)" strokeWidth="1.6" strokeLinecap="round" />
              </svg>
              <div>
                <div className="text-xs font-semibold" style={{ color: 'var(--text-primary)' }}>
                  ModelDock
                </div>
                <div className="text-[11px] font-mono-tech" style={{ color: 'var(--text-muted)' }}>
                  v0.1.0-portable
                </div>
              </div>
            </div>
            {paths?.portable_mode && (
              <span className="badge-neutral px-1.5 py-0.5 rounded-full text-[10px] uppercase tracking-wider">
                Portable
              </span>
            )}
          </div>

          <nav className="flex md:flex-col gap-1 overflow-x-auto md:overflow-visible">
            {[
              { id: 'overview', label: 'Overview', icon: SquaresFour },
              { id: 'discover', label: 'Discover & Links', icon: MagnifyingGlass },
              { id: 'downloads', label: 'Downloads', icon: DownloadSimple, badge: activeDlCount || undefined },
              { id: 'library', label: 'Library', icon: Books, badge: library.length || undefined },
              { id: 'apps', label: 'Apps & Agents', icon: HardDrives },
              { id: 'settings', label: 'Settings', icon: GearSix },
            ].map((item) => {
              const Icon = item.icon;
              return (
                <button
                  key={item.id}
                  onClick={() => setView(item.id as ViewKey)}
                  className={`nav-item flex items-center justify-between gap-2 px-2.5 py-2 text-xs whitespace-nowrap ${
                    view === item.id ? 'active' : ''
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <Icon size={16} weight={view === item.id ? 'fill' : 'regular'} />
                    {item.label}
                  </span>
                  {item.badge !== undefined && (
                    <span className="badge-neutral font-mono-tech text-[11px] px-1.5 rounded">
                      {item.badge}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Bottom Machine Summary */}
        <div className="hidden md:block pt-3 space-y-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
          <div className="text-[11px] uppercase tracking-wider font-medium px-1" style={{ color: 'var(--text-muted)' }}>
            This Machine
          </div>
          <div className="flat-card p-2.5 space-y-1.5 text-xs">
            <div className="font-medium truncate" style={{ color: 'var(--text-primary)' }}>
              {primaryGpu ? primaryGpu.name : 'CPU Only'}
            </div>
            <div className="flex justify-between font-mono-tech text-[11px]" style={{ color: 'var(--text-muted)' }}>
              <span>{hw?.primary_vram_gb ? `${hw.primary_vram_gb.toFixed(1)} GB VRAM` : 'No CUDA'}</span>
              <span>{hw ? `${hw.ram_total_gb.toFixed(0)} GB RAM` : '--'}</span>
            </div>
            {libDrive && (
              <div
                className="flex justify-between text-[11px] pt-1 font-mono-tech"
                style={{ borderTop: '1px solid var(--border-hairline)', color: 'var(--text-muted)' }}
              >
                <span>{libDrive.name} Free</span>
                <span style={{ color: 'var(--text-primary)' }}>{libDrive.free_gb.toFixed(1)} GB</span>
              </div>
            )}
          </div>
          <div className="flex items-center justify-between text-[11px] px-1" style={{ color: 'var(--text-muted)' }}>
            <span>HF Auth</span>
            <span className={`${settings?.has_hf_token ? 'badge-ok' : 'badge-warn'} px-2 py-0.5 rounded-full`}>
              {settings?.has_hf_token ? 'Token Set' : 'No Token'}
            </span>
          </div>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 min-w-0 overflow-y-auto p-5 sm:p-7">
        <div className="max-w-[1320px] mx-auto">
          {/* OVERVIEW */}
          {view === 'overview' && (
            <div className="space-y-6 fade-in">
              <div className="flex flex-wrap items-end justify-between gap-3">
                <div className="space-y-1">
                  <h1 className="font-editorial text-2xl sm:text-3xl font-normal">
                    Install any model. Run it anywhere.
                  </h1>
                  <p className="text-sm max-w-2xl" style={{ color: 'var(--text-muted)' }}>
                    Paste a Hugging Face org, model repo, GitHub node, Ollama tag, or direct URL. ModelDock checks this PC first and wires files cleanly into your apps.
                  </p>
                </div>
                <button onClick={() => void refreshAll()} className="btn-secondary px-3 py-1.5 text-xs inline-flex items-center gap-1.5">
                  <ArrowsClockwise size={14} weight="bold" />
                  Rescan PC
                </button>
              </div>

              {/* Quick Paste Link Bar */}
              <div className="flat-card p-4 space-y-2.5">
                <div className="flex flex-col sm:flex-row gap-2">
                  <div className="flex-1 input-box px-3 py-2 flex items-center gap-2 min-w-0">
                    <LinkSimple size={15} style={{ color: 'var(--text-muted)' }} className="shrink-0" />
                    <input
                      value={linkInput}
                      onChange={(e) => setLinkInput(e.target.value)}
                      onKeyDown={(e) => e.key === 'Enter' && handleSubmitDiscoverInput()}
                      placeholder="Search by name/tags (ideogram gguf, flux lora) or paste HF / Civitai / GitHub URL"
                      className="w-full bg-transparent text-xs sm:text-sm font-mono-tech outline-none"
                    />
                  </div>
                  <button
                    onClick={() => handleSubmitDiscoverInput()}
                    disabled={resolving || searching}
                    className="btn-primary px-4 py-2 text-xs font-medium whitespace-nowrap"
                  >
                    {resolving ? 'Resolving...' : searching ? 'Searching...' : looksLikeUrlOrRef(linkInput) ? 'Inspect Link' : 'Search Models'}
                  </button>
                </div>
                <div className="flex flex-wrap items-center gap-2 text-xs" style={{ color: 'var(--text-muted)' }}>
                  <span>Try:</span>
                  {[
                    { label: 'Search: ideogram gguf', run: () => { setLinkInput('ideogram'); setSearchType('gguf'); void handleSearch({ query: 'ideogram', typeFilter: 'gguf' }); } },
                    { label: 'Search: flux lora', run: () => { setLinkInput('flux'); setSearchType('lora'); void handleSearch({ query: 'flux', typeFilter: 'lora' }); } },
                    { label: 'Search: text encoder', run: () => { setLinkInput(''); setSearchType('text_encoder'); void handleSearch({ query: '', typeFilter: 'text_encoder' }); } },
                    { label: 'Search: qwen3 gguf', run: () => { setLinkInput('qwen3'); setSearchType('gguf_llm'); void handleSearch({ query: 'qwen3', typeFilter: 'gguf_llm' }); } },
                    { label: 'ideogram-ai', run: () => void handleResolve('https://huggingface.co/ideogram-ai') },
                    { label: 'civitai/models/264290', run: () => void handleResolve('https://civitai.com/models/264290') },
                  ].map((ex) => (
                    <button
                      key={ex.label}
                      onClick={ex.run}
                      className="badge-neutral px-2 py-0.5 rounded font-mono-tech cursor-pointer hover:opacity-80"
                    >
                      {ex.label}
                    </button>
                  ))}
                </div>
              </div>

              {/* Bento Hardware + Apps */}
              <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
                <div className="flat-card p-4 lg:col-span-5 space-y-3">
                  <div className="flex items-center justify-between">
                    <h2 className="text-xs uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                      Detected Hardware
                    </h2>
                    {hw && (
                      <span
                        className={`${
                          hw.primary_vram_gb >= 16
                            ? 'badge-ok'
                            : hw.primary_vram_gb >= 6
                              ? 'badge-warn'
                              : 'badge-err'
                        } px-2 py-0.5 rounded-full text-xs`}
                      >
                        {hw.tier_label}
                      </span>
                    )}
                  </div>
                  <div>
                    <div className="text-base font-semibold" style={{ color: 'var(--text-primary)' }}>
                      {primaryGpu ? primaryGpu.name : 'No discrete GPU detected'}
                    </div>
                    <div className="text-xs font-mono-tech mt-0.5" style={{ color: 'var(--text-muted)' }}>
                      {primaryGpu
                        ? `${primaryGpu.vram_total_mb} MiB VRAM${primaryGpu.driver_version ? ` · Driver ${primaryGpu.driver_version}` : ''}${primaryGpu.cuda_version ? ` · CUDA ${primaryGpu.cuda_version}` : ''}`
                        : `${hw?.cpu_cores ?? 0} cores · ${hw?.ram_total_gb ?? 0} GB RAM`}
                    </div>
                  </div>
                  <div className="pt-2 space-y-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                    <div className="text-xs font-medium" style={{ color: 'var(--text-muted)' }}>
                      Drive Free Space
                    </div>
                    {hw?.drives.map((d) => {
                      const usedPct = Math.min(100, Math.round(((d.total_bytes - d.free_bytes) / d.total_bytes) * 100));
                      const cls = d.free_gb < 10 ? 'progress-err' : d.free_gb < 45 ? 'progress-warn' : '';
                      return (
                        <div key={d.name} className="space-y-1">
                          <div className="flex justify-between text-xs font-mono-tech">
                            <span>{d.name}</span>
                            <span style={{ color: 'var(--text-muted)' }}>
                              {d.free_gb.toFixed(1)} GB free / {d.total_gb.toFixed(0)} GB
                            </span>
                          </div>
                          <div className="progress-track h-1.5">
                            <div className={`progress-fill ${cls}`} style={{ width: `${usedPct}%` }} />
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                <div className="flat-card p-4 lg:col-span-7 space-y-3">
                  <div className="flex items-center justify-between">
                    <h2 className="text-xs uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                      Detected Apps &amp; Runtimes
                    </h2>
                    <button onClick={() => setView('apps')} className="text-xs underline cursor-pointer" style={{ color: 'var(--info-fg)' }}>
                      Manage integrations
                    </button>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 text-xs">
                    <div className="p-3 rounded-md flex flex-col justify-between gap-2" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                      <div className="space-y-1">
                        <div className="flex items-center justify-between">
                          <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>ComfyUI</span>
                          <span className={`${comfyTarget ? 'badge-ok' : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                            {comfyTarget ? 'Ready' : 'Not Found'}
                          </span>
                        </div>
                        <div className="font-mono-tech truncate" style={{ color: 'var(--text-muted)' }}>
                          {comfyTarget ? comfyTarget.root_path : 'Not installed yet'}
                        </div>
                        {comfyTarget && (
                          <div style={{ color: 'var(--text-muted)' }}>
                            {comfyTarget.existing_custom_nodes.length} custom nodes · {comfyTarget.reusable_assets.length} assets
                          </div>
                        )}
                      </div>
                      <div className="flex items-center justify-end gap-1.5 pt-1" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                        {comfyTarget ? (
                          <>
                            <button
                              disabled={checkingUpdate === 'comfyui' || installingTool === 'comfyui'}
                              onClick={() => void handleCheckUpdate('comfyui')}
                              className="btn-secondary px-2.5 py-1 text-[11px]"
                            >
                              {checkingUpdate === 'comfyui' ? 'Checking...' : installingTool === 'comfyui' ? 'Updating...' : 'Update'}
                            </button>
                            <button
                              onClick={() =>
                                setDeleteToolModal({
                                  tool: 'comfyui',
                                  label: 'ComfyUI',
                                  detail: comfyTarget.root_path,
                                })
                              }
                              className="badge-err px-2.5 py-1 rounded-md text-[11px] font-medium cursor-pointer hover:opacity-90"
                            >
                              Delete
                            </button>
                          </>
                        ) : (
                          <button
                            disabled={installingTool === 'comfyui'}
                            onClick={() => void handleInstallTool('comfyui', 'ComfyUI')}
                            className="btn-primary px-2.5 py-1 text-[11px]"
                          >
                            {installingTool === 'comfyui' ? 'Installing...' : 'Install'}
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="p-3 rounded-md flex flex-col justify-between gap-2" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                      <div className="space-y-1">
                        <div className="flex items-center justify-between">
                          <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>Ollama</span>
                          <span className={`${ollamaTarget ? (ollamaTarget.healthy ? 'badge-ok' : 'badge-warn') : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                            {ollamaTarget ? ollamaTarget.version || 'Installed' : 'Not Found'}
                          </span>
                        </div>
                        <div className="font-mono-tech truncate" style={{ color: 'var(--text-muted)' }}>
                          {settings?.ollama_endpoint}
                        </div>
                        {ollamaTarget && (
                          <div style={{ color: 'var(--text-muted)' }}>
                            {ollamaTarget.existing_models_summary.length} models indexed
                          </div>
                        )}
                      </div>
                      <div className="flex items-center justify-end gap-1.5 pt-1" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                        {ollamaTarget ? (
                          <>
                            <button
                              disabled={checkingUpdate === 'ollama' || installingTool === 'ollama'}
                              onClick={() => void handleCheckUpdate('ollama')}
                              className="btn-secondary px-2.5 py-1 text-[11px]"
                            >
                              {checkingUpdate === 'ollama' ? 'Checking...' : installingTool === 'ollama' ? 'Updating...' : 'Update'}
                            </button>
                            <button
                              onClick={() =>
                                setDeleteToolModal({
                                  tool: 'ollama',
                                  label: 'Ollama',
                                  detail: ollamaTarget.root_path,
                                })
                              }
                              className="badge-err px-2.5 py-1 rounded-md text-[11px] font-medium cursor-pointer hover:opacity-90"
                            >
                              Delete
                            </button>
                          </>
                        ) : (
                          <button
                            disabled={installingTool === 'ollama'}
                            onClick={() => void handleInstallTool('ollama', 'Ollama Portable')}
                            className="btn-primary px-2.5 py-1 text-[11px]"
                          >
                            {installingTool === 'ollama' ? 'Installing...' : 'Install'}
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="p-3 rounded-md flex flex-col justify-between gap-2" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                      <div className="space-y-1">
                        <div className="flex items-center justify-between">
                          <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>Python / Diffusers</span>
                          <span className={`${uvStatus.installed ? 'badge-ok' : 'badge-info'} px-2 py-0.5 rounded-full text-[11px]`}>
                            {uvStatus.installed ? 'uv Ready' : 'On-Demand'}
                          </span>
                        </div>
                        <div className="font-mono-tech truncate" style={{ color: 'var(--text-muted)' }}>
                          {venvs.length} managed venv(s)
                        </div>
                        <div style={{ color: 'var(--text-muted)' }}>System Python untouched</div>
                      </div>
                      <div className="flex items-center justify-end gap-1.5 pt-1" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                        {uvStatus.installed || venvs.length > 0 ? (
                          <>
                            <button
                              disabled={checkingUpdate === 'diffusers' || installingTool === 'diffusers'}
                              onClick={() => void handleCheckUpdate('diffusers')}
                              className="btn-secondary px-2.5 py-1 text-[11px]"
                            >
                              {checkingUpdate === 'diffusers' ? 'Checking...' : installingTool === 'diffusers' ? 'Updating...' : 'Update'}
                            </button>
                            <button
                              onClick={() =>
                                setDeleteToolModal({
                                  tool: 'diffusers',
                                  label: 'Python / Diffusers Venvs',
                                  detail: venvs.length > 0 ? venvs.map((v) => v.path).join('\n') : uvStatus.path,
                                })
                              }
                              className="badge-err px-2.5 py-1 rounded-md text-[11px] font-medium cursor-pointer hover:opacity-90"
                            >
                              Delete
                            </button>
                          </>
                        ) : (
                          <button
                            disabled={installingTool === 'diffusers'}
                            onClick={() => void handleInstallTool('diffusers', 'Python / Diffusers Venv')}
                            className="btn-primary px-2.5 py-1 text-[11px]"
                          >
                            {installingTool === 'diffusers' ? 'Installing...' : 'Install'}
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="p-3 rounded-md flex flex-col justify-between gap-2" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                      <div className="space-y-1">
                        <div className="flex items-center justify-between">
                          <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>Agent Bridge (MCP)</span>
                          <span className="badge-neutral px-2 py-0.5 rounded-full text-[11px]">Built-in</span>
                        </div>
                        <div className="font-mono-tech truncate" style={{ color: 'var(--text-muted)' }}>
                          ModelDock.exe --mcp
                        </div>
                        <div style={{ color: 'var(--text-muted)' }}>Claude, Cursor, Antigravity</div>
                      </div>
                      <div className="flex items-center justify-end gap-1.5 pt-1" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                        <button
                          disabled={installingTool === 'mcp'}
                          onClick={() => void handleInstallTool('mcp', 'MCP Config')}
                          className="btn-secondary px-2.5 py-1 text-[11px]"
                        >
                          Export Config
                        </button>
                      </div>
                    </div>
                  </div>
                </div>
              </div>

              {/* Basic Requirements Installer */}
              {basicReqs.length > 0 && (
                <div className="flat-card p-4 space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <h2 className="text-xs uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                        Basic Requirements
                      </h2>
                      <p className="text-xs mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Core runtimes and system libraries needed to run local AI tools smoothly on any PC.
                      </p>
                    </div>
                    <button
                      onClick={() => void api.checkBasicRequirements().then(setBasicReqs)}
                      className="btn-secondary px-2.5 py-1 text-xs inline-flex items-center gap-1"
                    >
                      <ArrowsClockwise size={12} weight="bold" />
                      Recheck
                    </button>
                  </div>
                  <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-2.5 text-xs">
                    {basicReqs.map((req) => (
                      <div
                        key={req.id}
                        className="p-3 rounded-md flex flex-col justify-between gap-2"
                        style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                      >
                        <div className="space-y-1">
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-semibold truncate" style={{ color: 'var(--text-primary)' }}>
                              {req.name}
                            </span>
                            <span
                              className={`${req.installed ? 'badge-ok' : 'badge-warn'} px-2 py-0.5 rounded-full text-[11px] shrink-0`}
                            >
                              {req.installed ? req.version || 'Installed' : 'Missing'}
                            </span>
                          </div>
                          <div className="leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                            {req.description}
                          </div>
                          <div className="font-mono-tech text-[11px] truncate" style={{ color: 'var(--text-muted)' }}>
                            {req.source}
                          </div>
                        </div>
                        <div className="flex items-center justify-end pt-1.5" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                          {req.can_install ? (
                            <button
                              disabled={installingReq === req.id}
                              onClick={() => void handleInstallBasicReq(req)}
                              className={`${req.installed ? 'btn-secondary' : 'btn-primary'} px-2.5 py-1 text-[11px]`}
                            >
                              {installingReq === req.id ? 'Installing...' : req.action_label}
                            </button>
                          ) : (
                            <span className="badge-neutral px-2 py-0.5 rounded-full text-[11px]">
                              {req.action_label}
                            </span>
                          )}
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {/* Starter Recipes */}
              <div className="space-y-2.5">
                <h2 className="text-xs uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                  Verified Starter Recipes
                </h2>
                <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                  {recipes.map((r) => {
                    const fits = hw && hw.primary_vram_gb >= r.min_vram_gb;
                    return (
                      <div
                        key={r.id}
                        className="flat-card flat-card-interactive p-4 flex flex-col justify-between gap-3"
                      >
                        <div className="space-y-1.5">
                          <div className="flex items-center justify-between gap-2">
                            <span className="badge-info px-2 py-0.5 rounded-full text-[11px]">
                              {r.target_app}
                            </span>
                            <span className={`${fits ? 'badge-ok' : 'badge-warn'} px-2 py-0.5 rounded-full text-[11px]`}>
                              {r.min_vram_gb}+ GB VRAM
                            </span>
                          </div>
                          <div className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                            {r.title}
                          </div>
                          <p className="text-xs leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                            {r.description}
                          </p>
                        </div>
                        <div
                          className="pt-2.5 flex items-center justify-between text-xs"
                          style={{ borderTop: '1px solid var(--border-hairline)' }}
                        >
                          <span className="font-mono-tech" style={{ color: 'var(--text-muted)' }}>
                            {r.gated ? 'Gated (HF token)' : 'Public weights'}
                          </span>
                          <button
                            onClick={() => void handleReviewRecipe(r.id)}
                            disabled={planBusy}
                            className="btn-primary px-3 py-1 text-xs font-medium"
                          >
                            Review Plan
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>
          )}

          {/* DISCOVER & LINKS */}
          {view === 'discover' && (
            <div className="space-y-4 fade-in">
              <div className="flex flex-col sm:flex-row gap-2">
                <div className="flex-1 input-box px-3 py-2 flex items-center gap-2 min-w-0">
                  <MagnifyingGlass size={15} style={{ color: 'var(--text-muted)' }} className="shrink-0" />
                  <input
                    ref={linkInputRef}
                    value={linkInput}
                    onChange={(e) => setLinkInput(e.target.value)}
                    onKeyDown={(e) => e.key === 'Enter' && handleSubmitDiscoverInput()}
                    placeholder="Search models, checkpoints, LoRAs, GGUFs by name/tags — or paste any URL"
                    className="w-full bg-transparent text-xs sm:text-sm font-mono-tech outline-none"
                  />
                </div>
                <button
                  onClick={() => handleSubmitDiscoverInput()}
                  disabled={resolving || searching}
                  className="btn-primary px-4 py-2 text-xs font-medium whitespace-nowrap"
                >
                  {resolving ? 'Resolving...' : searching ? 'Searching...' : looksLikeUrlOrRef(linkInput) ? 'Resolve URL' : 'Search'}
                </button>
                <button
                  onClick={() => void handleSearch()}
                  disabled={searching}
                  className="btn-secondary px-3 py-2 text-xs whitespace-nowrap"
                >
                  Browse All
                </button>
              </div>

              {/* Search Filters Bar */}
              <div className="flat-card p-3.5 space-y-3 text-xs">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="font-medium mr-1" style={{ color: 'var(--text-muted)' }}>Type:</span>
                  {[
                    { id: 'all', label: 'All' },
                    { id: 'checkpoint', label: 'Checkpoint' },
                    { id: 'lora', label: 'LoRA' },
                    { id: 'text_encoder', label: 'Text Encoder' },
                    { id: 'safetensors', label: 'SafeTensors' },
                    { id: 'gguf', label: 'GGUF' },
                    { id: 'gguf_llm', label: 'GGUF LLM' },
                    { id: 'gguf_diffusion', label: 'GGUF Diff.' },
                    { id: 'vae', label: 'VAE' },
                    { id: 'controlnet', label: 'ControlNet' },
                    { id: 'embedding', label: 'Embedding' },
                    { id: 'llm', label: 'LLM' },
                  ].map((tp) => (
                    <button
                      key={tp.id}
                      onClick={() => {
                        setSearchType(tp.id);
                        void handleSearch({ typeFilter: tp.id });
                      }}
                      className={`${searchType === tp.id ? 'btn-primary' : 'btn-secondary'} px-2.5 py-1 text-[11px] whitespace-nowrap`}
                    >
                      {tp.label}
                    </button>
                  ))}
                </div>

                <div className="grid grid-cols-1 md:grid-cols-12 gap-2.5">
                  <div className="md:col-span-5">
                    <input
                      value={searchTags}
                      onChange={(e) => setSearchTags(e.target.value)}
                      onKeyDown={(e) => e.key === 'Enter' && void handleSearch({ tagFilter: searchTags })}
                      placeholder="Tags (comma-separated): comfyui, style, image-to-image"
                      className="w-full input-box px-2.5 py-1.5 font-mono-tech text-xs"
                    />
                  </div>
                  <div className="md:col-span-2">
                    <select
                      value={searchSource}
                      onChange={(e) => {
                        setSearchSource(e.target.value);
                        void handleSearch({ sourceFilter: e.target.value });
                      }}
                      className="w-full input-box px-2 py-1.5 text-xs"
                    >
                      <option value="all">All Sources</option>
                      <option value="huggingface">Hugging Face</option>
                      <option value="civitai">Civitai</option>
                    </select>
                  </div>
                  <div className="md:col-span-3">
                    <select
                      value={searchBase}
                      onChange={(e) => {
                        setSearchBase(e.target.value);
                        void handleSearch({ baseModelFilter: e.target.value });
                      }}
                      className="w-full input-box px-2 py-1.5 text-xs"
                    >
                      <option value="all">Any Base Model</option>
                      <option value="Ideogram">Ideogram</option>
                      <option value="Flux.1 D">Flux.1 D</option>
                      <option value="SDXL 1.0">SDXL 1.0</option>
                      <option value="Pony">Pony</option>
                      <option value="Illustrious">Illustrious</option>
                      <option value="Wan Video">Wan Video</option>
                      <option value="SD 1.5">SD 1.5</option>
                    </select>
                  </div>
                  <div className="md:col-span-2">
                    <select
                      value={searchSort}
                      onChange={(e) => {
                        setSearchSort(e.target.value);
                        void handleSearch({ sort: e.target.value });
                      }}
                      className="w-full input-box px-2 py-1.5 text-xs"
                    >
                      <option value="downloads">Downloads</option>
                      <option value="likes">Most Liked</option>
                      <option value="newest">Newest</option>
                    </select>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  <span style={{ color: 'var(--text-muted)' }}>Quick tags:</span>
                  {['ideogram', 'flux', 'sdxl', 'pony', 'qwen', 'wan', 'text-encoder', 'comfyui', 'image-to-image', 'style', 'photorealistic'].map((tg) => (
                    <button
                      key={tg}
                      onClick={() => {
                        const next = searchTags.toLowerCase().includes(tg)
                          ? searchTags
                          : searchTags.trim()
                            ? `${searchTags.trim()}, ${tg}`
                            : tg;
                        setSearchTags(next);
                        void handleSearch({ tagFilter: next });
                      }}
                      className="badge-neutral px-2 py-0.5 rounded-full font-mono-tech text-[11px] cursor-pointer hover:opacity-80"
                    >
                      #{tg}
                    </button>
                  ))}
                  {searchTags.trim() && (
                    <button
                      onClick={() => {
                        setSearchTags('');
                        void handleSearch({ tagFilter: '' });
                      }}
                      className="underline cursor-pointer text-[11px] ml-1"
                      style={{ color: 'var(--err-fg)' }}
                    >
                      Clear tags
                    </button>
                  )}
                </div>
              </div>

              {resolveErr && (
                <div className="badge-err p-3 rounded-md text-xs flex items-center gap-2">
                  <Warning size={15} weight="bold" />
                  <span>{resolveErr}</span>
                </div>
              )}

              {/* Search Results Grid */}
              {!resolved && searchResp && (
                <div className="space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                      {searchResp.results.length} results
                      <span className="font-normal font-mono-tech ml-2" style={{ color: 'var(--text-muted)' }}>
                        ({searchResp.hf_count} Hugging Face · {searchResp.civitai_count} Civitai)
                      </span>
                    </div>
                  </div>
                  {searchResp.warnings.map((w, i) => (
                    <div key={i} className="badge-warn px-3 py-2 rounded-md text-xs">{w}</div>
                  ))}
                  {searchResp.results.length === 0 ? (
                    <div className="flat-card p-6 text-center text-xs" style={{ color: 'var(--text-muted)' }}>
                      No models matched your search and filters. Try broadening the query, tags, or type.
                    </div>
                  ) : (
                    <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
                      {searchResp.results.map((r) => (
                        <div
                          key={r.id}
                          className="flat-card flat-card-interactive p-3 flex flex-col sm:flex-row gap-3.5 text-xs"
                        >
                          <SearchThumbnailConveyor
                            urls={r.image_urls || []}
                            alt={r.title}
                            compactSquare
                          />
                          <div className="flex-1 min-w-0 flex flex-col justify-between gap-2.5">
                            <div className="space-y-2 min-w-0">
                              <div className="flex items-start justify-between gap-2">
                                <div className="min-w-0">
                                  <div
                                    className="text-sm font-semibold truncate"
                                    style={{ color: 'var(--text-primary)' }}
                                    title={r.title}
                                  >
                                    {r.title}
                                  </div>
                                  <div
                                    className="font-mono-tech text-[11px] truncate"
                                    style={{ color: 'var(--text-muted)' }}
                                  >
                                    {r.subtitle}
                                  </div>
                                </div>
                                <div className="flex items-center gap-1.5 shrink-0">
                                  <span
                                    className={`${
                                      r.source === 'huggingface' ? 'badge-info' : 'badge-neutral'
                                    } px-2 py-0.5 rounded text-[11px] font-medium`}
                                  >
                                    {r.source === 'huggingface' ? 'HF' : 'Civitai'}
                                  </span>
                                  {r.gated && (
                                    <span className="badge-err px-2 py-0.5 rounded text-[11px] font-medium">
                                      Gated
                                    </span>
                                  )}
                                </div>
                              </div>

                              <div className="flex flex-wrap items-center gap-1.5">
                                <span className="badge-neutral px-2.5 py-0.5 rounded-full text-[11px] font-mono-tech">
                                  {r.model_kind}
                                </span>
                                {r.base_model && (
                                  <span className="badge-ok px-2.5 py-0.5 rounded-full text-[11px]">
                                    {r.base_model}
                                  </span>
                                )}
                                {(r.size_label || r.size_hint_bytes) && (
                                  <span className="badge-warn px-2.5 py-0.5 rounded-full text-[11px] font-mono-tech">
                                    {r.size_label || `~${formatBytes(r.size_hint_bytes || 0)}`}
                                  </span>
                                )}
                              </div>

                              {r.tags.length > 0 && (
                                <div className="flex flex-wrap gap-1.5">
                                  {r.tags.slice(0, 5).map((tg) => (
                                    <button
                                      key={tg}
                                      onClick={() => {
                                        setSearchTags(tg);
                                        void handleSearch({ tagFilter: tg });
                                      }}
                                      className="text-[11px] font-mono-tech px-2 py-0.5 rounded cursor-pointer hover:opacity-80"
                                      style={{
                                        background: 'var(--bg-canvas)',
                                        color: 'var(--text-muted)',
                                        border: '1px solid var(--border-hairline)',
                                      }}
                                    >
                                      #{tg}
                                    </button>
                                  ))}
                                </div>
                              )}
                            </div>

                            <div
                              className="pt-2.5 flex flex-wrap items-center justify-between gap-2"
                              style={{ borderTop: '1px solid var(--border-hairline)' }}
                            >
                              <div
                                className="font-mono-tech text-[11px] truncate"
                                style={{ color: 'var(--text-muted)' }}
                              >
                                {formatCount(r.downloads)} downloads · {formatCount(r.likes)} likes
                              </div>
                              <button
                                onClick={() => void handleResolve(r.url)}
                                disabled={resolving}
                                className="btn-primary px-3.5 py-1.5 text-xs font-medium whitespace-nowrap shrink-0"
                              >
                                Inspect &amp; Install
                              </button>
                            </div>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {!resolved && !searchResp && !resolving && !searching && !resolveErr && (
                <div className="flat-card p-6 text-center space-y-2 text-xs" style={{ color: 'var(--text-muted)' }}>
                  <p className="text-sm font-medium" style={{ color: 'var(--text-primary)' }}>
                    Search Hugging Face &amp; Civitai by name, type, or tags — or paste any link
                  </p>
                  <p>
                    Click any <span className="font-mono-tech">Type</span> pill or <span className="font-mono-tech">#tag</span> above, or type <span className="font-mono-tech">ideogram gguf</span>, <span className="font-mono-tech">flux lora</span>, or <span className="font-mono-tech">qwen3</span>.
                  </p>
                </div>
              )}

              {resolved && searchResp && (
                <button
                  onClick={() => { setResolved(null); setSelectedItem(null); }}
                  className="btn-secondary px-3 py-1.5 text-xs"
                >
                  Back to Search Results ({searchResp.results.length})
                </button>
              )}

              {resolved && (
                <>
                  <div className="flat-card p-4 flex flex-wrap items-center justify-between gap-3">
                    <div className="space-y-1 min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <h1 className="font-editorial text-xl font-normal">{resolved.title}</h1>
                        <span className="badge-neutral px-2 py-0.5 rounded-full text-[11px]">{resolved.kind}</span>
                        {resolved.gated_any && (
                          <span className="badge-err px-2 py-0.5 rounded-full text-[11px]">Gated Repos</span>
                        )}
                      </div>
                      <p className="text-xs" style={{ color: 'var(--text-muted)' }}>{resolved.subtitle}</p>
                    </div>
                    <div className="flex items-center gap-2 flex-wrap">
                      <select
                        value={targetApp}
                        onChange={(e) => setTargetApp(e.target.value)}
                        className="input-box px-2.5 py-1.5 text-xs"
                      >
                        <option value="comfyui">Target: ComfyUI</option>
                        <option value="ollama">Target: Ollama (auto-import GGUF)</option>
                        <option value="lmstudio">Target: LM Studio (link GGUF)</option>
                        <option value="diffusers">Target: Standalone Diffusers</option>
                        <option value="library">Target: Library Only</option>
                      </select>
                      <button
                        onClick={() => void api.openExternalUrl(resolved.source_url).catch((e) => notify(String(e)))}
                        className="btn-secondary px-3 py-1.5 text-xs inline-flex items-center gap-1"
                      >
                        <ArrowSquareOut size={13} weight="bold" />
                        Open Source
                      </button>
                    </div>
                  </div>

                  {resolved.matching_recipes.length > 0 && (
                    <div className="space-y-2">
                      <div className="text-xs uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                        Recommended Recipes for This Source
                      </div>
                      <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                        {resolved.matching_recipes.map((r) => (
                          <div key={r.id} className="flat-card p-3.5 flex items-center justify-between gap-3">
                            <div className="min-w-0">
                              <div className="text-xs font-semibold truncate" style={{ color: 'var(--text-primary)' }}>
                                {r.title}
                              </div>
                              <div className="text-xs truncate mt-0.5" style={{ color: 'var(--text-muted)' }}>
                                {r.description}
                              </div>
                            </div>
                            <button
                              onClick={() => void handleReviewRecipe(r.id)}
                              disabled={planBusy}
                              className="btn-primary px-3 py-1.5 text-xs shrink-0"
                            >
                              Use Recipe
                            </button>
                          </div>
                        ))}
                      </div>
                    </div>
                  )}

                  {/* Resolved Models Table */}
                  <div className="flat-card overflow-hidden">
                    <div className="overflow-x-auto">
                      <table className="w-full text-left border-collapse min-w-[680px]">
                        <thead>
                          <tr
                            className="text-[11px] uppercase tracking-wider"
                            style={{ background: 'var(--bg-canvas)', borderBottom: '1px solid var(--border-hairline)', color: 'var(--text-muted)' }}
                          >
                            <th className="py-2.5 px-4 font-medium">Repository</th>
                            <th className="py-2.5 px-3 font-medium">Task</th>
                            <th className="py-2.5 px-3 font-medium">Runtime</th>
                            <th className="py-2.5 px-3 font-medium">Est. Size</th>
                            <th className="py-2.5 px-3 font-medium">This PC</th>
                            <th className="py-2.5 px-4 font-medium text-right">Action</th>
                          </tr>
                        </thead>
                        <tbody className="text-xs">
                          {resolved.items.map((item, idx) => (
                            <tr
                              key={item.id}
                              onClick={() => {
                                setSelectedItem(item);
                                setSelectedFiles(item.files.filter((f) => f.selected_by_default).map((f) => f.path));
                              }}
                              className="cursor-pointer transition"
                              style={{
                                borderTop: idx > 0 ? '1px solid var(--border-hairline)' : undefined,
                                background: selectedItem?.id === item.id ? 'var(--bg-subtle)' : undefined,
                              }}
                            >
                              <td className="py-3 px-4">
                                <div className="font-medium flex items-center gap-1.5 flex-wrap" style={{ color: 'var(--text-primary)' }}>
                                  <span>{item.name}</span>
                                  {item.model_kind === 'lora' && (
                                    <span className="badge-info px-1.5 py-0.2 rounded text-[11px]">LoRA</span>
                                  )}
                                  {item.base_model && (
                                    <span className="badge-neutral px-1.5 py-0.2 rounded text-[11px]">
                                      {item.base_model}
                                    </span>
                                  )}
                                  {item.gated && <span className="badge-err px-1.5 py-0.2 rounded text-[11px]">Gated</span>}
                                  {item.precision_hint && (
                                    <span className="badge-neutral px-1.5 py-0.2 rounded font-mono-tech text-[11px]">
                                      {item.precision_hint}
                                    </span>
                                  )}
                                </div>
                                <div className="font-mono-tech text-[11px] mt-0.5" style={{ color: 'var(--text-muted)' }}>
                                  {item.repo_id}
                                </div>
                              </td>
                              <td className="py-3 px-3 whitespace-nowrap" style={{ color: 'var(--text-muted)' }}>
                                {item.pipeline_tag}
                              </td>
                              <td className="py-3 px-3 whitespace-nowrap">
                                <span className="badge-info px-2 py-0.5 rounded-full text-[11px]">
                                  {item.runtime_hint}
                                </span>
                              </td>
                              <td className="py-3 px-3 font-mono-tech whitespace-nowrap">
                                {formatBytes(item.total_size_bytes)}
                              </td>
                              <td className="py-3 px-3 whitespace-nowrap">
                                <span className={`${verdictBadgeClass(item.compatibility.verdict)} px-2 py-0.5 rounded-full text-[11px]`}>
                                  {item.compatibility.verdict_label}
                                </span>
                              </td>
                              <td className="py-3 px-4 text-right whitespace-nowrap">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void handleReviewModel(item);
                                  }}
                                  disabled={planBusy}
                                  className="btn-primary px-3 py-1.5 text-xs font-medium"
                                >
                                  Review Plan
                                </button>
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  </div>

                  {/* LoRA Metadata, Trigger Words & Subfolder */}
                  {selectedItem && (selectedItem.model_kind === 'lora' || selectedItem.trigger_words.length > 0) && (
                    <div className="flat-card p-3.5 flex flex-col md:flex-row md:items-center justify-between gap-3 text-xs">
                      <div className="space-y-1.5 min-w-0">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                            LoRA Details
                          </span>
                          {selectedItem.base_model && (
                            <span className="badge-neutral px-2 py-0.5 rounded-full">
                              Base: {selectedItem.base_model}
                            </span>
                          )}
                        </div>
                        {selectedItem.trigger_words.length > 0 ? (
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span style={{ color: 'var(--text-muted)' }}>Triggers:</span>
                            {selectedItem.trigger_words.map((tw) => (
                              <span key={tw} className="badge-info px-2 py-0.5 rounded-full font-mono-tech text-[11px]">
                                {tw}
                              </span>
                            ))}
                            <button
                              onClick={() => copyToClipboard('tw', selectedItem.trigger_words.join(', '))}
                              className="btn-secondary px-2 py-0.5 text-[11px]"
                            >
                              {copiedKey === 'tw' ? 'Copied' : 'Copy'}
                            </button>
                          </div>
                        ) : (
                          <div style={{ color: 'var(--text-muted)' }}>No trigger words required.</div>
                        )}
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <label style={{ color: 'var(--text-muted)' }} className="whitespace-nowrap">
                          loras/ subfolder:
                        </label>
                        <input
                          value={loraSubfolder}
                          onChange={(e) => setLoraSubfolder(e.target.value)}
                          placeholder="optional, e.g. flux"
                          className="w-36 input-box px-2.5 py-1.5 font-mono-tech text-xs"
                        />
                      </div>
                    </div>
                  )}

                  {/* Extra Requirements Preview Strip */}
                  {selectedItem && liveCompanions.length > 0 && (
                    <div
                      className="flat-card p-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-3 text-xs"
                      style={{ background: 'var(--bg-subtle)' }}
                    >
                      <div className="space-y-1.5 min-w-0">
                        <div className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                          Extra requirements detected for {selectedItem.name}
                        </div>
                        <div className="flex flex-wrap items-center gap-1.5">
                          {liveCompanions.map((c) => (
                            <span
                              key={c.id}
                              className={`${
                                c.already_installed
                                  ? 'badge-ok'
                                  : c.requirement === 'required'
                                    ? 'badge-warn'
                                    : 'badge-info'
                              } px-2 py-0.5 rounded-full text-[11px]`}
                            >
                              {c.role}: {c.already_installed ? 'Reused' : c.file_name || c.name}
                            </span>
                          ))}
                        </div>
                      </div>
                      <button
                        onClick={() => void handleReviewModel(selectedItem)}
                        disabled={planBusy}
                        className="btn-primary px-3 py-1.5 text-xs font-medium whitespace-nowrap shrink-0"
                      >
                        Review &amp; Choose Extras
                      </button>
                    </div>
                  )}

                  {/* File Picker for Selected Model */}
                  {selectedItem && selectedItem.files.length > 0 && (
                    <div className="flat-card overflow-hidden">
                      <div
                        className="px-4 py-3 flex flex-wrap items-center justify-between gap-2"
                        style={{ borderBottom: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                      >
                        <div className="text-xs font-semibold" style={{ color: 'var(--text-primary)' }}>
                          Files in <span className="font-mono-tech">{selectedItem.repo_id}</span> ({selectedFiles.length} selected)
                        </div>
                        <div className="flex items-center gap-2 text-xs">
                          <button
                            onClick={() => setSelectedFiles(selectedItem.files.filter((f) => f.category === 'weights' || f.category === 'workflow').map((f) => f.path))}
                            className="btn-secondary px-2 py-1 text-xs"
                          >
                            Select Weights
                          </button>
                          <button onClick={() => setSelectedFiles([])} className="btn-secondary px-2 py-1 text-xs">
                            Clear
                          </button>
                        </div>
                      </div>
                      <div className="max-h-[300px] overflow-y-auto divide-y" style={{ borderColor: 'var(--border-hairline)' }}>
                        {selectedItem.files.map((f) => {
                          const checked = selectedFiles.includes(f.path);
                          return (
                            <label
                              key={f.path}
                              className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs cursor-pointer hover-row"
                            >
                              <div className="flex items-center gap-2.5 min-w-0">
                                <input
                                  type="checkbox"
                                  checked={checked}
                                  onChange={() =>
                                    setSelectedFiles((prev) =>
                                      prev.includes(f.path)
                                        ? prev.filter((x) => x !== f.path)
                                        : [...prev, f.path],
                                    )
                                  }
                                />
                                <span className="font-mono-tech truncate" style={{ color: 'var(--text-primary)' }}>
                                  {f.path}
                                </span>
                                {f.comfy_subdir && (
                                  <span className="badge-neutral px-1.5 py-0.2 rounded text-[11px] shrink-0">
                                    {f.comfy_subdir}
                                  </span>
                                )}
                                {f.is_pickle_risk && (
                                  <span className="badge-err px-1.5 py-0.2 rounded text-[11px] shrink-0">
                                    pickle
                                  </span>
                                )}
                              </div>
                              <span className="font-mono-tech shrink-0" style={{ color: 'var(--text-muted)' }}>
                                {formatBytes(f.size_bytes)}
                              </span>
                            </label>
                          );
                        })}
                      </div>
                    </div>
                  )}
                </>
              )}
            </div>
          )}

          {/* DOWNLOADS */}
          {view === 'downloads' && (
            <div className="space-y-5 fade-in">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="font-editorial text-xl font-normal">Downloads &amp; Tasks</h1>
                  <p className="text-xs" style={{ color: 'var(--text-muted)' }}>
                    Resumable downloads with SHA-256 verification and redacted live logs.
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    onClick={() =>
                      void api.clearFinishedDownloads().then(async () => {
                        const updated = await api.listDownloadJobs();
                        setJobs(updated);
                        setSelectedJobIds((prev) => prev.filter((id) => updated.some((j) => j.id === id)));
                      })
                    }
                    className="btn-secondary px-3 py-1.5 text-xs"
                  >
                    Clear Finished
                  </button>
                </div>
              </div>

              {jobs.length > 0 && (
                <div className="flat-card px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2.5 text-xs">
                  <div className="flex flex-wrap items-center gap-2.5">
                    <label className="inline-flex items-center gap-2 cursor-pointer select-none">
                      <input
                        type="checkbox"
                        checked={jobs.length > 0 && selectedJobIds.length === jobs.length}
                        onChange={() =>
                          setSelectedJobIds(
                            selectedJobIds.length === jobs.length ? [] : jobs.map((j) => j.id),
                          )
                        }
                      />
                      <span style={{ color: 'var(--text-primary)' }}>
                        {selectedJobIds.length > 0 ? `${selectedJobIds.length} selected` : 'Select all'}
                      </span>
                    </label>
                    <button
                      onClick={() =>
                        setSelectedJobIds(
                          jobs
                            .filter((j) => j.status === 'completed' || j.status === 'cancelled')
                            .map((j) => j.id),
                        )
                      }
                      className="badge-neutral px-2 py-0.5 rounded cursor-pointer hover:opacity-80"
                    >
                      Select finished
                    </button>
                    <button
                      onClick={() =>
                        setSelectedJobIds(
                          jobs
                            .filter((j) => j.status === 'failed' || j.status === 'paused')
                            .map((j) => j.id),
                        )
                      }
                      className="badge-neutral px-2 py-0.5 rounded cursor-pointer hover:opacity-80"
                    >
                      Select failed / paused
                    </button>
                    {selectedJobIds.length > 0 && (
                      <button
                        onClick={() => setSelectedJobIds([])}
                        className="underline cursor-pointer"
                        style={{ color: 'var(--text-muted)' }}
                      >
                        Clear
                      </button>
                    )}
                  </div>

                  {selectedJobIds.length > 0 && (
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        disabled={deleteBusy}
                        onClick={() => void handleDeleteJobs(selectedJobIds, false)}
                        className="btn-secondary px-2.5 py-1 text-xs inline-flex items-center gap-1"
                      >
                        Remove info ({selectedJobIds.length})
                      </button>
                      <button
                        disabled={deleteBusy}
                        onClick={() => setDeleteConfirmIds([...selectedJobIds])}
                        className="badge-err px-2.5 py-1 rounded-md text-xs font-medium inline-flex items-center gap-1 cursor-pointer hover:opacity-90"
                      >
                        <Trash size={12} weight="bold" />
                        Delete + files ({selectedJobIds.length})
                      </button>
                    </div>
                  )}
                </div>
              )}

              {jobs.length === 0 ? (
                <div className="flat-card p-6 text-center text-xs" style={{ color: 'var(--text-muted)' }}>
                  No downloads in queue. Inspect a link or select a recipe to get started.
                </div>
              ) : (
                <div className="space-y-3">
                  {jobs.map((j) => {
                    const pct = j.expected_size > 0 ? Math.min(100, Math.round((j.downloaded_bytes / j.expected_size) * 100)) : 0;
                    const rem = Math.max(0, j.expected_size - j.downloaded_bytes);
                    const isSelected = selectedJobIds.includes(j.id);
                    return (
                      <div
                        key={j.id}
                        className="flat-card p-4 space-y-2.5 transition"
                        style={isSelected ? { borderColor: 'var(--border-strong)', background: 'var(--bg-subtle)' } : undefined}
                      >
                        <div className="flex flex-wrap items-start justify-between gap-2">
                          <div className="flex items-start gap-2.5 min-w-0">
                            <input
                              type="checkbox"
                              checked={isSelected}
                              onChange={() => toggleJobSelection(j.id)}
                              className="mt-0.5 shrink-0 cursor-pointer"
                              aria-label={`Select ${j.file_name}`}
                            />
                            <div className="min-w-0">
                              <div className="font-mono-tech text-xs font-semibold break-all" style={{ color: 'var(--text-primary)' }}>
                                {j.file_name}
                              </div>
                              <div className="text-xs mt-0.5 truncate" style={{ color: 'var(--text-muted)' }}>
                                {j.repo_id} {j.link_dest ? `-> ${j.link_dest}` : ''}
                              </div>
                            </div>
                          </div>
                          <div className="flex items-center gap-2 shrink-0">
                            <span className={`${statusBadgeClass(j.status)} px-2 py-0.5 rounded-full text-[11px]`}>
                              {j.status}
                            </span>
                            {j.status === 'downloading' && (
                              <button
                                onClick={() => void api.pauseDownloadJob(j.id)}
                                className="btn-secondary px-2 py-1 text-xs inline-flex items-center gap-1"
                              >
                                <Pause size={12} weight="bold" /> Pause
                              </button>
                            )}
                            {(j.status === 'paused' || j.status === 'failed') && (
                              <button
                                onClick={() => void api.resumeDownloadJob(j.id)}
                                className="btn-primary px-2 py-1 text-xs inline-flex items-center gap-1"
                              >
                                <Play size={12} weight="bold" /> Resume
                              </button>
                            )}
                            <button
                              disabled={deleteBusy}
                              onClick={() => setDeleteConfirmIds([j.id])}
                              className="btn-secondary p-1.5"
                              title="Delete task (entry only or with file)"
                              aria-label={`Delete ${j.file_name}`}
                            >
                              <Trash size={13} />
                            </button>
                          </div>
                        </div>
                        <div className="progress-track h-2">
                          <div
                            className={`progress-fill ${
                              j.status === 'completed'
                                ? 'progress-ok'
                                : j.status === 'paused'
                                  ? 'progress-warn'
                                  : j.status === 'failed'
                                    ? 'progress-err'
                                    : ''
                            }`}
                            style={{ width: `${j.status === 'completed' ? 100 : pct}%` }}
                          />
                        </div>
                        <div className="flex flex-wrap justify-between gap-2 text-xs font-mono-tech" style={{ color: 'var(--text-muted)' }}>
                          <span>
                            {formatBytes(j.downloaded_bytes)} / {formatBytes(j.expected_size)} ({pct}%)
                          </span>
                          <span>
                            {j.status === 'downloading' ? `${formatSpeed(j.speed_bps)} · ETA ${formatEta(rem, j.speed_bps)} · ` : ''}
                            SHA-256: {j.sha_status}
                          </span>
                        </div>
                        {j.status === 'failed' && j.error && (
                          <div className="badge-err px-2.5 py-1.5 rounded text-xs">
                            {j.error}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}

              {/* Live Log Panel */}
              <div className="flat-card overflow-hidden">
                <button
                  onClick={() => setLogOpen((o) => !o)}
                  className="w-full px-4 py-2.5 flex items-center justify-between text-xs font-medium cursor-pointer"
                  style={{ borderBottom: logOpen ? '1px solid var(--border-hairline)' : undefined, background: 'var(--bg-canvas)' }}
                >
                  <span className="flex items-center gap-2">
                    <span className="font-mono-tech">Task Log</span>
                    <span className="badge-neutral px-1.5 py-0.2 rounded text-[11px]">Secrets redacted</span>
                  </span>
                  {logOpen ? <CaretUp size={14} /> : <CaretDown size={14} />}
                </button>
                {logOpen && (
                  <pre
                    className="p-3.5 text-xs font-mono-tech leading-relaxed max-h-[260px] overflow-auto m-0"
                    style={{ color: 'var(--text-muted)' }}
                  >
                    {logs.length === 0
                      ? 'No logs yet.'
                      : logs.map((l) => `[${l.timestamp}] ${l.level.padEnd(5)} ${l.message}`).join('\n')}
                  </pre>
                )}
              </div>
            </div>
          )}

          {/* LIBRARY */}
          {view === 'library' && (
            <div className="space-y-5 fade-in">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="font-editorial text-xl font-normal">Installed Library</h1>
                  <p className="text-xs" style={{ color: 'var(--text-muted)' }}>
                    Canonical model files tracked in SQLite plus linked targets.
                  </p>
                </div>
                <span className="badge-neutral px-2.5 py-1 rounded-full text-xs font-mono-tech">
                  {library.length} managed · {ollamaModels.length} Ollama
                </span>
              </div>

              <div className="flat-card overflow-hidden">
                <div className="overflow-x-auto">
                  <table className="w-full text-left border-collapse min-w-[660px]">
                    <thead>
                      <tr
                        className="text-[11px] uppercase tracking-wider"
                        style={{ background: 'var(--bg-canvas)', borderBottom: '1px solid var(--border-hairline)', color: 'var(--text-muted)' }}
                      >
                        <th className="py-2.5 px-4 font-medium">Model</th>
                        <th className="py-2.5 px-3 font-medium">Task</th>
                        <th className="py-2.5 px-3 font-medium">Size</th>
                        <th className="py-2.5 px-3 font-medium">Runtime</th>
                        <th className="py-2.5 px-3 font-medium">Status</th>
                        <th className="py-2.5 px-4 font-medium text-right">Actions</th>
                      </tr>
                    </thead>
                    <tbody className="text-xs">
                      {library.length === 0 && ollamaModels.length === 0 && (
                        <tr>
                          <td colSpan={6} className="p-6 text-center" style={{ color: 'var(--text-muted)' }}>
                            No installed models recorded yet.
                          </td>
                        </tr>
                      )}
                      {library.map((m, idx) => {
                        const isExpanded = expandedModelIds.includes(m.id);
                        const roleGroups: Array<{ role: string; count: number; folderPath: string }> = [];
                        for (const item of m.content_items || []) {
                          const existing = roleGroups.find((g) => g.role === item.role);
                          if (existing) {
                            existing.count += 1;
                          } else {
                            roleGroups.push({
                              role: item.role,
                              count: 1,
                              folderPath: item.folder_path || m.install_dir,
                            });
                          }
                        }
                        const toggleExpand = () =>
                          setExpandedModelIds((prev) =>
                            prev.includes(m.id) ? prev.filter((id) => id !== m.id) : [...prev, m.id],
                          );
                        return (
                          <Fragment key={m.id}>
                            <tr
                              onClick={toggleExpand}
                              className="cursor-pointer hover-row transition-colors"
                              style={idx > 0 ? { borderTop: '1px solid var(--border-hairline)' } : undefined}
                              title="Click to expand/collapse downloaded files"
                            >
                              <td className="py-3 px-4">
                                <div className="font-medium flex items-center gap-1.5 flex-wrap" style={{ color: 'var(--text-primary)' }}>
                                  <span style={{ color: 'var(--text-muted)' }}>
                                    {isExpanded ? <CaretDown size={13} /> : <CaretRight size={13} />}
                                  </span>
                                  <span>{m.display_name}</span>
                                  {m.base_model && (
                                    <span className="badge-neutral px-1.5 py-0.2 rounded text-[11px]">
                                      {m.base_model}
                                    </span>
                                  )}
                                </div>
                                <div className="font-mono-tech text-[11px] pl-5" style={{ color: 'var(--text-muted)' }}>
                                  {m.repo_id}
                                </div>
                                {roleGroups.length > 0 && (
                                  <div className="flex flex-wrap items-center gap-1 mt-1.5 pl-5">
                                    {roleGroups.map((g) => (
                                      <button
                                        key={g.role}
                                        type="button"
                                        onClick={(e) => {
                                          e.stopPropagation();
                                          void api
                                            .openLocalFolder(g.folderPath)
                                            .catch((err) => notify(`Open folder failed: ${String(err)}`));
                                        }}
                                        className="badge-neutral px-1.5 py-0.2 rounded font-mono-tech text-[10px] inline-flex items-center gap-1 cursor-pointer hover:opacity-80"
                                        title={`Open ${g.role} folder: ${g.folderPath}`}
                                      >
                                        <FolderOpen size={10} />
                                        {g.role} ({g.count})
                                      </button>
                                    ))}
                                  </div>
                                )}
                                {m.trigger_words && m.trigger_words.length > 0 && (
                                  <div className="flex flex-wrap items-center gap-1 mt-1 pl-5">
                                    {m.trigger_words.slice(0, 4).map((tw) => (
                                      <span key={tw} className="badge-info px-1.5 py-0.2 rounded-full font-mono-tech text-[10px]">
                                        {tw}
                                      </span>
                                    ))}
                                    <button
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        copyToClipboard(`lib-${m.id}`, m.trigger_words.join(', '));
                                      }}
                                      className="underline cursor-pointer text-[11px]"
                                      style={{ color: 'var(--info-fg)' }}
                                    >
                                      Copy triggers
                                    </button>
                                  </div>
                                )}
                              </td>
                              <td className="py-3 px-3" style={{ color: 'var(--text-muted)' }}>{m.task_type}</td>
                              <td className="py-3 px-3 font-mono-tech">{formatBytes(m.total_bytes)}</td>
                              <td className="py-3 px-3">
                                <span className="badge-info px-2 py-0.5 rounded-full text-[11px]">{m.runtime}</span>
                              </td>
                              <td className="py-3 px-3">
                                {(() => {
                                  const st = m.status || 'installed';
                                  if (st === 'downloading') {
                                    return (
                                      <span className="badge-info px-2 py-0.5 rounded-full text-[11px]">
                                        Downloading
                                      </span>
                                    );
                                  }
                                  if (st === 'pending') {
                                    return (
                                      <span className="badge-warn px-2 py-0.5 rounded-full text-[11px]">
                                        Pending
                                      </span>
                                    );
                                  }
                                  if (st === 'partial') {
                                    return (
                                      <span className="badge-warn px-2 py-0.5 rounded-full text-[11px]">
                                        Partial
                                      </span>
                                    );
                                  }
                                  if (st === 'failed') {
                                    return (
                                      <span className="badge-err px-2 py-0.5 rounded-full text-[11px]">
                                        Failed
                                      </span>
                                    );
                                  }
                                  return (
                                    <span className={`${m.sha256_verified ? 'badge-ok' : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                                      {m.sha256_verified ? 'SHA-256 Verified' : 'Installed'}
                                    </span>
                                  );
                                })()}
                              </td>
                              <td className="py-3 px-4 text-right whitespace-nowrap space-x-1">
                                {m.install_dir && (
                                  <button
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      void api
                                        .openLocalFolder(m.install_dir)
                                        .catch((err) => notify(`Open folder failed: ${String(err)}`));
                                    }}
                                    className="btn-secondary p-1.5"
                                    title="Open root folder"
                                  >
                                    <FolderOpen size={13} />
                                  </button>
                                )}
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void api
                                      .deleteInstalledModel(m.id, false)
                                      .then(() => api.listInstalledModels().then(setLibrary))
                                      .then(() => notify('Removed entry from ModelDock catalog'));
                                  }}
                                  className="btn-secondary p-1.5"
                                  title="Remove from catalog"
                                >
                                  <Trash size={13} />
                                </button>
                              </td>
                            </tr>
                            {isExpanded && (
                              <tr style={{ background: 'var(--bg-canvas)', borderTop: '1px solid var(--border-hairline)' }}>
                                <td colSpan={6} className="px-6 py-3">
                                  <div className="space-y-2">
                                    <div className="flex items-center justify-between gap-2 text-[11px]" style={{ color: 'var(--text-muted)' }}>
                                      <span className="font-semibold uppercase tracking-wider">
                                        Files &amp; Components ({m.content_items?.length || 0})
                                      </span>
                                      <span className="font-mono-tech truncate max-w-[60%]" title={m.install_dir}>
                                        {m.install_dir}
                                      </span>
                                    </div>
                                    {!m.content_items || m.content_items.length === 0 ? (
                                      <div className="text-[11px] py-2" style={{ color: 'var(--text-subtle)' }}>
                                        No files discovered yet.
                                      </div>
                                    ) : (
                                      <div
                                        className="rounded-md overflow-hidden"
                                        style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-card)' }}
                                      >
                                        {m.content_items.map((item, fIdx) => (
                                          <div
                                            key={`${item.rel_path}-${fIdx}`}
                                            className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 text-[11px]"
                                            style={fIdx > 0 ? { borderTop: '1px solid var(--border-hairline)' } : undefined}
                                          >
                                            <div className="min-w-0 flex-1 space-y-0.5">
                                              <div className="flex items-center gap-2 flex-wrap">
                                                <button
                                                  type="button"
                                                  onClick={() =>
                                                    void api
                                                      .openLocalFolder(item.folder_path)
                                                      .catch((err) => notify(`Open folder failed: ${String(err)}`))
                                                  }
                                                  className="badge-neutral px-1.5 py-0.2 rounded font-mono-tech text-[10px] cursor-pointer hover:opacity-80"
                                                  title={`Open folder: ${item.folder_path}`}
                                                >
                                                  {item.role}
                                                </button>
                                                <span className="font-mono-tech font-medium break-all" style={{ color: 'var(--text-primary)' }}>
                                                  {item.name}
                                                </span>
                                              </div>
                                              <div className="font-mono-tech text-[10px] truncate" style={{ color: 'var(--text-subtle)' }} title={item.folder_path}>
                                                {item.rel_path}
                                              </div>
                                            </div>
                                            <div className="flex items-center gap-2 shrink-0">
                                              <span className="font-mono-tech" style={{ color: 'var(--text-muted)' }}>
                                                {item.size_bytes > 0 ? formatBytes(item.size_bytes) : '—'}
                                              </span>
                                              <span
                                                className={`${
                                                  item.status === 'downloaded'
                                                    ? 'badge-ok'
                                                    : item.status === 'downloading'
                                                      ? 'badge-info'
                                                      : item.status === 'failed'
                                                        ? 'badge-err'
                                                        : 'badge-warn'
                                                } px-1.5 py-0.2 rounded-full text-[10px] capitalize`}
                                              >
                                                {item.status}
                                              </span>
                                              <button
                                                type="button"
                                                onClick={() =>
                                                  void api
                                                    .openLocalFolder(item.folder_path)
                                                    .catch((err) => notify(`Open folder failed: ${String(err)}`))
                                                }
                                                className="btn-secondary p-1"
                                                title={`Open ${item.folder_path}`}
                                              >
                                                <FolderOpen size={12} />
                                              </button>
                                            </div>
                                          </div>
                                        ))}
                                      </div>
                                    )}
                                  </div>
                                </td>
                              </tr>
                            )}
                          </Fragment>
                        );
                      })}
                      {ollamaModels.map((om) => (
                        <tr key={`ol-${om.name}`} style={{ borderTop: '1px solid var(--border-hairline)' }}>
                          <td className="py-3 px-4 font-mono-tech font-medium" style={{ color: 'var(--text-primary)' }}>
                            {om.name}
                          </td>
                          <td className="py-3 px-3" style={{ color: 'var(--text-muted)' }}>text-generation</td>
                          <td className="py-3 px-3 font-mono-tech">{formatBytes(om.size_bytes)}</td>
                          <td className="py-3 px-3">
                            <span className="badge-neutral px-2 py-0.5 rounded-full text-[11px]">ollama</span>
                          </td>
                          <td className="py-3 px-3">
                            <span className="badge-ok px-2 py-0.5 rounded-full text-[11px]">Ollama Ready</span>
                          </td>
                          <td className="py-3 px-4 text-right whitespace-nowrap">
                            <button
                              onClick={() => {
                                setSmokeModel(om.name);
                                setAppTab('ollama');
                                setView('apps');
                              }}
                              className="btn-secondary px-2.5 py-1 text-xs"
                            >
                              Test
                            </button>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
            </div>
          )}

          {/* APPS & AGENTS */}
          {view === 'apps' && (
            <div className="space-y-5 fade-in">
              <div className="space-y-1">
                <h1 className="font-editorial text-xl font-normal">Apps &amp; Agents</h1>
                <p className="text-xs" style={{ color: 'var(--text-muted)' }}>
                  Wire models into ComfyUI, Ollama, isolated Diffusers APIs, LM Studio, or AI agents via MCP.
                </p>
              </div>

              <div
                className="flex items-center gap-1 overflow-x-auto"
                style={{ borderBottom: '1px solid var(--border-hairline)' }}
              >
                {[
                  { id: 'comfyui', label: 'ComfyUI' },
                  { id: 'ollama', label: 'Ollama' },
                  { id: 'diffusers', label: 'Diffusers Runner' },
                  { id: 'lmstudio', label: 'LM Studio' },
                  { id: 'agents', label: 'Agent Bridge (MCP)' },
                ].map((t) => (
                  <button
                    key={t.id}
                    onClick={() => setAppTab(t.id as AppTab)}
                    className="px-3 py-2 text-xs font-medium whitespace-nowrap cursor-pointer"
                    style={{
                      borderBottom: appTab === t.id ? '2px solid var(--text-primary)' : '2px solid transparent',
                      color: appTab === t.id ? 'var(--text-primary)' : 'var(--text-muted)',
                    }}
                  >
                    {t.label}
                  </button>
                ))}
              </div>

              {appTab === 'comfyui' && (
                <div className="flat-card p-5 space-y-4 text-xs">
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div>
                      <div className="text-sm font-semibold flex items-center gap-2" style={{ color: 'var(--text-primary)' }}>
                        ComfyUI
                        <span className={`${comfyTarget ? 'badge-ok' : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                          {comfyTarget ? 'Detected' : 'Not Found'}
                        </span>
                      </div>
                      <div className="font-mono-tech mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        {comfyTarget ? comfyTarget.root_path : 'No ComfyUI installation detected automatically.'}
                      </div>
                    </div>
                    <div className="flex items-center gap-2 flex-wrap">
                      {comfyTarget && (
                        <>
                          <button
                            onClick={() =>
                              void api
                                .launchComfyui(comfyTarget.root_path, hw?.recommended_comfy_flag || '--lowvram')
                                .then(notify)
                                .catch((e) => notify(String(e)))
                            }
                            className="btn-primary px-3 py-1.5 text-xs inline-flex items-center gap-1.5"
                          >
                            <Play size={13} weight="fill" />
                            Launch ({hw?.recommended_comfy_flag || '--lowvram'})
                          </button>
                          <button
                            onClick={() =>
                              void api
                                .openLocalFolder(comfyTarget.root_path)
                                .catch((e) => notify(`Open folder failed: ${String(e)}`))
                            }
                            className="btn-secondary px-3 py-1.5 text-xs inline-flex items-center gap-1.5"
                          >
                            <FolderOpen size={13} /> Open Folder
                          </button>
                        </>
                      )}
                      <button
                        disabled={installingTool === 'comfyui'}
                        onClick={() => void handleInstallTool('comfyui', 'ComfyUI')}
                        className="btn-secondary px-3 py-1.5 text-xs"
                      >
                        {installingTool === 'comfyui' ? 'Installing...' : comfyTarget ? 'Install Copy...' : 'Install ComfyUI...'}
                      </button>
                      <button
                        onClick={() =>
                          void handleBrowseFolder((dir) => {
                            if (settings) {
                              void handleSaveSettings({
                                ...settings,
                                custom_comfyui_paths: [...new Set([...settings.custom_comfyui_paths, dir])],
                              });
                            }
                          })
                        }
                        className="btn-secondary px-3 py-1.5 text-xs"
                      >
                        Add Custom Path
                      </button>
                    </div>
                  </div>
                  <div
                    className="p-3 rounded-md space-y-3"
                    style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                  >
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="space-y-0.5 min-w-0">
                        <div className="font-semibold flex items-center gap-2" style={{ color: 'var(--text-primary)' }}>
                          ComfyUI-Manager
                          <span className={`${hasComfyManager ? 'badge-ok' : hasMisnamedComfyManager ? 'badge-warn' : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                            {hasComfyManager
                              ? 'Installed'
                              : hasMisnamedComfyManager
                                ? 'Needs Reinstall (wrong folder name)'
                                : 'Not Installed'}
                          </span>
                        </div>
                        <div style={{ color: 'var(--text-muted)' }}>
                          Official custom node &amp; model manager (Comfy-Org/ComfyUI-Manager). Installs into{' '}
                          <span className="font-mono-tech">custom_nodes/ComfyUI-Manager</span> and installs Python requirements via portable uv.
                        </div>
                        {!comfyTarget && (
                          <div className="text-[11px]" style={{ color: 'var(--text-subtle)' }}>
                            Install or add a ComfyUI path above first.
                          </div>
                        )}
                        {hasComfyManager && (
                          <div className="text-[11px]" style={{ color: 'var(--text-subtle)' }}>
                            Restart ComfyUI after updating to load changes.
                          </div>
                        )}
                      </div>
                      <button
                        disabled={!comfyTarget || installingManager || installingTool === 'comfyui'}
                        onClick={() => void handleInstallComfyManager()}
                        className={hasComfyManager ? 'btn-secondary px-3 py-1.5 text-xs shrink-0' : 'btn-primary px-3 py-1.5 text-xs shrink-0'}
                      >
                        {installingManager
                          ? hasComfyManager
                            ? 'Updating...'
                            : 'Installing...'
                          : hasComfyManager
                            ? 'Update / Reinstall Manager'
                            : 'Install ComfyUI-Manager'}
                      </button>
                    </div>
                    {comfyTarget && (
                      <div
                        className="pt-2.5 flex flex-wrap items-center justify-between gap-3"
                        style={{ borderTop: '1px solid var(--border-hairline)' }}
                      >
                        <div className="space-y-0.5 min-w-0">
                          <div className="flex items-center gap-2 font-medium" style={{ color: 'var(--text-primary)' }}>
                            Allow PIP install
                            <span className={`${managerPipEnabled ? 'badge-warn' : 'badge-neutral'} px-1.5 py-0.2 rounded-full text-[10px]`}>
                              {managerPipEnabled ? 'Enabled' : 'Disabled'}
                            </span>
                          </div>
                          <div className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
                            Off by default for security. Keep ComfyUI bound to <span className="font-mono-tech">127.0.0.1</span> and only install trusted nodes. Restart ComfyUI after changing.
                          </div>
                          {managerPipPath && (
                            <div className="text-[10px] font-mono-tech truncate" style={{ color: 'var(--text-subtle)' }} title={managerPipPath}>
                              {managerPipPath}
                            </div>
                          )}
                        </div>
                        <button
                          disabled={savingManagerPip}
                          onClick={() => void handleToggleManagerPip(!managerPipEnabled)}
                          className={managerPipEnabled ? 'btn-secondary px-3 py-1.5 text-xs shrink-0' : 'btn-secondary px-3 py-1.5 text-xs shrink-0'}
                        >
                          {savingManagerPip
                            ? 'Saving...'
                            : managerPipEnabled
                              ? 'Disable PIP install'
                              : 'Enable PIP install'}
                        </button>
                      </div>
                    )}
                  </div>

                  <div
                    className="p-3 rounded-md flex flex-wrap items-center justify-between gap-3"
                    style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                  >
                    <div className="space-y-0.5 min-w-0">
                      <div className="font-semibold flex items-center gap-2" style={{ color: 'var(--text-primary)' }}>
                        PyTorch CUDA Backend
                        <span className="badge-neutral px-2 py-0.5 rounded-full text-[11px] font-mono-tech">
                          Target: {hw?.recommended_torch_backend || 'cpu'}
                        </span>
                      </div>
                      <div style={{ color: 'var(--text-muted)' }}>
                        Reinstalls <span className="font-mono-tech">torch / torchvision / torchaudio</span> in your ComfyUI Python environment using the best wheel index for your GPU and driver (uses <span className="font-mono-tech">cu130</span> on Turing+ GPUs with driver 580+ / CUDA 13.0+).
                      </div>
                    </div>
                    <button
                      disabled={!comfyTarget || upgradingTorch || installingTool === 'comfyui'}
                      onClick={() => void handleUpgradeComfyTorch()}
                      className="btn-secondary px-3 py-1.5 text-xs shrink-0"
                    >
                      {upgradingTorch
                        ? 'Upgrading...'
                        : `Upgrade PyTorch (${hw?.recommended_torch_backend || 'cpu'})`}
                    </button>
                  </div>

                  {comfyTarget && (
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                      <div className="p-3 rounded-md space-y-1.5" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                        <div className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                          Installed Custom Nodes ({comfyTarget.existing_custom_nodes.length})
                        </div>
                        <div className="font-mono-tech leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                          {comfyTarget.existing_custom_nodes.join(', ') || 'None detected'}
                        </div>
                      </div>
                      <div className="p-3 rounded-md space-y-1.5" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                        <div className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                          Reusable Existing Assets ({comfyTarget.reusable_assets.length})
                        </div>
                        <div className="font-mono-tech leading-relaxed max-h-[120px] overflow-y-auto whitespace-pre-line" style={{ color: 'var(--text-muted)' }}>
                          {comfyTarget.existing_models_summary.join('\n') || 'Empty'}
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              )}

              {appTab === 'ollama' && (
                <div className="flat-card p-5 space-y-4 text-xs">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <div className="text-sm font-semibold flex items-center gap-2" style={{ color: 'var(--text-primary)' }}>
                        Ollama
                        <span className={`${ollamaTarget?.healthy ? 'badge-ok' : 'badge-warn'} px-2 py-0.5 rounded-full text-[11px]`}>
                          {ollamaTarget?.healthy ? `API Ready · ${ollamaTarget.version || ''}` : ollamaTarget ? 'CLI Only (start server)' : 'Not Found'}
                        </span>
                      </div>
                      <div className="font-mono-tech mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        {settings?.ollama_endpoint}
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        disabled={installingTool === 'ollama'}
                        onClick={() => void handleInstallTool('ollama', 'Ollama Portable')}
                        className="btn-primary px-3 py-1.5 text-xs"
                      >
                        {installingTool === 'ollama' ? 'Installing...' : ollamaTarget ? 'Install Portable...' : 'Install Ollama...'}
                      </button>
                      <button
                        onClick={() => void api.ollamaListModels().then(setOllamaModels).catch((e) => notify(String(e)))}
                        className="btn-secondary px-3 py-1.5 text-xs"
                      >
                        Refresh Models
                      </button>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                    <div className="space-y-2">
                      <label className="font-semibold block" style={{ color: 'var(--text-primary)' }}>Pull Registry Model</label>
                      <div className="flex gap-2">
                        <input
                          value={pullTag}
                          onChange={(e) => setPullTag(e.target.value)}
                          placeholder="e.g. qwen3:8b"
                          className="flex-1 input-box px-3 py-2 font-mono-tech text-xs"
                        />
                        <button
                          disabled={ollamaBusy || !pullTag.trim()}
                          onClick={async () => {
                            setOllamaBusy(true);
                            try {
                              await api.ollamaPullModel(pullTag.trim());
                              notify(`Pulled ${pullTag.trim()}`);
                              setOllamaModels(await api.ollamaListModels());
                            } catch (e) {
                              notify(String(e));
                            } finally {
                              setOllamaBusy(false);
                            }
                          }}
                          className="btn-primary px-3 py-2 text-xs"
                        >
                          Pull
                        </button>
                      </div>
                    </div>

                    <div className="space-y-2">
                      <label className="font-semibold block" style={{ color: 'var(--text-primary)' }}>Import HF / Local GGUF via Modelfile</label>
                      <div className="flex gap-2">
                        <input
                          value={ggufTag}
                          onChange={(e) => setGgufTag(e.target.value)}
                          placeholder="tag name"
                          className="w-28 input-box px-2.5 py-2 font-mono-tech text-xs"
                        />
                        <input
                          value={ggufPath}
                          onChange={(e) => setGgufPath(e.target.value)}
                          placeholder="C:\path\to\model.gguf"
                          className="flex-1 input-box px-2.5 py-2 font-mono-tech text-xs min-w-0"
                        />
                        <button
                          onClick={() =>
                            void handleBrowseFile('gguf', (p) => {
                              setGgufPath(p);
                              if (!ggufTag.trim()) {
                                const base = p.split(/[\\/]/).pop() || 'model';
                                setGgufTag(base.replace(/\.gguf$/i, '').toLowerCase().replace(/[^a-z0-9-_]/g, '-'));
                              }
                            })
                          }
                          className="btn-secondary px-2.5 py-2 text-xs"
                        >
                          Browse
                        </button>
                        <button
                          disabled={ollamaBusy || !ggufTag.trim() || !ggufPath.trim()}
                          onClick={async () => {
                            setOllamaBusy(true);
                            try {
                              const msg = await api.ollamaImportGguf(ggufTag.trim(), ggufPath.trim());
                              notify(msg);
                              setOllamaModels(await api.ollamaListModels());
                            } catch (e) {
                              notify(String(e));
                            } finally {
                              setOllamaBusy(false);
                            }
                          }}
                          className="btn-secondary px-3 py-2 text-xs"
                        >
                          Import
                        </button>
                      </div>
                      {libraryGgufs.length > 0 && (
                        <div className="flex flex-wrap gap-1.5 items-center pt-1">
                          <span style={{ color: 'var(--text-muted)' }}>Library GGUFs:</span>
                          {libraryGgufs.map((g) => (
                            <button
                              key={g.path}
                              onClick={() => {
                                setGgufPath(g.path);
                                setGgufTag(g.name.replace(/\.gguf$/i, '').toLowerCase().replace(/[^a-z0-9-_]/g, '-'));
                              }}
                              className="badge-neutral px-2 py-0.5 rounded font-mono-tech text-[11px] cursor-pointer"
                            >
                              {g.name} ({formatBytes(g.size_bytes)})
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  </div>

                  <div className="pt-3 space-y-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                    <label className="font-semibold block" style={{ color: 'var(--text-primary)' }}>Quick Smoke Test</label>
                    <div className="flex flex-col sm:flex-row gap-2">
                      <select
                        value={smokeModel}
                        onChange={(e) => setSmokeModel(e.target.value)}
                        className="input-box px-2.5 py-2 text-xs font-mono-tech"
                      >
                        {ollamaModels.length === 0 && <option value="">No running models</option>}
                        {ollamaModels.map((m) => (
                          <option key={m.name} value={m.name}>{m.name}</option>
                        ))}
                      </select>
                      <input
                        value={smokePrompt}
                        onChange={(e) => setSmokePrompt(e.target.value)}
                        className="flex-1 input-box px-3 py-2 text-xs min-w-0"
                      />
                      <button
                        disabled={ollamaBusy || !smokeModel}
                        onClick={async () => {
                          setOllamaBusy(true);
                          setSmokeResult(null);
                          try {
                            setSmokeResult(await api.ollamaSmokeTest(smokeModel, smokePrompt));
                          } catch (e) {
                            notify(String(e));
                          } finally {
                            setOllamaBusy(false);
                          }
                        }}
                        className="btn-primary px-3 py-2 text-xs"
                      >
                        Run Test
                      </button>
                    </div>
                    {smokeResult && (
                      <div className="p-3 rounded-md space-y-1" style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}>
                        <div className="font-mono-tech text-[11px]" style={{ color: 'var(--ok-fg)' }}>
                          {smokeResult.model} responded in {smokeResult.elapsed_ms} ms
                        </div>
                        <div className="whitespace-pre-wrap leading-relaxed">{smokeResult.output}</div>
                      </div>
                    )}
                  </div>
                </div>
              )}

              {appTab === 'diffusers' && (
                <div className="flat-card p-5 space-y-4 text-xs">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                      <div className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                        Standalone Diffusers Runner
                      </div>
                      <p style={{ color: 'var(--text-muted)' }}>
                        Uses portable <span className="font-mono-tech">uv.exe</span> to manage isolated Python venvs without touching system Python.
                      </p>
                    </div>
                    <span className={`${uvStatus.installed ? 'badge-ok' : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                      {uvStatus.installed ? 'uv.exe Ready' : 'Not Bootstrapped'}
                    </span>
                  </div>

                  <div className="flex flex-wrap gap-2">
                    <button
                      onClick={async () => {
                        try {
                          const p = await api.bootstrapUvOnly();
                          setUvStatus({ installed: true, path: p });
                          notify('Portable uv.exe bootstrapped');
                        } catch (e) {
                          notify(String(e));
                        }
                      }}
                      className="btn-secondary px-3 py-1.5 text-xs"
                    >
                      Bootstrap portable uv.exe
                    </button>
                    <button
                      disabled={installingTool === 'diffusers'}
                      onClick={() => void handleInstallTool('diffusers', 'Python / Diffusers Venv')}
                      className="btn-primary px-3 py-1.5 text-xs"
                    >
                      {installingTool === 'diffusers' ? 'Installing...' : 'Install to Chosen Folder...'}
                    </button>
                    <button
                      onClick={async () => {
                        try {
                          const venv = await api.bootstrapDiffusersRuntime('diffusers-ideogram46', [
                            'https://github.com/huggingface/diffusers/archive/refs/heads/main.zip',
                            'transformers>=5.18.0',
                            'accelerate',
                            'safetensors',
                            'pillow',
                            'opencv-python-headless',
                            'fastapi',
                            'uvicorn',
                          ]);
                          setVenvs((prev) => [venv, ...prev]);
                          notify(`Created venv: ${venv.name}`);
                        } catch (e) {
                          notify(String(e));
                        }
                      }}
                      className="btn-primary px-3 py-1.5 text-xs"
                    >
                      Provision Ideogram Diffusers Venv
                    </button>
                  </div>

                  {venvs.length > 0 && (
                    <div className="pt-3 space-y-2.5" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                      <div className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                        Local OpenAI-Compatible Image Bridge
                      </div>
                      <div className="flex flex-col sm:flex-row gap-2">
                        <input
                          value={bridgeModelPath}
                          onChange={(e) => setBridgeModelPath(e.target.value)}
                          placeholder="Repo ID or local path, e.g. ideogram-ai/Ideogram-4.6-dev"
                          className="flex-1 input-box px-3 py-2 font-mono-tech text-xs"
                        />
                        <select
                          value={bridgePipeline}
                          onChange={(e) => setBridgePipeline(e.target.value)}
                          className="input-box px-2.5 py-2 text-xs"
                        >
                          <option value="ideogram46">Ideogram46Pipeline</option>
                          <option value="auto">AutoPipeline</option>
                        </select>
                        {!bridgeRunningUrl ? (
                          <button
                            onClick={async () => {
                              try {
                                const url = await api.startDiffusersBridge(
                                  venvs[0].path,
                                  bridgeModelPath,
                                  bridgePipeline,
                                  7865,
                                );
                                setBridgeRunningUrl(url);
                                notify(`Bridge started at ${url}`);
                              } catch (e) {
                                notify(String(e));
                              }
                            }}
                            className="btn-primary px-3 py-2 text-xs inline-flex items-center gap-1"
                          >
                            <Play size={12} weight="fill" /> Start
                          </button>
                        ) : (
                          <button
                            onClick={async () => {
                              await api.stopDiffusersBridge();
                              setBridgeRunningUrl(null);
                              notify('Bridge stopped');
                            }}
                            className="btn-secondary px-3 py-2 text-xs inline-flex items-center gap-1"
                          >
                            <Stop size={12} weight="fill" /> Stop
                          </button>
                        )}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {appTab === 'lmstudio' && (
                <div className="flat-card p-5 space-y-4 text-xs">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <div className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                        LM Studio
                      </div>
                      <div className="font-mono-tech mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        {lmTarget ? lmTarget.root_path : 'Not detected in default ~/.lmstudio/models'}
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        disabled={installingTool === 'lmstudio'}
                        onClick={() => void handleInstallTool('lmstudio', 'LM Studio')}
                        className="btn-secondary px-3 py-1.5 text-xs"
                      >
                        Install LM Studio...
                      </button>
                      <button
                        onClick={() =>
                          void handleBrowseFile('gguf', async (src) => {
                            const name = (src.split(/[\\/]/).pop() || 'model.gguf').replace(/\.gguf$/i, '');
                            try {
                              notify(await api.linkFileToLmstudio(src, 'local', name));
                            } catch (e) {
                              notify(String(e));
                            }
                          })
                        }
                        className="btn-primary px-3 py-1.5 text-xs"
                      >
                        Link Local GGUF
                      </button>
                      <button
                        onClick={() =>
                          void handleBrowseFolder((dir) => {
                            if (settings) {
                              void handleSaveSettings({
                                ...settings,
                                custom_lmstudio_paths: [...new Set([...settings.custom_lmstudio_paths, dir])],
                              });
                            }
                          })
                        }
                        className="btn-secondary px-3 py-1.5 text-xs"
                      >
                        Set Folder
                      </button>
                    </div>
                  </div>
                  {libraryGgufs.length > 0 && (
                    <div className="space-y-1.5 pt-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                      <div className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                        Link Downloaded Library GGUFs ({libraryGgufs.length})
                      </div>
                      {libraryGgufs.map((g) => (
                        <div
                          key={g.path}
                          className="p-2.5 rounded-md flex items-center justify-between gap-2"
                          style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                        >
                          <div className="font-mono-tech truncate">{g.name} ({formatBytes(g.size_bytes)})</div>
                          <button
                            onClick={async () => {
                              try {
                                const repo = g.name.replace(/\.gguf$/i, '');
                                notify(await api.linkFileToLmstudio(g.path, 'modeldock', repo));
                              } catch (e) {
                                notify(String(e));
                              }
                            }}
                            className="btn-secondary px-2.5 py-1 text-xs shrink-0"
                          >
                            Link
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {appTab === 'agents' && bridgeCfg && (
                <div className="space-y-4 text-xs">
                  <div className="flat-card p-4 space-y-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <div>
                        <div className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                          Built-in MCP Server (stdio)
                        </div>
                        <p style={{ color: 'var(--text-muted)' }}>
                          Add this snippet to Claude Desktop, Cursor, or Antigravity to expose hardware, library, link inspection, and Ollama tools.
                        </p>
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          disabled={installingTool === 'mcp'}
                          onClick={() => void handleInstallTool('mcp', 'MCP Config')}
                          className="btn-secondary px-3 py-1.5 text-xs"
                        >
                          Export Config...
                        </button>
                        <button
                          onClick={() => copyToClipboard('mcp', bridgeCfg.mcp_config)}
                          className="btn-primary px-3 py-1.5 text-xs inline-flex items-center gap-1.5"
                        >
                          {copiedKey === 'mcp' ? <Check size={13} weight="bold" /> : <Copy size={13} />}
                          Copy JSON
                        </button>
                      </div>
                    </div>
                    <pre
                      className="p-3 rounded-md font-mono-tech overflow-x-auto m-0"
                      style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                    >
                      {bridgeCfg.mcp_config}
                    </pre>
                  </div>

                  <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                    <div className="flat-card p-4 space-y-2">
                      <div className="flex items-center justify-between">
                        <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>OpenAI SDK (Ollama)</span>
                        <button
                          onClick={() => copyToClipboard('py', bridgeCfg.openai_python)}
                          className="btn-secondary px-2 py-1 text-xs"
                        >
                          Copy
                        </button>
                      </div>
                      <pre
                        className="p-3 rounded-md font-mono-tech overflow-x-auto m-0"
                        style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                      >
                        {bridgeCfg.openai_python}
                      </pre>
                    </div>
                    <div className="flat-card p-4 space-y-2">
                      <div className="flex items-center justify-between">
                        <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>Diffusers Bridge cURL</span>
                        <button
                          onClick={() => copyToClipboard('curl', bridgeCfg.diffusers_curl)}
                          className="btn-secondary px-2 py-1 text-xs"
                        >
                          Copy
                        </button>
                      </div>
                      <pre
                        className="p-3 rounded-md font-mono-tech overflow-x-auto m-0"
                        style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)' }}
                      >
                        {bridgeCfg.diffusers_curl}
                      </pre>
                    </div>
                  </div>
                </div>
              )}
            </div>
          )}

          {/* SETTINGS */}
          {view === 'settings' && settings && paths && (
            <div className="space-y-5 fade-in text-xs">
              <div className="space-y-1">
                <h1 className="font-editorial text-xl font-normal">Settings &amp; Portability</h1>
                <p style={{ color: 'var(--text-muted)' }}>
                  Data directory stays self-contained next to <span className="font-mono-tech">ModelDock.exe</span> when writable.
                </p>
              </div>

              <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
                <div className="flat-card p-4 space-y-3.5">
                  <div className="flex items-center justify-between">
                    <h2 className="uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                      Storage &amp; Linking
                    </h2>
                    <span className={`${paths.portable_mode ? 'badge-ok' : 'badge-warn'} px-2 py-0.5 rounded-full text-[11px]`}>
                      {paths.portable_mode ? 'Portable Sidecar' : 'LocalAppData Fallback'}
                    </span>
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium block">Data Folder</label>
                    <div
                      className="px-3 py-2 rounded-md font-mono-tech break-all"
                      style={{ border: '1px solid var(--border-hairline)', background: 'var(--bg-canvas)', color: 'var(--text-muted)' }}
                    >
                      {paths.data_dir}
                    </div>
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium block">Central Model Library</label>
                    <div className="flex gap-2">
                      <input
                        value={settings.library_dir}
                        onChange={(e) => setSettings({ ...settings, library_dir: e.target.value })}
                        className="flex-1 input-box px-3 py-2 font-mono-tech text-xs min-w-0"
                      />
                      <button
                        onClick={() => void handleBrowseFolder((dir) => setSettings({ ...settings, library_dir: dir }))}
                        className="btn-secondary px-3 py-2 text-xs"
                      >
                        Browse
                      </button>
                    </div>
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    <div className="space-y-1">
                      <label className="font-medium block">Link Strategy</label>
                      <select
                        value={settings.link_mode}
                        onChange={(e) => setSettings({ ...settings, link_mode: e.target.value as LinkMode })}
                        className="w-full input-box px-2.5 py-2 text-xs"
                      >
                        <option value="hardlink">Hardlink (0 extra bytes)</option>
                        <option value="symlink">Symlink (fallback Copy)</option>
                        <option value="copy">Copy</option>
                      </select>
                    </div>
                    <div className="space-y-1">
                      <label className="font-medium block">Concurrent Downloads</label>
                      <input
                        type="number"
                        min={1}
                        max={6}
                        value={settings.max_concurrent_downloads}
                        onChange={(e) =>
                          setSettings({
                            ...settings,
                            max_concurrent_downloads: Number(e.target.value) || 2,
                          })
                        }
                        className="w-full input-box px-2.5 py-2 font-mono-tech text-xs"
                      />
                    </div>
                  </div>
                  <button
                    onClick={() => void handleSaveSettings(settings)}
                    className="btn-primary px-4 py-2 text-xs font-medium"
                  >
                    Save Storage Settings
                  </button>
                </div>

                <div className="flat-card p-4 space-y-3.5">
                  <div className="flex items-center justify-between">
                    <h2 className="uppercase tracking-wider font-semibold" style={{ color: 'var(--text-muted)' }}>
                      Hugging Face Auth &amp; Network
                    </h2>
                    <span className={`${settings.has_hf_token ? 'badge-ok' : 'badge-warn'} px-2 py-0.5 rounded-full text-[11px]`}>
                      {settings.has_hf_token ? 'Saved' : 'Not Set'}
                    </span>
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium block">Access Token (for gated repos like ideogram-ai)</label>
                    <div className="flex gap-2">
                      <input
                        type="password"
                        value={tokenDraft}
                        onChange={(e) => setTokenDraft(e.target.value)}
                        placeholder={settings.has_hf_token ? 'Enter new token to replace...' : 'hf_...'}
                        className="flex-1 input-box px-3 py-2 font-mono-tech text-xs min-w-0"
                      />
                      <button
                        disabled={verifyingToken}
                        onClick={() => void handleSaveToken()}
                        className="btn-primary px-3 py-2 text-xs whitespace-nowrap"
                      >
                        {verifyingToken ? 'Checking...' : 'Save & Verify'}
                      </button>
                    </div>
                    <div className="flex items-center justify-between pt-1">
                      <select
                        value={settings.hf_token_mode}
                        onChange={(e) => setSettings({ ...settings, hf_token_mode: e.target.value as SecretMode })}
                        className="input-box px-2 py-1 text-[11px]"
                      >
                        <option value="dpapi">Encrypt with Windows DPAPI (this PC)</option>
                        <option value="plain_portable">Portable obfuscated (USB / multi-PC)</option>
                      </select>
                      <button
                        onClick={() => void api.openExternalUrl('https://huggingface.co/settings/tokens').catch((e) => notify(`Could not open browser: ${String(e)}`))}
                        className="underline cursor-pointer text-[11px]"
                        style={{ color: 'var(--info-fg)' }}
                      >
                        Create token on HF
                      </button>
                    </div>
                    {whoami && (
                      <div className={`${whoami.valid ? 'badge-ok' : 'badge-err'} px-2.5 py-1.5 rounded text-xs inline-flex items-center gap-1.5 mt-1`}>
                        <ShieldCheck size={13} weight="bold" />
                        {whoami.valid ? `Signed in as ${whoami.username}` : whoami.error}
                      </div>
                    )}
                  </div>
                  <div className="space-y-1 pt-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
                    <div className="flex items-center justify-between">
                      <label className="font-medium block">Civitai API Key (optional, for early-access / gated models)</label>
                      <span className={`${settings.has_civitai_token ? 'badge-ok' : 'badge-neutral'} px-2 py-0.5 rounded-full text-[11px]`}>
                        {settings.has_civitai_token ? 'Saved' : 'Not Set'}
                      </span>
                    </div>
                    <div className="flex gap-2">
                      <input
                        type="password"
                        value={civitaiDraft}
                        onChange={(e) => setCivitaiDraft(e.target.value)}
                        placeholder={settings.has_civitai_token ? 'Enter new key to replace...' : 'Paste Civitai API key'}
                        className="flex-1 input-box px-3 py-2 font-mono-tech text-xs min-w-0"
                      />
                      <button
                        disabled={verifyingCivitai}
                        onClick={() => void handleSaveCivitaiToken()}
                        className="btn-secondary px-3 py-2 text-xs whitespace-nowrap"
                      >
                        {verifyingCivitai ? 'Checking...' : 'Save & Verify'}
                      </button>
                    </div>
                    <div className="flex items-center justify-between pt-0.5">
                      <span className="text-[11px]" style={{ color: 'var(--text-muted)' }}>
                        Only sent to <span className="font-mono-tech">civitai.com</span>; stripped on CDN redirect.
                      </span>
                      <button
                        onClick={() => void api.openExternalUrl('https://civitai.com/user/account').catch((e) => notify(`Could not open browser: ${String(e)}`))}
                        className="underline cursor-pointer text-[11px]"
                        style={{ color: 'var(--info-fg)' }}
                      >
                        Get API key
                      </button>
                    </div>
                    {civitaiWhoami && (
                      <div className={`${civitaiWhoami.valid ? 'badge-ok' : 'badge-err'} px-2.5 py-1.5 rounded text-xs inline-flex items-center gap-1.5 mt-1`}>
                        <ShieldCheck size={13} weight="bold" />
                        {civitaiWhoami.valid ? `Signed in as ${civitaiWhoami.username}` : civitaiWhoami.error}
                      </div>
                    )}
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium block">Proxy (HTTP / SOCKS5)</label>
                    <input
                      value={settings.proxy_url}
                      onChange={(e) => setSettings({ ...settings, proxy_url: e.target.value })}
                      placeholder="Optional, e.g. socks5://127.0.0.1:10808"
                      className="w-full input-box px-3 py-2 font-mono-tech text-xs"
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium block">Hugging Face Endpoint / Mirror</label>
                    <input
                      value={settings.hf_endpoint}
                      onChange={(e) => setSettings({ ...settings, hf_endpoint: e.target.value })}
                      className="w-full input-box px-3 py-2 font-mono-tech text-xs"
                    />
                  </div>
                  <div className="flex gap-2">
                    <button
                      onClick={() => void handleSaveSettings(settings)}
                      className="btn-secondary px-3 py-1.5 text-xs"
                    >
                      Save Network
                    </button>
                    <button
                      onClick={() =>
                        void api
                          .exportDiagnostics()
                          .then((p) => notify(`Exported redacted diagnostics: ${p}`))
                          .catch((e) => notify(String(e)))
                      }
                      className="btn-secondary px-3 py-1.5 text-xs"
                    >
                      Export Diagnostics
                    </button>
                  </div>
                </div>
              </div>

              <div className="flat-card p-3.5 flex flex-wrap items-center justify-between gap-3 text-xs" style={{ color: 'var(--text-muted)' }}>
                <div className="flex flex-wrap items-center gap-3">
                  <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>Shortcuts:</span>
                  <span><span className="kbd">Ctrl</span> + <span className="kbd">L</span> Focus Link Bar</span>
                  <span><span className="kbd">Ctrl</span> + <span className="kbd">D</span> Downloads</span>
                  <span><span className="kbd">Esc</span> Close Modal</span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>Theme:</span>
                  <button
                    onClick={() => setTheme('dark')}
                    className={`${theme === 'dark' ? 'btn-primary' : 'btn-secondary'} px-2.5 py-1 text-xs`}
                  >
                    Dark
                  </button>
                  <button
                    onClick={() => setTheme('light')}
                    className={`${theme === 'light' ? 'btn-primary' : 'btn-secondary'} px-2.5 py-1 text-xs`}
                  >
                    Light
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>
      </main>

      {plan && (
        <InstallPlanModal
          plan={plan}
          busy={planBusy}
          onClose={() => setPlan(null)}
          onConfirm={(p) => void handleConfirmPlan(p)}
        />
      )}

      {deleteConfirmIds && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: 'var(--scrim)' }}
          onClick={() => !deleteBusy && setDeleteConfirmIds(null)}
        >
          <div
            className="flat-card w-full max-w-md p-5 space-y-4 fade-in text-xs"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="space-y-1">
              <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                Delete {deleteConfirmIds.length} download task{deleteConfirmIds.length === 1 ? '' : 's'}?
              </h2>
              <p style={{ color: 'var(--text-muted)' }}>
                Choose whether to remove only the task history entry or also delete the downloaded file(s), any <span className="font-mono-tech">.part</span> temp file, and linked copies from disk.
              </p>
            </div>
            <div
              className="max-h-36 overflow-y-auto rounded-md p-2.5 space-y-1 font-mono-tech text-[11px]"
              style={{ background: 'var(--bg-canvas)', border: '1px solid var(--border-hairline)', color: 'var(--text-muted)' }}
            >
              {jobs
                .filter((j) => deleteConfirmIds.includes(j.id))
                .map((j) => (
                  <div key={j.id} className="truncate">
                    {j.file_name} ({formatBytes(j.downloaded_bytes)})
                  </div>
                ))}
            </div>
            <div className="flex flex-wrap items-center justify-end gap-2">
              <button
                disabled={deleteBusy}
                onClick={() => setDeleteConfirmIds(null)}
                className="btn-secondary px-3 py-1.5 text-xs"
              >
                Cancel
              </button>
              <button
                disabled={deleteBusy}
                onClick={() => void handleDeleteJobs(deleteConfirmIds, false)}
                className="btn-secondary px-3 py-1.5 text-xs"
              >
                Remove info only
              </button>
              <button
                disabled={deleteBusy}
                onClick={() => void handleDeleteJobs(deleteConfirmIds, true)}
                className="badge-err px-3 py-1.5 rounded-md text-xs font-medium cursor-pointer"
              >
                {deleteBusy ? 'Deleting...' : 'Delete + files'}
              </button>
            </div>
          </div>
        </div>
      )}

      {updateModal && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: 'var(--scrim)' }}
          onClick={() => setUpdateModal(null)}
        >
          <div
            className="flat-card w-full max-w-md p-5 space-y-4 fade-in text-xs"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="space-y-1">
              <div className="flex items-center justify-between gap-2">
                <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                  {updateModal.display_name} Update Check
                </h2>
                <span className={`${updateModal.update_available ? 'badge-info' : 'badge-ok'} px-2 py-0.5 rounded-full text-[11px]`}>
                  {updateModal.update_available ? 'Update Available' : 'Up to Date'}
                </span>
              </div>
              <p className="leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                {updateModal.message}
              </p>
            </div>
            {(updateModal.current_version || updateModal.latest_version) && (
              <div
                className="rounded-md p-3 font-mono-tech text-[11px] flex items-center justify-between"
                style={{ background: 'var(--bg-canvas)', border: '1px solid var(--border-hairline)' }}
              >
                <span>Current: {updateModal.current_version || 'unknown'}</span>
                <span>Latest: {updateModal.latest_version || 'unknown'}</span>
              </div>
            )}
            <div className="flex flex-wrap items-center justify-end gap-2">
              {updateModal.release_url && (
                <button
                  onClick={() => void api.openExternalUrl(updateModal.release_url!).catch((e) => notify(String(e)))}
                  className="btn-secondary px-3 py-1.5 text-xs"
                >
                  Release Notes
                </button>
              )}
              <button onClick={() => setUpdateModal(null)} className="btn-secondary px-3 py-1.5 text-xs">
                Close
              </button>
              {updateModal.update_available && (
                <button
                  onClick={() => void handleApplyUpdate(updateModal.tool)}
                  className="btn-primary px-3.5 py-1.5 text-xs font-medium"
                >
                  Install Update
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {stopProcModal && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: 'var(--scrim)' }}
          onClick={() => !stoppingProcs && setStopProcModal(null)}
        >
          <div
            className="flat-card w-full max-w-lg p-5 space-y-4 fade-in text-xs"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="space-y-1">
              <div className="flex items-center justify-between gap-2">
                <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                  Stop running process(es) first?
                </h2>
                <span className="badge-warn px-2 py-0.5 rounded-full text-[11px]">
                  Permission Required
                </span>
              </div>
              <p className="leading-relaxed" style={{ color: 'var(--text-muted)' }}>
                {stopProcModal.reason}
              </p>
            </div>
            <div
              className="rounded-md p-2.5 max-h-[180px] overflow-y-auto space-y-2"
              style={{ background: 'var(--bg-canvas)', border: '1px solid var(--border-hairline)' }}
            >
              {stopProcModal.processes.map((p) => (
                <div key={p.pid} className="space-y-0.5">
                  <div className="flex items-center gap-2">
                    <span className="font-semibold" style={{ color: 'var(--text-primary)' }}>
                      {p.name || 'process'}
                    </span>
                    <span className="badge-neutral px-1.5 py-0.5 rounded text-[10px] font-mono-tech">
                      PID {p.pid}
                    </span>
                  </div>
                  {p.command_line && (
                    <div className="font-mono-tech text-[10px] break-all" style={{ color: 'var(--text-subtle)' }}>
                      {p.command_line}
                    </div>
                  )}
                </div>
              ))}
            </div>
            <div className="flex flex-wrap items-center justify-end gap-2">
              <button
                disabled={stoppingProcs}
                onClick={() => setStopProcModal(null)}
                className="btn-secondary px-3 py-1.5 text-xs"
              >
                Cancel
              </button>
              <button
                disabled={stoppingProcs}
                onClick={() => void handleConfirmStopAndContinue()}
                className="btn-primary px-3.5 py-1.5 text-xs font-medium"
              >
                {stoppingProcs ? 'Stopping...' : 'Stop & Continue'}
              </button>
            </div>
          </div>
        </div>
      )}

      {deleteToolModal && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4"
          style={{ background: 'var(--scrim)' }}
          onClick={() => !deleteBusy && setDeleteToolModal(null)}
        >
          <div
            className="flat-card w-full max-w-md p-5 space-y-4 fade-in text-xs"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="space-y-1">
              <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
                Remove {deleteToolModal.label}?
              </h2>
              <p style={{ color: 'var(--text-muted)' }}>
                {deleteToolModal.tool === 'ollama'
                  ? 'Portable Ollama folders are deleted directly. System-installed Ollama opens Windows Apps & Features so you can uninstall it safely.'
                  : 'Choose whether to unregister from ModelDock (keep files on disk) or delete the installed folder permanently.'}
              </p>
            </div>
            <div
              className="rounded-md p-2.5 font-mono-tech text-[11px] whitespace-pre-wrap break-all"
              style={{ background: 'var(--bg-canvas)', border: '1px solid var(--border-hairline)', color: 'var(--text-muted)' }}
            >
              {deleteToolModal.detail}
            </div>
            <div className="flex flex-wrap items-center justify-end gap-2">
              <button
                disabled={deleteBusy}
                onClick={() => setDeleteToolModal(null)}
                className="btn-secondary px-3 py-1.5 text-xs"
              >
                Cancel
              </button>
              {deleteToolModal.tool !== 'ollama' && (
                <button
                  disabled={deleteBusy}
                  onClick={() => void handleDeleteTool(deleteToolModal.tool, false)}
                  className="btn-secondary px-3 py-1.5 text-xs"
                >
                  Unregister Only
                </button>
              )}
              <button
                disabled={deleteBusy}
                onClick={() => void handleDeleteTool(deleteToolModal.tool, true)}
                className="badge-err px-3 py-1.5 rounded-md text-xs font-medium cursor-pointer"
              >
                {deleteBusy ? 'Removing...' : deleteToolModal.tool === 'ollama' ? 'Uninstall' : 'Delete Files'}
              </button>
            </div>
          </div>
        </div>
      )}

      {toastMsg && (
        <div
          className="fixed bottom-4 right-4 z-50 flat-card px-3.5 py-2.5 text-xs fade-in"
          style={{ color: 'var(--text-primary)', boxShadow: '0 2px 10px rgba(0,0,0,0.06)' }}
        >
          {toastMsg}
        </div>
      )}
    </div>
  );
}
