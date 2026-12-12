pub mod chunker;
pub mod parser;
pub mod tree;
pub mod watcher;
pub mod wikilinks;

use std::path::{Path, PathBuf};

use ambra_core::{resolve_safe_vault_path, AmbraError};

pub use chunker::{chunk_markdown_body, ParsedChunk};
pub use parser::{parse_document, ParsedVaultDoc};
pub use tree::{sanitize_attachment_filename, RenameRewriteResult, VaultEngine};
pub use watcher::{start_vault_watcher, VaultWatchEvent, VaultWatcherHandle};
pub use wikilinks::{extract_wikilinks, resolve_wikilink_target, rewrite_wikilinks, ParsedLink};

#[derive(Debug, Clone)]
pub struct VaultHandle {
    pub root: PathBuf,
}

impl VaultHandle {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, AmbraError> {
        let canonical = std::fs::canonicalize(root.as_ref()).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Cannot access vault '{}': {e}",
                root.as_ref().display()
            ))
        })?;
        Ok(Self { root: canonical })
    }

    pub async fn open_async(root: PathBuf) -> Result<Self, AmbraError> {
        tokio::task::spawn_blocking(move || Self::open(root))
            .await
            .map_err(|e| AmbraError::VaultIo(format!("Vault open task failed: {e}")))?
    }

    pub fn resolve_note(&self, rel_path: &str) -> Result<PathBuf, AmbraError> {
        resolve_safe_vault_path(&self.root, rel_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn vault_handle_resolves_safe_paths_and_rejects_traversal() {
        let dir = tempdir().unwrap();
        let vault = VaultHandle::open(dir.path()).unwrap();
        let ok = vault.resolve_note("Daily/2026-12-12.md").unwrap();
        assert!(ok.starts_with(&vault.root));
        assert!(matches!(
            vault.resolve_note("../secret.md"),
            Err(AmbraError::PathSecurityViolation(_))
        ));
    }
}
