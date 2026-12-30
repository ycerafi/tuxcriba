//! Built-in themes and discovery of user-created TOML themes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use tuxcriba_core::config::DEFAULT_THEME;
use tuxcriba_core::fs_util;

use crate::theme::{sanitize_name, Theme, ThemeError, ThemeMode};

const BUILTINS: &[&str] = &[
    include_str!("../themes/high-contrast.toml"),
    include_str!("../themes/ink.toml"),
    include_str!("../themes/paper.toml"),
    include_str!("../themes/sepia.toml"),
    include_str!("../themes/solarized-dark.toml"),
    include_str!("../themes/solarized-light.toml"),
];

#[derive(Debug, Clone)]
pub struct ThemeRegistry {
    themes: BTreeMap<String, Theme>,
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

impl ThemeRegistry {
    /// Registry containing only the themes bundled with the application.
    pub fn builtin() -> Self {
        let mut themes = BTreeMap::new();
        for source in BUILTINS {
            let theme = Theme::from_toml(source).expect("bundled themes must be valid");
            themes.insert(theme.name.clone(), theme);
        }
        Self { themes }
    }

    /// Built-in themes plus valid `*.toml` files from `user_dir`.
    /// A user theme with the same name as a built-in overrides it.
    /// Invalid files are logged and skipped so one bad theme never blocks startup.
    pub fn with_user_dir(user_dir: &Path) -> Result<Self, ThemeError> {
        let mut registry = Self::builtin();
        if !user_dir.exists() {
            return Ok(registry);
        }

        for entry in fs::read_dir(user_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            match fs::read_to_string(&path).and_then(|text| {
                Theme::from_toml(&text).map_err(|e| std::io::Error::other(e.to_string()))
            }) {
                Ok(theme) => {
                    tracing::info!(path = %path.display(), name = %theme.name, "loaded user theme");
                    registry.themes.insert(theme.name.clone(), theme);
                }
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "skipping invalid theme");
                }
            }
        }
        Ok(registry)
    }

    pub fn get(&self, name: &str) -> Option<&Theme> {
        self.themes.get(name)
    }

    /// Resolve the configured theme, falling back to the built-in default.
    pub fn get_or_default(&self, name: &str) -> &Theme {
        self.get(name)
            .or_else(|| self.get(DEFAULT_THEME))
            .unwrap_or_else(|| {
                self.themes
                    .values()
                    .next()
                    .expect("built-ins are non-empty")
            })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.themes.keys().map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Theme> {
        self.themes.values()
    }

    pub fn len(&self) -> usize {
        self.themes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.themes.is_empty()
    }

    /// Write an editable copy of a theme into `user_dir` as a starting point
    /// for creating new themes.
    pub fn export(&self, name: &str, user_dir: &Path) -> Result<PathBuf, ThemeError> {
        let theme = self
            .get(name)
            .ok_or_else(|| ThemeError::Invalid(format!("unknown theme {name:?}")))?;
        fs::create_dir_all(user_dir)?;
        let path = user_dir.join(format!("{}.toml", sanitize_name(&theme.name)));
        if path.exists() {
            return Err(ThemeError::Invalid(format!(
                "{} already exists; edit it directly instead",
                path.display()
            )));
        }
        let text = theme.to_toml()?;
        fs_util::atomic_write(&path, text.as_bytes())?;
        Ok(path)
    }

    /// A theme suitable for native OS dialogs, derived from the active theme.
    pub fn is_dark(&self, name: &str) -> bool {
        matches!(self.get_or_default(name).mode, ThemeMode::Dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_themes_are_valid_and_include_defaults() {
        let registry = ThemeRegistry::builtin();
        assert!(registry.len() >= 6);
        assert!(registry.get("Ink").is_some());
        assert!(registry.get("Paper").is_some());
        assert!(registry.get("Sepia").is_some());
        assert!(registry.get("High Contrast").is_some());
        assert!(registry.get_or_default("Nonexistent").name == DEFAULT_THEME);
        assert!(registry.is_dark("Ink"));
        assert!(!registry.is_dark("Paper"));
    }

    #[test]
    fn user_dir_loads_overrides_and_skips_invalid_files() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-themes-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("custom.toml"),
            "name = \"Custom\"\n[colors]\nbackground = \"#112233\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("broken.toml"),
            "name = \"Broken\"\n[colors]\ntext = \"???\"\n",
        )
        .unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();
        fs::write(
            dir.join("ink-override.toml"),
            "name = \"Ink\"\n[colors]\nbackground = \"#010203\"\n",
        )
        .unwrap();

        let registry = ThemeRegistry::with_user_dir(&dir).unwrap();
        assert_eq!(
            registry
                .get("Custom")
                .unwrap()
                .colors
                .background
                .to_string(),
            "#112233"
        );
        assert_eq!(
            registry.get("Ink").unwrap().colors.background.to_string(),
            "#010203"
        );
        assert!(registry.get("Broken").is_none());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn export_creates_editable_copy() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-export-{}", std::process::id()));
        let registry = ThemeRegistry::builtin();
        let path = registry.export("Sepia", &dir).unwrap();
        assert_eq!(path, dir.join("Sepia.toml"));
        let exported = Theme::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(exported, *registry.get("Sepia").unwrap());
        assert!(registry.export("Sepia", &dir).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
