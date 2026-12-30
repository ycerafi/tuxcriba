//! Platform-specific locations for Tuxcriba's configuration and user data.
//!
//! Everything lives under one application directory so users can easily find
//! their themes, custom fonts and backups, or move their setup to another machine:
//! - Windows: `%APPDATA%\tuxcriba`
//! - Linux:   `$XDG_CONFIG_HOME/tuxcriba` (usually `~/.config/tuxcriba`)
//! - macOS:   `~/Library/Application Support/tuxcriba`
//!
//! Set `TUXCRIBA_CONFIG_DIR` to override the root (useful for portable installs
//! and isolated tests).

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Environment variable that overrides the application root directory.
pub const ENV_OVERRIDE: &str = "TUXCRIBA_CONFIG_DIR";
const APP_DIR_NAME: &str = "tuxcriba";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
    cache_root: PathBuf,
}

impl Paths {
    /// Resolve paths for the current platform, honouring [`ENV_OVERRIDE`].
    pub fn discover() -> Result<Self> {
        if let Some(override_dir) = std::env::var_os(ENV_OVERRIDE) {
            if !override_dir.is_empty() {
                let root = PathBuf::from(override_dir);
                return Ok(Self {
                    cache_root: root.join("cache"),
                    root,
                });
            }
        }

        let root = dirs::config_dir()
            .ok_or_else(|| Error::Config("could not determine the user config directory".into()))?
            .join(APP_DIR_NAME);
        let cache_root = dirs::cache_dir()
            .unwrap_or_else(|| root.clone())
            .join(APP_DIR_NAME);

        Ok(Self { root, cache_root })
    }

    /// Use an explicit root directory (for tests or portable mode).
    pub fn custom(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            cache_root: root.join("cache"),
            root,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn recent_file(&self) -> PathBuf {
        self.root.join("recent.json")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.root.join("themes")
    }

    pub fn fonts_dir(&self) -> PathBuf {
        self.root.join("fonts")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.cache_root.clone()
    }

    /// Create all managed directories if they do not exist yet.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            self.root(),
            &self.themes_dir(),
            &self.fonts_dir(),
            &self.backups_dir(),
            &self.cache_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_paths_are_under_root() {
        let root = std::env::temp_dir().join("tuxcriba-paths-test");
        let paths = Paths::custom(&root);

        assert_eq!(paths.config_file(), root.join("config.toml"));
        assert_eq!(paths.recent_file(), root.join("recent.json"));
        assert_eq!(paths.themes_dir(), root.join("themes"));
        assert_eq!(paths.fonts_dir(), root.join("fonts"));
        assert_eq!(paths.backups_dir(), root.join("backups"));
        assert_eq!(paths.cache_dir(), root.join("cache"));
    }

    #[test]
    fn ensure_dirs_creates_all_directories() {
        let root = std::env::temp_dir().join(format!("tuxcriba-dirs-test-{}", std::process::id()));
        let paths = Paths::custom(&root);
        paths.ensure_dirs().unwrap();

        for dir in [
            paths.root(),
            &paths.themes_dir(),
            &paths.fonts_dir(),
            &paths.backups_dir(),
            &paths.cache_dir(),
        ] {
            assert!(dir.is_dir(), "missing {}", dir.display());
        }

        std::fs::remove_dir_all(&root).unwrap();
    }
}
