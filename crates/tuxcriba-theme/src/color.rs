//! sRGB colors serialized as hex strings in theme files.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::theme::ThemeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Normalized RGBA components in `0.0..=1.0` (ready for `iced::Color`).
    pub fn as_rgba(&self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    pub fn with_alpha(mut self, alpha: u8) -> Self {
        self.a = alpha;
        self
    }

    /// WCAG relative luminance, useful for checking contrast between colors.
    pub fn relative_luminance(&self) -> f32 {
        let channel = |v: u8| -> f32 {
            let c = v as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    pub fn contrast_ratio(&self, other: Color) -> f32 {
        let a = self.relative_luminance();
        let b = other.relative_luminance();
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
}

impl FromStr for Color {
    type Err = ThemeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        let parse_byte = |part: &str| -> Result<u8, ThemeError> {
            u8::from_str_radix(part, 16).map_err(|_| ThemeError::InvalidColor(s.to_string()))
        };

        match hex.len() {
            3 => {
                let r = parse_byte(&hex[0..1])?;
                let g = parse_byte(&hex[1..2])?;
                let b = parse_byte(&hex[2..3])?;
                Ok(Color::rgb(r * 17, g * 17, b * 17))
            }
            4 => {
                let r = parse_byte(&hex[0..1])?;
                let g = parse_byte(&hex[1..2])?;
                let b = parse_byte(&hex[2..3])?;
                let a = parse_byte(&hex[3..4])?;
                Ok(Color::rgba(r * 17, g * 17, b * 17, a * 17))
            }
            6 => Ok(Color::rgb(
                parse_byte(&hex[0..2])?,
                parse_byte(&hex[2..4])?,
                parse_byte(&hex[4..6])?,
            )),
            8 => Ok(Color::rgba(
                parse_byte(&hex[0..2])?,
                parse_byte(&hex[2..4])?,
                parse_byte(&hex[4..6])?,
                parse_byte(&hex[6..8])?,
            )),
            _ => Err(ThemeError::InvalidColor(s.to_string())),
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            write!(
                f,
                "#{:02x}{:02x}{:02x}{:02x}",
                self.r, self.g, self.b, self.a
            )
        }
    }
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        color.to_string()
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_shorthand_and_alpha() {
        assert_eq!(
            "#abc".parse::<Color>().unwrap(),
            Color::rgb(0xaa, 0xbb, 0xcc)
        );
        assert_eq!(
            "#1234".parse::<Color>().unwrap(),
            Color::rgba(0x11, 0x22, 0x33, 0x44)
        );
        assert_eq!(
            "#112233".parse::<Color>().unwrap(),
            Color::rgb(0x11, 0x22, 0x33)
        );
        assert_eq!(
            "#11223380".parse::<Color>().unwrap(),
            Color::rgba(0x11, 0x22, 0x33, 0x80)
        );
        assert_eq!(Color::rgb(0x11, 0x22, 0x33).to_string(), "#112233");
        assert_eq!(Color::rgba(0x11, 0x22, 0x33, 0x80).to_string(), "#11223380");
    }

    #[test]
    fn rejects_invalid_colors() {
        for bad in ["", "#12", "#12345", "#1234567", "#gggggg", "#123456789"] {
            assert!(bad.parse::<Color>().is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn contrast_ratio_black_on_white_is_21() {
        let black = Color::rgb(0, 0, 0);
        let white = Color::rgb(255, 255, 255);
        assert!((black.contrast_ratio(white) - 21.0).abs() < 0.01);
    }
}
