//! Recent files library state (M6). The modal view lives in `library_view.rs`;
//! keeping state and persistence helpers here makes every action unit-testable
//! without an `iced` event loop.
//!
//! Removing an entry only edits `recent.json` — manuscript files on disk are
//! never deleted or overwritten by this module.

use std::path::{Path, PathBuf};

use tuxcriba_storage::{RecentEntry, RecentFiles};

pub const LIBRARY_FILTER_INPUT_ID: &str = "library-filter-input";

#[derive(Debug, Clone, Default)]
pub struct LibraryUiState {
    pub open: bool,
    pub filter: String,
    pub entries: Vec<RecentEntry>,
    /// Path of the highlighted entry (keyboard selection), independent of
    /// row index so filtering/removing never points at the wrong file.
    pub selected_path: Option<PathBuf>,
    pub status: Option<String>,
}

impl LibraryUiState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_library(&mut self, recent_file: &Path) {
        self.filter.clear();
        self.status = None;
        self.reload_entries(recent_file);
        self.selected_path = self
            .entries
            .iter()
            .find(|e| !e.missing)
            .or_else(|| self.entries.first())
            .map(|e| e.path.clone());
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn reload_entries(&mut self, recent_file: &Path) {
        match RecentFiles::load(recent_file) {
            Ok(mut recent) => {
                recent.refresh_missing();
                self.entries = recent.entries;
            }
            Err(e) => {
                self.entries.clear();
                self.selected_path = None;
                self.status = Some(format!("Could not load recent.json: {e}"));
            }
        }
    }

    pub fn refresh(&mut self, recent_file: &Path) {
        self.reload_entries(recent_file);
        self.ensure_visible_selection();
    }

    pub fn set_filter(&mut self, value: String) {
        self.filter = value;
        self.status = None;
        self.ensure_visible_selection();
    }

    fn ensure_visible_selection(&mut self) {
        let visible = self.visible_indices();
        let still_visible = self
            .selected_path
            .as_ref()
            .is_some_and(|sel| visible.iter().any(|&i| &self.entries[i].path == sel));
        if !still_visible {
            self.selected_path = visible.first().map(|&i| self.entries[i].path.clone());
        }
    }

    /// Indices into `self.entries` matching the current filter (in MRU order).
    pub fn visible_indices(&self) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if needle.is_empty() {
                    return true;
                }
                e.title.to_lowercase().contains(&needle)
                    || e.path.to_string_lossy().to_lowercase().contains(&needle)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Underlying `self.entries` index of the currently highlighted row among
    /// the filtered rows, if any.
    pub fn selected_entry_index(&self) -> Option<usize> {
        let visible = self.visible_indices();
        if visible.is_empty() {
            return None;
        }
        if let Some(sel) = &self.selected_path {
            if let Some(&idx) = visible.iter().find(|&&i| &self.entries[i].path == sel) {
                return Some(idx);
            }
        }
        visible.first().copied()
    }

    pub fn move_selection(&mut self, delta: isize) {
        let visible = self.visible_indices();
        if visible.is_empty() {
            self.selected_path = None;
            return;
        }
        let pos = self
            .selected_path
            .as_ref()
            .and_then(|sel| visible.iter().position(|&i| &self.entries[i].path == sel))
            .unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, visible.len() as isize - 1) as usize;
        self.selected_path = Some(self.entries[visible[next]].path.clone());
        self.status = None;
    }

    pub fn select_entry_index(&mut self, entry_index: usize) {
        if let Some(entry) = self.entries.get(entry_index) {
            self.selected_path = Some(entry.path.clone());
        }
    }

    /// Forget the entry at `self.entries[entry_index]` from `recent.json` only.
    /// Never touches the manuscript file on disk. Returns its title on success.
    pub fn remove_entry_index(
        &mut self,
        entry_index: usize,
        recent_file: &Path,
    ) -> Result<String, String> {
        if entry_index >= self.entries.len() {
            return Err("That entry is no longer in the recent list".into());
        }

        // Remember which filtered row position was selected so removal can
        // highlight its neighbor naturally.
        let visible_before = self.visible_indices();
        let selected_visible_pos = self
            .selected_path
            .as_ref()
            .and_then(|sel| {
                visible_before
                    .iter()
                    .position(|&i| &self.entries[i].path == sel)
            })
            .unwrap_or(0);
        let removed_selected_path = self
            .selected_path
            .as_ref()
            .filter(|sel| **sel == self.entries[entry_index].path)
            .cloned();

        let mut recent = RecentFiles {
            entries: self.entries.clone(),
        };
        let title = recent
            .remove_at(entry_index)
            .map(|e| e.title)
            .unwrap_or_default();
        recent.refresh_missing();
        recent
            .save(recent_file)
            .map_err(|e| format!("Could not update recent.json: {e}"))?;

        self.entries = recent.entries;
        let visible_after = self.visible_indices();
        let keep_current = removed_selected_path.is_none()
            && self
                .selected_path
                .as_ref()
                .is_some_and(|sel| visible_after.iter().any(|&i| &self.entries[i].path == sel));
        if !keep_current {
            let fallback_pos = selected_visible_pos.min(visible_after.len().saturating_sub(1));
            self.selected_path = visible_after
                .get(fallback_pos)
                .map(|&i| self.entries[i].path.clone());
        }
        Ok(title)
    }
}

/// Compact `YYYY-MM-DD HH:MM` (UTC) from an RFC 3339 timestamp.
pub fn format_stamp(stamp: &str) -> String {
    let date = stamp.get(..10).unwrap_or(stamp);
    match stamp.get(11..16) {
        Some(time) if !time.is_empty() => format!("{date} {time}"),
        _ => date.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuxcriba_core::{fs_util, Project};

    fn fixture_entry(path: PathBuf, title: &str, missing: bool) -> RecentEntry {
        RecentEntry {
            path,
            title: title.into(),
            word_count: 120,
            modified: "2026-12-29T08:09:10+00:00".into(),
            opened: "2026-12-30T10:11:12+00:00".into(),
            missing,
        }
    }

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tuxcriba-library-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn format_stamp_compacts_rfc3339() {
        assert_eq!(
            format_stamp("2026-12-30T10:11:12.123456+00:00"),
            "2026-12-30 10:11"
        );
        assert_eq!(format_stamp("2026-12-30"), "2026-12-30");
    }

    #[test]
    fn open_filter_select_and_missing_badges() {
        let dir = temp_dir("filter");
        let recent_file = dir.join("recent.json");
        let a = dir.join("novel.tux");
        let b = dir.join("short-story.tux");
        fs_util::atomic_write(&a, b"x").unwrap();
        // b intentionally does not exist on disk -> missing.

        let mut recent = RecentFiles {
            entries: vec![
                fixture_entry(a.clone(), "Novel", false),
                fixture_entry(b.clone(), "Short Story", true),
            ],
        };
        // Mark missing flags from disk state.
        recent.refresh_missing();
        assert!(!recent.entries[0].missing);
        assert!(recent.entries[1].missing);
        recent.save(&recent_file).unwrap();

        let mut lib = LibraryUiState::new();
        lib.open_library(&recent_file);
        assert!(lib.open);
        assert_eq!(lib.entries.len(), 2);
        assert!(lib.entries[1].missing);
        assert_eq!(lib.selected_path.as_deref(), Some(a.as_path()));

        // Filter by title and by path, case-insensitive.
        lib.set_filter("STORY".into());
        assert_eq!(lib.visible_indices(), vec![1]);
        assert_eq!(lib.selected_entry_index(), Some(1));

        lib.set_filter("novel.tux".into());
        assert_eq!(lib.visible_indices(), vec![0]);
        assert_eq!(lib.selected_entry_index(), Some(0));

        lib.set_filter("no-match-xyz".into());
        assert!(lib.visible_indices().is_empty());
        assert_eq!(lib.selected_entry_index(), None);
        lib.move_selection(1);
        assert_eq!(lib.selected_path, None);

        lib.set_filter(String::new());
        assert_eq!(lib.visible_indices(), vec![0, 1]);
        lib.move_selection(1);
        assert_eq!(lib.selected_entry_index(), Some(1));
        lib.move_selection(5);
        assert_eq!(lib.selected_entry_index(), Some(1), "clamped at bottom");
        lib.move_selection(-10);
        assert_eq!(lib.selected_entry_index(), Some(0), "clamped at top");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remove_entry_forgets_in_json_only_and_never_deletes_files() {
        let dir = temp_dir("remove");
        let recent_file = dir.join("recent.json");
        let a = dir.join("keep-a.tux");
        let b = dir.join("remove-b.tux");
        fs_util::atomic_write(&a, b"a").unwrap();
        fs_util::atomic_write(&b, b"b").unwrap();

        let mut recent = RecentFiles::default();
        recent.record(&Project::new("Keep A"), &a, 50).unwrap();
        recent.record(&Project::new("Remove B"), &b, 50).unwrap();
        recent.save(&recent_file).unwrap();

        let mut lib = LibraryUiState::new();
        lib.open_library(&recent_file);
        assert_eq!(lib.entries.len(), 2);
        // Newest recorded is first: index 0 = Remove B.
        assert_eq!(lib.entries[0].title, "Remove B");

        // Out-of-range removal errors without touching disk list.
        assert!(lib.remove_entry_index(5, &recent_file).is_err());
        assert_eq!(RecentFiles::load(&recent_file).unwrap().entries.len(), 2);

        let removed_title = lib.remove_entry_index(0, &recent_file).unwrap();
        assert_eq!(removed_title, "Remove B");
        assert_eq!(lib.entries.len(), 1);
        assert_eq!(lib.selected_entry_index(), Some(0));
        assert_eq!(lib.entries[0].title, "Keep A");
        let on_disk = RecentFiles::load(&recent_file).unwrap();
        assert_eq!(on_disk.entries.len(), 1);
        assert_eq!(on_disk.entries[0].title, "Keep A");

        // Both manuscript files still exist on disk.
        assert!(a.exists());
        assert!(b.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
