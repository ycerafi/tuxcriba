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

    /// Forget the entry at `index` in the MRU list. Only removes the list
    /// entry — never touches the manuscript file on disk.
    pub fn remove_at(&mut self, index: usize) -> Option<RecentEntry> {
        if index < self.entries.len() {
            Some(self.entries.remove(index))
        } else {
            None
        }
    }

    /// Forget entries pointing at `path` (matched by canonical path key).
    /// Returns `true` when at least one entry was removed. Never touches the
    /// manuscript file on disk.
    pub fn remove_path(&mut self, path: &Path) -> bool {
        let key = canonical_key(path);
        let before = self.entries.len();
        self.entries
            .retain(|entry| canonical_key(&entry.path) != key);
        self.entries.len() != before
    }

    /// Forget every entry in the list. Never touches manuscript files on disk.
    pub fn clear(&mut self) {
        self.entries.clear();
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

    #[test]
    fn remove_and_clear_only_forget_list_entries_never_files() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tuxcriba-recent-remove-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let json = dir.join("recent.json");

        let a = dir.join("alpha.tux");
        let b = dir.join("beta.tux");
        let c = dir.join("gamma.tux");
        for file in [&a, &b, &c] {
            std::fs::write(file, b"placeholder").unwrap();
        }

        let mut recent = RecentFiles::default();
        recent.record(&Project::new("Alpha"), &a, 10).unwrap();
        recent.record(&Project::new("Beta"), &b, 10).unwrap();
        recent.record(&Project::new("Gamma"), &c, 10).unwrap();
        assert_eq!(recent.entries.len(), 3);
        assert_eq!(recent.entries[0].title, "Gamma");

        // remove_at bounds + targeted removal; files stay on disk.
        assert!(recent.remove_at(99).is_none());
        let removed = recent.remove_at(1).unwrap();
        assert_eq!(removed.title, "Beta");
        assert_eq!(recent.entries.len(), 2);
        assert_eq!(recent.entries[0].title, "Gamma");
        assert_eq!(recent.entries[1].title, "Alpha");
        assert!(b.exists());

        // remove_path canonical matching, missing path returns false.
        assert!(!recent.remove_path(&dir.join("absent.tux")));
        assert!(recent.remove_path(&a));
        assert_eq!(recent.entries.len(), 1);
        assert!(!recent.remove_path(&a));
        assert!(a.exists());

        // Persisted form reflects removals.
        recent.save(&json).unwrap();
        assert_eq!(RecentFiles::load(&json).unwrap(), recent);

        // clear empties list and never deletes manuscript files.
        recent.clear();
        assert!(recent.entries.is_empty());
        recent.save(&json).unwrap();
        assert!(RecentFiles::load(&json).unwrap().entries.is_empty());
        assert!(a.exists() && b.exists() && c.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
