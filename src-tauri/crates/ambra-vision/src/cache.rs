use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ambra_core::config::{validate_cache_isolation, ScreenStorageMode};
use ambra_core::dto::ScreenCacheStatsDto;
use ambra_core::AmbraError;

pub const STAGING_ORPHAN_MAX_AGE_SECS: u64 = 2 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub removed_staging_files: usize,
    pub removed_ring_files: usize,
}

#[derive(Debug, Clone)]
pub struct ScreenCacheManager {
    cache_dir: PathBuf,
    staging_dir: PathBuf,
    ring_dir: PathBuf,
}

impl ScreenCacheManager {
    pub fn new(vault_root: &Path, cache_dir: &Path) -> Result<Self, AmbraError> {
        validate_cache_isolation(vault_root, cache_dir)?;

        let staging_dir = cache_dir.join("staging");
        let ring_dir = cache_dir.join("ring");

        fs::create_dir_all(&staging_dir).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create screen staging dir '{}': {e}",
                staging_dir.display()
            ))
        })?;
        fs::create_dir_all(&ring_dir).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to create screen ring dir '{}': {e}",
                ring_dir.display()
            ))
        })?;

        Ok(Self {
            cache_dir: cache_dir.to_path_buf(),
            staging_dir,
            ring_dir,
        })
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn staging_dir(&self) -> &Path {
        &self.staging_dir
    }

    pub fn ring_dir(&self) -> &Path {
        &self.ring_dir
    }

    pub fn write_staging_file(&self, filename: &str, bytes: &[u8]) -> Result<PathBuf, AmbraError> {
        let safe_name = Path::new(filename)
            .file_name()
            .ok_or_else(|| AmbraError::Validation("Invalid staging filename".to_string()))?;
        let target = self.staging_dir.join(safe_name);
        fs::write(&target, bytes).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to write staging file '{}': {e}",
                target.display()
            ))
        })?;
        Ok(target)
    }

    /// Commits post-DB cleanup according to storage mode:
    /// - `BurnAfterAnalysis`: deletes all batch staging frames + grid immediately
    /// - `RingBuffer`: deletes raw staging frames, moves grid to `ring/`, enforces retention + 90% FIFO quota
    /// - `MetadataOnly`: cleans any staging/grid files if present and retains 0 bytes
    pub fn commit_batch_cleanup(
        &self,
        storage_mode: ScreenStorageMode,
        batch_files: &[PathBuf],
        grid_path: Option<&Path>,
        retention_hours: u32,
        ring_max_mb: u32,
    ) -> Result<(), AmbraError> {
        for path in batch_files {
            remove_if_exists(path)?;
        }

        match storage_mode {
            ScreenStorageMode::BurnAfterAnalysis | ScreenStorageMode::MetadataOnly => {
                if let Some(grid) = grid_path {
                    remove_if_exists(grid)?;
                }
            }
            ScreenStorageMode::RingBuffer => {
                if let Some(grid) = grid_path {
                    if grid.exists() {
                        let file_name = grid.file_name().ok_or_else(|| {
                            AmbraError::Validation("Invalid grid path".to_string())
                        })?;
                        let dest = self.ring_dir.join(file_name);
                        if grid != dest {
                            move_file(grid, &dest)?;
                        }
                    }
                }
                self.enforce_ring_limits(retention_hours, ring_max_mb, SystemTime::now())?;
            }
        }

        Ok(())
    }

    pub fn store_ring_grid(
        &self,
        filename: &str,
        jpeg_bytes: &[u8],
        retention_hours: u32,
        ring_max_mb: u32,
    ) -> Result<PathBuf, AmbraError> {
        let safe_name = Path::new(filename)
            .file_name()
            .ok_or_else(|| AmbraError::Validation("Invalid ring filename".to_string()))?;
        let dest = self.ring_dir.join(safe_name);
        fs::write(&dest, jpeg_bytes).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to write ring grid '{}': {e}",
                dest.display()
            ))
        })?;
        self.enforce_ring_limits(retention_hours, ring_max_mb, SystemTime::now())?;
        Ok(dest)
    }

    pub fn sweep_orphans(
        &self,
        retention_hours: u32,
        ring_max_mb: u32,
    ) -> Result<SweepReport, AmbraError> {
        self.sweep_orphans_at(retention_hours, ring_max_mb, SystemTime::now())
    }

    pub fn sweep_orphans_at(
        &self,
        retention_hours: u32,
        ring_max_mb: u32,
        now: SystemTime,
    ) -> Result<SweepReport, AmbraError> {
        let mut report = SweepReport::default();
        let max_staging_age = Duration::from_secs(STAGING_ORPHAN_MAX_AGE_SECS);

        for entry in collect_files_with_meta(&self.staging_dir)? {
            let age = now.duration_since(entry.modified).unwrap_or(Duration::ZERO);
            if age > max_staging_age {
                remove_if_exists(&entry.path)?;
                report.removed_staging_files += 1;
            }
        }

        report.removed_ring_files = self.enforce_ring_limits(retention_hours, ring_max_mb, now)?;
        Ok(report)
    }

    pub fn purge_all(&self) -> Result<usize, AmbraError> {
        let mut removed = 0usize;
        for dir in [&self.staging_dir, &self.ring_dir] {
            for entry in collect_files_with_meta(dir)? {
                remove_if_exists(&entry.path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub fn get_cache_stats(
        &self,
        storage_mode: ScreenStorageMode,
        ring_max_mb: u32,
    ) -> Result<ScreenCacheStatsDto, AmbraError> {
        let staging = collect_files_with_meta(&self.staging_dir)?;
        let ring = collect_files_with_meta(&self.ring_dir)?;

        let bytes_used: u64 = staging.iter().chain(ring.iter()).map(|f| f.size).sum();
        let file_count = staging.len() + ring.len();

        let max_bytes = match storage_mode {
            ScreenStorageMode::MetadataOnly => 0,
            ScreenStorageMode::BurnAfterAnalysis => 20 * 1024 * 1024,
            ScreenStorageMode::RingBuffer => u64::from(ring_max_mb) * 1024 * 1024,
        };

        Ok(ScreenCacheStatsDto {
            bytes_used,
            file_count,
            max_bytes,
        })
    }

    fn enforce_ring_limits(
        &self,
        retention_hours: u32,
        ring_max_mb: u32,
        now: SystemTime,
    ) -> Result<usize, AmbraError> {
        let mut files = collect_files_with_meta(&self.ring_dir)?;
        let mut removed = 0usize;

        let max_age = Duration::from_secs(u64::from(retention_hours) * 3600);
        if retention_hours > 0 {
            let mut retained = Vec::with_capacity(files.len());
            for entry in files {
                let age = now.duration_since(entry.modified).unwrap_or(Duration::ZERO);
                if age > max_age {
                    remove_if_exists(&entry.path)?;
                    removed += 1;
                } else {
                    retained.push(entry);
                }
            }
            files = retained;
        }

        let max_bytes = u64::from(ring_max_mb) * 1024 * 1024;
        let watermark_bytes = max_bytes * 90 / 100;
        let mut total_bytes: u64 = files.iter().map(|f| f.size).sum();

        if total_bytes > max_bytes {
            // Sort oldest first by modified time, then path for determinism
            files.sort_by(|a, b| {
                a.modified
                    .cmp(&b.modified)
                    .then_with(|| a.path.cmp(&b.path))
            });
            for entry in files {
                if total_bytes <= watermark_bytes {
                    break;
                }
                remove_if_exists(&entry.path)?;
                total_bytes = total_bytes.saturating_sub(entry.size);
                removed += 1;
            }
        }

        Ok(removed)
    }
}

#[derive(Debug, Clone)]
struct FileEntryMeta {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

fn collect_files_with_meta(dir: &Path) -> Result<Vec<FileEntryMeta>, AmbraError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| {
        AmbraError::VaultIo(format!("Failed to read cache dir '{}': {e}", dir.display()))
    })?;

    for entry in entries {
        let entry = entry.map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed reading cache entry in '{}': {e}",
                dir.display()
            ))
        })?;
        let path = entry.path();
        let meta = entry.metadata().map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed reading metadata for '{}': {e}",
                path.display()
            ))
        })?;
        if meta.is_file() {
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push(FileEntryMeta {
                path,
                size: meta.len(),
                modified,
            });
        }
    }
    Ok(out)
}

fn remove_if_exists(path: &Path) -> Result<(), AmbraError> {
    if path.exists() {
        fs::remove_file(path).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to remove cache file '{}': {e}",
                path.display()
            ))
        })?;
    }
    Ok(())
}

fn move_file(src: &Path, dst: &Path) -> Result<(), AmbraError> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed to copy '{}' to '{}': {e}",
                    src.display(),
                    dst.display()
                ))
            })?;
            remove_if_exists(src)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rejects_cache_inside_vault() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        fs::create_dir_all(&vault).unwrap();

        let err = ScreenCacheManager::new(&vault, &vault.join("screen-cache")).unwrap_err();
        assert!(matches!(err, AmbraError::PathSecurityViolation(_)));
    }

    #[test]
    fn burn_after_analysis_leaves_zero_files_and_zero_vault_writes() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache = tmp.path().join("LocalCache");
        fs::create_dir_all(&vault).unwrap();

        let mgr = ScreenCacheManager::new(&vault, &cache).unwrap();
        let f1 = mgr.write_staging_file("f1.jpg", &[1u8; 1024]).unwrap();
        let f2 = mgr.write_staging_file("f2.jpg", &[2u8; 1024]).unwrap();
        let grid = mgr.write_staging_file("grid.jpg", &[3u8; 2048]).unwrap();

        mgr.commit_batch_cleanup(
            ScreenStorageMode::BurnAfterAnalysis,
            &[f1, f2],
            Some(&grid),
            48,
            300,
        )
        .unwrap();

        let stats = mgr
            .get_cache_stats(ScreenStorageMode::BurnAfterAnalysis, 300)
            .unwrap();
        assert_eq!(stats.file_count, 0);
        assert_eq!(stats.bytes_used, 0);
        assert_eq!(fs::read_dir(&vault).unwrap().count(), 0);
    }

    #[test]
    fn ring_buffer_fifo_evicts_oldest_down_to_90_percent_watermark() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache = tmp.path().join("LocalCache");
        fs::create_dir_all(&vault).unwrap();

        let mgr = ScreenCacheManager::new(&vault, &cache).unwrap();
        // ring_max_mb = 1 MB => 1_048_576 bytes, 90% watermark = 943_718 bytes.
        // Write 4 files of 300 KB each (~1.2 MB total), sleeping briefly or setting distinct order.
        let chunk = vec![7u8; 300 * 1024];
        for i in 0..4 {
            std::thread::sleep(Duration::from_millis(20));
            mgr.store_ring_grid(&format!("grid_{i}.jpg"), &chunk, 48, 1)
                .unwrap();
        }

        let stats = mgr
            .get_cache_stats(ScreenStorageMode::RingBuffer, 1)
            .unwrap();
        assert!(
            stats.bytes_used <= 1024 * 1024 * 90 / 100,
            "bytes_used={} exceeded 90% watermark",
            stats.bytes_used
        );
        assert!(!mgr.ring_dir().join("grid_0.jpg").exists());
        assert!(mgr.ring_dir().join("grid_3.jpg").exists());
    }

    #[test]
    fn sweep_orphans_removes_staging_older_than_two_hours() {
        let tmp = tempdir().unwrap();
        let vault = tmp.path().join("Vault");
        let cache = tmp.path().join("LocalCache");
        fs::create_dir_all(&vault).unwrap();

        let mgr = ScreenCacheManager::new(&vault, &cache).unwrap();
        let orphan = mgr.write_staging_file("orphan.jpg", &[9u8; 512]).unwrap();
        assert!(orphan.exists());

        // Not swept when now is current
        let r_now = mgr.sweep_orphans(48, 300).unwrap();
        assert_eq!(r_now.removed_staging_files, 0);
        assert!(orphan.exists());

        // Swept when 3 hours in the future
        let future = SystemTime::now() + Duration::from_secs(3 * 3600);
        let r_future = mgr.sweep_orphans_at(48, 300, future).unwrap();
        assert_eq!(r_future.removed_staging_files, 1);
        assert!(!orphan.exists());
    }
}
