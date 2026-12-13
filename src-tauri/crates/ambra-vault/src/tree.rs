use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ambra_core::dto::{AttachmentReceipt, RenameReceipt, VaultNode, WriteReceipt};
use ambra_core::{resolve_safe_vault_path, AmbraError};

use crate::parser::{content_hash_hex, count_words};
use crate::wikilinks::{normalize_rel_path, rewrite_wikilinks};

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRewriteResult {
    pub receipt: RenameReceipt,
    pub modified_contents: Vec<(String, String, i64)>,
}

#[derive(Debug, Clone)]
pub struct VaultEngine {
    root: PathBuf,
}

impl VaultEngine {
    pub fn new(root: PathBuf) -> Result<Self, AmbraError> {
        let canonical = std::fs::canonicalize(&root).map_err(|e| {
            AmbraError::VaultIo(format!("Cannot access vault '{}': {e}", root.display()))
        })?;
        if !canonical.is_dir() {
            return Err(AmbraError::VaultIo(format!(
                "Vault path is not a directory: '{}'",
                canonical.display()
            )));
        }
        Ok(Self { root: canonical })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn list_tree(&self) -> Result<Vec<VaultNode>, AmbraError> {
        self.read_dir_nodes(&self.root, "")
    }

    pub fn list_markdown_paths(&self) -> Result<Vec<String>, AmbraError> {
        let mut paths = Vec::new();
        self.collect_markdown_paths(&self.root, "", &mut paths)?;
        paths.sort_by(|a, b| {
            a.to_lowercase()
                .cmp(&b.to_lowercase())
                .then_with(|| a.cmp(b))
        });
        Ok(paths)
    }

    pub fn read_raw(&self, rel_path: &str) -> Result<(String, i64), AmbraError> {
        let target = resolve_safe_vault_path(&self.root, rel_path)?;
        if !target.exists() {
            return Err(AmbraError::VaultIo(format!(
                "Document does not exist: {rel_path}"
            )));
        }
        if !target.is_file() {
            return Err(AmbraError::VaultIo(format!(
                "Path is not a file: {rel_path}"
            )));
        }

        let content = std::fs::read_to_string(&target).map_err(|e| {
            AmbraError::VaultIo(format!("Failed to read '{}': {e}", target.display()))
        })?;
        let mtime_ms = read_mtime_ms(&target)?;
        Ok((content, mtime_ms))
    }

    pub fn write_atomic(&self, rel_path: &str, content: &str) -> Result<WriteReceipt, AmbraError> {
        let target = resolve_safe_vault_path(&self.root, rel_path)?;
        let mtime_ms = write_bytes_atomic(&target, content.as_bytes())?;
        let canonical_rel = self.relative_forward_slash(&target)?;
        Ok(WriteReceipt {
            path: canonical_rel,
            content_hash: content_hash_hex(content),
            word_count: count_words(content),
            mtime_ms,
        })
    }

    pub fn create_doc(
        &self,
        rel_path: &str,
        initial_content: Option<&str>,
    ) -> Result<WriteReceipt, AmbraError> {
        let target = resolve_safe_vault_path(&self.root, rel_path)?;
        if target.exists() {
            return Err(AmbraError::VaultIo(format!(
                "Document already exists: {rel_path}"
            )));
        }

        let body = match initial_content {
            Some(c) => c.to_string(),
            None => {
                let title = target
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Untitled");
                format!("# {title}\n\n")
            }
        };

        self.write_atomic(rel_path, &body)
    }

    pub fn delete_to_trash(&self, rel_path: &str) -> Result<(), AmbraError> {
        self.delete_with(rel_path, |path| {
            trash::delete(path).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed to move '{}' to recycle bin: {e}",
                    path.display()
                ))
            })
        })
    }

    pub fn delete_with<F>(&self, rel_path: &str, deleter: F) -> Result<(), AmbraError>
    where
        F: FnOnce(&Path) -> Result<(), AmbraError>,
    {
        let target = resolve_safe_vault_path(&self.root, rel_path)?;
        if !target.exists() {
            return Err(AmbraError::VaultIo(format!(
                "Cannot delete missing path: {rel_path}"
            )));
        }
        deleter(&target)
    }

    pub fn save_attachment(
        &self,
        doc_path: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<AttachmentReceipt, AmbraError> {
        let _validated_doc = resolve_safe_vault_path(&self.root, doc_path)?;
        let attachments_dir = resolve_safe_vault_path(&self.root, "Attachments")?;
        std::fs::create_dir_all(&attachments_dir).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create Attachments directory '{}': {e}",
                attachments_dir.display()
            ))
        })?;

        let safe_base = sanitize_attachment_filename(file_name);
        let safe_name = resolve_unique_filename(&attachments_dir, &safe_base);
        let target_rel = format!("Attachments/{safe_name}");
        let target_path = resolve_safe_vault_path(&self.root, &target_rel)?;
        let _ = write_bytes_atomic(&target_path, bytes)?;

        Ok(AttachmentReceipt {
            rel_path: target_rel,
            markdown_link: format!("![[{safe_name}]]"),
        })
    }

    pub fn rename_doc_with_backlinks(
        &self,
        old_path: &str,
        new_path: &str,
        update_backlinks: bool,
    ) -> Result<RenameRewriteResult, AmbraError> {
        let old_target = resolve_safe_vault_path(&self.root, old_path)?;
        let new_target = resolve_safe_vault_path(&self.root, new_path)?;

        if !old_target.exists() || !old_target.is_file() {
            return Err(AmbraError::VaultIo(format!(
                "Source document does not exist: {old_path}"
            )));
        }

        let old_rel = self.relative_forward_slash(&old_target)?;
        let new_rel = self.relative_forward_slash(&new_target)?;

        if old_rel == new_rel {
            return Ok(RenameRewriteResult {
                receipt: RenameReceipt {
                    old_path: old_rel,
                    new_path: new_rel,
                    updated_files: Vec::new(),
                    updated_link_count: 0,
                },
                modified_contents: Vec::new(),
            });
        }

        let is_case_only_rename = cfg!(windows) && old_rel.eq_ignore_ascii_case(&new_rel);
        if new_target.exists() && !is_case_only_rename {
            return Err(AmbraError::VaultIo(format!(
                "Destination document already exists: {new_path}"
            )));
        }

        let pre_rename_paths = self.list_markdown_paths()?;

        if let Some(parent) = new_target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed to create destination parent '{}': {e}",
                    parent.display()
                ))
            })?;
        }

        std::fs::rename(&old_target, &new_target).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to rename '{}' to '{}': {e}",
                old_target.display(),
                new_target.display()
            ))
        })?;

        let mut updated_files = Vec::new();
        let mut updated_link_count = 0usize;
        let mut modified_contents = Vec::new();

        if update_backlinks {
            let current_md_paths = self.list_markdown_paths()?;
            for md_path in current_md_paths {
                let (content, _) = self.read_raw(&md_path)?;
                let (rewritten, count) =
                    rewrite_wikilinks(&content, &old_rel, &new_rel, &pre_rename_paths);
                if count > 0 {
                    let receipt = self.write_atomic(&md_path, &rewritten)?;
                    updated_files.push(receipt.path.clone());
                    updated_link_count += count;
                    modified_contents.push((receipt.path, rewritten, receipt.mtime_ms));
                }
            }
        }

        Ok(RenameRewriteResult {
            receipt: RenameReceipt {
                old_path: old_rel,
                new_path: new_rel,
                updated_files,
                updated_link_count,
            },
            modified_contents,
        })
    }

    pub fn create_folder(&self, rel_path: &str) -> Result<String, AmbraError> {
        let trimmed = rel_path.trim().trim_matches('/').trim_matches('\\');
        if trimmed.is_empty() {
            return Err(AmbraError::Validation(
                "Folder path cannot be empty".to_string(),
            ));
        }
        let target = resolve_safe_vault_path(&self.root, trimmed)?;
        if target.exists() {
            if target.is_dir() {
                return self.relative_forward_slash(&target);
            }
            return Err(AmbraError::VaultIo(format!(
                "A file already exists at folder path: {trimmed}"
            )));
        }
        std::fs::create_dir_all(&target).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create folder '{}': {e}",
                target.display()
            ))
        })?;
        self.relative_forward_slash(&target)
    }

    pub fn rename_folder_with_backlinks(
        &self,
        old_path: &str,
        new_path: &str,
        update_backlinks: bool,
    ) -> Result<(RenameRewriteResult, Vec<(String, String)>), AmbraError> {
        let old_target = resolve_safe_vault_path(&self.root, old_path)?;
        let new_target = resolve_safe_vault_path(&self.root, new_path)?;

        if !old_target.exists() || !old_target.is_dir() {
            return Err(AmbraError::VaultIo(format!(
                "Source folder does not exist: {old_path}"
            )));
        }

        let old_rel = self.relative_forward_slash(&old_target)?;
        let new_rel = self.relative_forward_slash(&new_target)?;
        if old_rel == new_rel {
            return Ok((
                RenameRewriteResult {
                    receipt: RenameReceipt {
                        old_path: old_rel,
                        new_path: new_rel,
                        updated_files: Vec::new(),
                        updated_link_count: 0,
                    },
                    modified_contents: Vec::new(),
                },
                Vec::new(),
            ));
        }
        if new_rel.starts_with(&format!("{old_rel}/")) {
            return Err(AmbraError::Validation(
                "Cannot move a folder inside itself".to_string(),
            ));
        }
        let is_case_only_rename = cfg!(windows) && old_rel.eq_ignore_ascii_case(&new_rel);
        if new_target.exists() && !is_case_only_rename {
            return Err(AmbraError::VaultIo(format!(
                "Destination folder already exists: {new_path}"
            )));
        }

        let pre_rename_paths = self.list_markdown_paths()?;
        let old_prefix = format!("{old_rel}/");
        let moved_docs: Vec<(String, String)> = pre_rename_paths
            .iter()
            .filter_map(|p| {
                p.strip_prefix(&old_prefix)
                    .map(|suffix| (p.clone(), format!("{new_rel}/{suffix}")))
            })
            .collect();

        if let Some(parent) = new_target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed to create destination parent '{}': {e}",
                    parent.display()
                ))
            })?;
        }
        std::fs::rename(&old_target, &new_target).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to rename folder '{}' to '{}': {e}",
                old_target.display(),
                new_target.display()
            ))
        })?;

        let mut updated_files = Vec::new();
        let mut updated_link_count = 0usize;
        let mut modified_contents = Vec::new();
        let mut seen_updated = std::collections::HashSet::new();

        if update_backlinks && !moved_docs.is_empty() {
            let current_md_paths = self.list_markdown_paths()?;
            for md_path in current_md_paths {
                let (mut content, _) = self.read_raw(&md_path)?;
                let mut file_count = 0usize;
                for (old_doc, new_doc) in &moved_docs {
                    let (rewritten, count) =
                        rewrite_wikilinks(&content, old_doc, new_doc, &pre_rename_paths);
                    if count > 0 {
                        content = rewritten;
                        file_count += count;
                    }
                }
                if file_count > 0 {
                    let receipt = self.write_atomic(&md_path, &content)?;
                    if seen_updated.insert(receipt.path.clone()) {
                        updated_files.push(receipt.path.clone());
                    }
                    updated_link_count += file_count;
                    modified_contents.push((receipt.path, content, receipt.mtime_ms));
                }
            }
        }

        Ok((
            RenameRewriteResult {
                receipt: RenameReceipt {
                    old_path: old_rel,
                    new_path: new_rel,
                    updated_files,
                    updated_link_count,
                },
                modified_contents,
            },
            moved_docs,
        ))
    }

    fn relative_forward_slash(&self, abs_path: &Path) -> Result<String, AmbraError> {
        let rel = abs_path.strip_prefix(&self.root).map_err(|_| {
            AmbraError::PathSecurityViolation(format!(
                "Path '{}' escapes vault root",
                abs_path.display()
            ))
        })?;
        Ok(normalize_rel_path(&rel.to_string_lossy()))
    }

    fn read_dir_nodes(&self, dir: &Path, rel_prefix: &str) -> Result<Vec<VaultNode>, AmbraError> {
        let entries = std::fs::read_dir(dir).map_err(|e| {
            AmbraError::VaultIo(format!("Failed to read directory '{}': {e}", dir.display()))
        })?;

        let mut nodes = Vec::new();
        for entry_res in entries {
            let entry = entry_res.map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed reading directory entry in '{}': {e}",
                    dir.display()
                ))
            })?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_excluded_entry_name(&name) {
                continue;
            }

            let entry_path = entry.path();
            if let Ok(canonical_entry) = std::fs::canonicalize(&entry_path) {
                if !canonical_entry.starts_with(&self.root) {
                    continue;
                }
            } else {
                continue;
            }

            let meta = std::fs::metadata(&entry_path).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed reading metadata for '{}': {e}",
                    entry_path.display()
                ))
            })?;
            let rel_path = if rel_prefix.is_empty() {
                name.clone()
            } else {
                format!("{rel_prefix}/{name}")
            };

            if meta.is_dir() {
                let children = self.read_dir_nodes(&entry_path, &rel_path)?;
                nodes.push(VaultNode {
                    name,
                    path: rel_path,
                    is_dir: true,
                    children: Some(children),
                    mtime_ms: None,
                });
            } else if meta.is_file() {
                let mtime_ms = metadata_mtime_ms(&meta);
                nodes.push(VaultNode {
                    name,
                    path: rel_path,
                    is_dir: false,
                    children: None,
                    mtime_ms: Some(mtime_ms),
                });
            }
        }

        nodes.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        });

        Ok(nodes)
    }

    fn collect_markdown_paths(
        &self,
        dir: &Path,
        rel_prefix: &str,
        out: &mut Vec<String>,
    ) -> Result<(), AmbraError> {
        let entries = std::fs::read_dir(dir).map_err(|e| {
            AmbraError::VaultIo(format!("Failed to read directory '{}': {e}", dir.display()))
        })?;

        for entry_res in entries {
            let entry = entry_res.map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed reading directory entry in '{}': {e}",
                    dir.display()
                ))
            })?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_excluded_entry_name(&name) {
                continue;
            }

            let entry_path = entry.path();
            if let Ok(canonical_entry) = std::fs::canonicalize(&entry_path) {
                if !canonical_entry.starts_with(&self.root) {
                    continue;
                }
            } else {
                continue;
            }

            let meta = std::fs::metadata(&entry_path).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed reading metadata for '{}': {e}",
                    entry_path.display()
                ))
            })?;
            let rel_path = if rel_prefix.is_empty() {
                name.clone()
            } else {
                format!("{rel_prefix}/{name}")
            };

            if meta.is_dir() {
                self.collect_markdown_paths(&entry_path, &rel_path, out)?;
            } else if meta.is_file() && name.to_ascii_lowercase().ends_with(".md") {
                out.push(rel_path);
            }
        }

        Ok(())
    }
}

pub(crate) fn is_excluded_entry_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(".git")
        || name.eq_ignore_ascii_case(".obsidian")
        || name.eq_ignore_ascii_case(".ambra")
        || name.to_ascii_lowercase().ends_with(".tmp")
}

fn metadata_mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_mtime_ms(path: &Path) -> Result<i64, AmbraError> {
    let meta = std::fs::metadata(path).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Failed to read metadata for '{}': {e}",
            path.display()
        ))
    })?;
    Ok(metadata_mtime_ms(&meta))
}

fn write_bytes_atomic(target: &Path, bytes: &[u8]) -> Result<i64, AmbraError> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create parent directories '{}': {e}",
                parent.display()
            ))
        })?;
    }

    let mut tmp_os = OsString::from(target.as_os_str());
    tmp_os.push(".ambra.tmp");
    let tmp_path = PathBuf::from(tmp_os);

    {
        let mut file = std::fs::File::create(&tmp_path).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create temp file '{}': {e}",
                tmp_path.display()
            ))
        })?;
        file.write_all(bytes).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            AmbraError::VaultIo(format!(
                "Failed to write temp file '{}': {e}",
                tmp_path.display()
            ))
        })?;
        file.sync_all().map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            AmbraError::VaultIo(format!(
                "Failed to sync temp file '{}': {e}",
                tmp_path.display()
            ))
        })?;
    }

    std::fs::rename(&tmp_path, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        AmbraError::VaultIo(format!(
            "Failed to atomically rename '{}' to '{}': {e}",
            tmp_path.display(),
            target.display()
        ))
    })?;

    read_mtime_ms(target)
}

pub fn sanitize_attachment_filename(raw_name: &str) -> String {
    let leaf = raw_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw_name)
        .trim();

    let mut cleaned = String::with_capacity(leaf.len());
    for ch in leaf.chars() {
        if ch.is_control() || matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }

    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c == ' ');
    let base = if cleaned.is_empty() {
        "attachment.bin".to_string()
    } else {
        cleaned.to_string()
    };

    let (stem, ext) = split_stem_ext(&base);
    let stem_clean = stem.trim_matches(|c: char| c == '.' || c == ' ');
    let safe_stem = if stem_clean.is_empty() {
        "attachment".to_string()
    } else if WINDOWS_RESERVED_NAMES
        .iter()
        .any(|&reserved| stem_clean.eq_ignore_ascii_case(reserved))
    {
        format!("attachment_{stem_clean}")
    } else {
        stem_clean.to_string()
    };

    match ext {
        Some(e) if !e.is_empty() => format!("{safe_stem}.{e}"),
        _ => safe_stem,
    }
}

fn split_stem_ext(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    }
}

fn resolve_unique_filename(dir: &Path, safe_name: &str) -> String {
    if !dir.join(safe_name).exists() {
        return safe_name.to_string();
    }

    let (stem, ext) = split_stem_ext(safe_name);
    let mut counter = 1usize;
    loop {
        let candidate = match ext {
            Some(e) if !e.is_empty() => format!("{stem}-{counter}.{e}"),
            _ => format!("{stem}-{counter}"),
        };
        if !dir.join(&candidate).exists() {
            return candidate;
        }
        counter += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rejects_path_traversal_and_protected_dirs() {
        let dir = tempdir().unwrap();
        let engine = VaultEngine::new(dir.path().to_path_buf()).unwrap();

        for bad in [
            "../outside.md",
            "C:\\Windows\\system.ini",
            "\\\\server\\share\\file.md",
            ".git/config",
            ".obsidian/workspace.json",
            ".ambra/state.db",
        ] {
            assert!(
                matches!(
                    engine.write_atomic(bad, "bad"),
                    Err(AmbraError::PathSecurityViolation(_))
                ),
                "expected PathSecurityViolation for {bad}"
            );
            assert!(matches!(
                engine.read_raw(bad),
                Err(AmbraError::PathSecurityViolation(_))
            ));
        }
    }

    #[test]
    fn atomic_write_create_read_and_tree_listing_exclude_tmp_and_internal_dirs() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        std::fs::create_dir_all(dir.path().join(".obsidian")).unwrap();
        std::fs::write(dir.path().join(".obsidian/app.json"), "{}").unwrap();
        std::fs::create_dir_all(dir.path().join(".ambra")).unwrap();
        std::fs::write(dir.path().join(".ambra/meta.json"), "{}").unwrap();
        std::fs::write(dir.path().join("orphan.ambra.tmp"), "tmp").unwrap();

        let engine = VaultEngine::new(dir.path().to_path_buf()).unwrap();

        let created = engine.create_doc("Notes/First Note.md", None).unwrap();
        assert_eq!(created.path, "Notes/First Note.md");
        assert!(engine.create_doc("Notes/First Note.md", None).is_err());

        let (raw, _) = engine.read_raw("Notes/First Note.md").unwrap();
        assert_eq!(raw, "# First Note\n\n");

        engine
            .write_atomic("zeta.md", "Last alphabetically")
            .unwrap();
        engine
            .write_atomic("alpha.md", "First alphabetically")
            .unwrap();
        engine
            .write_atomic("Notes/beta.md", "Inside directory")
            .unwrap();

        let tree = engine.list_tree().unwrap();
        assert_eq!(tree.len(), 3);
        assert!(tree[0].is_dir);
        assert_eq!(tree[0].name, "Notes");
        assert_eq!(tree[1].name, "alpha.md");
        assert_eq!(tree[2].name, "zeta.md");

        let md_paths = engine.list_markdown_paths().unwrap();
        assert_eq!(
            md_paths,
            vec![
                "alpha.md",
                "Notes/beta.md",
                "Notes/First Note.md",
                "zeta.md"
            ]
        );
    }

    #[test]
    fn sanitizes_attachments_and_resolves_collisions() {
        let dir = tempdir().unwrap();
        let engine = VaultEngine::new(dir.path().to_path_buf()).unwrap();

        let r1 = engine
            .save_attachment("Notes/Doc.md", "../../CON.png", b"png1")
            .unwrap();
        assert_eq!(r1.rel_path, "Attachments/attachment_CON.png");
        assert_eq!(r1.markdown_link, "![[attachment_CON.png]]");

        let r2 = engine
            .save_attachment("Notes/Doc.md", "CON.png", b"png2")
            .unwrap();
        assert_eq!(r2.rel_path, "Attachments/attachment_CON-1.png");
        assert_eq!(r2.markdown_link, "![[attachment_CON-1.png]]");

        let r3 = engine
            .save_attachment("Notes/Doc.md", "bad:name*?.png", b"png3")
            .unwrap();
        assert_eq!(r3.rel_path, "Attachments/bad_name__.png");
    }

    #[test]
    fn rename_doc_rewrites_backlinks_preserving_aliases_headings_and_code() {
        let dir = tempdir().unwrap();
        let engine = VaultEngine::new(dir.path().to_path_buf()).unwrap();

        engine
            .write_atomic("Notes/Target.md", "# Target\nOriginal body\n")
            .unwrap();
        engine
            .write_atomic(
                "Journal/2026-12-12.md",
                concat!(
                    "See [[Target]], [[Target|My Alias]], [[Notes/Target#Details|Here]].\n",
                    "Keep `[[Target]]` and:\n```\n[[Target]]\n```\n"
                ),
            )
            .unwrap();

        let res = engine
            .rename_doc_with_backlinks("Notes/Target.md", "Archive/Renamed.md", true)
            .unwrap();

        assert_eq!(res.receipt.old_path, "Notes/Target.md");
        assert_eq!(res.receipt.new_path, "Archive/Renamed.md");
        assert_eq!(res.receipt.updated_files, vec!["Journal/2026-12-12.md"]);
        assert_eq!(res.receipt.updated_link_count, 3);
        assert_eq!(res.modified_contents.len(), 1);

        let (updated, _) = engine.read_raw("Journal/2026-12-12.md").unwrap();
        assert!(updated.contains("[[Renamed]]"));
        assert!(updated.contains("[[Renamed|My Alias]]"));
        assert!(updated.contains("[[Archive/Renamed#Details|Here]]"));
        assert!(updated.contains("`[[Target]]`"));
        assert!(updated.contains("```\n[[Target]]\n```"));

        // Renaming onto an existing file must fail cleanly
        assert!(matches!(
            engine.rename_doc_with_backlinks("Archive/Renamed.md", "Journal/2026-12-12.md", true),
            Err(AmbraError::VaultIo(_))
        ));
    }

    #[test]
    fn delete_with_moves_or_deletes_safely() {
        let dir = tempdir().unwrap();
        let engine = VaultEngine::new(dir.path().to_path_buf()).unwrap();
        engine.write_atomic("temp.md", "# Temp").unwrap();

        engine
            .delete_with("temp.md", |p| {
                std::fs::remove_file(p).map_err(|e| AmbraError::VaultIo(e.to_string()))
            })
            .unwrap();
        assert!(!dir.path().join("temp.md").exists());
    }
}
