use crate::types::LinkMode;
use std::fs;
use std::path::Path;

/// Links `src` to `dest` using the preferred mode, gracefully falling back to copy if cross-drive or unprivileged.
/// Returns the actual mode string used.
pub fn attach_file(src: &Path, dest: &Path, preferred: LinkMode) -> Result<String, String> {
    if !src.exists() {
        return Err(format!("Source file missing: {}", src.display()));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating target directory {}: {e}", parent.display()))?;
    }
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }

    match preferred {
        LinkMode::Hardlink => {
            if fs::hard_link(src, dest).is_ok() {
                return Ok("hardlink".to_string());
            }
            fs::copy(src, dest)
                .map_err(|e| format!("Hardlink and copy fallback failed ({}): {e}", dest.display()))?;
            Ok("copy".to_string())
        }
        LinkMode::Symlink => {
            #[cfg(windows)]
            {
                if std::os::windows::fs::symlink_file(src, dest).is_ok() {
                    return Ok("symlink".to_string());
                }
            }
            #[cfg(not(windows))]
            {
                if std::os::unix::fs::symlink(src, dest).is_ok() {
                    return Ok("symlink".to_string());
                }
            }
            fs::copy(src, dest)
                .map_err(|e| format!("Symlink and copy fallback failed ({}): {e}", dest.display()))?;
            Ok("copy".to_string())
        }
        LinkMode::Copy => {
            fs::copy(src, dest)
                .map_err(|e| format!("Copy failed ({}): {e}", dest.display()))?;
            Ok("copy".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardlink_creates_linked_file_without_duplicating() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("model.safetensors");
        let dst = tmp.path().join("comfy/models/vae/model.safetensors");
        fs::write(&src, b"weights-data-123").unwrap();

        let used = attach_file(&src, &dst, LinkMode::Hardlink).unwrap();
        assert!(used == "hardlink" || used == "copy");
        assert_eq!(fs::read(&dst).unwrap(), b"weights-data-123");

        // Removing dest must leave src intact.
        fs::remove_file(&dst).unwrap();
        assert!(src.exists());
    }
}
