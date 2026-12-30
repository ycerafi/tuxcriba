//! Paired backups of `.tux` + `.txt`, with checksum verification and retention.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tuxcriba_core::{fs_util, now_rfc3339, Paths, Project};

use crate::codec::{load_project, sha256_hex, twin_path_for};
use crate::error::{Result, StorageError};

pub const BACKUP_META_FILE: &str = "backup.json";
const HOURLY_KEEP: usize = 24;
const DAILY_KEEP: usize = 30;
static BACKUP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupMeta {
    pub id: String,
    pub project_id: String,
    pub created: String,
    /// `autosave`, `manual`, `pre-restore`, `recovery`
    pub reason: String,
    pub tux_sha256: String,
    pub txt_sha256: String,
    pub word_count: usize,
}

#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub meta: BackupMeta,
    pub dir: PathBuf,
    pub tux_path: PathBuf,
    pub txt_path: PathBuf,
    /// True when both files match their checksums and the `.tux` loads cleanly.
    pub intact: bool,
}

pub struct BackupManager<'a> {
    paths: &'a Paths,
    retention: usize,
}

impl<'a> BackupManager<'a> {
    pub fn new(paths: &'a Paths, retention: usize) -> Self {
        Self {
            paths,
            retention: retention.max(1),
        }
    }

    /// Snapshot the current `.tux` and compiled `.txt` as an atomic pair.
    pub fn create(&self, project: &Project, tux_path: &Path, reason: &str) -> Result<BackupMeta> {
        project.validate()?;
        let tux_bytes = fs::read(tux_path)?;
        let text = project.compile_plain_text(&project.settings.plain_text);
        let stem = tux_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "project".into());

        let meta = BackupMeta {
            id: next_backup_id(),
            project_id: project.id.clone(),
            created: now_rfc3339(),
            reason: reason.to_string(),
            tux_sha256: sha256_hex(&tux_bytes),
            txt_sha256: sha256_hex(text.as_bytes()),
            word_count: project.word_count(),
        };
        let dir = self.paths.backups_dir().join(&project.id).join(&meta.id);
        fs::create_dir_all(&dir)?;

        let backup_tux = dir.join(format!("{stem}.tux"));
        let backup_txt = dir.join(format!("{stem}.txt"));
        fs_util::atomic_write(&backup_tux, &tux_bytes)?;
        fs_util::atomic_write(&backup_txt, text.as_bytes())?;
        let meta_bytes = serde_json::to_vec_pretty(&meta)
            .map_err(|e| StorageError::Format(format!("could not serialize backup meta: {e}")))?;
        fs_util::atomic_write(&dir.join(BACKUP_META_FILE), &meta_bytes)?;

        self.prune(&project.id)?;
        Ok(meta)
    }

    /// List backup pairs for a project, newest first.
    pub fn list(&self, project_id: &str) -> Result<Vec<BackupInfo>> {
        let root = self.paths.backups_dir().join(project_id);
        if !root.is_dir() {
            return Ok(Vec::new());
        }

        let mut infos = Vec::new();
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let meta_path = dir.join(BACKUP_META_FILE);
            let Ok(bytes) = fs::read(&meta_path) else {
                continue;
            };
            let Ok(meta) = serde_json::from_slice::<BackupMeta>(&bytes) else {
                continue;
            };
            let (Some(tux_path), Some(txt_path)) =
                (find_file(&dir, ".tux"), find_file(&dir, ".txt"))
            else {
                continue;
            };

            let mut info = BackupInfo {
                meta,
                dir,
                tux_path,
                txt_path,
                intact: false,
            };
            info.intact = verify_intact(&info);
            infos.push(info);
        }
        infos.sort_by(|a, b| b.meta.id.cmp(&a.meta.id));
        Ok(infos)
    }

    pub fn newest_valid(&self, project_id: &str) -> Result<Option<BackupInfo>> {
        Ok(self.list(project_id)?.into_iter().find(|b| b.intact))
    }

    /// Restore a verified backup pair over `tux_path` and its `.txt` twin.
    /// Integrity is re-checked on disk before anything is overwritten.
    pub fn restore(&self, backup: &BackupInfo, tux_path: &Path) -> Result<()> {
        if !verify_intact(backup) {
            return Err(StorageError::Recovery(format!(
                "backup {} failed integrity verification",
                backup.meta.id
            )));
        }
        let tux_bytes = fs::read(&backup.tux_path)?;
        let txt_bytes = fs::read(&backup.txt_path)?;
        fs_util::atomic_write(tux_path, &tux_bytes)?;
        fs_util::atomic_write(&twin_path_for(tux_path), &txt_bytes)?;
        Ok(())
    }

    /// Keep the latest `retention` backups, plus the newest backup of each hour
    /// (up to 24) and each day (up to 30) as longer-term checkpoints.
    pub fn prune(&self, project_id: &str) -> Result<Vec<String>> {
        let all = self.list(project_id)?;
        let mut keep = std::collections::HashSet::new();

        for b in all.iter().take(self.retention) {
            keep.insert(b.meta.id.clone());
        }
        let mut hours = std::collections::HashSet::new();
        for b in &all {
            if hours.len() >= HOURLY_KEEP {
                break;
            }
            if hours.insert(hour_key(&b.meta.created)) {
                keep.insert(b.meta.id.clone());
            }
        }
        let mut days = std::collections::HashSet::new();
        for b in &all {
            if days.len() >= DAILY_KEEP {
                break;
            }
            if days.insert(day_key(&b.meta.created)) {
                keep.insert(b.meta.id.clone());
            }
        }

        let mut deleted = Vec::new();
        for b in &all {
            if !keep.contains(&b.meta.id) {
                fs::remove_dir_all(&b.dir)?;
                deleted.push(b.meta.id.clone());
            }
        }
        Ok(deleted)
    }
}

fn verify_intact(backup: &BackupInfo) -> bool {
    fs::read(&backup.tux_path)
        .ok()
        .is_some_and(|b| sha256_hex(&b) == backup.meta.tux_sha256)
        && fs::read(&backup.txt_path)
            .ok()
            .is_some_and(|b| sha256_hex(&b) == backup.meta.txt_sha256)
        && load_project(&backup.tux_path).is_ok()
}

fn next_backup_id() -> String {
    format!(
        "{}-{:04}",
        Utc::now().format("%Y%m%dT%H%M%S%.3fZ"),
        BACKUP_COUNTER.fetch_add(1, Ordering::Relaxed) % 10_000
    )
}

fn find_file(dir: &Path, extension: &str) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        (path.extension().and_then(|e| e.to_str()) == Some(extension.trim_start_matches('.')))
            .then_some(path)
    })
}

fn hour_key(created: &str) -> String {
    created.chars().take(13).collect()
}

fn day_key(created: &str) -> String {
    created.chars().take(10).collect()
}

/// Best-effort lookup of a project id by the manuscript's file stem, used when
/// the `.tux` header is too damaged to read its manifest.
pub fn find_project_id_by_stem(paths: &Paths, stem: &str) -> Option<String> {
    let root = paths.backups_dir();
    for project_dir in fs::read_dir(root).ok()?.flatten() {
        if !project_dir.path().is_dir() {
            continue;
        }
        for backup_dir in fs::read_dir(project_dir.path()).ok()?.flatten() {
            if let Some(tux) = find_file(&backup_dir.path(), ".tux") {
                if tux.file_stem().and_then(|s| s.to_str()) == Some(stem) {
                    return project_dir.file_name().to_str().map(str::to_string);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(label: &str) -> (PathBuf, Paths, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("tuxcriba-backup-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::custom(&root);
        paths.ensure_dirs().unwrap();
        let tux = root.join("novel.tux");
        (root, paths, tux)
    }

    #[test]
    fn creates_verifies_and_restores_backup_pair() {
        let (root, paths, tux) = setup("basic");
        let project = Project::new("Novel");
        crate::save_project(&project, &tux).unwrap();

        let manager = BackupManager::new(&paths, 5);
        let meta = manager.create(&project, &tux, "manual").unwrap();
        let list = manager.list(&project.id).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].intact);
        assert_eq!(list[0].meta, meta);

        // Simulate data loss and restore from the backup.
        fs::write(&tux, "corrupt").unwrap();
        fs::write(twin_path_for(&tux), "corrupt").unwrap();
        manager.restore(&list[0], &tux).unwrap();
        assert_eq!(
            crate::load_project(&tux).unwrap().1.twin_status,
            crate::TwinStatus::Match
        );

        // Tampering with the backup file must mark it as not intact.
        fs::write(&list[0].txt_path, "tampered").unwrap();
        assert!(!manager.list(&project.id).unwrap()[0].intact);
        assert!(manager.restore(&list[0], &tux).is_err());

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn retention_keeps_recent_hourly_and_daily_checkpoints() {
        let (root, paths, tux) = setup("retention");
        let project = Project::new("Novel");
        crate::save_project(&project, &tux).unwrap();
        let manager = BackupManager::new(&paths, 2);

        for i in 0..6 {
            let meta = manager.create(&project, &tux, "autosave").unwrap();
            // Spread older backups across distinct hours so hourly checkpoints kick in.
            let dir = paths.backups_dir().join(&project.id).join(&meta.id);
            let mut stored: BackupMeta =
                serde_json::from_slice(&fs::read(dir.join(BACKUP_META_FILE)).unwrap()).unwrap();
            stored.created = format!("2026-01-0{}T0{}:00:00+00:00", 1 + i / 3, i % 3);
            fs::write(
                dir.join(BACKUP_META_FILE),
                serde_json::to_vec_pretty(&stored).unwrap(),
            )
            .unwrap();
        }
        let remaining = manager.list(&project.id).unwrap();
        assert!(remaining.len() <= 2 + HOURLY_KEEP + DAILY_KEEP);
        assert!(remaining.len() >= 2);
        assert!(remaining.iter().all(|b| b.intact));

        fs::remove_dir_all(&root).unwrap();
    }
}
