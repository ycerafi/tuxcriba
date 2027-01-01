//! Journaled paired saves, autosave scheduling and crash recovery.
//!
//! Save order is designed so the authoritative `.tux` is never lost:
//! 1. write `InProgress` journal beside the project
//! 2. atomically replace `.tux`, then `.txt` (see `codec::save_project`)
//! 3. create a backup pair and prune old backups
//! 4. write `Committed` journal, then remove the journal
//!
//! If the process dies at any point, `recover_project` uses the journal,
//! `.tux`, `.txt` twin and backup pairs to restore the newest consistent state.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Utc;
use tracing::warn;
use tuxcriba_core::{AppConfig, Paths, Project};

use crate::backup::{find_project_id_by_stem, BackupInfo, BackupManager};
use crate::codec::{
    import_plain_text, load_project, read_manifest, repair_plain_text_twin, save_project,
    sha256_hex, twin_path_for, TwinStatus,
};
use crate::error::{Result, StorageError};
use crate::journal::{
    cleanup_stale_temps, clear_journal, commit_journal, find_stale_temps, journal_path_for,
    new_journal, read_journal, write_journal, JournalState,
};

const STALE_TEMP_AGE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct SaveRecord {
    pub tux_path: PathBuf,
    pub txt_path: PathBuf,
    pub backup_id: String,
    pub word_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    Healthy,
    /// `.tux` was valid; the `.txt` twin was refreshed and/or an interrupted journal cleared.
    RecoveredFromTux {
        twin_repaired: bool,
        interrupted_save: bool,
    },
    /// `.tux` was corrupt and the newest intact backup pair was restored.
    RestoredFromBackup {
        backup_id: String,
    },
    /// Both `.tux` and backups were unavailable; the `.txt` twin was imported.
    RebuiltFromPlainText {
        txt_path: PathBuf,
    },
}

#[derive(Debug, Clone)]
pub struct RecoveryStatus {
    pub journal: Option<JournalState>,
    pub journal_corrupt: bool,
    pub tux_valid: bool,
    pub twin_status: Option<TwinStatus>,
    pub stale_temp_files: usize,
    pub valid_backups: usize,
}

pub struct ProjectStore {
    tux_path: PathBuf,
    paths: Paths,
    config: AppConfig,
}

impl ProjectStore {
    pub fn new(tux_path: impl Into<PathBuf>, paths: Paths, config: AppConfig) -> Self {
        Self {
            tux_path: tux_path.into(),
            paths,
            config,
        }
    }

    pub fn tux_path(&self) -> &Path {
        &self.tux_path
    }

    /// Save the project, maintain its plain-text twin, and create a backup pair.
    pub fn save(&self, project: &Project, reason: &str) -> Result<SaveRecord> {
        project.validate()?;
        let txt_path = twin_path_for(&self.tux_path);
        let plain_text = project.compile_plain_text(&project.settings.plain_text);
        let mut journal = new_journal(&self.tux_path, &txt_path, sha256_hex(plain_text.as_bytes()));
        let journal_path = journal_path_for(&self.tux_path);
        write_journal(&journal_path, &journal)?;

        let result = (|| -> Result<SaveRecord> {
            let summary = save_project(project, &self.tux_path)?;
            let manager = BackupManager::new(&self.paths, self.config.backup_retention);
            let backup = manager.create(project, &self.tux_path, reason)?;
            commit_journal(&mut journal, backup.id.clone());
            write_journal(&journal_path, &journal)?;
            Ok(SaveRecord {
                tux_path: summary.tux_path,
                txt_path: summary.txt_path,
                backup_id: backup.id,
                word_count: summary.word_count,
            })
        })();

        if result.is_ok() {
            clear_journal(&journal_path)?;
        }
        result
    }

    pub fn backups(&self) -> Result<Vec<BackupInfo>> {
        let project_id = read_manifest(&self.tux_path)
            .ok()
            .map(|m| m.id)
            .or_else(|| {
                self.tux_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|stem| find_project_id_by_stem(&self.paths, stem))
            })
            .ok_or_else(|| {
                StorageError::Recovery(format!(
                    "cannot identify project for {}",
                    self.tux_path.display()
                ))
            })?;
        BackupManager::new(&self.paths, self.config.backup_retention).list(&project_id)
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }
}

/// Inspect crash-recovery state without modifying anything.
pub fn detect_recovery_status(tux_path: &Path, paths: &Paths) -> Result<RecoveryStatus> {
    let journal_path = journal_path_for(tux_path);
    let (journal, journal_corrupt) = match read_journal(&journal_path) {
        Ok(j) => (j.map(|j| j.state), false),
        Err(_) => (None, true),
    };
    let (tux_valid, twin_status) = match load_project(tux_path) {
        Ok((_, report)) => (true, Some(report.twin_status)),
        Err(_) => (false, None),
    };
    let parent = tux_path.parent().unwrap_or_else(|| Path::new("."));
    let stale_temp_files = find_stale_temps(parent, STALE_TEMP_AGE)?.len();

    let project_id = read_manifest(tux_path).ok().map(|m| m.id).or_else(|| {
        tux_path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|stem| find_project_id_by_stem(paths, stem))
    });
    let valid_backups = match project_id {
        Some(id) => BackupManager::new(paths, 20)
            .list(&id)?
            .into_iter()
            .filter(|b| b.intact)
            .count(),
        None => 0,
    };

    Ok(RecoveryStatus {
        journal,
        journal_corrupt,
        tux_valid,
        twin_status,
        stale_temp_files,
        valid_backups,
    })
}

/// Safely recover a project, preferring authoritative `.tux`, then the newest
/// intact backup pair, then the plain-text twin. A corrupt `.tux` is always
/// quarantined before replacement.
pub fn recover_project(
    tux_path: &Path,
    paths: &Paths,
    config: &AppConfig,
) -> Result<RecoveryOutcome> {
    let journal_path = journal_path_for(tux_path);
    let journal = read_journal(&journal_path).unwrap_or(None);
    let interrupted = journal
        .as_ref()
        .is_some_and(|j| j.state == JournalState::InProgress);

    match load_project(tux_path) {
        Ok((_, report)) => {
            let twin_repaired = report.twin_status != TwinStatus::Match;
            if twin_repaired {
                repair_plain_text_twin(tux_path)?;
            }
            clear_journal(&journal_path)?;
            cleanup_stale_temps(
                tux_path.parent().unwrap_or_else(|| Path::new(".")),
                STALE_TEMP_AGE,
            )?;
            Ok(if twin_repaired || interrupted {
                RecoveryOutcome::RecoveredFromTux {
                    twin_repaired,
                    interrupted_save: interrupted,
                }
            } else {
                RecoveryOutcome::Healthy
            })
        }
        Err(load_err) => {
            warn!(path = %tux_path.display(), error = %load_err, "recovering corrupt .tux");
            quarantine_corrupt(tux_path, paths);

            let stem = tux_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "project".into());
            let project_id = read_manifest(tux_path)
                .ok()
                .map(|m| m.id)
                .or_else(|| find_project_id_by_stem(paths, &stem));

            let manager = BackupManager::new(paths, config.backup_retention);
            if let Some(backup) = project_id
                .as_deref()
                .and_then(|id| manager.newest_valid(id).ok().flatten())
            {
                manager.restore(&backup, tux_path)?;
                clear_journal(&journal_path)?;
                cleanup_stale_temps(
                    tux_path.parent().unwrap_or_else(|| Path::new(".")),
                    STALE_TEMP_AGE,
                )?;
                return Ok(RecoveryOutcome::RestoredFromBackup {
                    backup_id: backup.meta.id,
                });
            }

            let txt_path = twin_path_for(tux_path);
            if txt_path.is_file() {
                let manifest = read_manifest(tux_path).ok();
                let mut project = import_plain_text(&txt_path)?;
                if let Some(m) = manifest {
                    project.title = m.title;
                    project.settings = m.settings;
                }
                save_project(&project, tux_path)?;
                let store = ProjectStore::new(tux_path, paths.clone(), config.clone());
                let _ = store.save(&project, "recovery");
                clear_journal(&journal_path)?;
                cleanup_stale_temps(
                    tux_path.parent().unwrap_or_else(|| Path::new(".")),
                    STALE_TEMP_AGE,
                )?;
                return Ok(RecoveryOutcome::RebuiltFromPlainText { txt_path });
            }

            Err(StorageError::Recovery(format!(
                "no valid .tux, backup pair or plain-text twin for {}",
                tux_path.display()
            )))
        }
    }
}

fn quarantine_corrupt(tux_path: &Path, paths: &Paths) {
    if let Ok(bytes) = std::fs::read(tux_path) {
        let stem = tux_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let name = format!(
            "{stem}.corrupt-{}.tux",
            Utc::now().format("%Y%m%dT%H%M%S%.3fZ")
        );
        let dest = paths.backups_dir().join("quarantine").join(name);
        if let Err(e) = tuxcriba_core::fs_util::atomic_write(&dest, &bytes) {
            warn!(path = %dest.display(), error = %e, "could not quarantine corrupt .tux");
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveState {
    Clean,
    Dirty,
    Saving,
    Saved(String),
    Error(String),
}

enum AutosaveCommand {
    Dirty,
    SaveNow,
    Shutdown,
}

/// Background autosave controller. Only writes when dirty, debouncing edits
/// until `config.autosave_seconds` have elapsed since the first change.
pub struct AutosaveHandle {
    tx: mpsc::Sender<AutosaveCommand>,
    state: Arc<Mutex<SaveState>>,
    thread: Option<JoinHandle<()>>,
}

impl AutosaveHandle {
    pub fn spawn(store: ProjectStore, project: Arc<Mutex<Project>>, config: AppConfig) -> Self {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(SaveState::Clean));
        let worker_state = Arc::clone(&state);
        let thread = thread::spawn(move || {
            autosave_worker(store, project, config, rx, worker_state);
        });
        Self {
            tx,
            state,
            thread: Some(thread),
        }
    }

    pub fn mark_dirty(&self) {
        let _ = self.tx.send(AutosaveCommand::Dirty);
    }

    pub fn save_now(&self) {
        let _ = self.tx.send(AutosaveCommand::SaveNow);
    }

    pub fn state(&self) -> SaveState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Flush any pending edits and stop the background thread.
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(AutosaveCommand::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AutosaveHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn set_state(state: &Arc<Mutex<SaveState>>, next: SaveState) {
    *state.lock().unwrap_or_else(|e| e.into_inner()) = next;
}

fn autosave_worker(
    store: ProjectStore,
    project: Arc<Mutex<Project>>,
    config: AppConfig,
    rx: mpsc::Receiver<AutosaveCommand>,
    state: Arc<Mutex<SaveState>>,
) {
    let interval = Duration::from_secs(config.autosave_seconds.max(1));
    let tick = Duration::from_millis(200).min(interval);
    let mut first_dirty: Option<Instant> = None;

    loop {
        let command = if first_dirty.is_some_and(|t| t.elapsed() >= interval) {
            match rx.try_recv() {
                Ok(cmd) => cmd,
                Err(mpsc::TryRecvError::Empty) => AutosaveCommand::SaveNow,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        } else {
            match rx.recv_timeout(tick) {
                Ok(cmd) => cmd,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };

        match command {
            AutosaveCommand::Dirty => {
                if first_dirty.is_none() {
                    first_dirty = Some(Instant::now());
                }
                set_state(&state, SaveState::Dirty);
            }
            AutosaveCommand::SaveNow => {
                do_save(&store, &project, &state, "autosave");
                first_dirty = None;
            }
            AutosaveCommand::Shutdown => {
                if first_dirty.is_some() {
                    do_save(&store, &project, &state, "autosave");
                }
                break;
            }
        }
    }
}

fn do_save(
    store: &ProjectStore,
    project: &Arc<Mutex<Project>>,
    state: &Arc<Mutex<SaveState>>,
    reason: &str,
) {
    set_state(state, SaveState::Saving);
    let guarded = project.lock().unwrap_or_else(|e| e.into_inner());
    match store.save(&guarded, reason) {
        Ok(record) => set_state(state, SaveState::Saved(record.backup_id)),
        Err(e) => set_state(state, SaveState::Error(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup(label: &str) -> (PathBuf, Paths, AppConfig, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("tuxcriba-store-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::custom(&root);
        paths.ensure_dirs().unwrap();
        let config = AppConfig::default();
        let tux = root.join("novel.tux");
        (root, paths, config, tux)
    }

    #[test]
    fn journaled_save_produces_backup_and_clears_journal() {
        let (root, paths, config, tux) = setup("save");
        let project = Project::new("Novel");
        let store = ProjectStore::new(&tux, paths.clone(), config);
        let record = store.save(&project, "manual").unwrap();

        assert!(tux.is_file());
        assert_eq!(record.txt_path, twin_path_for(&tux));
        assert!(!journal_path_for(&tux).exists());
        assert_eq!(store.backups().unwrap().len(), 1);
        assert!(record.backup_id.starts_with("20"));

        let status = detect_recovery_status(&tux, &paths).unwrap();
        assert!(status.tux_valid);
        assert_eq!(status.twin_status, Some(TwinStatus::Match));
        assert_eq!(status.journal, None);
        assert_eq!(status.valid_backups, 1);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recovers_interrupted_save_from_healthy_tux_and_repairs_twin() {
        let (root, paths, config, tux) = setup("interrupted");
        let project = Project::new("Novel");
        ProjectStore::new(&tux, paths.clone(), config.clone())
            .save(&project, "manual")
            .unwrap();

        fs::write(twin_path_for(&tux), "stale twin\n").unwrap();
        let journal = new_journal(&tux, &twin_path_for(&tux), "abc".into());
        write_journal(&journal_path_for(&tux), &journal).unwrap();

        let status = detect_recovery_status(&tux, &paths).unwrap();
        assert_eq!(status.journal, Some(JournalState::InProgress));
        assert_eq!(status.twin_status, Some(TwinStatus::Stale));

        let outcome = recover_project(&tux, &paths, &config).unwrap();
        assert_eq!(
            outcome,
            RecoveryOutcome::RecoveredFromTux {
                twin_repaired: true,
                interrupted_save: true,
            }
        );
        assert!(!journal_path_for(&tux).exists());
        assert_eq!(
            detect_recovery_status(&tux, &paths).unwrap().twin_status,
            Some(TwinStatus::Match)
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn restores_newest_valid_backup_when_tux_is_corrupt() {
        let (root, paths, config, tux) = setup("restore");
        let mut project = Project::new("Novel");
        project.binder[0].title_mut().push_str(" (saved)");
        let store = ProjectStore::new(&tux, paths.clone(), config.clone());
        let first = store.save(&project, "manual").unwrap();

        project.binder[0].title_mut().push_str(" + later");
        let second = store.save(&project, "autosave").unwrap();

        fs::write(&tux, b"not a zip archive").unwrap();
        fs::write(twin_path_for(&tux), "not the twin").unwrap();

        let outcome = recover_project(&tux, &paths, &config).unwrap();
        assert_eq!(
            outcome,
            RecoveryOutcome::RestoredFromBackup {
                backup_id: second.backup_id.clone()
            }
        );
        let (loaded, report) = load_project(&tux).unwrap();
        assert_eq!(loaded.binder[0].title(), "Chapter 1 (saved) + later");
        assert_eq!(report.twin_status, TwinStatus::Match);
        assert!(
            paths
                .backups_dir()
                .join("quarantine")
                .read_dir()
                .unwrap()
                .count()
                >= 1
        );
        assert_ne!(first.backup_id, second.backup_id);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rebuilds_from_plain_text_when_no_backups_exist() {
        let (root, paths, config, tux) = setup("rebuild");
        let project = Project::new("Novel");
        crate::save_project(&project, &tux).unwrap();
        // Remove all backups, then corrupt .tux but keep its twin.
        if let Ok(entries) = fs::read_dir(paths.backups_dir().join(&project.id)) {
            for entry in entries {
                fs::remove_dir_all(entry.unwrap().path()).unwrap();
            }
        }
        fs::write(twin_path_for(&tux), "Only the twin survived.\n").unwrap();
        fs::write(&tux, "corrupt").unwrap();

        let outcome = recover_project(&tux, &paths, &config).unwrap();
        assert_eq!(
            outcome,
            RecoveryOutcome::RebuiltFromPlainText {
                txt_path: twin_path_for(&tux)
            }
        );
        let (loaded, report) = load_project(&tux).unwrap();
        assert_eq!(
            loaded.documents().next().unwrap().body,
            "Only the twin survived.\n"
        );
        assert_eq!(report.twin_status, TwinStatus::Match);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn autosave_writes_when_dirty() {
        let (root, paths, mut config, tux) = setup("autosave");
        config.autosave_seconds = 1;
        let project = Project::new("Novel");
        let store = ProjectStore::new(&tux, paths.clone(), config.clone());
        store.save(&project, "manual").unwrap();

        let shared = Arc::new(Mutex::new(project));
        let mut handle = AutosaveHandle::spawn(store, Arc::clone(&shared), config);
        {
            let mut p = shared.lock().unwrap();
            let id = p.binder[0].id().to_string();
            p.document_mut(&id).unwrap().body = "New words here".into();
        }
        handle.mark_dirty();

        let deadline = Instant::now() + Duration::from_secs(5);
        while !matches!(handle.state(), SaveState::Saved(_)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            matches!(handle.state(), SaveState::Saved(_)),
            "state: {:?}",
            handle.state()
        );
        let (loaded, _) = load_project(&tux).unwrap();
        assert_eq!(loaded.documents().next().unwrap().body, "New words here");
        handle.shutdown();

        fs::remove_dir_all(&root).unwrap();
    }
}
