//! Theme schema. Every section is optional when writing a theme file: omitted
//! values inherit from [`Theme::default()`], so a custom theme can be just a
//! few color overrides.

use std::path::Path;

use serde::{Deserialize, Serialize};

use tuxcriba_core::fs_util;

use crate::color::Color;

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid color {0:?}; expected #RGB, #RGBA, #RRGGBB or #RRGGBBAA")]
    InvalidColor(String),

    #[error("invalid TOML theme: {0}")]
    Parse(#[from] toml::de::Error),

    #[error("invalid theme: {0}")]
    Invalid(String),

    #[error(transparent)]
    Core(#[from] tuxcriba_core::Error),
}

pub type Result<T> = std::result::Result<T, ThemeError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub background: Color,
    pub surface: Color,
    pub editor_background: Color,
    pub text: Color,
    pub muted_text: Color,
    pub caret: Color,
    pub selection: Color,
    pub selection_text: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub border: Color,
    pub button: Color,
    pub button_hover: Color,
    pub danger: Color,
    pub warning: Color,
    pub status_bar: Color,
    pub status_text: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: Color::rgb(0x14, 0x16, 0x1a),
            surface: Color::rgb(0x1c, 0x1f, 0x26),
            editor_background: Color::rgb(0x14, 0x16, 0x1a),
            text: Color::rgb(0xe6, 0xe6, 0xe6),
            muted_text: Color::rgb(0x9a, 0xa0, 0xaa),
            caret: Color::rgb(0xe6, 0xa2, 0x3c),
            selection: Color::rgb(0x2f, 0x4b, 0x6e),
            selection_text: Color::rgb(0xff, 0xff, 0xff),
            accent: Color::rgb(0xd1, 0x9a, 0x66),
            accent_text: Color::rgb(0x14, 0x16, 0x1a),
            border: Color::rgb(0x2b, 0x30, 0x3a),
            button: Color::rgb(0x25, 0x2a, 0x33),
            button_hover: Color::rgb(0x30, 0x37, 0x44),
            danger: Color::rgb(0xc9, 0x5c, 0x5c),
            warning: Color::rgb(0xd1, 0xa6, 0x5c),
            status_bar: Color::rgb(0x1c, 0x1f, 0x26),
            status_text: Color::rgb(0x9a, 0xa0, 0xaa),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typography {
    /// Prose font family; generic names ("serif", "sans-serif", "monospace")
    /// work on every platform, and concrete families can be chosen in M5.
    pub font_family: String,
    pub ui_font_family: String,
    pub font_size: f32,
    pub ui_font_size: f32,
    pub line_height: f32,
    pub paragraph_spacing: f32,
    /// Literal characters inserted at the start of every new paragraph.
    /// TOML basic strings support escapes, e.g. `"\t"` or `"    "`.
    pub first_line_indent: String,
    /// Maximum width of the writing column in average character widths.
    pub text_width_chars: u16,
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            font_family: "serif".into(),
            ui_font_family: "sans-serif".into(),
            font_size: 18.0,
            ui_font_size: 14.0,
            line_height: 1.6,
            paragraph_spacing: 0.0,
            first_line_indent: "\t".into(),
            text_width_chars: 78,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub padding: f32,
    pub corner_radius: f32,
    pub show_status_bar: bool,
    pub focus_mode: bool,
    /// Opacity of non-active lines in focus mode, in `0.0..=1.0`.
    pub focus_dim: f32,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            padding: 16.0,
            corner_radius: 4.0,
            show_status_bar: true,
            focus_mode: false,
            focus_dim: 0.45,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub description: String,
    pub mode: ThemeMode,
    pub colors: Colors,
    pub typography: Typography,
    pub ui: UiSettings,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            description: String::new(),
            mode: ThemeMode::Dark,
            colors: Colors::default(),
            typography: Typography::default(),
            ui: UiSettings::default(),
        }
    }
}

impl Theme {
    pub fn from_toml(input: &str) -> Result<Self> {
        let theme: Self = toml::from_str(input)?;
        theme.validate()?;
        Ok(theme)
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|e| ThemeError::Invalid(e.to_string()))
    }

    /// Write a theme as a TOML file atomically.
    pub fn save_to(&self, dir: &Path) -> Result<std::path::PathBuf> {
        self.validate()?;
        let file_name = format!("{}.toml", sanitize_name(&self.name));
        let path = dir.join(file_name);
        let text = self.to_toml()?;
        fs_util::atomic_write(&path, text.as_bytes())?;
        Ok(path)
    }

    pub fn validate(&self) -> Result<()> {
        let t = &self.typography;
        let u = &self.ui;

        if self.name.trim().is_empty() || self.name.chars().count() > 64 {
            return Err(ThemeError::Invalid("name must be 1..=64 characters".into()));
        }
        check_range("typography.font_size", t.font_size, 8.0..=48.0)?;
        check_range("typography.ui_font_size", t.ui_font_size, 8.0..=32.0)?;
        check_range("typography.line_height", t.line_height, 0.8..=4.0)?;
        check_range(
            "typography.paragraph_spacing",
            t.paragraph_spacing,
            0.0..=64.0,
        )?;
        if t.font_family.trim().is_empty() || t.ui_font_family.trim().is_empty() {
            return Err(ThemeError::Invalid("font families cannot be empty".into()));
        }
        if !(30..=200).contains(&t.text_width_chars) {
            return Err(ThemeError::Invalid(
                "typography.text_width_chars must be in 30..=200".into(),
            ));
        }
        if t.first_line_indent.chars().count() > 16 || t.first_line_indent.contains(['\n', '\r']) {
            return Err(ThemeError::Invalid(
                "typography.first_line_indent must be <= 16 chars and contain no newlines".into(),
            ));
        }
        check_range("ui.padding", u.padding, 0.0..=64.0)?;
        check_range("ui.corner_radius", u.corner_radius, 0.0..=32.0)?;
        check_range("ui.focus_dim", u.focus_dim, 0.0..=1.0)?;
        Ok(())
    }
}

fn check_range(field: &str, value: f32, range: std::ops::RangeInclusive<f32>) -> Result<()> {
    if !value.is_finite() || !range.contains(&value) {
        return Err(ThemeError::Invalid(format!(
            "{field} must be in {:.1}..={:.1}",
            range.start(),
            range.end()
        )));
    }
    Ok(())
}

/// Turn a theme name into a safe, portable file stem.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "theme".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_theme_inherits_defaults() {
        let theme = Theme::from_toml(
            r##"
name = "My Paper"
mode = "light"

[colors]
background = "#faf8f3"
text = "#2b2b2b"
"##,
        )
        .unwrap();

        assert_eq!(theme.name, "My Paper");
        assert_eq!(theme.mode, ThemeMode::Light);
        assert_eq!(theme.colors.background, Color::rgb(0xfa, 0xf8, 0xf3));
        assert_eq!(theme.colors.text, Color::rgb(0x2b, 0x2b, 0x2b));
        assert_eq!(theme.colors.accent, Colors::default().accent);
        assert_eq!(theme.typography.first_line_indent, "\t");
    }

    #[test]
    fn round_trip_theme() {
        let theme = Theme::from_toml(
            r#"
name = "Roundtrip"
description = "A test theme"
[typography]
first_line_indent = "    "
font_size = 20
"#,
        )
        .unwrap();
        let encoded = theme.to_toml().unwrap();
        assert_eq!(Theme::from_toml(&encoded).unwrap(), theme);
    }

    #[test]
    fn validation_rejects_bad_values() {
        assert!(Theme::from_toml("name = \"Bad\"\n[colors]\ntext = \"nope\"\n").is_err());
        assert!(Theme::from_toml("name = \"\"\n").is_err());
        assert!(Theme::from_toml("name = \"Bad\"\n[typography]\nfont_size = 2\n").is_err());
        assert!(Theme::from_toml("name = \"Bad\"\n[typography]\nline_height = -1\n").is_err());
        assert!(Theme::from_toml("name = \"Bad\"\n[ui]\nfocus_dim = 2.0\n").is_err());
        assert!(
            Theme::from_toml("name = \"Bad\"\n[typography]\nfirst_line_indent = \"a\\nb\"\n")
                .is_err()
        );
    }
}
