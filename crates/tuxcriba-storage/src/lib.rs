//! Project persistence: `.tux` ZIP container + auto-written `.txt` twin,
//! journaled paired atomic saves, autosave, paired backups and crash recovery.

pub mod backup;
pub mod codec;
pub mod error;
pub mod journal;
pub mod recent;
pub mod store;

pub use backup::{BackupInfo, BackupManager, BackupMeta};
pub use codec::{
    export_plain_text, import_plain_text, load_project, read_manifest, repair_plain_text_twin,
    save_project, twin_path_for, verify_project, LoadReport, ManifestSummary, SaveSummary,
    TwinStatus, VerifyReport, PLAIN_TEXT_EXTENSION, PROJECT_EXTENSION,
};
pub use error::{Result, StorageError};
pub use journal::{Journal, JournalState};
pub use recent::{RecentEntry, RecentFiles};
pub use store::{
    detect_recovery_status, recover_project, AutosaveHandle, ProjectStore, RecoveryOutcome,
    RecoveryStatus, SaveRecord, SaveState,
};
