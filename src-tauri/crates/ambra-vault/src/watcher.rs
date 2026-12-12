use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use ambra_core::AmbraError;
use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::tree::is_excluded_entry_name;

const DEBOUNCE_DURATION: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultWatchEvent {
    pub changed_paths: Vec<String>,
    pub removed_paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingKind {
    Changed,
    Removed,
}

pub struct VaultWatcherHandle {
    watcher: Option<RecommendedWatcher>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl VaultWatcherHandle {
    pub fn shutdown(&mut self) {
        self.watcher.take();
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Drop for VaultWatcherHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start_vault_watcher(
    vault_root: PathBuf,
    tx: mpsc::UnboundedSender<VaultWatchEvent>,
) -> Result<VaultWatcherHandle, AmbraError> {
    let canonical_root = std::fs::canonicalize(&vault_root).map_err(|e| {
        AmbraError::VaultIo(format!(
            "Cannot watch vault root '{}': {e}",
            vault_root.display()
        ))
    })?;
    if !canonical_root.is_dir() {
        return Err(AmbraError::VaultIo(format!(
            "Vault watch root is not a directory: '{}'",
            canonical_root.display()
        )));
    }

    let handle = tokio::runtime::Handle::try_current().map_err(|e| {
        AmbraError::VaultIo(format!(
            "Vault watcher requires an active Tokio runtime: {e}"
        ))
    })?;

    let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<Event>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| match res {
        Ok(ev) => {
            let _ = raw_tx.send(ev);
        }
        Err(_) => {
            // Ignore transient OS watcher errors.
        }
    })
    .map_err(|e| AmbraError::VaultIo(format!("Failed to initialize filesystem watcher: {e}")))?;

    watcher
        .watch(&canonical_root, RecursiveMode::Recursive)
        .map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to watch directory '{}': {e}",
                canonical_root.display()
            ))
        })?;

    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
    let root_for_task = canonical_root;

    let task = handle.spawn(async move {
        let mut pending: HashMap<String, (PendingKind, Instant)> = HashMap::new();

        loop {
            let next_deadline = pending.values().map(|(_, d)| *d).min();

            match next_deadline {
                Some(deadline) => {
                    tokio::select! {
                        _ = &mut shutdown_rx => {
                            break;
                        }
                        maybe_ev = raw_rx.recv() => {
                            match maybe_ev {
                                Some(ev) => record_notify_event(&root_for_task, ev, &mut pending),
                                None => break,
                            }
                        }
                        _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                            flush_due_events(&mut pending, &tx);
                        }
                    }
                }
                None => {
                    tokio::select! {
                        _ = &mut shutdown_rx => {
                            break;
                        }
                        maybe_ev = raw_rx.recv() => {
                            match maybe_ev {
                                Some(ev) => record_notify_event(&root_for_task, ev, &mut pending),
                                None => break,
                            }
                        }
                    }
                }
            }
        }
    });

    Ok(VaultWatcherHandle {
        watcher: Some(watcher),
        shutdown_tx: Some(shutdown_tx),
        task: Some(task),
    })
}

fn record_notify_event(
    vault_root: &Path,
    event: Event,
    pending: &mut HashMap<String, (PendingKind, Instant)>,
) {
    if matches!(event.kind, EventKind::Access(_)) {
        return;
    }

    let deadline = Instant::now() + DEBOUNCE_DURATION;

    match event.kind {
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if event.paths.len() >= 2 => {
            if let Some(rel_from) = to_filtered_markdown_rel(vault_root, &event.paths[0]) {
                pending.insert(rel_from, (PendingKind::Removed, deadline));
            }
            if let Some(rel_to) = to_filtered_markdown_rel(vault_root, &event.paths[1]) {
                pending.insert(rel_to, (PendingKind::Changed, deadline));
            }
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) | EventKind::Remove(_) => {
            for p in &event.paths {
                if let Some(rel) = to_filtered_markdown_rel(vault_root, p) {
                    pending.insert(rel, (PendingKind::Removed, deadline));
                }
            }
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
            for p in &event.paths {
                if let Some(rel) = to_filtered_markdown_rel(vault_root, p) {
                    pending.insert(rel, (PendingKind::Changed, deadline));
                }
            }
        }
        _ => {
            for p in &event.paths {
                if let Some(rel) = to_filtered_markdown_rel(vault_root, p) {
                    let kind = if p.exists() {
                        PendingKind::Changed
                    } else {
                        PendingKind::Removed
                    };
                    pending.insert(rel, (kind, deadline));
                }
            }
        }
    }
}

fn flush_due_events(
    pending: &mut HashMap<String, (PendingKind, Instant)>,
    tx: &mpsc::UnboundedSender<VaultWatchEvent>,
) {
    let now = Instant::now();
    let due_keys: Vec<String> = pending
        .iter()
        .filter_map(|(path, (_, deadline))| {
            if *deadline <= now {
                Some(path.clone())
            } else {
                None
            }
        })
        .collect();

    if due_keys.is_empty() {
        return;
    }

    let mut changed_paths = Vec::new();
    let mut removed_paths = Vec::new();

    for key in due_keys {
        if let Some((kind, _)) = pending.remove(&key) {
            match kind {
                PendingKind::Changed => changed_paths.push(key),
                PendingKind::Removed => removed_paths.push(key),
            }
        }
    }

    changed_paths.sort();
    removed_paths.sort();

    if !changed_paths.is_empty() || !removed_paths.is_empty() {
        let _ = tx.send(VaultWatchEvent {
            changed_paths,
            removed_paths,
        });
    }
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn relative_components(root: &Path, target: &Path) -> Option<Vec<String>> {
    let norm_root = strip_verbatim_prefix(root);
    let norm_target = strip_verbatim_prefix(target);

    if let Ok(rel) = norm_target.strip_prefix(&norm_root) {
        return collect_normal_components(rel);
    }

    if cfg!(windows) {
        let root_comps: Vec<Component<'_>> = norm_root.components().collect();
        let target_comps: Vec<Component<'_>> = norm_target.components().collect();
        if target_comps.len() <= root_comps.len() {
            return None;
        }
        let matches_prefix = root_comps.iter().zip(target_comps.iter()).all(|(a, b)| {
            a.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
        });
        if matches_prefix {
            let mut out = Vec::new();
            for comp in &target_comps[root_comps.len()..] {
                if let Component::Normal(s) = comp {
                    out.push(s.to_string_lossy().into_owned());
                } else {
                    return None;
                }
            }
            return Some(out);
        }
    }

    None
}

fn collect_normal_components(rel: &Path) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for comp in rel.components() {
        if let Component::Normal(s) = comp {
            out.push(s.to_string_lossy().into_owned());
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn to_filtered_markdown_rel(vault_root: &Path, abs_path: &Path) -> Option<String> {
    let comps = relative_components(vault_root, abs_path)?;
    if comps.iter().any(|seg| is_excluded_entry_name(seg)) {
        return None;
    }

    let file_name = comps.last()?;
    if !file_name.to_ascii_lowercase().ends_with(".md") {
        return None;
    }

    Some(comps.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn debounces_burst_writes_and_ignores_internal_or_tmp_files() {
        let dir = tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        std::fs::create_dir_all(root.join(".ambra")).unwrap();
        std::fs::create_dir_all(root.join("Notes")).unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut handle = start_vault_watcher(root.clone(), tx).unwrap();

        // Give OS watcher a moment to arm
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Excluded files should produce zero events
        std::fs::write(root.join(".git/index.md"), "ignored").unwrap();
        std::fs::write(root.join(".obsidian/note.md"), "ignored").unwrap();
        std::fs::write(root.join(".ambra/cache.md"), "ignored").unwrap();
        std::fs::write(root.join("Notes/draft.md.ambra.tmp"), "ignored").unwrap();
        std::fs::write(root.join("Notes/plain.txt"), "ignored").unwrap();

        // Burst writes to the same markdown file within < 300ms
        let target = root.join("Notes/Burst.md");
        for i in 0..5 {
            std::fs::write(&target, format!("# Burst {i}\n")).unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        let mut events = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(700), rx.recv()).await {
                Ok(Some(ev)) => {
                    events.push(ev);
                    // Wait slightly to ensure no duplicate burst events arrive
                    if tokio::time::timeout(Duration::from_millis(450), rx.recv())
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                _ => break,
            }
        }

        assert_eq!(
            events.len(),
            1,
            "expected burst writes to coalesce into 1 debounced event, got {events:?}"
        );
        assert_eq!(events[0].changed_paths, vec!["Notes/Burst.md"]);
        assert!(events[0].removed_paths.is_empty());

        // Removing the file should emit removed_paths after debounce
        std::fs::remove_file(&target).unwrap();
        let removed_ev = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("timed out waiting for removal event")
            .expect("watcher channel closed");
        handle.shutdown();

        assert_eq!(removed_ev.removed_paths, vec!["Notes/Burst.md"]);
    }
}
