//! Application-level settings stored in `config.toml`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{fs_util, Error, Result, WritingSettings};

pub const DEFAULT_THEME: &str = "Ink";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Name of the active theme (built-in or from the user's `themes/` folder).
    pub theme: String,
    /// Autosave interval in seconds while the document is dirty.
    pub autosave_seconds: u64,
    /// Number of paired backups to keep per project.
    pub backup_retention: usize,
    /// Strip first-line indent characters when writing the `.txt` twin.
    pub strip_indent_in_plain_text: bool,
    /// Maximum number of entries in the recent projects list.
    pub recent_files_limit: usize,
    /// Start the editor in focus / typewriter mode.
    pub focus_mode_by_default: bool,
    /// Global smart-typography rules (paragraph indent comes from the theme).
    #[serde(default)]
    pub writing: WritingSettings,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME.to_string(),
            autosave_seconds: 5,
            backup_retention: 20,
            strip_indent_in_plain_text: false,
            recent_files_limit: 50,
            focus_mode_by_default: false,
            writing: WritingSettings::default(),
        }
    }
}

impl AppConfig {
    /// Load `config.toml`, writing defaults on first run.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            let config = Self::default();
            config.save(path)?;
            return Ok(config);
        }

        let text = std::fs::read_to_string(path)?;
        let config: Self =
            toml::from_str(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
        config.validate()?;
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self)
            .map_err(|e| Error::Config(format!("could not serialize config: {e}")))?;
        fs_util::atomic_write(path, text.as_bytes())
    }

    pub fn validate(&self) -> Result<()> {
        if self.theme.trim().is_empty() {
            return Err(Error::Config("theme name cannot be empty".into()));
        }
        if self.autosave_seconds == 0 {
            return Err(Error::Config("autosave_seconds must be at least 1".into()));
        }
        if self.backup_retention == 0 {
            return Err(Error::Config("backup_retention must be at least 1".into()));
        }
        if self.recent_files_limit == 0 {
            return Err(Error::Config(
                "recent_files_limit must be at least 1".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_creates_defaults_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-config-{}", std::process::id()));
        let file = dir.join("config.toml");

        let defaults = AppConfig::load(&file).unwrap();
        assert_eq!(defaults, AppConfig::default());

        let mut edited = defaults;
        edited.theme = "Sepia".into();
        edited.autosave_seconds = 10;
        edited.strip_indent_in_plain_text = true;
        edited.save(&file).unwrap();

        assert_eq!(AppConfig::load(&file).unwrap(), edited);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let parsed: AppConfig = toml::from_str("theme = \"Paper\"\n").unwrap();
        assert_eq!(parsed.theme, "Paper");
        assert_eq!(parsed.autosave_seconds, 5);
    }

    #[test]
    fn invalid_values_are_rejected() {
        let parsed: AppConfig = toml::from_str("autosave_seconds = 0\n").unwrap();
        assert!(parsed.validate().is_err());
    }
}
