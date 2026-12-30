//! Tuxcriba theming: colors, typography, UI settings, built-in themes and
//! user-defined TOML themes.

pub mod color;
pub mod registry;
pub mod theme;

pub use color::Color;
pub use registry::ThemeRegistry;
pub use theme::{Colors, Theme, ThemeMode, Typography, UiSettings};
