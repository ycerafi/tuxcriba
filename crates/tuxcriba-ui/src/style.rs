//! Mapping Tuxcriba TOML themes onto `iced` colors, fonts and widget styles.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use iced::font::Family;
use iced::widget::{button, container, text, text_editor, text_input};
use iced::{theme, Background, Border, Color, Font, Theme as IcedTheme};
use tuxcriba_theme::Theme;

pub fn iced_color(color: tuxcriba_theme::Color) -> Color {
    let [r, g, b, a] = color.as_rgba();
    Color { r, g, b, a }
}

/// Convert a theme into an `iced` theme so built-in widgets inherit its palette.
pub fn iced_theme(theme: &Theme) -> IcedTheme {
    let palette = theme::Palette {
        background: iced_color(theme.colors.background),
        text: iced_color(theme.colors.text),
        primary: iced_color(theme.colors.accent),
        success: iced_color(theme.colors.accent),
        warning: iced_color(theme.colors.warning),
        danger: iced_color(theme.colors.danger),
    };
    IcedTheme::custom(theme.name.clone(), palette)
}

/// Resolve a generic or named font family from a theme.
///
/// `iced::font::Family::Name` requires a `'static` str, so concrete family
/// names are interned once per process.
pub fn font_from_family(family: &str) -> Font {
    let family = family.trim();
    let family = match family.to_ascii_lowercase().as_str() {
        "serif" => Family::Serif,
        "sans-serif" | "sans" => Family::SansSerif,
        "monospace" | "mono" => Family::Monospace,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        _ => {
            static INTERNED: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
            let map = INTERNED.get_or_init(|| Mutex::new(HashMap::new()));
            let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
            let name = map
                .entry(family.to_string())
                .or_insert_with(|| Box::leak(family.to_string().into_boxed_str()));
            Family::Name(name)
        }
    };
    Font {
        family,
        ..Font::DEFAULT
    }
}

pub fn text_color(color: tuxcriba_theme::Color) -> impl Fn(&IcedTheme) -> text::Style {
    move |_| text::Style {
        color: Some(iced_color(color)),
    }
}

pub fn surface_container(
    background: tuxcriba_theme::Color,
    border: tuxcriba_theme::Color,
    radius: f32,
) -> impl Fn(&IcedTheme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(iced_color(background))),
        text_color: None,
        border: Border {
            color: iced_color(border),
            width: 1.0,
            radius: radius.into(),
        },
        ..container::Style::default()
    }
}

pub fn toolbar_button(
    theme: &Theme,
) -> impl Fn(&IcedTheme, button::Status) -> button::Style + 'static {
    let colors = theme.colors.clone();
    let radius = theme.ui.corner_radius;
    move |_, status| {
        let background = match status {
            button::Status::Hovered => colors.button_hover,
            button::Status::Pressed => colors.accent,
            button::Status::Disabled => colors.surface,
            button::Status::Active => colors.button,
        };
        let text_color = match status {
            button::Status::Pressed => colors.accent_text,
            button::Status::Disabled => colors.muted_text,
            _ => colors.text,
        };
        button::Style {
            background: Some(Background::Color(iced_color(background))),
            text_color: iced_color(text_color),
            border: Border {
                color: iced_color(colors.border),
                width: 1.0,
                radius: radius.into(),
            },
            ..button::Style::default()
        }
    }
}

pub fn editor_style(
    theme: &Theme,
) -> impl Fn(&IcedTheme, text_editor::Status) -> text_editor::Style + 'static {
    let colors = theme.colors.clone();
    move |_, _| text_editor::Style {
        background: Background::Color(iced_color(colors.editor_background)),
        border: Border {
            color: iced_color(colors.editor_background),
            width: 0.0,
            radius: 0.0.into(),
        },
        placeholder: iced_color(colors.muted_text),
        value: iced_color(colors.text),
        selection: iced_color(colors.selection),
    }
}

/// Bordered multi-line editor for panel fields (e.g. scene synopsis).
pub fn panel_editor_style(
    theme: &Theme,
) -> impl Fn(&IcedTheme, text_editor::Status) -> text_editor::Style + 'static {
    let colors = theme.colors.clone();
    let radius = theme.ui.corner_radius;
    move |_, status| {
        let border_color = match status {
            text_editor::Status::Focused { .. } => colors.accent,
            _ => colors.border,
        };
        text_editor::Style {
            background: Background::Color(iced_color(colors.editor_background)),
            border: Border {
                color: iced_color(border_color),
                width: 1.0,
                radius: radius.into(),
            },
            placeholder: iced_color(colors.muted_text),
            value: iced_color(colors.text),
            selection: iced_color(colors.selection),
        }
    }
}

pub fn text_input_style(
    theme: &Theme,
) -> impl Fn(&IcedTheme, text_input::Status) -> text_input::Style + 'static {
    let colors = theme.colors.clone();
    let radius = theme.ui.corner_radius;
    move |_, status| {
        let border_color = match status {
            text_input::Status::Focused { .. } => colors.accent,
            text_input::Status::Hovered => colors.muted_text,
            _ => colors.border,
        };
        text_input::Style {
            background: Background::Color(iced_color(colors.editor_background)),
            border: Border {
                color: iced_color(border_color),
                width: 1.0,
                radius: radius.into(),
            },
            icon: iced_color(colors.muted_text),
            placeholder: iced_color(colors.muted_text),
            value: iced_color(colors.text),
            selection: iced_color(colors.selection),
        }
    }
}

/// Borderless row button for binder items and search hits; `selected` rows get
/// the theme's accent fill and foreground.
pub fn selectable_row_button(
    theme: &Theme,
    selected: bool,
) -> impl Fn(&IcedTheme, button::Status) -> button::Style + 'static {
    let colors = theme.colors.clone();
    let radius = theme.ui.corner_radius;
    move |_, status| {
        let (bg, fg) = if selected {
            (iced_color(colors.accent), iced_color(colors.accent_text))
        } else {
            match status {
                button::Status::Active => (Color::TRANSPARENT, iced_color(colors.text)),
                button::Status::Hovered => {
                    (iced_color(colors.button_hover), iced_color(colors.text))
                }
                button::Status::Pressed => (iced_color(colors.button), iced_color(colors.text)),
                button::Status::Disabled => (Color::TRANSPARENT, iced_color(colors.muted_text)),
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Accent-filled button used for active mode toggles (Scene vs Scrivenings,
/// active case-sensitivity toggle, etc.).
pub fn accent_button_style(
    theme: &Theme,
) -> impl Fn(&IcedTheme, button::Status) -> button::Style + 'static {
    let colors = theme.colors.clone();
    let radius = theme.ui.corner_radius;
    move |_, _| button::Style {
        background: Some(Background::Color(iced_color(colors.accent))),
        text_color: iced_color(colors.accent_text),
        border: Border {
            color: iced_color(colors.accent),
            width: 1.0,
            radius: radius.into(),
        },
        ..button::Style::default()
    }
}

pub fn danger_button_style(
    theme: &Theme,
) -> impl Fn(&IcedTheme, button::Status) -> button::Style + 'static {
    let colors = theme.colors.clone();
    let radius = theme.ui.corner_radius;
    let fg = if colors.danger.relative_luminance() > 0.35 {
        tuxcriba_theme::Color::rgb(0x14, 0x14, 0x18)
    } else {
        tuxcriba_theme::Color::rgb(0xff, 0xff, 0xff)
    };
    move |_, _| button::Style {
        background: Some(Background::Color(iced_color(colors.danger))),
        text_color: iced_color(fg),
        border: Border {
            color: iced_color(colors.danger),
            width: 1.0,
            radius: radius.into(),
        },
        ..button::Style::default()
    }
}
