use crate::types::SecretMode;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use regex::Regex;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub fn redact_secrets(text: &str) -> String {
    static HF_RE: OnceLock<Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<Regex> = OnceLock::new();
    static TOKEN_QS_RE: OnceLock<Regex> = OnceLock::new();

    let hf_re = HF_RE.get_or_init(|| Regex::new(r"hf_[A-Za-z0-9]{12,}").unwrap());
    let bearer_re =
        BEARER_RE.get_or_init(|| Regex::new(r"(?i)(Bearer\s+)[A-Za-z0-9._\-]{12,}").unwrap());
    let token_qs_re =
        TOKEN_QS_RE.get_or_init(|| Regex::new(r"(?i)([?&]token=)[A-Za-z0-9._\-]{8,}").unwrap());

    let step1 = hf_re.replace_all(text, "hf_[REDACTED]");
    let step2 = bearer_re.replace_all(&step1, "$1[REDACTED]");
    token_qs_re.replace_all(&step2, "$1[REDACTED]").to_string()
}

pub fn is_pickle_risk_file(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    lower.ends_with(".ckpt")
        || lower.ends_with(".pkl")
        || lower.ends_with(".pickle")
        || lower.ends_with(".pt")
        || lower.ends_with(".pth")
        || lower.ends_with(".bin")
}

pub fn file_format_label(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    for (ext, label) in [
        (".safetensors", "safetensors"),
        (".gguf", "gguf"),
        (".onnx", "onnx"),
        (".ckpt", "ckpt (pickle)"),
        (".pt", "pt (pickle)"),
        (".pth", "pth (pickle)"),
        (".bin", "bin"),
        (".json", "json"),
        (".yaml", "yaml"),
        (".yml", "yaml"),
        (".txt", "text"),
        (".md", "markdown"),
        (".zip", "zip"),
    ] {
        if lower.ends_with(ext) {
            return label.to_string();
        }
    }
    "file".to_string()
}

/// Validates a zip entry path against Zip-Slip traversal attacks.
pub fn validate_archive_rel_path(entry_name: &str) -> Result<PathBuf, String> {
    if entry_name.contains('\0') {
        return Err("Archive entry contains null byte".to_string());
    }
    if entry_name.starts_with('/') || entry_name.starts_with('\\') {
        return Err(format!("Absolute path rejected in archive: {entry_name}"));
    }
    if entry_name.len() >= 2 && entry_name.as_bytes()[1] == b':' {
        return Err(format!("Drive-prefixed path rejected in archive: {entry_name}"));
    }

    let normalized = entry_name.replace('\\', "/");
    let path = Path::new(&normalized);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Unsafe traversal segment in archive: {entry_name}"));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("Empty archive entry path".to_string());
    }
    Ok(clean)
}

/// Safely extracts a ZIP archive, stripping an optional single top-level directory (GitHub zip style).
pub fn extract_zip_safe(zip_path: &Path, dest_dir: &Path, strip_top_dir: bool) -> Result<Vec<PathBuf>, String> {
    let file = fs::File::open(zip_path)
        .map_err(|e| format!("Failed opening archive {}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Invalid ZIP archive {}: {e}", zip_path.display()))?;

    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating extraction dir {}: {e}", dest_dir.display()))?;

    let mut top_dir: Option<String> = None;
    if strip_top_dir && !archive.is_empty() {
        let mut consistent = true;
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(|e| format!("Zip read error: {e}"))?;
            let clean = validate_archive_rel_path(entry.name())?;
            let first = clean
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().to_string());
            match (&top_dir, first) {
                (None, Some(f)) => top_dir = Some(f),
                (Some(existing), Some(f)) if existing == &f => {}
                _ => {
                    consistent = false;
                    break;
                }
            }
        }
        if !consistent {
            top_dir = None;
        }
    }

    let mut extracted = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Zip entry error: {e}"))?;
        let raw_name = entry.name().to_string();
        let rel = validate_archive_rel_path(&raw_name)?;

        let final_rel = if let Some(ref td) = top_dir {
            rel.strip_prefix(td).unwrap_or(&rel).to_path_buf()
        } else {
            rel
        };
        if final_rel.as_os_str().is_empty() {
            continue;
        }

        let out_path = dest_dir.join(&final_rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Failed creating dir {}: {e}", out_path.display()))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating parent {}: {e}", parent.display()))?;
            }
            let mut out_file = fs::File::create(&out_path)
                .map_err(|e| format!("Failed creating file {}: {e}", out_path.display()))?;
            io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Failed extracting {}: {e}", out_path.display()))?;
            extracted.push(out_path);
        }
    }

    Ok(extracted)
}

pub fn encrypt_secret(secret: &str, mode: SecretMode) -> Result<String, String> {
    if secret.is_empty() {
        return Ok(String::new());
    }
    match mode {
        SecretMode::Dpapi => dpapi_encrypt(secret),
        SecretMode::PlainPortable => Ok(format!("plain:{}", B64.encode(secret.as_bytes()))),
    }
}

pub fn decrypt_secret(encoded: &str) -> Result<String, String> {
    if encoded.is_empty() {
        return Ok(String::new());
    }
    if let Some(rest) = encoded.strip_prefix("plain:") {
        let bytes = B64
            .decode(rest)
            .map_err(|e| format!("Invalid portable token encoding: {e}"))?;
        String::from_utf8(bytes).map_err(|e| format!("Invalid UTF-8 token: {e}"))
    } else if let Some(rest) = encoded.strip_prefix("dpapi:") {
        dpapi_decrypt(rest)
    } else {
        Err("Unrecognized encrypted token format".to_string())
    }
}

#[cfg(windows)]
fn dpapi_encrypt(secret: &str) -> Result<String, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};

    let bytes = secret.as_bytes();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(&in_blob, None, None, None, None, 0, &mut out_blob)
            .map_err(|e| format!("DPAPI encrypt failed: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encoded = format!("dpapi:{}", B64.encode(slice));
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut _));
        Ok(encoded)
    }
}

#[cfg(windows)]
fn dpapi_decrypt(b64_payload: &str) -> Result<String, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

    let cipher = B64
        .decode(b64_payload)
        .map_err(|e| format!("Invalid DPAPI base64 payload: {e}"))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(&in_blob, None, None, None, None, 0, &mut out_blob)
            .map_err(|e| format!("DPAPI decrypt failed (token may be from another Windows user/PC): {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let text = String::from_utf8(slice.to_vec())
            .map_err(|e| format!("Decrypted token is not valid UTF-8: {e}"));
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut _));
        text
    }
}

#[cfg(not(windows))]
fn dpapi_encrypt(secret: &str) -> Result<String, String> {
    Ok(format!("plain:{}", B64.encode(secret.as_bytes())))
}

#[cfg(not(windows))]
fn dpapi_decrypt(b64_payload: &str) -> Result<String, String> {
    let bytes = B64.decode(b64_payload).map_err(|e| format!("{e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_hf_and_bearer_tokens() {
        let s = "Error with hf_abcdefghijklmnopqrstuvwxyz1234 and Bearer mysecrettokenvalue123";
        let out = redact_secrets(s);
        assert!(!out.contains("abcdefghijklmnopqrstuvwxyz1234"));
        assert!(!out.contains("mysecrettokenvalue123"));
        assert!(out.contains("hf_[REDACTED]"));
        assert!(out.contains("Bearer [REDACTED]"));
    }

    #[test]
    fn rejects_zip_slip_paths() {
        assert!(validate_archive_rel_path("../evil.py").is_err());
        assert!(validate_archive_rel_path("foo/../../evil.py").is_err());
        assert!(validate_archive_rel_path("/etc/passwd").is_err());
        assert!(validate_archive_rel_path("C:\\Windows\\System32\\a.dll").is_err());
        assert!(validate_archive_rel_path("repo-main/nodes/init.py").is_ok());
    }

    #[test]
    fn classifies_pickle_formats() {
        assert!(is_pickle_risk_file("model.ckpt"));
        assert!(is_pickle_risk_file("weights.pt"));
        assert!(!is_pickle_risk_file("model.safetensors"));
        assert!(!is_pickle_risk_file("model-Q4_K_M.gguf"));
    }
}
