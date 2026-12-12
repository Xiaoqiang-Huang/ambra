use std::path::{Component, Path, PathBuf};

use crate::AmbraError;

const PROTECTED_INTERNAL_DIRS: &[&str] = &[".git", ".obsidian", ".ambra"];

pub fn resolve_safe_vault_path(vault_root: &Path, rel_path: &str) -> Result<PathBuf, AmbraError> {
    resolve_safe_vault_path_with_options(vault_root, rel_path, false)
}

pub fn resolve_safe_vault_path_with_options(
    vault_root: &Path,
    rel_path: &str,
    allow_internal: bool,
) -> Result<PathBuf, AmbraError> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() {
        return Err(AmbraError::PathSecurityViolation(
            "Relative vault path must not be empty".to_string(),
        ));
    }

    if rel_path.contains('\0') {
        return Err(AmbraError::PathSecurityViolation(
            "Path contains NUL byte".to_string(),
        ));
    }

    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err(AmbraError::PathSecurityViolation(format!(
            "UNC path rejected: {rel_path}"
        )));
    }

    // Reject Windows drive letter prefixes (e.g. C:, C:\, c:/foo)
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(AmbraError::PathSecurityViolation(format!(
            "Drive-prefixed path rejected: {rel_path}"
        )));
    }

    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(AmbraError::PathSecurityViolation(format!(
            "Absolute path rejected: {rel_path}"
        )));
    }

    let normalized = trimmed.replace('\\', "/");
    let mut clean_segments: Vec<String> = Vec::new();

    for raw_seg in normalized.split('/') {
        if raw_seg.is_empty() || raw_seg == "." {
            continue;
        }
        if raw_seg == ".." {
            return Err(AmbraError::PathSecurityViolation(format!(
                "Parent traversal '..' rejected: {rel_path}"
            )));
        }

        if !allow_internal
            && PROTECTED_INTERNAL_DIRS
                .iter()
                .any(|dir| raw_seg.eq_ignore_ascii_case(dir))
        {
            return Err(AmbraError::PathSecurityViolation(format!(
                "Access to protected internal directory '{raw_seg}' rejected: {rel_path}"
            )));
        }

        clean_segments.push(raw_seg.to_string());
    }

    if clean_segments.is_empty() {
        return Err(AmbraError::PathSecurityViolation(
            "Path resolves to vault root itself".to_string(),
        ));
    }

    // Secondary guard via std::path::Path::components
    let joined_rel = clean_segments.join("/");
    for comp in Path::new(&joined_rel).components() {
        match comp {
            Component::Normal(_) => {}
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(AmbraError::PathSecurityViolation(format!(
                    "Disallowed path component in '{rel_path}'"
                )));
            }
        }
    }

    let canonical_vault = std::fs::canonicalize(vault_root).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to canonicalize vault root '{}': {e}",
            vault_root.display()
        ))
    })?;

    let mut candidate = canonical_vault.clone();
    for seg in &clean_segments {
        candidate.push(seg);
    }

    if candidate.exists() {
        let canonical_target = std::fs::canonicalize(&candidate).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to canonicalize target '{}': {e}",
                candidate.display()
            ))
        })?;
        if !canonical_target.starts_with(&canonical_vault) {
            return Err(AmbraError::PathSecurityViolation(format!(
                "Resolved target escapes vault root: {rel_path}"
            )));
        }
        return Ok(canonical_target);
    }

    // Target does not exist yet: canonicalize nearest existing ancestor and verify containment.
    let mut existing_prefix = canonical_vault.clone();
    let mut pending_segments: Vec<&str> = Vec::new();
    let mut still_existing = true;

    for seg in &clean_segments {
        if still_existing {
            let next = existing_prefix.join(seg);
            if next.exists() {
                existing_prefix = next;
            } else {
                still_existing = false;
                pending_segments.push(seg.as_str());
            }
        } else {
            pending_segments.push(seg.as_str());
        }
    }

    let canonical_ancestor = std::fs::canonicalize(&existing_prefix).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to canonicalize ancestor '{}': {e}",
            existing_prefix.display()
        ))
    })?;

    if !canonical_ancestor.starts_with(&canonical_vault) {
        return Err(AmbraError::PathSecurityViolation(format!(
            "Nearest existing ancestor escapes vault root: {rel_path}"
        )));
    }

    let mut resolved = canonical_ancestor;
    for seg in pending_segments {
        resolved.push(seg);
    }

    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rejects_empty_nul_drive_unc_and_traversal() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        for bad in [
            "",
            "   ",
            "note\0.md",
            "C:\\Windows\\System32\\cmd.exe",
            "c:/users/secret.md",
            "\\\\server\\share\\file.md",
            "//server/share/file.md",
            "/etc/passwd",
            "\\abs\\path.md",
            "../outside.md",
            "folder/../../outside.md",
            "..",
            ".",
            ".git/config",
            "sub/.git/HEAD",
            ".obsidian/app.json",
            ".ambra/state.json",
        ] {
            let err = resolve_safe_vault_path(root, bad).unwrap_err();
            assert!(
                matches!(err, AmbraError::PathSecurityViolation(_)),
                "expected PathSecurityViolation for '{bad}', got {err:?}"
            );
        }
    }

    #[test]
    fn allows_internal_when_explicitly_permitted() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let resolved =
            resolve_safe_vault_path_with_options(root, ".ambra/config.json", true).unwrap();
        assert!(
            resolved.ends_with(".ambra\\config.json") || resolved.ends_with(".ambra/config.json")
        );
    }

    #[test]
    fn resolves_existing_and_non_existing_paths_inside_vault() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Notes")).unwrap();
        std::fs::write(root.join("Notes/Hello.md"), "# Hello").unwrap();

        let existing = resolve_safe_vault_path(root, "Notes/Hello.md").unwrap();
        assert!(existing.exists());
        assert!(existing.starts_with(std::fs::canonicalize(root).unwrap()));

        let non_existing = resolve_safe_vault_path(root, "Notes/Sub/New Note.md").unwrap();
        assert!(!non_existing.exists());
        assert!(non_existing.starts_with(std::fs::canonicalize(root).unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_on_unix() {
        use std::os::unix::fs::symlink;
        let vault = tempdir().unwrap();
        let outside = tempdir().unwrap();
        std::fs::write(outside.path().join("secret.md"), "secret").unwrap();
        symlink(outside.path(), vault.path().join("linked")).unwrap();

        let err = resolve_safe_vault_path(vault.path(), "linked/secret.md").unwrap_err();
        assert!(matches!(err, AmbraError::PathSecurityViolation(_)));
    }
}
