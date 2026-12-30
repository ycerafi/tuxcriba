//! Most-recently-used project list, persisted as JSON in the config directory.
//! Used by the home/library view (M6) and quick project switching.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tuxcriba_core::{fs_util, now_rfc3339, Project};

use crate::error::{Result, StorageError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: PathBuf,
    pub title: String,
    pub word_count: usize,
    pub modified: String,
    pub opened: String,
    /// True when the file no longer exists at its recorded path.
    #[serde(default)]
    pub missing: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentFiles {
    #[serde(default)]
    pub entries: Vec<RecentEntry>,
}

impl RecentFiles {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| StorageError::Format(format!("invalid recent files list: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| StorageError::Format(format!("could not serialize recent files: {e}")))?;
        Ok(fs_util::atomic_write(path, &bytes)?)
    }

    /// Move a project to the front of the MRU list, updating its metadata and
    /// trimming to `limit` entries.
    pub fn record(&mut self, project: &Project, tux_path: &Path, limit: usize) -> Result<()> {
        let key = canonical_key(tux_path);
        let existing = self
            .entries
            .iter()
            .position(|e| canonical_key(&e.path) == key);
        let entry = RecentEntry {
            path: tux_path.to_path_buf(),
            title: project.title.clone(),
            word_count: project.word_count(),
            modified: project.modified.clone(),
            opened: now_rfc3339(),
            missing: !tux_path.exists(),
        };
        if let Some(index) = existing {
            self.entries.remove(index);
        }
        self.entries.insert(0, entry);
        self.entries.truncate(limit.max(1));
        Ok(())
    }

    /// Mark entries whose files disappeared since they were recorded.
    pub fn refresh_missing(&mut self) {
        for entry in &mut self.entries {
            entry.missing = !entry.path.exists();
        }
    }
}

fn canonical_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_deduplicates_updates_and_trims() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("recent.json");

        let mut recent = RecentFiles::load(&file).unwrap();
        let a = dir.join("a.tux");
        let b = dir.join("b.tux");
        let c = dir.join("c.tux");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        std::fs::write(&c, "c").unwrap();

        recent.record(&Project::new("A"), &a, 2).unwrap();
        recent.record(&Project::new("B"), &b, 2).unwrap();
        recent.record(&Project::new("A again"), &a, 2).unwrap();
        assert_eq!(recent.entries.len(), 2);
        assert_eq!(recent.entries[0].title, "A again");
        assert_eq!(recent.entries[1].title, "B");

        recent.save(&file).unwrap();
        assert_eq!(RecentFiles::load(&file).unwrap(), recent);

        std::fs::remove_file(&b).unwrap();
        recent.refresh_missing();
        assert!(recent.entries[1].missing);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
