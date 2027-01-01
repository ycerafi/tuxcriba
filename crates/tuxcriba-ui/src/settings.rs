//! In-app settings & theme-editor state and persistence helpers (M5).
//!
//! `SettingsUiState` owns the editable draft buffers so every control is
//! unit-testable without running an `iced` event loop. Edits mutate `draft`
//! and immediately mirror it onto `State::theme` for live preview; Theme footer
//! actions are New (new unsaved draft), Save (to `theme_file_path` or Save As)
//! and Revert (reload from saved `.toml` or registry). Bundled built-in TOML
//! files are never written.

use std::path::{Path, PathBuf};

use tuxcriba_core::config::DEFAULT_THEME;
use tuxcriba_core::{fs_util, AppConfig, Paths, QuoteStyle};
use tuxcriba_theme::theme::sanitize_name;
use tuxcriba_theme::{Color, Colors, Theme, ThemeRegistry};

use crate::fonts;

pub const THEME_NAME_INPUT_ID: &str = "settings-theme-name";
pub const FONT_FILTER_INPUT_ID: &str = "settings-font-filter";
pub const FONT_FAMILY_INPUT_ID: &str = "settings-font-family";
pub const FONT_SIZE_INPUT_ID: &str = "settings-font-size";
pub const FIRST_LINE_INDENT_INPUT_ID: &str = "settings-first-line-indent";
pub const TAB_SIZE_INPUT_ID: &str = "settings-tab-size";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Theme,
    Fonts,
    General,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeSubTab {
    Colors,
    Layout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorKey {
    Background,
    Surface,
    EditorBackground,
    Text,
    MutedText,
    Caret,
    Selection,
    SelectionText,
    Accent,
    AccentText,
    Border,
    Button,
    ButtonHover,
    Danger,
    Warning,
    StatusBar,
    StatusText,
}

impl ColorKey {
    pub const ALL: [ColorKey; 17] = [
        ColorKey::Background,
        ColorKey::Surface,
        ColorKey::EditorBackground,
        ColorKey::Text,
        ColorKey::MutedText,
        ColorKey::Caret,
        ColorKey::Selection,
        ColorKey::SelectionText,
        ColorKey::Accent,
        ColorKey::AccentText,
        ColorKey::Border,
        ColorKey::Button,
        ColorKey::ButtonHover,
        ColorKey::Danger,
        ColorKey::Warning,
        ColorKey::StatusBar,
        ColorKey::StatusText,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            ColorKey::Background => "Window background",
            ColorKey::Surface => "Panel surface",
            ColorKey::EditorBackground => "Editor background",
            ColorKey::Text => "Text",
            ColorKey::MutedText => "Muted text",
            ColorKey::Caret => "Caret (stored in TOML)",
            ColorKey::Selection => "Selection",
            ColorKey::SelectionText => "Selection text",
            ColorKey::Accent => "Accent",
            ColorKey::AccentText => "Accent text",
            ColorKey::Border => "Border",
            ColorKey::Button => "Button",
            ColorKey::ButtonHover => "Button hover",
            ColorKey::Danger => "Danger",
            ColorKey::Warning => "Warning",
            ColorKey::StatusBar => "Status bar",
            ColorKey::StatusText => "Status text",
        }
    }

    pub fn widget_id(self) -> &'static str {
        match self {
            ColorKey::Background => "settings-color-background",
            ColorKey::Surface => "settings-color-surface",
            ColorKey::EditorBackground => "settings-color-editor-background",
            ColorKey::Text => "settings-color-text",
            ColorKey::MutedText => "settings-color-muted-text",
            ColorKey::Caret => "settings-color-caret",
            ColorKey::Selection => "settings-color-selection",
            ColorKey::SelectionText => "settings-color-selection-text",
            ColorKey::Accent => "settings-color-accent",
            ColorKey::AccentText => "settings-color-accent-text",
            ColorKey::Border => "settings-color-border",
            ColorKey::Button => "settings-color-button",
            ColorKey::ButtonHover => "settings-color-button-hover",
            ColorKey::Danger => "settings-color-danger",
            ColorKey::Warning => "settings-color-warning",
            ColorKey::StatusBar => "settings-color-status-bar",
            ColorKey::StatusText => "settings-color-status-text",
        }
    }

    pub fn get(self, colors: &Colors) -> Color {
        match self {
            ColorKey::Background => colors.background,
            ColorKey::Surface => colors.surface,
            ColorKey::EditorBackground => colors.editor_background,
            ColorKey::Text => colors.text,
            ColorKey::MutedText => colors.muted_text,
            ColorKey::Caret => colors.caret,
            ColorKey::Selection => colors.selection,
            ColorKey::SelectionText => colors.selection_text,
            ColorKey::Accent => colors.accent,
            ColorKey::AccentText => colors.accent_text,
            ColorKey::Border => colors.border,
            ColorKey::Button => colors.button,
            ColorKey::ButtonHover => colors.button_hover,
            ColorKey::Danger => colors.danger,
            ColorKey::Warning => colors.warning,
            ColorKey::StatusBar => colors.status_bar,
            ColorKey::StatusText => colors.status_text,
        }
    }

    pub fn set(self, colors: &mut Colors, value: Color) {
        match self {
            ColorKey::Background => colors.background = value,
            ColorKey::Surface => colors.surface = value,
            ColorKey::EditorBackground => colors.editor_background = value,
            ColorKey::Text => colors.text = value,
            ColorKey::MutedText => colors.muted_text = value,
            ColorKey::Caret => colors.caret = value,
            ColorKey::Selection => colors.selection = value,
            ColorKey::SelectionText => colors.selection_text = value,
            ColorKey::Accent => colors.accent = value,
            ColorKey::AccentText => colors.accent_text = value,
            ColorKey::Border => colors.border = value,
            ColorKey::Button => colors.button = value,
            ColorKey::ButtonHover => colors.button_hover = value,
            ColorKey::Danger => colors.danger = value,
            ColorKey::Warning => colors.warning = value,
            ColorKey::StatusBar => colors.status_bar = value,
            ColorKey::StatusText => colors.status_text = value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeSlider {
    FontSize,
    UiFontSize,
    LineHeight,
    ParagraphSpacing,
    TextWidthChars,
    Padding,
    CornerRadius,
    FocusDim,
}

impl ThemeSlider {
    pub fn label(self) -> &'static str {
        match self {
            ThemeSlider::FontSize => "Prose font size (pt)",
            ThemeSlider::UiFontSize => "Interface font size (pt)",
            ThemeSlider::LineHeight => "Line height",
            ThemeSlider::ParagraphSpacing => "Paragraph spacing (stored in theme)",
            ThemeSlider::TextWidthChars => "Writing column width (characters)",
            ThemeSlider::Padding => "Window padding",
            ThemeSlider::CornerRadius => "Corner radius",
            ThemeSlider::FocusDim => "Focus mode non-active line opacity",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            ThemeSlider::FontSize => (8.0, 48.0),
            ThemeSlider::UiFontSize => (8.0, 32.0),
            ThemeSlider::LineHeight => (0.8, 4.0),
            ThemeSlider::ParagraphSpacing => (0.0, 64.0),
            ThemeSlider::TextWidthChars => (30.0, 200.0),
            ThemeSlider::Padding => (0.0, 64.0),
            ThemeSlider::CornerRadius => (0.0, 32.0),
            ThemeSlider::FocusDim => (0.0, 1.0),
        }
    }

    pub fn step(self) -> f32 {
        match self {
            ThemeSlider::LineHeight | ThemeSlider::FocusDim => 0.05,
            _ => 1.0,
        }
    }

    pub fn value(self, draft: &Theme) -> f32 {
        let t = &draft.typography;
        match self {
            ThemeSlider::FontSize => t.font_size,
            ThemeSlider::UiFontSize => t.ui_font_size,
            ThemeSlider::LineHeight => t.line_height,
            ThemeSlider::ParagraphSpacing => t.paragraph_spacing,
            ThemeSlider::TextWidthChars => f32::from(t.text_width_chars),
            ThemeSlider::Padding => draft.ui.padding,
            ThemeSlider::CornerRadius => draft.ui.corner_radius,
            ThemeSlider::FocusDim => draft.ui.focus_dim,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentPreset {
    Tab,
    TwoSpaces,
    FourSpaces,
    None,
}

impl IndentPreset {
    pub const ALL: [IndentPreset; 4] = [
        IndentPreset::Tab,
        IndentPreset::TwoSpaces,
        IndentPreset::FourSpaces,
        IndentPreset::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            IndentPreset::Tab => "Tab",
            IndentPreset::TwoSpaces => "2 spaces",
            IndentPreset::FourSpaces => "4 spaces",
            IndentPreset::None => "None",
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            IndentPreset::Tab => "\t",
            IndentPreset::TwoSpaces => "  ",
            IndentPreset::FourSpaces => "    ",
            IndentPreset::None => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritingToggle {
    Quotes,
    Dashes,
    Ellipsis,
    Guillemets,
    Symbols,
}

/// Live preview accepts 6- or 8-digit hex (with optional `#`) so partially typed
/// colors never flash a wrong shade mid-edit.
pub fn parse_hex_live(input: &str) -> Option<Color> {
    let trimmed = input.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if matches!(digits.len(), 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        trimmed.parse::<Color>().ok()
    } else {
        None
    }
}

/// Submit accepts `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA` (with or without `#`).
pub fn parse_hex_any(input: &str) -> Option<Color> {
    let trimmed = input.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if matches!(digits.len(), 3 | 4 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        trimmed.parse::<Color>().ok()
    } else {
        None
    }
}

pub fn indent_to_buffer(indent: &str) -> String {
    let mut out = String::with_capacity(indent.len());
    for c in indent.chars() {
        match c {
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            other => out.push(other),
        }
    }
    out
}

/// Convert the single-line buffer (`\t` for tab, spaces literal) into the
/// literal indent string stored in `first_line_indent`.
pub fn buffer_to_indent(buffer: &str) -> Option<String> {
    if buffer.contains(['\n', '\r']) {
        return None;
    }
    let mut out = String::new();
    let mut chars = buffer.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                't' => out.push('\t'),
                's' => out.push(' '),
                '\\' => out.push('\\'),
                _ => return None,
            },
            ' ' => out.push(' '),
            _ => return None,
        }
    }
    if out.chars().count() > 16 {
        return None;
    }
    Some(out)
}

pub fn format_font_size(value: f32) -> String {
    if (value - value.round()).abs() < 1e-4 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// Find a non-colliding `"{base} Copy"` name that is neither registered nor on
/// disk in `themes_dir`.
pub fn unique_copy_name(base: &str, registry: &ThemeRegistry, themes_dir: &Path) -> String {
    let trimmed: String = base.trim().chars().take(48).collect();
    let base = if trimmed.is_empty() {
        "Theme"
    } else {
        trimmed.as_str()
    };
    for n in 1usize.. {
        let candidate = if n == 1 {
            format!("{base} Copy")
        } else {
            format!("{base} Copy {n}")
        };
        let on_disk = themes_dir
            .join(format!("{}.toml", sanitize_name(&candidate)))
            .exists();
        if registry.get(&candidate).is_none() && !on_disk {
            return candidate;
        }
    }
    unreachable!("copy name search is unbounded")
}

fn user_theme_file_for(name: &str, themes_dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(themes_dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    files.sort();
    let preferred = format!("{}.toml", sanitize_name(name));
    let mut matches: Vec<PathBuf> = files
        .into_iter()
        .filter(|path| {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|text| Theme::from_toml(&text).ok())
                .map(|theme| theme.name == name)
                .unwrap_or(false)
        })
        .collect();
    if matches.is_empty() {
        return None;
    }
    let preferred_idx = matches
        .iter()
        .position(|p| p.file_name().and_then(|n| n.to_str()) == Some(preferred.as_str()));
    if let Some(idx) = preferred_idx {
        return Some(matches.remove(idx));
    }
    matches.into_iter().next()
}

#[derive(Debug, Clone)]
pub struct SettingsUiState {
    pub open: bool,
    pub tab: SettingsTab,
    pub theme_sub_tab: ThemeSubTab,
    pub registry: ThemeRegistry,
    pub draft: Theme,
    pub active_theme_name: String,
    /// Path of the `.toml` file backing `draft`, or `None` for a never-saved
    /// draft or a pure built-in theme. `None` makes Save open a Save As dialog.
    pub theme_file_path: Option<PathBuf>,
    pub hex_buffers: [String; 17],
    pub name_buffer: String,
    pub font_size_buffer: String,
    pub indent_buffer: String,
    pub font_filter: String,
    pub prose_family_buffer: String,
    pub font_catalog: Vec<String>,
    pub tab_width_buffer: String,
    pub config_hint: Option<String>,
    pub status: Option<String>,
}

impl SettingsUiState {
    pub fn new(theme: &Theme, config: &AppConfig, paths: &Paths) -> Self {
        let registry = ThemeRegistry::with_user_dir(&paths.themes_dir())
            .unwrap_or_else(|_| ThemeRegistry::builtin());
        let mut state = Self {
            open: false,
            tab: SettingsTab::Theme,
            theme_sub_tab: ThemeSubTab::Colors,
            registry,
            draft: theme.clone(),
            active_theme_name: theme.name.clone(),
            theme_file_path: user_theme_file_for(&theme.name, &paths.themes_dir()),
            hex_buffers: Default::default(),
            name_buffer: String::new(),
            font_size_buffer: String::new(),
            indent_buffer: String::new(),
            font_filter: String::new(),
            prose_family_buffer: String::new(),
            font_catalog: Vec::new(),
            tab_width_buffer: String::new(),
            config_hint: None,
            status: None,
        };
        state.sync_theme_buffers();
        state.sync_config_buffers(config);
        state
    }

    pub fn open_settings(&mut self, theme: &Theme, config: &AppConfig, paths: &Paths) {
        self.registry = ThemeRegistry::with_user_dir(&paths.themes_dir())
            .unwrap_or_else(|_| ThemeRegistry::builtin());
        self.draft = theme.clone();
        self.active_theme_name = self.draft.name.clone();
        self.theme_file_path = user_theme_file_for(&self.draft.name, &paths.themes_dir());
        self.sync_theme_buffers();
        self.sync_config_buffers(config);
        self.status = None;
        self.config_hint = None;
        if self.tab == SettingsTab::Fonts {
            self.refresh_font_catalog(paths);
        }
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn initial_input_id(&self) -> &'static str {
        match self.tab {
            SettingsTab::Theme => THEME_NAME_INPUT_ID,
            SettingsTab::Fonts => FONT_FILTER_INPUT_ID,
            SettingsTab::General => TAB_SIZE_INPUT_ID,
        }
    }

    pub fn refresh_registry(&mut self, paths: &Paths) {
        self.registry = ThemeRegistry::with_user_dir(&paths.themes_dir())
            .unwrap_or_else(|_| ThemeRegistry::builtin());
    }

    pub fn refresh_font_catalog(&mut self, paths: &Paths) {
        self.font_catalog = fonts::font_catalog(&paths.fonts_dir());
    }

    pub fn sync_theme_buffers(&mut self) {
        for key in ColorKey::ALL {
            self.hex_buffers[key.index()] = key.get(&self.draft.colors).to_string();
        }
        self.name_buffer = self.draft.name.clone();
        self.font_size_buffer = format_font_size(self.draft.typography.font_size);
        self.indent_buffer = indent_to_buffer(&self.draft.typography.first_line_indent);
        self.prose_family_buffer = self.draft.typography.font_family.clone();
    }

    pub fn sync_config_buffers(&mut self, config: &AppConfig) {
        self.tab_width_buffer = config.tab_width.to_string();
        self.config_hint = None;
    }

    fn apply_draft(&self, theme: &mut Theme) {
        *theme = self.draft.clone();
    }

    pub fn select_tab(&mut self, tab: SettingsTab, paths: &Paths) {
        self.tab = tab;
        self.status = None;
        if tab == SettingsTab::Fonts {
            self.refresh_font_catalog(paths);
        }
    }

    pub fn select_theme(
        &mut self,
        name: &str,
        theme: &mut Theme,
        config: &mut AppConfig,
        paths: &Paths,
    ) -> Result<(), String> {
        let Some(selected) = self.registry.get(name).cloned() else {
            let msg = format!("Theme \"{name}\" is no longer available");
            self.status = Some(msg.clone());
            return Err(msg);
        };
        self.draft = selected;
        self.active_theme_name = self.draft.name.clone();
        self.theme_file_path = user_theme_file_for(&self.draft.name, &paths.themes_dir());
        self.sync_theme_buffers();
        self.apply_draft(theme);
        config.theme = self.draft.name.clone();
        if let Err(e) = config.save(&paths.config_file()) {
            let msg = format!("Theme previewed, but config could not be saved: {e}");
            self.status = Some(msg.clone());
            return Err(msg);
        }
        self.status = Some(format!("Theme: {}", self.draft.name));
        Ok(())
    }

    pub fn set_color_input(&mut self, key: ColorKey, value: String, theme: &mut Theme) {
        self.hex_buffers[key.index()] = value;
        if let Some(color) = parse_hex_live(&self.hex_buffers[key.index()]) {
            key.set(&mut self.draft.colors, color);
            self.apply_draft(theme);
        }
    }

    pub fn submit_color(&mut self, key: ColorKey, theme: &mut Theme) {
        if let Some(color) = parse_hex_any(&self.hex_buffers[key.index()]) {
            key.set(&mut self.draft.colors, color);
            self.hex_buffers[key.index()] = color.to_string();
            self.apply_draft(theme);
            self.status = None;
        } else {
            self.status = Some(format!(
                "Invalid color \"{}\" - use #RGB or #RRGGBB",
                self.hex_buffers[key.index()]
            ));
        }
    }

    pub fn set_name_input(&mut self, value: String) {
        self.name_buffer = value;
    }

    pub fn set_slider(&mut self, slider: ThemeSlider, value: f32, theme: &mut Theme) {
        let (lo, hi) = slider.range();
        let clamped = if slider.step() < 1.0 {
            ((value * 100.0).round() / 100.0).clamp(lo, hi)
        } else {
            value.round().clamp(lo, hi)
        };
        match slider {
            ThemeSlider::FontSize => {
                self.draft.typography.font_size = clamped;
                self.font_size_buffer = format_font_size(clamped);
            }
            ThemeSlider::UiFontSize => self.draft.typography.ui_font_size = clamped,
            ThemeSlider::LineHeight => self.draft.typography.line_height = clamped,
            ThemeSlider::ParagraphSpacing => self.draft.typography.paragraph_spacing = clamped,
            ThemeSlider::TextWidthChars => self.draft.typography.text_width_chars = clamped as u16,
            ThemeSlider::Padding => self.draft.ui.padding = clamped,
            ThemeSlider::CornerRadius => self.draft.ui.corner_radius = clamped,
            ThemeSlider::FocusDim => self.draft.ui.focus_dim = clamped,
        }
        self.apply_draft(theme);
    }

    /// Live-preview the theme's `ui.focus_mode` flag (persisted with Save).
    pub fn set_focus_mode(&mut self, enabled: bool, theme: &mut Theme) {
        self.draft.ui.focus_mode = enabled;
        self.apply_draft(theme);
    }

    /// Persist `focus_mode_by_default` in `config.toml` immediately, rolling
    /// back on write failure (same pattern as strip-indent default).
    pub fn set_focus_default(&mut self, enabled: bool, config: &mut AppConfig, paths: &Paths) {
        let old = config.focus_mode_by_default;
        config.focus_mode_by_default = enabled;
        if let Err(e) = config.save(&paths.config_file()) {
            config.focus_mode_by_default = old;
            self.config_hint = Some(format!("Could not save config.toml: {e}"));
        } else {
            self.config_hint = None;
            self.status = Some("Startup focus mode setting saved to config.toml".into());
        }
    }

    pub fn set_font_size_input(&mut self, value: String, theme: &mut Theme) {
        self.font_size_buffer = value;
        if let Ok(parsed) = self.font_size_buffer.trim().parse::<f32>() {
            if parsed.is_finite() && (8.0..=48.0).contains(&parsed) {
                self.draft.typography.font_size = parsed;
                self.apply_draft(theme);
                self.config_hint = None;
                return;
            }
        }
        self.config_hint = Some("Font size must be between 8 and 48".into());
    }

    pub fn submit_font_size(&mut self, theme: &mut Theme) {
        if let Ok(parsed) = self.font_size_buffer.trim().parse::<f32>() {
            if parsed.is_finite() && (8.0..=48.0).contains(&parsed) {
                self.draft.typography.font_size = parsed;
                self.font_size_buffer = format_font_size(parsed);
                self.apply_draft(theme);
                self.config_hint = None;
                return;
            }
        }
        self.font_size_buffer = format_font_size(self.draft.typography.font_size);
        self.status = Some("Font size must be between 8 and 48".into());
    }

    pub fn set_indent_input(&mut self, value: String, theme: &mut Theme) {
        self.indent_buffer = value;
        match buffer_to_indent(&self.indent_buffer) {
            Some(indent) => {
                self.draft.typography.first_line_indent = indent;
                self.apply_draft(theme);
                self.config_hint = None;
            }
            None => {
                self.config_hint = Some(
                    "Indent: use spaces, \\t for tab, or \\s for space (max 16 characters)".into(),
                );
            }
        }
    }

    pub fn set_indent_preset(&mut self, preset: IndentPreset, theme: &mut Theme) {
        self.draft.typography.first_line_indent = preset.value().to_string();
        self.indent_buffer = indent_to_buffer(preset.value());
        self.config_hint = None;
        self.apply_draft(theme);
    }

    pub fn set_status_bar_visible(&mut self, visible: bool, theme: &mut Theme) {
        self.draft.ui.show_status_bar = visible;
        self.apply_draft(theme);
    }

    /// Validate `name_buffer` without touching any files. Used by Save before
    /// deciding between direct save and the Save As dialog.
    pub fn validated_theme_name(&self) -> Result<String, String> {
        let name = self.name_buffer.trim();
        if name.is_empty() || name.chars().count() > 64 {
            Err("Theme name must be 1-64 characters".to_string())
        } else {
            Ok(name.to_string())
        }
    }

    /// Persist the current draft to an explicit `.toml` path (atomically).
    /// Bundled built-in TOML files inside the installation directory are never
    /// targets unless the caller explicitly picks that path in Save As.
    pub fn save_theme_to(
        &mut self,
        path: &Path,
        theme: &mut Theme,
        config: &mut AppConfig,
        paths: &Paths,
    ) -> Result<(), String> {
        let name = self.validated_theme_name()?;
        let previous_draft_name = self.draft.name.clone();
        self.draft.name = name;
        if let Err(e) = self.draft.validate() {
            self.draft.name = previous_draft_name;
            let msg = format!("Invalid theme: {e}");
            self.status = Some(msg.clone());
            return Err(msg);
        }
        if path.is_dir() {
            self.draft.name = previous_draft_name;
            let msg = format!("Cannot save theme: {} is a folder", path.display());
            self.status = Some(msg.clone());
            return Err(msg);
        }
        let result = (|| -> Result<(), String> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Could not create directory {}: {e}", parent.display()))?;
            }
            let text = self
                .draft
                .to_toml()
                .map_err(|e| format!("Could not serialize theme: {e}"))?;
            fs_util::atomic_write(path, text.as_bytes())
                .map_err(|e| format!("Could not save theme: {e}"))
        })();
        if let Err(msg) = result {
            self.draft.name = previous_draft_name;
            self.status = Some(msg.clone());
            return Err(msg);
        }

        self.theme_file_path = Some(path.to_path_buf());
        self.active_theme_name = self.draft.name.clone();
        self.refresh_registry(paths);
        self.sync_theme_buffers();
        self.apply_draft(theme);
        self.config_hint = None;
        self.status = Some(format!(
            "Saved \"{}\" to {}",
            self.draft.name,
            path.display()
        ));

        if self.registry.get(&self.draft.name).is_some() {
            config.theme = self.draft.name.clone();
            if let Err(e) = config.save(&paths.config_file()) {
                let warn = format!("Theme saved, but config.toml could not be updated: {e}");
                self.status = Some(warn.clone());
                return Err(warn);
            }
        }
        Ok(())
    }

    /// Start a fresh never-saved theme draft (based on the current draft's
    /// colors/typography, with a non-colliding name). `theme_file_path` becomes
    /// `None` so the next Save opens Save As in `themes/`.
    pub fn new_theme_draft(&mut self, theme: &mut Theme, paths: &Paths) -> String {
        let base = {
            let typed = self.name_buffer.trim();
            if typed.is_empty() {
                self.draft.name.as_str()
            } else {
                typed
            }
        };
        let new_name = unique_copy_name(base, &self.registry, &paths.themes_dir());
        self.draft.name = new_name.clone();
        self.name_buffer = new_name.clone();
        self.theme_file_path = None;
        self.status = Some(format!(
            "New theme draft \"{new_name}\" - press Save to choose where to save it"
        ));
        self.apply_draft(theme);
        new_name
    }

    pub fn revert_theme(
        &mut self,
        paths: &Paths,
        theme: &mut Theme,
        config: &mut AppConfig,
    ) -> Result<(), String> {
        self.refresh_registry(paths);
        // When we know the backing `.toml` file and it still exists, reload it
        // directly so themes saved outside `themes/` also revert correctly.
        if let Some(path) = self.theme_file_path.clone().filter(|p| p.is_file()) {
            let loaded = std::fs::read_to_string(&path)
                .map_err(|e| format!("Could not read {}: {e}", path.display()))
                .and_then(|text| {
                    Theme::from_toml(&text).map_err(|e| format!("Could not parse theme: {e}"))
                });
            match loaded {
                Ok(saved) => {
                    self.draft = saved;
                    self.active_theme_name = self.draft.name.clone();
                    self.sync_theme_buffers();
                    self.apply_draft(theme);
                    self.config_hint = None;
                    if self.registry.get(&self.draft.name).is_some()
                        && config.theme != self.draft.name
                    {
                        config.theme = self.draft.name.clone();
                        config.save(&paths.config_file()).map_err(|e| {
                            format!("Reverted preview, but config could not be saved: {e}")
                        })?;
                    }
                    self.status = Some(format!("Reverted to saved \"{}\"", self.draft.name));
                    return Ok(());
                }
                Err(msg) => {
                    self.status = Some(msg.clone());
                    return Err(msg);
                }
            }
        }

        self.theme_file_path = None;
        let resolved = self
            .registry
            .get(&self.active_theme_name)
            .or_else(|| self.registry.get(&config.theme))
            .unwrap_or_else(|| self.registry.get_or_default(DEFAULT_THEME))
            .clone();
        self.draft = resolved;
        self.active_theme_name = self.draft.name.clone();
        self.theme_file_path = user_theme_file_for(&self.draft.name, &paths.themes_dir());
        self.sync_theme_buffers();
        self.apply_draft(theme);
        self.config_hint = None;
        if self.registry.get(&self.draft.name).is_some() && config.theme != self.draft.name {
            config.theme = self.draft.name.clone();
            if let Err(e) = config.save(&paths.config_file()) {
                let msg = format!("Reverted preview, but config could not be saved: {e}");
                self.status = Some(msg.clone());
                return Err(msg);
            }
        }
        self.status = Some(format!("Reverted to saved \"{}\"", self.draft.name));
        Ok(())
    }

    // ---- Fonts tab (prose font family only) ----

    pub fn set_font_family_input(&mut self, value: String, theme: &mut Theme) {
        let trimmed = value.trim().to_string();
        self.prose_family_buffer = value;
        if !trimmed.is_empty() {
            self.draft.typography.font_family = trimmed;
            self.apply_draft(theme);
        }
    }

    pub fn pick_font_family(&mut self, family: &str, theme: &mut Theme) {
        let trimmed = family.trim();
        if trimmed.is_empty() {
            return;
        }
        self.prose_family_buffer = trimmed.to_string();
        self.draft.typography.font_family = trimmed.to_string();
        self.apply_draft(theme);
    }

    // ---- General tab ----

    pub fn set_tab_insert_spaces(&mut self, spaces: bool, config: &mut AppConfig, paths: &Paths) {
        let old = config.tab_insert_spaces;
        config.tab_insert_spaces = spaces;
        if let Err(e) = config.save(&paths.config_file()) {
            config.tab_insert_spaces = old;
            self.config_hint = Some(format!("Could not save config.toml: {e}"));
        } else {
            self.config_hint = None;
            self.status = Some("Tab settings saved".into());
        }
    }

    pub fn set_tab_width_input(&mut self, value: String, config: &mut AppConfig, paths: &Paths) {
        self.tab_width_buffer = value;
        let parsed = self.tab_width_buffer.trim().parse::<usize>().ok();
        let Some(parsed) = parsed.filter(|v| (1..=16).contains(v)) else {
            self.config_hint = Some("Tab size must be a whole number between 1 and 16".into());
            return;
        };
        self.config_hint = None;
        if config.tab_width == parsed {
            return;
        }
        let old = config.tab_width;
        config.tab_width = parsed;
        if let Err(e) = config.save(&paths.config_file()) {
            config.tab_width = old;
            self.config_hint = Some(format!("Could not save config.toml: {e}"));
        }
    }

    pub fn set_strip_indent_default(
        &mut self,
        enabled: bool,
        config: &mut AppConfig,
        paths: &Paths,
    ) {
        let old = config.strip_indent_in_plain_text;
        config.strip_indent_in_plain_text = enabled;
        if let Err(e) = config.save(&paths.config_file()) {
            config.strip_indent_in_plain_text = old;
            self.config_hint = Some(format!("Could not save config.toml: {e}"));
        } else {
            self.config_hint = None;
        }
    }

    pub fn set_writing_toggle(
        &mut self,
        field: WritingToggle,
        enabled: bool,
        config: &mut AppConfig,
        paths: &Paths,
    ) {
        let old = config.writing.clone();
        match field {
            WritingToggle::Quotes => config.writing.smart_quotes = enabled,
            WritingToggle::Dashes => config.writing.smart_dashes = enabled,
            WritingToggle::Ellipsis => config.writing.smart_ellipsis = enabled,
            WritingToggle::Guillemets => config.writing.smart_guillemets = enabled,
            WritingToggle::Symbols => config.writing.smart_symbols = enabled,
        }
        if let Err(e) = config.save(&paths.config_file()) {
            config.writing = old;
            self.status = Some(format!("Could not save config.toml: {e}"));
        } else {
            self.status = Some("Writing settings saved".into());
        }
    }

    pub fn set_quote_style(&mut self, style: QuoteStyle, config: &mut AppConfig, paths: &Paths) {
        let old = config.writing.quote_style;
        config.writing.quote_style = style;
        if let Err(e) = config.save(&paths.config_file()) {
            config.writing.quote_style = old;
            self.status = Some(format!("Could not save config.toml: {e}"));
        } else {
            self.status = Some("Quote style saved".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_paths(label: &str) -> (PathBuf, Paths) {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "tuxcriba-settings-{label}-{}-{nanos}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let paths = Paths::custom(&root);
        paths.ensure_dirs().unwrap();
        (root, paths)
    }

    #[test]
    fn color_key_table_covers_all_fields_and_ids() {
        assert_eq!(ColorKey::ALL.len(), 17);
        let mut ids: Vec<&str> = ColorKey::ALL.iter().map(|k| k.widget_id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 17);

        let mut colors = Colors::default();
        let probe = Color::rgb(0x12, 0x34, 0x56);
        for (idx, key) in ColorKey::ALL.iter().enumerate() {
            assert_eq!(key.index(), idx);
            key.set(&mut colors, probe);
            assert_eq!(key.get(&colors), probe);
        }
    }

    #[test]
    fn hex_and_indent_parsing_rules() {
        assert_eq!(
            parse_hex_live("#1a2b3c"),
            Some(Color::rgb(0x1a, 0x2b, 0x3c))
        );
        assert_eq!(
            parse_hex_live("1A2B3C80"),
            Some(Color::rgba(0x1a, 0x2b, 0x3c, 0x80))
        );
        assert_eq!(parse_hex_live("#abc"), None);
        assert_eq!(parse_hex_live("#gggggg"), None);
        assert_eq!(parse_hex_live(""), None);

        assert_eq!(parse_hex_any("#abc"), Some(Color::rgb(0xaa, 0xbb, 0xcc)));
        assert_eq!(
            parse_hex_any("1234"),
            Some(Color::rgba(0x11, 0x22, 0x33, 0x44))
        );
        assert_eq!(parse_hex_any("#12345"), None);

        assert_eq!(indent_to_buffer("\t  "), "\\t  ");
        assert_eq!(buffer_to_indent("\\t  "), Some("\t  ".to_string()));
        assert_eq!(buffer_to_indent("    "), Some("    ".to_string()));
        assert_eq!(buffer_to_indent(""), Some(String::new()));
        assert_eq!(buffer_to_indent("a"), None);
        assert_eq!(buffer_to_indent("\\q"), None);
        assert_eq!(buffer_to_indent("line\nbreak"), None);
        assert_eq!(buffer_to_indent(&" ".repeat(17)), None);
        assert_eq!(buffer_to_indent(&" ".repeat(16)), Some(" ".repeat(16)));
    }

    #[test]
    fn color_edit_previews_live_only_for_complete_hex() {
        let (root, paths) = temp_paths("color-live");
        let mut config = AppConfig::default();
        let mut theme = ThemeRegistry::builtin().get_or_default("Ink").clone();
        let mut settings = SettingsUiState::new(&theme, &config, &paths);
        settings.open_settings(&theme, &config, &paths);

        settings.set_color_input(ColorKey::EditorBackground, "#1a".into(), &mut theme);
        assert_eq!(
            theme.colors.editor_background,
            ThemeRegistry::builtin()
                .get_or_default("Ink")
                .colors
                .editor_background
        );

        settings.set_color_input(ColorKey::EditorBackground, "#1a2b3c".into(), &mut theme);
        assert_eq!(theme.colors.editor_background, Color::rgb(0x1a, 0x2b, 0x3c));
        assert_eq!(theme.colors.editor_background.to_string(), "#1a2b3c");

        // Invalid hex on Enter does not clobber the draft color.
        settings.set_color_input(ColorKey::EditorBackground, "oops".into(), &mut theme);
        settings.submit_color(ColorKey::EditorBackground, &mut theme);
        assert_eq!(theme.colors.editor_background, Color::rgb(0x1a, 0x2b, 0x3c));
        assert!(settings
            .status
            .as_deref()
            .unwrap_or("")
            .contains("Invalid color"));

        // Shorthand on Enter normalizes the buffer.
        settings.set_color_input(ColorKey::Accent, "#abc".into(), &mut theme);
        settings.submit_color(ColorKey::Accent, &mut theme);
        assert_eq!(settings.hex_buffers[ColorKey::Accent.index()], "#aabbcc");
        assert_eq!(theme.colors.accent, Color::rgb(0xaa, 0xbb, 0xcc));

        config.theme = "Ink".into();
        let _ = config.save(&paths.config_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_theme_to_creates_override_and_saves_custom_paths() {
        let (root, paths) = temp_paths("override");
        let builtin_paper = ThemeRegistry::builtin().get_or_default("Paper").clone();
        let mut theme = builtin_paper.clone();
        let mut config = AppConfig {
            theme: "Paper".into(),
            ..Default::default()
        };
        config.save(&paths.config_file()).unwrap();

        let mut settings = SettingsUiState::new(&theme, &config, &paths);
        settings.open_settings(&theme, &config, &paths);
        assert!(settings.registry.get("Paper").is_some());
        assert!(settings.theme_file_path.is_none());

        settings.set_color_input(ColorKey::EditorBackground, "#102030".into(), &mut theme);
        let override_path = paths.themes_dir().join("Paper.toml");
        settings
            .save_theme_to(&override_path, &mut theme, &mut config, &paths)
            .unwrap();

        assert_eq!(
            settings.theme_file_path.as_deref(),
            Some(override_path.as_path())
        );
        assert!(override_path.is_file());
        assert_eq!(config.theme, "Paper");
        assert_eq!(
            AppConfig::load(&paths.config_file()).unwrap().theme,
            "Paper"
        );
        let reloaded_registry = ThemeRegistry::with_user_dir(&paths.themes_dir()).unwrap();
        assert_eq!(
            reloaded_registry
                .get("Paper")
                .unwrap()
                .colors
                .editor_background,
            Color::rgb(0x10, 0x20, 0x30)
        );
        assert_eq!(
            ThemeRegistry::builtin()
                .get_or_default("Paper")
                .colors
                .editor_background,
            builtin_paper.colors.editor_background,
            "in-memory built-in theme must remain unchanged"
        );

        // Saving an explicit path outside themes/ writes there, tracks path and reverts from it.
        settings.set_name_input("My Novel Light".into());
        let external_path = root.join("custom").join("External.toml");
        settings
            .save_theme_to(&external_path, &mut theme, &mut config, &paths)
            .unwrap();
        assert_eq!(settings.draft.name, "My Novel Light");
        assert_eq!(
            settings.theme_file_path.as_deref(),
            Some(external_path.as_path())
        );
        assert!(external_path.is_file());
        assert!(!paths.themes_dir().join("My Novel Light.toml").exists());

        settings.set_color_input(ColorKey::EditorBackground, "#abcdef".into(), &mut theme);
        settings
            .revert_theme(&paths, &mut theme, &mut config)
            .unwrap();
        assert_eq!(
            theme.colors.editor_background,
            Color::rgb(0x10, 0x20, 0x30),
            "revert reloads from theme_file_path outside themes/"
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn new_theme_draft_and_revert_flows_never_overwrite_unselected_files() {
        let (root, paths) = temp_paths("copy-revert");
        let mut theme = ThemeRegistry::builtin().get_or_default("Paper").clone();
        let mut config = AppConfig::default();
        let mut settings = SettingsUiState::new(&theme, &config, &paths);
        settings
            .select_theme("Paper", &mut theme, &mut config, &paths)
            .unwrap();

        let saved_bg = theme.colors.editor_background;
        settings.set_color_input(ColorKey::EditorBackground, "#ff0000".into(), &mut theme);
        settings.set_slider(ThemeSlider::FontSize, 30.0, &mut theme);

        // New creates an unsaved draft based on the current look; Save is a fresh .toml.
        let name = settings.new_theme_draft(&mut theme, &paths);
        assert_eq!(name, "Paper Copy");
        assert_eq!(settings.theme_file_path, None);
        assert_eq!(settings.draft.name, "Paper Copy");
        assert_eq!(theme.typography.font_size, 30.0);
        assert_eq!(theme.colors.editor_background, Color::rgb(0xff, 0, 0));
        assert!(!paths.themes_dir().join("Paper Copy.toml").exists());

        let copy_path = paths.themes_dir().join("Paper Copy.toml");
        settings
            .save_theme_to(&copy_path, &mut theme, &mut config, &paths)
            .unwrap();
        assert_eq!(config.theme, "Paper Copy");
        assert!(copy_path.is_file());
        assert!(!paths.themes_dir().join("Paper.toml").exists());
        let first_copy_text = std::fs::read_to_string(&copy_path).unwrap();

        // Another New draft gets a fresh distinct name and never touches the old file.
        settings.set_color_input(ColorKey::EditorBackground, "#00ff00".into(), &mut theme);
        let next_name = settings.new_theme_draft(&mut theme, &paths);
        assert_ne!(next_name, "Paper Copy");
        assert_eq!(settings.theme_file_path, None);
        assert_eq!(
            std::fs::read_to_string(&copy_path).unwrap(),
            first_copy_text,
            "a new draft must never touch a previously saved theme file"
        );

        // Revert on a never-saved new draft returns to the last saved/registry theme.
        settings
            .revert_theme(&paths, &mut theme, &mut config)
            .unwrap();
        assert_eq!(theme, settings.draft);

        // Revert on the pathed saved copy restores its saved bytes.
        settings
            .select_theme("Sepia", &mut theme, &mut config, &paths)
            .unwrap();
        assert_eq!(theme.name, "Sepia");
        assert_eq!(config.theme, "Sepia");
        assert_eq!(settings.name_buffer, "Sepia");
        assert_eq!(settings.theme_file_path, None);
        assert_eq!(
            theme.colors.editor_background,
            ThemeRegistry::builtin()
                .get("Sepia")
                .unwrap()
                .colors
                .editor_background
        );
        assert_ne!(saved_bg, theme.colors.editor_background);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn save_theme_to_rejects_invalid_names_without_writing() {
        let (root, paths) = temp_paths("invalid-theme-name");
        let mut theme = Theme::default();
        let mut config = AppConfig::default();
        let mut settings = SettingsUiState::new(&theme, &config, &paths);

        for bad in ["", "   ", &"x".repeat(65)] {
            settings.set_name_input(bad.to_string());
            assert!(settings
                .save_theme_to(
                    &paths.themes_dir().join("ShouldNotExist.toml"),
                    &mut theme,
                    &mut config,
                    &paths,
                )
                .is_err());
        }
        assert!(!paths.themes_dir().join("ShouldNotExist.toml").exists());
        assert_eq!(
            std::fs::read_dir(paths.themes_dir()).unwrap().count(),
            0,
            "failed validation writes no theme files"
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unique_copy_name_skips_existing_files_and_registry_names() {
        let (root, paths) = temp_paths("unique-copy");
        let registry = ThemeRegistry::with_user_dir(&paths.themes_dir()).unwrap();
        assert_eq!(
            unique_copy_name("Ink", &registry, &paths.themes_dir()),
            "Ink Copy"
        );
        // Even if registry hasn't been refreshed, an existing file on disk is avoided.
        std::fs::write(
            paths.themes_dir().join("Ink Copy.toml"),
            "name = \"Ink Copy\"\n",
        )
        .unwrap();
        assert_eq!(
            unique_copy_name("Ink", &registry, &paths.themes_dir()),
            "Ink Copy 2"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tab_settings_validate_and_persist_without_touching_other_config() {
        let (root, paths) = temp_paths("tab-settings");
        let mut config = AppConfig {
            focus_mode_by_default: true,
            autosave_seconds: 12,
            backup_retention: 7,
            recent_files_limit: 20,
            ..Default::default()
        };
        config.save(&paths.config_file()).unwrap();
        let theme = Theme::default();
        let mut settings = SettingsUiState::new(&theme, &config, &paths);
        settings.open_settings(&theme, &config, &paths);
        settings.select_tab(SettingsTab::General, &paths);
        assert_eq!(settings.initial_input_id(), TAB_SIZE_INPUT_ID);
        assert_eq!(settings.tab_width_buffer, "4");

        for invalid in ["", "0", "17", "abc", "-3", "99999"] {
            settings.set_tab_width_input(invalid.into(), &mut config, &paths);
            assert_eq!(config.tab_width, 4);
            assert_eq!(settings.tab_width_buffer, invalid);
            assert!(settings.config_hint.is_some());
            assert_eq!(AppConfig::load(&paths.config_file()).unwrap().tab_width, 4);
        }

        settings.set_tab_width_input(" 2 ".into(), &mut config, &paths);
        assert_eq!(config.tab_width, 2);
        assert!(settings.config_hint.is_none());
        assert_eq!(config.tab_unit(), "\t");

        settings.set_tab_insert_spaces(true, &mut config, &paths);
        assert!(config.tab_insert_spaces);
        assert_eq!(config.tab_unit(), "  ");
        settings.set_tab_insert_spaces(false, &mut config, &paths);
        assert_eq!(config.tab_unit(), "\t");

        let on_disk = AppConfig::load(&paths.config_file()).unwrap();
        assert_eq!(on_disk.tab_width, 2);
        assert!(!on_disk.tab_insert_spaces);
        assert_eq!(on_disk.autosave_seconds, 12);
        assert_eq!(on_disk.backup_retention, 7);
        assert_eq!(on_disk.recent_files_limit, 20);
        assert!(on_disk.focus_mode_by_default);
        assert_eq!(on_disk.writing, config.writing);

        settings.set_strip_indent_default(true, &mut config, &paths);
        assert!(
            AppConfig::load(&paths.config_file())
                .unwrap()
                .strip_indent_in_plain_text
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn smart_typography_and_font_controls_update_immediately() {
        let (root, paths) = temp_paths("writing-fonts");
        let mut config = AppConfig::default();
        config.save(&paths.config_file()).unwrap();
        let mut theme = Theme::default();
        let ui_family_before = theme.typography.ui_font_family.clone();
        let mut settings = SettingsUiState::new(&theme, &config, &paths);

        settings.set_writing_toggle(WritingToggle::Dashes, false, &mut config, &paths);
        settings.set_quote_style(QuoteStyle::Spanish, &mut config, &paths);
        let loaded = AppConfig::load(&paths.config_file()).unwrap();
        assert!(!loaded.writing.smart_dashes);
        assert_eq!(loaded.writing.quote_style, QuoteStyle::Spanish);
        assert!(loaded.writing.smart_quotes);

        settings.set_font_family_input("Georgia".into(), &mut theme);
        assert_eq!(theme.typography.font_family, "Georgia");
        assert_eq!(theme.typography.ui_font_family, ui_family_before);
        assert_eq!(settings.prose_family_buffer, "Georgia");
        settings.pick_font_family("monospace", &mut theme);
        assert_eq!(theme.typography.font_family, "monospace");
        assert_eq!(theme.typography.ui_font_family, ui_family_before);
        assert_eq!(settings.prose_family_buffer, "monospace");

        settings.set_indent_preset(IndentPreset::Tab, &mut theme);
        assert_eq!(theme.typography.first_line_indent, "\t");
        assert_eq!(settings.indent_buffer, "\\t");
        settings.set_font_size_input("99".into(), &mut theme);
        assert_eq!(theme.typography.font_size, 18.0);
        assert!(settings.config_hint.is_some());
        settings.set_font_size_input("24".into(), &mut theme);
        assert_eq!(theme.typography.font_size, 24.0);
        assert!(theme.validate().is_ok());

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn focus_slider_and_focus_defaults_validate_and_persist() {
        let (root, paths) = temp_paths("focus-settings");
        let mut theme = ThemeRegistry::builtin().get_or_default("Ink").clone();
        let mut config = AppConfig::default();
        let mut settings = SettingsUiState::new(&theme, &config, &paths);

        assert_eq!(ThemeSlider::FocusDim.range(), (0.0, 1.0));
        assert!((ThemeSlider::FocusDim.step() - 0.05).abs() < f32::EPSILON);

        settings.set_slider(ThemeSlider::FocusDim, 0.35, &mut theme);
        assert!((theme.ui.focus_dim - 0.35).abs() < f32::EPSILON);
        assert_eq!(settings.draft.ui.focus_dim, theme.ui.focus_dim);
        assert!((ThemeSlider::FocusDim.value(&settings.draft) - 0.35).abs() < f32::EPSILON);
        assert!(theme.validate().is_ok());

        // Out-of-range values clamp into 0.0..=1.0 and round to 2 decimals.
        settings.set_slider(ThemeSlider::FocusDim, 2.7, &mut theme);
        assert_eq!(theme.ui.focus_dim, 1.0);
        settings.set_slider(ThemeSlider::FocusDim, -0.4, &mut theme);
        assert_eq!(theme.ui.focus_dim, 0.0);
        settings.set_slider(ThemeSlider::FocusDim, 0.333, &mut theme);
        assert!((theme.ui.focus_dim - 0.33).abs() < f32::EPSILON);
        assert!(theme.validate().is_ok());

        // Theme focus toggle previews live into draft and theme.
        settings.set_focus_mode(true, &mut theme);
        assert!(theme.ui.focus_mode);
        assert!(settings.draft.ui.focus_mode);
        settings.set_focus_mode(false, &mut theme);
        assert!(!theme.ui.focus_mode);
        assert!(!settings.draft.ui.focus_mode);

        // Startup default persists in config.toml without requiring a theme save.
        assert!(!config.focus_mode_by_default);
        settings.set_focus_default(true, &mut config, &paths);
        assert!(config.focus_mode_by_default);
        assert!(
            AppConfig::load(&paths.config_file())
                .unwrap()
                .focus_mode_by_default
        );
        assert!(settings.status.is_some());

        settings.set_focus_default(false, &mut config, &paths);
        assert!(!config.focus_mode_by_default);
        assert!(
            !AppConfig::load(&paths.config_file())
                .unwrap()
                .focus_mode_by_default
        );

        let _ = std::fs::remove_dir_all(root);
    }
}
