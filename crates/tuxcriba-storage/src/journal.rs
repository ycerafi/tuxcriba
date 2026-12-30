//! Save journal and stale temp-file detection for crash recovery.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tuxcriba_core::{fs_util, now_rfc3339};

use crate::error::{Result, StorageError};

pub const JOURNAL_SUFFIX: &str = ".journal.json";
pub const TEMP_MARKER: &str = ".tmp-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JournalState {
    InProgress,
    Committed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub state: JournalState,
    pub tux_path: PathBuf,
    pub txt_path: PathBuf,
    /// SHA-256 of the compiled plain text that was being written.
    pub expected_txt_sha256: String,
    pub started: String,
    pub finished: Option<String>,
    pub backup_id: Option<String>,
}

pub fn journal_path_for(tux_path: &Path) -> PathBuf {
    let mut name = tux_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project.tux".into());
    name.push_str(JOURNAL_SUFFIX);
    tux_path.with_file_name(name)
}

pub fn write_journal(path: &Path, journal: &Journal) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(journal)
        .map_err(|e| StorageError::Format(format!("could not serialize journal: {e}")))?;
    Ok(fs_util::atomic_write(path, &bytes)?)
}

/// Returns `Ok(None)` when no journal exists; corrupt journals return an error.
pub fn read_journal(path: &Path) -> Result<Option<Journal>> {
    match fs::read(path) {
        Ok(bytes) => {
            let journal: Journal = serde_json::from_slice(&bytes).map_err(|e| {
                StorageError::Format(format!("corrupt journal {}: {e}", path.display()))
            })?;
            Ok(Some(journal))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn clear_journal(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub fn new_journal(tux_path: &Path, txt_path: &Path, expected_txt_sha256: String) -> Journal {
    Journal {
        state: JournalState::InProgress,
        tux_path: tux_path.to_path_buf(),
        txt_path: txt_path.to_path_buf(),
        expected_txt_sha256,
        started: now_rfc3339(),
        finished: None,
        backup_id: None,
    }
}

pub fn commit_journal(journal: &mut Journal, backup_id: String) {
    journal.state = JournalState::Committed;
    journal.finished = Some(now_rfc3339());
    journal.backup_id = Some(backup_id);
}

/// Find leftover `.tmp-*` files from interrupted atomic writes older than `max_age`.
pub fn find_stale_temps(dir: &Path, max_age: Duration) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let now = SystemTime::now();
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.contains(TEMP_MARKER) {
            continue;
        }
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        if age.is_some_and(|a| a >= max_age) {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// Remove stale temp files and return the removed paths.
pub fn cleanup_stale_temps(dir: &Path, max_age: Duration) -> Result<Vec<PathBuf>> {
    let found = find_stale_temps(dir, max_age)?;
    for path in &found {
        fs::remove_file(path)?;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn journal_round_trip_and_clear() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-journal-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let tux = dir.join("book.tux");
        let path = journal_path_for(&tux);
        assert_eq!(path, dir.join("book.tux.journal.json"));

        assert!(read_journal(&path).unwrap().is_none());
        let mut journal = new_journal(&tux, &dir.join("book.txt"), "abc".into());
        write_journal(&path, &journal).unwrap();
        assert_eq!(
            read_journal(&path).unwrap().unwrap().state,
            JournalState::InProgress
        );

        commit_journal(&mut journal, "backup-1".into());
        write_journal(&path, &journal).unwrap();
        let loaded = read_journal(&path).unwrap().unwrap();
        assert_eq!(loaded.state, JournalState::Committed);
        assert_eq!(loaded.backup_id.as_deref(), Some("backup-1"));

        clear_journal(&path).unwrap();
        assert!(read_journal(&path).unwrap().is_none());
        clear_journal(&path).unwrap(); // idempotent

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stale_temp_cleanup_only_removes_old_temps() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-temps-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("book.tux.tmp-1-1");
        let fresh = dir.join("book.tux.tmp-1-2");
        let real = dir.join("book.tux");
        fs::write(&old, "old").unwrap();
        fs::write(&fresh, "fresh").unwrap();
        fs::write(&real, "real").unwrap();
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();

        let removed = cleanup_stale_temps(&dir, Duration::from_secs(60)).unwrap();
        assert_eq!(removed, vec![old]);
        assert!(fresh.exists());
        assert!(real.exists());

        fs::remove_dir_all(&dir).unwrap();
    }
}
