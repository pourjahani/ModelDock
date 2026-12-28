use crate::linker::attach_file;
use crate::security::redact_secrets;
use crate::types::DownloadJob;
use chrono::Utc;
use futures_util::StreamExt;
use reqwest::header::{AUTHORIZATION, CONTENT_RANGE, RANGE};
use reqwest::redirect::Policy;
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Debug)]
pub struct DownloadOutcome {
    pub bytes_written: u64,
    pub sha_status: String,
    pub link_mode_used: Option<String>,
}

/// Builds a redirect-safe reqwest client that strips Authorization headers on cross-origin redirects.
pub fn build_download_client(proxy_url: &str, origin_host: Option<String>) -> Result<Client, String> {
    let custom_redirect = Policy::custom(move |attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects");
        }
        // Reqwest automatically handles sensitive headers only in some cases;
        // we verify host manually inside follow loop below, so Policy::none() is used there.
        let _ = &origin_host;
        attempt.follow()
    });
    let _ = custom_redirect;

    let mut builder = Client::builder()
        .user_agent("ModelDock/0.1.0")
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(3600));

    let proxy = proxy_url.trim();
    if !proxy.is_empty() {
        let p = reqwest::Proxy::all(proxy).map_err(|e| format!("Invalid proxy URL '{proxy}': {e}"))?;
        builder = builder.proxy(p);
    }
    builder
        .build()
        .map_err(|e| format!("Failed creating download client: {e}"))
}

/// Resolves HTTP redirects manually, stripping Authorization on cross-origin hops (Hugging Face -> CDN/Xet).
pub async fn send_with_safe_redirects(
    client: &Client,
    initial_url: &str,
    bearer_token: Option<&str>,
    range_start: Option<u64>,
) -> Result<reqwest::Response, String> {
    let initial = Url::parse(initial_url).map_err(|e| format!("Invalid download URL: {e}"))?;
    let initial_host = initial.host_str().unwrap_or("").to_ascii_lowercase();
    let mut current_url = initial_url.to_string();

    for _hop in 0..10 {
        let parsed = Url::parse(&current_url).map_err(|e| format!("Invalid redirect URL: {e}"))?;
        let current_host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        let same_origin = current_host == initial_host;

        let mut req = client.get(&current_url);
        if same_origin {
            if let Some(tok) = bearer_token.filter(|s| !s.is_empty()) {
                req = req.header(AUTHORIZATION, format!("Bearer {tok}"));
            }
        }
        if let Some(start) = range_start.filter(|&s| s > 0) {
            req = req.header(RANGE, format!("bytes={start}-"));
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("Request error: {}", redact_secrets(&e.to_string())))?;
        let status = resp.status();

        if status.is_redirection() {
            let Some(loc) = resp.headers().get(reqwest::header::LOCATION) else {
                return Err("Redirect missing Location header".to_string());
            };
            let loc_str = loc.to_str().map_err(|_| "Invalid redirect Location header".to_string())?;
            let next = parsed
                .join(loc_str)
                .map_err(|e| format!("Failed resolving redirect URL: {e}"))?;
            current_url = next.to_string();
            continue;
        }
        return Ok(resp);
    }

    Err("Too many HTTP redirects while downloading file".to_string())
}

pub async fn execute_resumable_download<F>(
    job: &mut DownloadJob,
    proxy_url: &str,
    hf_token: Option<&str>,
    cancel: CancellationToken,
    mut on_progress: F,
) -> Result<DownloadOutcome, String>
where
    F: FnMut(&DownloadJob),
{
    let dest = PathBuf::from(&job.canonical_dest);
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Failed creating dir {}: {e}", parent.display()))?;
    }

    let part_path = PathBuf::from(format!("{}.part", job.canonical_dest));
    let mut existing_bytes = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    // If canonical file already exists with expected size, skip download and verify.
    if dest.exists() {
        if let Ok(meta) = tokio::fs::metadata(&dest).await {
            if job.expected_size == 0 || meta.len() == job.expected_size {
                job.downloaded_bytes = meta.len();
                job.expected_size = meta.len();
                job.status = "completed".to_string();
                job.error = None;
                let sha_status = verify_sha256_blocking(&dest, job.expected_sha256.clone()).await?;
                job.sha_status = sha_status.clone();
                let link_mode_used = if let Some(ref link_dst) = job.link_dest {
                    Some(attach_file(&dest, Path::new(link_dst), job.link_mode)?)
                } else {
                    None
                };
                on_progress(job);
                return Ok(DownloadOutcome {
                    bytes_written: meta.len(),
                    sha_status,
                    link_mode_used,
                });
            }
        }
    }

    let client = build_download_client(proxy_url, None)?;
    let resp = send_with_safe_redirects(&client, &job.url, hf_token, Some(existing_bytes)).await?;
    let status = resp.status();

    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!(
            "HTTP {}: Access denied. If this is a gated Hugging Face repository (e.g., ideogram-ai), accept its license on Hugging Face and verify your HF token in Settings.",
            status.as_u16()
        ));
    }
    if status.as_u16() == 416 {
        // Already completely downloaded in .part file
        tokio::fs::rename(&part_path, &dest)
            .await
            .map_err(|e| format!("Failed finalizing download: {e}"))?;
        let sha_status = verify_sha256_blocking(&dest, job.expected_sha256.clone()).await?;
        let link_mode_used = if let Some(ref link_dst) = job.link_dest {
            Some(attach_file(&dest, Path::new(link_dst), job.link_mode)?)
        } else {
            None
        };
        job.status = "completed".to_string();
        job.error = None;
        job.sha_status = sha_status.clone();
        job.downloaded_bytes = existing_bytes;
        on_progress(job);
        return Ok(DownloadOutcome {
            bytes_written: existing_bytes,
            sha_status,
            link_mode_used,
        });
    }
    if !status.is_success() {
        return Err(format!("Download failed with HTTP {}", status.as_u16()));
    }

    let append_mode = status.as_u16() == 206 && existing_bytes > 0;
    if !append_mode {
        existing_bytes = 0;
    }

    if job.expected_size == 0 {
        if let Some(cr) = resp.headers().get(CONTENT_RANGE).and_then(|h| h.to_str().ok()) {
            if let Some(total_str) = cr.split('/').nth(1) {
                job.expected_size = total_str.trim().parse().unwrap_or(0);
            }
        } else if let Some(cl) = resp.content_length() {
            job.expected_size = existing_bytes + cl;
        }
    }

    let mut file = if append_mode {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(&part_path)
            .await
            .map_err(|e| format!("Failed opening .part file for resume: {e}"))?
    } else {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&part_path)
            .await
            .map_err(|e| format!("Failed creating .part file: {e}"))?
    };

    job.downloaded_bytes = existing_bytes;
    job.status = "downloading".to_string();
    job.error = None;
    job.updated_at = Utc::now().to_rfc3339();
    on_progress(job);

    let mut stream = resp.bytes_stream();
    let mut bytes_since_tick = 0u64;
    let mut last_tick = Instant::now();

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = file.flush().await;
                job.status = "paused".to_string();
                job.error = None;
                job.speed_bps = 0;
                job.updated_at = Utc::now().to_rfc3339();
                on_progress(job);
                return Err("PAUSED".to_string());
            }
            next = stream.next() => {
                match next {
                    Some(Ok(chunk)) => {
                        file.write_all(&chunk)
                            .await
                            .map_err(|e| format!("Disk write error: {e}"))?;
                        let len = chunk.len() as u64;
                        job.downloaded_bytes += len;
                        bytes_since_tick += len;

                        let elapsed = last_tick.elapsed();
                        if elapsed >= Duration::from_millis(120) {
                            job.speed_bps = (bytes_since_tick as f64 / elapsed.as_secs_f64()) as u64;
                            job.updated_at = Utc::now().to_rfc3339();
                            on_progress(job);
                            bytes_since_tick = 0;
                            last_tick = Instant::now();
                        }
                    }
                    Some(Err(e)) => {
                        let _ = file.flush().await;
                        return Err(format!("Stream interrupted: {}", redact_secrets(&e.to_string())));
                    }
                    None => break,
                }
            }
        }
    }

    file.flush().await.map_err(|e| format!("Flush error: {e}"))?;
    drop(file);

    tokio::fs::rename(&part_path, &dest)
        .await
        .map_err(|e| format!("Failed moving .part to destination: {e}"))?;

    job.status = "verifying".to_string();
    job.error = None;
    job.speed_bps = 0;
    on_progress(job);

    let sha_status = verify_sha256_blocking(&dest, job.expected_sha256.clone()).await?;
    let link_mode_used = if let Some(ref link_dst) = job.link_dest {
        Some(attach_file(&dest, Path::new(link_dst), job.link_mode)?)
    } else {
        None
    };

    job.status = "completed".to_string();
    job.error = None;
    job.sha_status = sha_status.clone();
    job.updated_at = Utc::now().to_rfc3339();
    on_progress(job);

    Ok(DownloadOutcome {
        bytes_written: job.downloaded_bytes,
        sha_status,
        link_mode_used,
    })
}

async fn verify_sha256_blocking(path: &Path, expected: Option<String>) -> Result<String, String> {
    let Some(exp) = expected.filter(|s| s.len() == 64) else {
        return Ok("skipped".to_string());
    };
    let path_owned = path.to_path_buf();
    let actual = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let mut file = std::fs::File::open(&path_owned)
            .map_err(|e| format!("SHA-256 open failed: {e}"))?;
        let mut hasher = Sha256::new();
        std::io::copy(&mut file, &mut hasher)
            .map_err(|e| format!("SHA-256 read failed: {e}"))?;
        Ok(hex::encode(hasher.finalize()))
    })
    .await
    .map_err(|e| format!("SHA-256 join error: {e}"))??;

    if actual.eq_ignore_ascii_case(&exp) {
        Ok("verified".to_string())
    } else {
        Err(format!("SHA-256 mismatch: expected {exp}, got {actual}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LinkMode;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn resumes_download_and_strips_auth_on_cross_origin_redirect() {
        // Start CDN server (asserts NO Authorization header!)
        let cdn_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cdn_addr = cdn_listener.local_addr().unwrap();
        let payload = b"0123456789ABCDEFhello-modeldock-payload";
        let expected_sha = hex::encode(Sha256::digest(payload));

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = cdn_listener.accept().await else { break };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    !req.to_ascii_lowercase().contains("authorization:"),
                    "Authorization header leaked to cross-origin CDN: {req}"
                );

                let start = req
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=").map(|r| r.to_string()))
                    .and_then(|r| r.split('-').next().and_then(|s| s.parse::<usize>().ok()))
                    .unwrap_or(0);
                let body = &payload[start..];
                let resp = if start > 0 {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                        body.len(),
                        start,
                        payload.len() - 1,
                        payload.len()
                    )
                } else {
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
                };
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.write_all(body).await;
            }
        });

        // Start origin server that redirects to localhost alias 127.0.0.1 vs "localhost"
        let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_addr = origin_listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = origin_listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{}/file\r\nConnection: close\r\n\r\n",
                    cdn_addr.port()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("weights.bin");
        let part = tmp.path().join("weights.bin.part");
        // Seed first 10 bytes to simulate resumed download.
        std::fs::write(&part, &payload[..10]).unwrap();

        let mut job = DownloadJob {
            id: "j1".into(),
            plan_id: "p1".into(),
            file_name: "weights.bin".into(),
            repo_id: "org/repo".into(),
            url: format!("http://localhost:{}/resolve/main/weights.bin", origin_addr.port()),
            canonical_dest: dest.to_string_lossy().to_string(),
            link_dest: None,
            link_mode: LinkMode::Hardlink,
            expected_size: payload.len() as u64,
            expected_sha256: Some(expected_sha),
            downloaded_bytes: 0,
            speed_bps: 0,
            status: "queued".into(),
            sha_status: "pending".into(),
            error: Some("previous transient network error".into()),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
        };

        let out = execute_resumable_download(&mut job, "", Some("hf_secret123456"), CancellationToken::new(), |_| {})
            .await
            .unwrap();
        assert_eq!(out.sha_status, "verified");
        assert!(job.error.is_none(), "Stale error should be cleared on resumed download");
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }
}
