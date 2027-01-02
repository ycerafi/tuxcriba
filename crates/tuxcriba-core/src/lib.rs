//! Shared foundation for Tuxcriba: errors, platform paths, application config,
//! and atomic file writes.

pub mod binder;
pub mod config;
pub mod error;
pub mod fs_util;
pub mod model;
pub mod paths;
pub mod scrivening;
pub mod search;
pub mod typography;

pub use config::AppConfig;
pub use error::{Error, Result};
pub use model::{
    count_words, normalize_newlines, now_rfc3339, BinderNode, DocumentNode, FolderNode,
    PlainTextOptions, Project, ProjectSettings, TextSpan, FORMAT_VERSION,
};
pub use paths::Paths;
pub use scrivening::{
    diff_span, reconcile_edit, SceneSpan, Scrivening, ScriveningScope, SCRIVENING_SEPARATOR,
};
pub use search::{
    byte_offset_to_position, find_matches, position_to_byte_offset, search_project, snippet,
    SearchHit, TextPosition,
};
pub use typography::{
    indent_for_new_line, should_remove_indent_on_backspace, transform_typed, QuoteStyle,
    TypographyEdit, WritingSettings,
};
