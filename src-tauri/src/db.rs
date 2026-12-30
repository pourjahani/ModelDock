use crate::types::{
    DownloadJob, InstallPlan, InstalledModel, LinkMode, ManagedVenv, Settings, TargetLinkRecord,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        let conn = Connection::open(db_path)
            .map_err(|e| format!("Failed opening SQLite db {}: {e}", db_path.display()))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS installed_models (
                id TEXT PRIMARY KEY,
                source_url TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                revision TEXT NOT NULL,
                display_name TEXT NOT NULL,
                task_type TEXT NOT NULL,
                runtime TEXT NOT NULL,
                variant TEXT NOT NULL,
                license TEXT,
                install_dir TEXT NOT NULL,
                total_bytes INTEGER NOT NULL,
                sha256_verified INTEGER NOT NULL DEFAULT 0,
                installed_at TEXT NOT NULL,
                base_model TEXT,
                trigger_words_json TEXT NOT NULL DEFAULT '[]',
                status TEXT NOT NULL DEFAULT 'installed'
            );

            CREATE TABLE IF NOT EXISTS target_links (
                id TEXT PRIMARY KEY,
                model_id TEXT NOT NULL,
                target_app TEXT NOT NULL,
                dest_path TEXT NOT NULL,
                link_mode TEXT NOT NULL,
                FOREIGN KEY (model_id) REFERENCES installed_models(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS download_jobs (
                id TEXT PRIMARY KEY,
                plan_id TEXT NOT NULL,
                file_name TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                url TEXT NOT NULL,
                canonical_dest TEXT NOT NULL,
                link_dest TEXT,
                link_mode TEXT NOT NULL,
                expected_size INTEGER NOT NULL,
                expected_sha256 TEXT,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                speed_bps INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                sha_status TEXT NOT NULL,
                error TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS install_plans (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                target_app TEXT NOT NULL,
                plan_json TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS managed_venvs (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                python_version TEXT NOT NULL,
                torch_backend TEXT NOT NULL,
                path TEXT NOT NULL,
                packages_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| format!("Failed initializing schema: {e}"))?;
        // Safe migrations for existing catalog.db files from earlier builds
        let _ = conn.execute("ALTER TABLE installed_models ADD COLUMN base_model TEXT", []);
        let _ = conn.execute(
            "ALTER TABLE installed_models ADD COLUMN trigger_words_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE installed_models ADD COLUMN status TEXT NOT NULL DEFAULT 'installed'",
            [],
        );
        Ok(())
    }

    pub fn load_settings(&self, default_library_dir: &str, portable_mode: bool) -> Result<Settings, String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let raw: Option<String> = conn
            .query_row("SELECT value_json FROM settings WHERE key = 'app_settings'", [], |r| r.get(0))
            .optional()
            .map_err(|e| format!("Failed reading settings: {e}"))?;

        let mut settings = if let Some(json) = raw {
            serde_json::from_str::<Settings>(&json).unwrap_or_default()
        } else {
            Settings::default()
        };

        if settings.library_dir.trim().is_empty() {
            settings.library_dir = default_library_dir.to_string();
        }
        settings.portable_mode = portable_mode;
        settings.has_hf_token = settings
            .hf_token_encrypted
            .as_ref()
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        settings.has_civitai_token = settings
            .civitai_token_encrypted
            .as_ref()
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let json = serde_json::to_string(settings).map_err(|e| format!("Serialize error: {e}"))?;
        conn.execute(
            "INSERT INTO settings (key, value_json) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![json],
        )
        .map_err(|e| format!("Failed saving settings: {e}"))?;
        Ok(())
    }

    pub fn save_plan(&self, plan: &InstallPlan, status: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let json = serde_json::to_string(plan).map_err(|e| format!("Serialize plan error: {e}"))?;
        conn.execute(
            "INSERT INTO install_plans (id, title, target_app, plan_json, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status, plan_json = excluded.plan_json",
            params![plan.id, plan.title, plan.target_app, json, status, plan.created_at],
        )
        .map_err(|e| format!("Failed saving plan: {e}"))?;
        Ok(())
    }

    pub fn upsert_download_job(&self, job: &DownloadJob) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let mode_str = serde_json::to_string(&job.link_mode)
            .unwrap_or_else(|_| "\"hardlink\"".to_string())
            .trim_matches('"')
            .to_string();
        conn.execute(
            "INSERT INTO download_jobs (
                id, plan_id, file_name, repo_id, url, canonical_dest, link_dest, link_mode,
                expected_size, expected_sha256, downloaded_bytes, speed_bps, status, sha_status,
                error, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
             ON CONFLICT(id) DO UPDATE SET
                downloaded_bytes = excluded.downloaded_bytes,
                speed_bps = excluded.speed_bps,
                status = excluded.status,
                sha_status = excluded.sha_status,
                error = excluded.error,
                updated_at = excluded.updated_at",
            params![
                job.id,
                job.plan_id,
                job.file_name,
                job.repo_id,
                job.url,
                job.canonical_dest,
                job.link_dest,
                mode_str,
                job.expected_size as i64,
                job.expected_sha256,
                job.downloaded_bytes as i64,
                job.speed_bps as i64,
                job.status,
                job.sha_status,
                job.error,
                job.created_at,
                job.updated_at
            ],
        )
        .map_err(|e| format!("Failed saving download job: {e}"))?;
        Ok(())
    }

    pub fn list_download_jobs(&self) -> Result<Vec<DownloadJob>, String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, plan_id, file_name, repo_id, url, canonical_dest, link_dest, link_mode,
                        expected_size, expected_sha256, downloaded_bytes, speed_bps, status,
                        sha_status, error, created_at, updated_at
                 FROM download_jobs ORDER BY created_at DESC",
            )
            .map_err(|e| format!("Failed preparing jobs query: {e}"))?;

        let rows = stmt
            .query_map([], |r| {
                let mode_raw: String = r.get(7)?;
                let link_mode = match mode_raw.as_str() {
                    "symlink" => LinkMode::Symlink,
                    "copy" => LinkMode::Copy,
                    _ => LinkMode::Hardlink,
                };
                Ok(DownloadJob {
                    id: r.get(0)?,
                    plan_id: r.get(1)?,
                    file_name: r.get(2)?,
                    repo_id: r.get(3)?,
                    url: r.get(4)?,
                    canonical_dest: r.get(5)?,
                    link_dest: r.get(6)?,
                    link_mode,
                    expected_size: r.get::<_, i64>(8)? as u64,
                    expected_sha256: r.get(9)?,
                    downloaded_bytes: r.get::<_, i64>(10)? as u64,
                    speed_bps: r.get::<_, i64>(11)? as u64,
                    status: r.get(12)?,
                    sha_status: r.get(13)?,
                    error: r.get(14)?,
                    created_at: r.get(15)?,
                    updated_at: r.get(16)?,
                })
            })
            .map_err(|e| format!("Failed listing jobs: {e}"))?;

        let mut list = Vec::new();
        for row in rows {
            list.push(row.map_err(|e| format!("Job row error: {e}"))?);
        }
        Ok(list)
    }

    pub fn clear_finished_downloads(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        conn.execute(
            "DELETE FROM download_jobs WHERE status IN ('completed', 'cancelled')",
            [],
        )
        .map_err(|e| format!("Failed clearing jobs: {e}"))?;
        Ok(())
    }

    pub fn delete_download_jobs(&self, job_ids: &[String]) -> Result<Vec<DownloadJob>, String> {
        if job_ids.is_empty() {
            return Ok(Vec::new());
        }
        let all = self.list_download_jobs()?;
        let removed: Vec<DownloadJob> = all
            .into_iter()
            .filter(|j| job_ids.iter().any(|id| id == &j.id))
            .collect();

        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        for id in job_ids {
            conn.execute("DELETE FROM download_jobs WHERE id = ?1", params![id])
                .map_err(|e| format!("Failed deleting download job {id}: {e}"))?;
        }
        Ok(removed)
    }

    pub fn upsert_installed_model(&self, model: &InstalledModel) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let tw_json = serde_json::to_string(&model.trigger_words).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "INSERT INTO installed_models (
                id, source_url, repo_id, revision, display_name, task_type, runtime, variant,
                license, install_dir, total_bytes, sha256_verified, installed_at, base_model, trigger_words_json, status
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
             ON CONFLICT(id) DO UPDATE SET
                install_dir = excluded.install_dir,
                total_bytes = excluded.total_bytes,
                sha256_verified = excluded.sha256_verified,
                base_model = excluded.base_model,
                trigger_words_json = excluded.trigger_words_json,
                status = excluded.status",
            params![
                model.id,
                model.source_url,
                model.repo_id,
                model.revision,
                model.display_name,
                model.task_type,
                model.runtime,
                model.variant,
                model.license,
                model.install_dir,
                model.total_bytes as i64,
                if model.sha256_verified { 1 } else { 0 },
                model.installed_at,
                model.base_model,
                tw_json,
                if model.status.trim().is_empty() { "installed" } else { model.status.as_str() }
            ],
        )
        .map_err(|e| format!("Failed inserting model: {e}"))?;
        Ok(())
    }

    pub fn add_target_link(&self, link: &TargetLinkRecord) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        conn.execute(
            "INSERT INTO target_links (id, model_id, target_app, dest_path, link_mode)
             VALUES (?1,?2,?3,?4,?5)",
            params![link.id, link.model_id, link.target_app, link.dest_path, link.link_mode],
        )
        .map_err(|e| format!("Failed adding link record: {e}"))?;
        Ok(())
    }

    pub fn list_installed_models(&self) -> Result<Vec<InstalledModel>, String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, source_url, repo_id, revision, display_name, task_type, runtime,
                        variant, license, install_dir, total_bytes, sha256_verified, installed_at,
                        base_model, trigger_words_json, status
                 FROM installed_models ORDER BY installed_at DESC",
            )
            .map_err(|e| format!("Failed querying installed models: {e}"))?;

        let rows = stmt
            .query_map([], |r| {
                let raw_tw: String = r.get(14).unwrap_or_else(|_| "[]".to_string());
                let trigger_words: Vec<String> = serde_json::from_str(&raw_tw).unwrap_or_default();
                let status: String = r
                    .get::<_, String>(15)
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "installed".to_string());
                Ok(InstalledModel {
                    id: r.get(0)?,
                    source_url: r.get(1)?,
                    repo_id: r.get(2)?,
                    revision: r.get(3)?,
                    display_name: r.get(4)?,
                    task_type: r.get(5)?,
                    runtime: r.get(6)?,
                    variant: r.get(7)?,
                    license: r.get(8)?,
                    install_dir: r.get(9)?,
                    total_bytes: r.get::<_, i64>(10)? as u64,
                    sha256_verified: r.get::<_, i64>(11)? != 0,
                    installed_at: r.get(12)?,
                    base_model: r.get(13).ok(),
                    trigger_words,
                    status,
                    contents_summary: Vec::new(),
                    content_items: Vec::new(),
                    links: Vec::new(),
                })
            })
            .map_err(|e| format!("Model rows error: {e}"))?;

        let mut models = Vec::new();
        for row in rows {
            models.push(row.map_err(|e| format!("Model row parse error: {e}"))?);
        }

        let mut link_stmt = conn
            .prepare("SELECT id, model_id, target_app, dest_path, link_mode FROM target_links")
            .map_err(|e| format!("Failed querying links: {e}"))?;
        let link_rows = link_stmt
            .query_map([], |r| {
                Ok(TargetLinkRecord {
                    id: r.get(0)?,
                    model_id: r.get(1)?,
                    target_app: r.get(2)?,
                    dest_path: r.get(3)?,
                    link_mode: r.get(4)?,
                })
            })
            .map_err(|e| format!("Link rows error: {e}"))?;

        for l in link_rows {
            let link = l.map_err(|e| format!("Link row error: {e}"))?;
            if let Some(m) = models.iter_mut().find(|m| m.id == link.model_id) {
                m.links.push(link);
            }
        }
        drop(link_stmt);
        drop(stmt);
        drop(conn);

        let all_jobs = self.list_download_jobs().unwrap_or_default();
        for m in &mut models {
            let matched_jobs = jobs_for_model(m, &all_jobs);
            if m.status != "installed" {
                m.status = derive_model_status(&m.status, &matched_jobs);
            }
            let (summary, items) = scan_model_content_details(
                std::path::Path::new(&m.install_dir),
                &m.links,
                &matched_jobs,
            );
            m.contents_summary = summary;
            m.content_items = items;
        }
        Ok(models)
    }

    pub fn delete_installed_model(&self, model_id: &str) -> Result<Option<InstalledModel>, String> {
        let all = self.list_installed_models()?;
        let found = all.into_iter().find(|m| m.id == model_id);
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        conn.execute("DELETE FROM installed_models WHERE id = ?1", params![model_id])
            .map_err(|e| format!("Failed deleting model: {e}"))?;
        Ok(found)
    }

    pub fn upsert_managed_venv(&self, venv: &ManagedVenv) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let pkgs = serde_json::to_string(&venv.packages).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "INSERT INTO managed_venvs (id, name, python_version, torch_backend, path, packages_json, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET packages_json = excluded.packages_json, torch_backend = excluded.torch_backend",
            params![venv.id, venv.name, venv.python_version, venv.torch_backend, venv.path, pkgs, venv.created_at],
        )
        .map_err(|e| format!("Failed saving venv: {e}"))?;
        Ok(())
    }

    pub fn list_managed_venvs(&self) -> Result<Vec<ManagedVenv>, String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        let mut stmt = conn
            .prepare("SELECT id, name, python_version, torch_backend, path, packages_json, created_at FROM managed_venvs ORDER BY created_at DESC")
            .map_err(|e| format!("Failed querying venvs: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                let raw_pkgs: String = r.get(5)?;
                let packages: Vec<String> = serde_json::from_str(&raw_pkgs).unwrap_or_default();
                Ok(ManagedVenv {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    python_version: r.get(2)?,
                    torch_backend: r.get(3)?,
                    path: r.get(4)?,
                    packages,
                    created_at: r.get(6)?,
                })
            })
            .map_err(|e| format!("Venv rows error: {e}"))?;
        let mut list = Vec::new();
        for row in rows {
            list.push(row.map_err(|e| format!("Venv row parse error: {e}"))?);
        }
        Ok(list)
    }

    pub fn delete_managed_venv(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB mutex poisoned".to_string())?;
        conn.execute("DELETE FROM managed_venvs WHERE id = ?1", params![id])
            .map_err(|e| format!("Failed deleting venv: {e}"))?;
        Ok(())
    }
}

fn norm_dir_prefix(raw: &str) -> String {
    let s = raw.replace('/', "\\").to_ascii_lowercase();
    let trimmed = s.trim_end_matches('\\');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\\")
    }
}

fn jobs_for_model<'a>(model: &InstalledModel, jobs: &'a [DownloadJob]) -> Vec<&'a DownloadJob> {
    let dir_prefix = norm_dir_prefix(&model.install_dir);
    let mut matched: Vec<&DownloadJob> = jobs
        .iter()
        .filter(|j| {
            if !dir_prefix.is_empty() {
                let dest = j.canonical_dest.replace('/', "\\").to_ascii_lowercase();
                if dest.starts_with(&dir_prefix) {
                    return true;
                }
            }
            false
        })
        .collect();
    if matched.is_empty() {
        matched = jobs
            .iter()
            .filter(|j| !model.repo_id.is_empty() && j.repo_id.eq_ignore_ascii_case(&model.repo_id))
            .collect();
    }
    matched
}

pub fn derive_model_status(current: &str, jobs: &[&DownloadJob]) -> String {
    if jobs.is_empty() {
        return current.to_string();
    }
    let mut downloading = 0usize;
    let mut pending = 0usize;
    let mut completed = 0usize;
    let mut failed = 0usize;
    for j in jobs {
        match j.status.as_str() {
            "downloading" | "verifying" => downloading += 1,
            "queued" | "paused" => pending += 1,
            "completed" => completed += 1,
            "failed" => failed += 1,
            _ => pending += 1,
        }
    }
    if downloading > 0 {
        "downloading".to_string()
    } else if completed == jobs.len() {
        "installed".to_string()
    } else if completed > 0 {
        if pending > 0 {
            "pending".to_string()
        } else {
            "partial".to_string()
        }
    } else if pending > 0 {
        "pending".to_string()
    } else if failed > 0 {
        "failed".to_string()
    } else {
        current.to_string()
    }
}

fn known_content_subdir(path_str: &str) -> Option<String> {
    let lower = path_str.replace('/', "\\");
    let known = [
        "checkpoints",
        "diffusion_models",
        "unet",
        "text_encoders",
        "text_encoder",
        "text_encoder_2",
        "clip",
        "clip_vision",
        "vae",
        "loras",
        "controlnet",
        "embeddings",
        "upscale_models",
        "workflows",
        "scheduler",
        "tokenizer",
        "tokenizer_2",
        "feature_extractor",
        "safety_checker",
        "transformer",
    ];
    for seg in lower.split('\\') {
        let sl = seg.to_ascii_lowercase();
        if known.contains(&sl.as_str()) {
            return Some(sl);
        }
    }
    None
}

const CONTENT_PRIORITY: &[&str] = &[
    "checkpoints",
    "diffusion_models",
    "transformer",
    "unet",
    "text_encoders",
    "text_encoder",
    "text_encoder_2",
    "clip",
    "clip_vision",
    "vae",
    "loras",
    "controlnet",
    "embeddings",
    "upscale_models",
    "workflows",
    "gguf",
    "safetensors",
    "ckpt",
    "scheduler",
    "tokenizer",
    "tokenizer_2",
    "feature_extractor",
    "safety_checker",
];

fn role_priority_index(role: &str) -> usize {
    CONTENT_PRIORITY
        .iter()
        .position(|p| p.eq_ignore_ascii_case(role))
        .unwrap_or(CONTENT_PRIORITY.len() + 1)
}

fn infer_content_role(rel_path: &str, file_name: &str) -> String {
    if let Some(sub) = known_content_subdir(rel_path) {
        return sub;
    }
    let clean = file_name
        .trim_end_matches(".part")
        .to_ascii_lowercase();
    if clean.ends_with(".gguf") {
        "gguf".to_string()
    } else if clean.ends_with(".safetensors") {
        "safetensors".to_string()
    } else if clean.ends_with(".ckpt") {
        "ckpt".to_string()
    } else if clean.ends_with(".pt") || clean.ends_with(".pth") || clean.ends_with(".bin") {
        "weights".to_string()
    } else if clean.ends_with(".onnx") {
        "onnx".to_string()
    } else if clean.ends_with(".json") {
        "config".to_string()
    } else {
        "file".to_string()
    }
}

fn collect_disk_items(
    root: &std::path::Path,
    dir: &std::path::Path,
    depth: usize,
    out: &mut Vec<crate::types::ModelContentItem>,
) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.to_ascii_lowercase().ends_with(".tmp") {
            continue;
        }
        if p.is_dir() {
            collect_disk_items(root, &p, depth - 1, out);
        } else {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            let is_part = name.to_ascii_lowercase().ends_with(".part");
            let display_name = if is_part {
                name[..name.len() - 5].to_string()
            } else {
                name.clone()
            };
            let folder_path = p
                .parent()
                .unwrap_or(root)
                .to_string_lossy()
                .to_string();
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let role = infer_content_role(&rel, &display_name);
            out.push(crate::types::ModelContentItem {
                name: display_name,
                role,
                rel_path: rel,
                folder_path,
                size_bytes,
                status: if is_part {
                    "downloading".to_string()
                } else {
                    "downloaded".to_string()
                },
            });
        }
    }
}

pub fn scan_model_content_details(
    install_dir: &std::path::Path,
    links: &[TargetLinkRecord],
    jobs: &[&DownloadJob],
) -> (Vec<String>, Vec<crate::types::ModelContentItem>) {
    use std::collections::{BTreeMap, HashSet};

    let mut items: Vec<crate::types::ModelContentItem> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    // Map jobs by lowercase filename for live status enrichment
    let mut job_by_name: BTreeMap<String, &DownloadJob> = BTreeMap::new();
    for j in jobs {
        job_by_name.insert(j.file_name.to_ascii_lowercase(), j);
    }

    if install_dir.exists() {
        let mut disk_items = Vec::new();
        collect_disk_items(install_dir, install_dir, 4, &mut disk_items);
        for mut it in disk_items {
            let key = it.name.to_ascii_lowercase();
            if let Some(j) = job_by_name.get(&key) {
                match j.status.as_str() {
                    "downloading" | "verifying" => it.status = "downloading".to_string(),
                    "queued" | "paused" => it.status = "pending".to_string(),
                    "failed" => it.status = "failed".to_string(),
                    "completed" => it.status = "downloaded".to_string(),
                    _ => {}
                }
                if it.size_bytes == 0 && j.expected_size > 0 {
                    it.size_bytes = j.expected_size;
                }
            }
            seen_keys.insert(format!("{}:{}", it.role, key));
            seen_keys.insert(key);
            items.push(it);
        }
    }

    // Add linked companion / ComfyUI target items not already present under install_dir
    for link in links {
        let lp = std::path::Path::new(&link.dest_path);
        let fname = lp
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| link.dest_path.clone());
        let key = fname.to_ascii_lowercase();
        let role = infer_content_role(&link.dest_path, &fname);
        if seen_keys.contains(&key) || seen_keys.contains(&format!("{role}:{key}")) {
            continue;
        }
        let folder_path = lp
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| install_dir.to_string_lossy().to_string());
        let disk_size = std::fs::metadata(lp).map(|m| m.len()).unwrap_or(0);
        let (size_bytes, status) = if let Some(j) = job_by_name.get(&key) {
            let st = match j.status.as_str() {
                "completed" => "downloaded",
                "downloading" | "verifying" => "downloading",
                "failed" => "failed",
                _ => "pending",
            };
            (if disk_size > 0 { disk_size } else { j.expected_size }, st.to_string())
        } else if lp.exists() {
            (disk_size, "downloaded".to_string())
        } else {
            (0, "pending".to_string())
        };
        seen_keys.insert(key);
        items.push(crate::types::ModelContentItem {
            name: fname.clone(),
            role: role.clone(),
            rel_path: format!("{role}/{fname}"),
            folder_path,
            size_bytes,
            status,
        });
    }

    // Add any remaining download jobs not yet on disk or in links
    for j in jobs {
        let key = j.file_name.to_ascii_lowercase();
        if seen_keys.contains(&key) {
            continue;
        }
        let target_str = j
            .link_dest
            .as_deref()
            .unwrap_or(&j.canonical_dest);
        let role = infer_content_role(target_str, &j.file_name);
        let folder_path = std::path::Path::new(&j.canonical_dest)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| install_dir.to_string_lossy().to_string());
        let st = match j.status.as_str() {
            "completed" => "downloaded",
            "downloading" | "verifying" => "downloading",
            "failed" => "failed",
            _ => "pending",
        };
        seen_keys.insert(key);
        items.push(crate::types::ModelContentItem {
            name: j.file_name.clone(),
            role: role.clone(),
            rel_path: format!("{role}/{}", j.file_name),
            folder_path,
            size_bytes: j.expected_size,
            status: st.to_string(),
        });
    }

    items.sort_by(|a, b| {
        role_priority_index(&a.role)
            .cmp(&role_priority_index(&b.role))
            .then_with(|| a.role.cmp(&b.role))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for it in &items {
        *counts.entry(it.role.clone()).or_insert(0) += 1;
    }
    let mut labels = Vec::new();
    for key in CONTENT_PRIORITY {
        if let Some(c) = counts.remove(*key) {
            labels.push(format!("{key} ({c})"));
        }
    }
    for (key, c) in counts {
        labels.push(format!("{key} ({c})"));
    }
    (labels, items)
}

pub fn scan_model_contents(
    install_dir: &std::path::Path,
    links: &[TargetLinkRecord],
    jobs: &[&DownloadJob],
) -> Vec<String> {
    scan_model_content_details(install_dir, links, jobs).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_model_subfolders_and_tracks_partial_status() {
        let tmp = tempfile::tempdir().unwrap();
        let model_dir = tmp.path().join("org__repo");
        std::fs::create_dir_all(model_dir.join("unet")).unwrap();
        std::fs::create_dir_all(model_dir.join("vae")).unwrap();
        std::fs::create_dir_all(model_dir.join("text_encoders")).unwrap();
        std::fs::write(model_dir.join("unet").join("m.safetensors"), b"x").unwrap();
        std::fs::write(model_dir.join("vae").join("v.safetensors"), b"x").unwrap();
        std::fs::write(model_dir.join("text_encoders").join("t.safetensors"), b"x").unwrap();
        std::fs::write(model_dir.join("model_index.json"), b"{}").unwrap();

        let db = Database::open(&tmp.path().join("lib.db")).unwrap();
        let model = InstalledModel {
            id: "m1".into(),
            source_url: "https://huggingface.co/org/repo".into(),
            repo_id: "org/repo".into(),
            revision: "main".into(),
            display_name: "Test Model".into(),
            task_type: "text-to-image".into(),
            runtime: "comfyui".into(),
            variant: "safetensors".into(),
            license: None,
            install_dir: model_dir.to_string_lossy().to_string(),
            total_bytes: 1024,
            sha256_verified: false,
            installed_at: "2026-01-01T00:00:00Z".into(),
            base_model: None,
            trigger_words: vec![],
            status: "downloading".into(),
            contents_summary: vec![],
            content_items: vec![],
            links: vec![],
        };
        db.upsert_installed_model(&model).unwrap();

        for (id, st) in [("j1", "completed"), ("j2", "failed")] {
            db.upsert_download_job(&DownloadJob {
                id: id.into(),
                plan_id: "p1".into(),
                file_name: format!("{id}.safetensors"),
                repo_id: "org/repo".into(),
                url: "https://example.com/f".into(),
                canonical_dest: model_dir.join("unet").join(format!("{id}.safetensors")).to_string_lossy().to_string(),
                link_dest: None,
                link_mode: LinkMode::Hardlink,
                expected_size: 10,
                expected_sha256: None,
                downloaded_bytes: 10,
                speed_bps: 0,
                status: st.into(),
                sha_status: "pending".into(),
                error: None,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();
        }

        let listed = db.list_installed_models().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].status, "partial");
        assert!(listed[0].contents_summary.iter().any(|s| s.starts_with("unet (")));
        assert!(listed[0].contents_summary.contains(&"text_encoders (1)".to_string()));
        assert!(listed[0].contents_summary.contains(&"vae (1)".to_string()));
        assert!(listed[0].contents_summary.contains(&"config (1)".to_string()));
        assert!(listed[0].content_items.iter().any(|i| i.role == "unet" && i.folder_path.ends_with("unet")));
        assert!(listed[0].content_items.iter().any(|i| i.role == "vae" && i.folder_path.ends_with("vae")));
        assert!(listed[0].content_items.iter().any(|i| i.role == "text_encoders" && i.folder_path.ends_with("text_encoders")));
        assert!(listed[0].content_items.iter().any(|i| i.name == "model_index.json" && i.role == "config"));
    }

    #[test]
    fn deletes_selected_download_jobs_only() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("jobs.db")).unwrap();
        for id in ["j1", "j2", "j3"] {
            db.upsert_download_job(&DownloadJob {
                id: id.into(),
                plan_id: "p1".into(),
                file_name: format!("{id}.safetensors"),
                repo_id: "org/repo".into(),
                url: "https://example.com/f".into(),
                canonical_dest: tmp.path().join(format!("{id}.safetensors")).to_string_lossy().to_string(),
                link_dest: None,
                link_mode: LinkMode::Hardlink,
                expected_size: 100,
                expected_sha256: None,
                downloaded_bytes: 50,
                speed_bps: 0,
                status: "paused".into(),
                sha_status: "pending".into(),
                error: None,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();
        }
        let deleted = db.delete_download_jobs(&["j1".into(), "j3".into()]).unwrap();
        assert_eq!(deleted.len(), 2);
        let remaining = db.list_download_jobs().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "j2");
    }
}
