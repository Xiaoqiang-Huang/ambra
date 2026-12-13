//! User-installable customization packs (custom UI themes and desktop-pet characters).
//!
//! Packs live under `<data_dir>/themes/<id>/` and `<data_dir>/pets/<id>/`. Every pack is a
//! plain folder with a JSON manifest plus static assets. All filesystem entry points in this
//! module validate ids, reject path traversal and symlinks, enforce an extension allow-list and
//! a total size budget before anything is copied into the application data directory.

pub mod css;
pub mod pet;
pub mod theme;

use std::path::{Component, Path, PathBuf};

use crate::AmbraError;

pub use css::sanitize_theme_css;
pub use pet::{
    create_pet_from_images, delete_pet, install_pet_from_dir, install_pet_from_spritesheet_bytes,
    install_pet_from_zip, install_pet_from_zip_bytes, list_pets, write_pet_template,
    PetCreateRequest, PetEffects, PetLines, PetLive2dSpec, PetManifest, PetPackDto, PetRenderer,
    PetSpriteSheetRow, PetSpriteSheetSpec, PetSpriteSpec, RemoteSpriteSheetInstall, PET_EMOTIONS,
    PET_MAX_BYTES,
};
pub use theme::{
    delete_theme, install_theme_from_dir, list_themes, read_theme_css, save_theme,
    write_theme_template, BackgroundFit, ThemeBackground, ThemeBase, ThemeManifest, ThemePackDto,
};

/// Maximum number of files accepted in a single pack.
pub(crate) const MAX_PACK_FILES: usize = 2000;
/// Maximum directory depth inside a pack.
const MAX_PACK_DEPTH: usize = 8;
/// Files silently skipped while scanning a source folder (OS metadata noise).
const IGNORED_FILE_NAMES: &[&str] = &["thumbs.db", "desktop.ini"];

pub(crate) fn pack_err(msg: impl Into<String>) -> AmbraError {
    AmbraError::Validation(msg.into())
}

pub(crate) fn io_err(context: &str, err: std::io::Error) -> AmbraError {
    AmbraError::PackIo(format!("{context}: {err}"))
}

/// `^[a-z0-9][a-z0-9-]{1,47}$`
pub fn is_valid_pack_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if !(2..=48).contains(&bytes.len()) {
        return false;
    }
    let first_ok = bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit();
    first_ok
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub(crate) fn require_pack_id(id: &str) -> Result<(), AmbraError> {
    if is_valid_pack_id(id) {
        Ok(())
    } else {
        Err(pack_err(format!(
            "Invalid pack id '{id}': expected ^[a-z0-9][a-z0-9-]{{1,47}}$"
        )))
    }
}

/// Lower-cased extension of a path (without the dot).
pub(crate) fn ext_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

/// Validates a manifest-relative asset path such as `bg.jpg` or `model/x.model3.json`.
pub(crate) fn validate_relative_asset(
    rel: &str,
    allowed_ext: &[&str],
) -> Result<PathBuf, AmbraError> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.len() > 240 {
        return Err(pack_err(format!("Invalid asset path '{rel}'")));
    }
    if trimmed.contains('\\') || trimmed.contains(':') || trimmed.starts_with('/') {
        return Err(pack_err(format!(
            "Asset path '{rel}' must be a relative path using '/' separators"
        )));
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(pack_err(format!(
                    "Asset path '{rel}' must not contain '.', '..' or root components"
                )))
            }
        }
    }
    match ext_of(&path) {
        Some(ext) if allowed_ext.contains(&ext.as_str()) => Ok(path),
        _ => Err(pack_err(format!(
            "Asset '{rel}' has an unsupported extension (allowed: {})",
            allowed_ext.join(", ")
        ))),
    }
}

/// A scanned, validated source file (path relative to the pack root).
#[derive(Debug, Clone)]
pub(crate) struct ScannedFile {
    pub rel: PathBuf,
}

/// Recursively scans `src`, rejecting symlinks, disallowed extensions and oversize packs.
pub(crate) fn scan_source_dir(
    src: &Path,
    allowed_ext: &[&str],
    max_total_bytes: u64,
) -> Result<Vec<ScannedFile>, AmbraError> {
    let meta = std::fs::symlink_metadata(src)
        .map_err(|e| io_err(&format!("Cannot read pack folder '{}'", src.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(pack_err(format!(
            "Pack source '{}' must be a real folder (symlinks are not allowed)",
            src.display()
        )));
    }

    let mut files = Vec::new();
    let mut total: u64 = 0;
    let mut stack: Vec<(PathBuf, usize)> = vec![(PathBuf::new(), 0)];
    while let Some((rel_dir, depth)) = stack.pop() {
        if depth > MAX_PACK_DEPTH {
            return Err(pack_err("Pack folder is nested too deeply"));
        }
        let abs_dir = src.join(&rel_dir);
        let entries = std::fs::read_dir(&abs_dir)
            .map_err(|e| io_err(&format!("Cannot list '{}'", abs_dir.display()), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_err("Cannot read folder entry", e))?;
            let name = entry.file_name();
            let name_str = name.to_string_lossy().to_string();
            let rel = rel_dir.join(&name);
            let ft = entry
                .file_type()
                .map_err(|e| io_err(&format!("Cannot stat '{name_str}'"), e))?;
            if ft.is_symlink() {
                return Err(pack_err(format!(
                    "Symlinks are not allowed inside packs: '{}'",
                    rel.display()
                )));
            }
            if name_str.starts_with('.')
                || IGNORED_FILE_NAMES.contains(&name_str.to_ascii_lowercase().as_str())
            {
                continue;
            }
            if ft.is_dir() {
                stack.push((rel, depth + 1));
                continue;
            }
            if !ft.is_file() {
                return Err(pack_err(format!("Unsupported entry '{}'", rel.display())));
            }
            match ext_of(&rel) {
                Some(ext) if allowed_ext.contains(&ext.as_str()) => {}
                _ => {
                    return Err(pack_err(format!(
                        "File '{}' has an unsupported extension (allowed: {})",
                        rel.display(),
                        allowed_ext.join(", ")
                    )))
                }
            }
            let size = entry
                .metadata()
                .map_err(|e| io_err(&format!("Cannot stat '{}'", rel.display()), e))?
                .len();
            total = total.saturating_add(size);
            if total > max_total_bytes {
                return Err(pack_err(format!(
                    "Pack exceeds the size limit of {} MB",
                    max_total_bytes / (1024 * 1024)
                )));
            }
            files.push(ScannedFile { rel });
            if files.len() > MAX_PACK_FILES {
                return Err(pack_err("Pack contains too many files"));
            }
        }
    }
    Ok(files)
}

pub(crate) fn contains_rel(files: &[ScannedFile], rel: &Path) -> bool {
    files.iter().any(|f| f.rel == rel)
}

/// Copies scanned files into `<root>/<id>` atomically (staging dir + rename).
pub(crate) fn install_scanned(
    src: &Path,
    files: &[ScannedFile],
    root: &Path,
    id: &str,
) -> Result<PathBuf, AmbraError> {
    require_pack_id(id)?;
    std::fs::create_dir_all(root).map_err(|e| io_err("Cannot create pack root", e))?;
    let staging = root.join(format!(".staging-{id}-{}", ulid::Ulid::new()));
    let result = (|| {
        for file in files {
            let dest = staging.join(&file.rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io_err("Cannot create folder", e))?;
            }
            std::fs::copy(src.join(&file.rel), &dest)
                .map_err(|e| io_err(&format!("Cannot copy '{}'", file.rel.display()), e))?;
        }
        let target = root.join(id);
        if target.exists() {
            remove_pack_dir(root, id)?;
        }
        std::fs::rename(&staging, &target).map_err(|e| io_err("Cannot finalize pack", e))?;
        Ok(target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

/// Removes `<root>/<id>` after validating the id and refusing symlinked pack folders.
pub(crate) fn remove_pack_dir(root: &Path, id: &str) -> Result<(), AmbraError> {
    require_pack_id(id)?;
    let target = root.join(id);
    let meta = std::fs::symlink_metadata(&target)
        .map_err(|e| io_err(&format!("Pack '{id}' not found"), e))?;
    if meta.file_type().is_symlink() {
        std::fs::remove_file(&target).map_err(|e| io_err("Cannot remove pack link", e))?;
        return Ok(());
    }
    if !meta.is_dir() {
        return Err(pack_err(format!("Pack '{id}' is not a folder")));
    }
    std::fs::remove_dir_all(&target).map_err(|e| io_err(&format!("Cannot delete pack '{id}'"), e))
}

/// Derives a unique pack id from a display name (non-ASCII names get a random suffix).
pub(crate) fn unique_id_from_name(root: &Path, name: &str, fallback_prefix: &str) -> String {
    let mut slug = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_matches('-').to_string();
    slug.truncate(36);
    let slug = slug.trim_matches('-').to_string();
    let base = if is_valid_pack_id(&slug) {
        slug
    } else {
        let token = ulid::Ulid::new().to_string().to_ascii_lowercase();
        format!("{fallback_prefix}-{}", &token[token.len() - 8..])
    };
    let mut candidate = base.clone();
    let mut n = 2;
    while root.join(&candidate).exists() {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    candidate
}

/// Reads and parses a JSON manifest with a size cap.
pub(crate) fn read_json_manifest<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<T, AmbraError> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| io_err(&format!("Missing manifest '{}'", path.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 256 * 1024 {
        return Err(pack_err(format!(
            "Invalid manifest file '{}'",
            path.display()
        )));
    }
    let raw = std::fs::read_to_string(path).map_err(|e| io_err("Cannot read manifest", e))?;
    let raw = raw.trim_start_matches('\u{feff}');
    serde_json::from_str(raw).map_err(|e| pack_err(format!("Invalid manifest JSON: {e}")))
}

pub(crate) fn write_json_pretty<T: serde::Serialize>(
    path: &Path,
    value: &T,
) -> Result<(), AmbraError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| pack_err(format!("Cannot serialize manifest: {e}")))?;
    std::fs::write(path, text).map_err(|e| io_err("Cannot write manifest", e))
}

pub(crate) fn validate_text_field(
    label: &str,
    value: &str,
    max_chars: usize,
    required: bool,
) -> Result<(), AmbraError> {
    let count = value.trim().chars().count();
    if required && count == 0 {
        return Err(pack_err(format!("{label} is required")));
    }
    if count > max_chars || value.chars().any(|c| c.is_control()) {
        return Err(pack_err(format!(
            "{label} must be at most {max_chars} printable characters"
        )));
    }
    Ok(())
}

pub(crate) fn path_string(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn pack_id_rules() {
        assert!(is_valid_pack_id("nailong"));
        assert!(is_valid_pack_id("my-theme-2"));
        assert!(is_valid_pack_id("0x"));
        assert!(!is_valid_pack_id("a"));
        assert!(!is_valid_pack_id("-abc"));
        assert!(!is_valid_pack_id("Abc"));
        assert!(!is_valid_pack_id("../evil"));
        assert!(!is_valid_pack_id(&"a".repeat(49)));
    }

    #[test]
    fn relative_asset_rules() {
        let img = ["png", "jpg"];
        assert!(validate_relative_asset("bg.png", &img).is_ok());
        assert!(validate_relative_asset("img/bg.jpg", &img).is_ok());
        assert!(validate_relative_asset("../bg.png", &img).is_err());
        assert!(validate_relative_asset("/etc/bg.png", &img).is_err());
        assert!(validate_relative_asset("C:/bg.png", &img).is_err());
        assert!(validate_relative_asset("a\\bg.png", &img).is_err());
        assert!(validate_relative_asset("bg.exe", &img).is_err());
        assert!(validate_relative_asset("", &img).is_err());
    }

    #[test]
    fn scan_rejects_bad_extensions_and_size() {
        let tmp = tempdir().unwrap();
        std::fs::write(tmp.path().join("a.png"), [0u8; 16]).unwrap();
        std::fs::write(tmp.path().join(".DS_Store"), b"x").unwrap();
        std::fs::create_dir_all(tmp.path().join("sub")).unwrap();
        std::fs::write(tmp.path().join("sub").join("b.png"), [0u8; 16]).unwrap();
        let files = scan_source_dir(tmp.path(), &["png"], 1024).unwrap();
        assert_eq!(files.len(), 2);
        assert!(scan_source_dir(tmp.path(), &["png"], 20).is_err());
        std::fs::write(tmp.path().join("run.exe"), b"x").unwrap();
        assert!(scan_source_dir(tmp.path(), &["png"], 1024).is_err());
        assert!(scan_source_dir(&tmp.path().join("missing"), &["png"], 1024).is_err());
    }

    #[test]
    fn unique_ids_from_names() {
        let tmp = tempdir().unwrap();
        assert_eq!(
            unique_id_from_name(tmp.path(), "My Theme!", "theme"),
            "my-theme"
        );
        std::fs::create_dir_all(tmp.path().join("my-theme")).unwrap();
        assert_eq!(
            unique_id_from_name(tmp.path(), "My Theme", "theme"),
            "my-theme-2"
        );
        let cjk = unique_id_from_name(tmp.path(), "奶龙", "pet");
        assert!(cjk.starts_with("pet-") && is_valid_pack_id(&cjk));
    }

    #[test]
    fn remove_pack_validates_id() {
        let tmp = tempdir().unwrap();
        assert!(remove_pack_dir(tmp.path(), "..").is_err());
        assert!(remove_pack_dir(tmp.path(), "missing-pack").is_err());
        std::fs::create_dir_all(tmp.path().join("ok-pack")).unwrap();
        remove_pack_dir(tmp.path(), "ok-pack").unwrap();
        assert!(!tmp.path().join("ok-pack").exists());
    }
}
