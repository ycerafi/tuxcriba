//! Smart typography rules for the writing view.
//!
//! Rules fire only on a single typed character, never on paste or file load,
//! so the UI can group the deletion + insertion into one undo step. `remove_chars`
//! is counted in Unicode scalar values (characters), not bytes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuoteStyle {
    /// `"..."` → `“…”`, `'...'` → `‘…’`
    #[default]
    Curly,
    /// `"..."` → `«…»`, `'...'` → `“…”` (nested Spanish quotes)
    Spanish,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WritingSettings {
    pub smart_dashes: bool,
    pub smart_quotes: bool,
    pub quote_style: QuoteStyle,
    pub smart_ellipsis: bool,
    pub smart_guillemets: bool,
    pub smart_symbols: bool,
}

impl Default for WritingSettings {
    fn default() -> Self {
        Self {
            smart_dashes: true,
            smart_quotes: true,
            quote_style: QuoteStyle::Curly,
            smart_ellipsis: true,
            smart_guillemets: true,
            smart_symbols: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypographyEdit {
    /// Characters immediately before the cursor to delete.
    pub remove_chars: usize,
    /// Text to insert at the cursor (replacing those characters and `typed`).
    pub insert: String,
}

/// Evaluate a newly typed character against the surrounding text.
///
/// `before` is the text of the current line before the cursor, `after` is the
/// text after the cursor, and `typed` is the character just entered (not yet
/// part of `before`).
pub fn transform_typed(
    before: &str,
    after: &str,
    typed: char,
    settings: &WritingSettings,
) -> Option<TypographyEdit> {
    let last = before.chars().next_back();

    let edit = match typed {
        '-' => {
            if settings.smart_dashes && last == Some('-') {
                Some(TypographyEdit {
                    remove_chars: 1,
                    insert: "—".into(),
                })
            } else if settings.smart_symbols && last == Some('<') {
                Some(TypographyEdit {
                    remove_chars: 1,
                    insert: "←".into(),
                })
            } else {
                None
            }
        }
        '>' => {
            if settings.smart_symbols && last == Some('-') {
                Some(TypographyEdit {
                    remove_chars: 1,
                    insert: "→".into(),
                })
            } else if settings.smart_guillemets && last == Some('>') {
                Some(TypographyEdit {
                    remove_chars: 1,
                    insert: "»".into(),
                })
            } else {
                None
            }
        }
        '<' => {
            if settings.smart_guillemets && last == Some('<') {
                Some(TypographyEdit {
                    remove_chars: 1,
                    insert: "«".into(),
                })
            } else {
                None
            }
        }
        '.' => {
            if settings.smart_ellipsis && before.ends_with("..") {
                Some(TypographyEdit {
                    remove_chars: 2,
                    insert: "…".into(),
                })
            } else {
                None
            }
        }
        '"' if settings.smart_quotes => {
            let (open, close) = match settings.quote_style {
                QuoteStyle::Curly => ('“', '”'),
                QuoteStyle::Spanish => ('«', '»'),
            };
            let ch = if is_opening_context(before) {
                open
            } else {
                close
            };
            Some(TypographyEdit {
                remove_chars: 0,
                insert: ch.to_string(),
            })
        }
        '\'' if settings.smart_quotes => {
            let next = after.chars().next();
            if is_apostrophe(last, next) {
                return None;
            }
            let (open, close) = match settings.quote_style {
                QuoteStyle::Curly => ('‘', '’'),
                QuoteStyle::Spanish => ('“', '”'),
            };
            let ch = if is_opening_context(before) {
                open
            } else {
                close
            };
            Some(TypographyEdit {
                remove_chars: 0,
                insert: ch.to_string(),
            })
        }
        'c' if settings.smart_symbols && last == Some('(') => Some(TypographyEdit {
            remove_chars: 1,
            insert: "©".into(),
        }),
        'r' if settings.smart_symbols && last == Some('(') => Some(TypographyEdit {
            remove_chars: 1,
            insert: "®".into(),
        }),
        'm' if settings.smart_symbols && before.ends_with("(t") => Some(TypographyEdit {
            remove_chars: 2,
            insert: "™".into(),
        }),
        _ => None,
    };

    edit
}

fn is_opening_context(before: &str) -> bool {
    match before.chars().next_back() {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || matches!(c, '(' | '[' | '{' | '«' | '“' | '‘' | '—' | '–' | '-' | '/')
        }
    }
}

fn is_apostrophe(prev: Option<char>, next: Option<char>) -> bool {
    match (prev, next) {
        // Contractions and possessives while editing inside a word: don't, it's, dogs'
        (Some(p), Some(n)) if p.is_alphanumeric() && n.is_alphanumeric() => true,
        // Decades and abbreviated years: '80s, '99
        (None | Some(' '), Some(n)) if n.is_ascii_digit() => true,
        _ => false,
    }
}

/// Literal indent to insert when pressing Enter after a non-blank line.
pub fn indent_for_new_line<'a>(line_before_cursor: &str, indent: &'a str) -> Option<&'a str> {
    if line_before_cursor.trim().is_empty() {
        None
    } else {
        Some(indent)
    }
}

/// Whether Backspace at the start of an auto-indented line should remove the
/// whole indent as one action.
pub fn should_remove_indent_on_backspace(line_before_cursor: &str, indent: &str) -> bool {
    !indent.is_empty() && line_before_cursor == indent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(
        before: &str,
        after: &str,
        typed: char,
        settings: &WritingSettings,
    ) -> Option<(usize, String)> {
        transform_typed(before, after, typed, settings).map(|e| (e.remove_chars, e.insert))
    }

    #[test]
    fn double_hyphen_becomes_em_dash() {
        let s = WritingSettings::default();
        assert_eq!(rule("", "", '-', &s), None);
        assert_eq!(rule("-", "", '-', &s), Some((1, "—".into())));
        assert_eq!(rule("word -", "", '-', &s), Some((1, "—".into())));
        assert_eq!(
            rule(
                "¿Y si",
                "",
                '-',
                &WritingSettings {
                    smart_dashes: false,
                    ..s
                }
            ),
            None
        );
    }

    #[test]
    fn ellipsis_and_arrows() {
        let s = WritingSettings::default();
        assert_eq!(rule("..", "", '.', &s), Some((2, "…".into())));
        assert_eq!(rule(".", "", '.', &s), None);
        assert_eq!(rule("-", "", '>', &s), Some((1, "→".into())));
        assert_eq!(rule("<", "", '-', &s), Some((1, "←".into())));
    }

    #[test]
    fn curly_quotes_and_apostrophes() {
        let s = WritingSettings::default();
        assert_eq!(rule("", "", '"', &s), Some((0, "“".into())));
        assert_eq!(rule("She said ", "", '"', &s), Some((0, "“".into())));
        assert_eq!(rule("She said “hello", "", '"', &s), Some((0, "”".into())));
        assert_eq!(rule("(", "", '"', &s), Some((0, "“".into())));

        assert_eq!(rule("", "80s", '\'', &s), None);
        assert_eq!(rule("don", "t", '\'', &s), None);
        assert_eq!(rule("", "", '\'', &s), Some((0, "‘".into())));
        assert_eq!(rule("It was ", "", '\'', &s), Some((0, "‘".into())));
        assert_eq!(rule("‘hello", "", '\'', &s), Some((0, "’".into())));
    }

    #[test]
    fn spanish_quote_style_and_guillemets() {
        let s = WritingSettings {
            quote_style: QuoteStyle::Spanish,
            ..WritingSettings::default()
        };
        assert_eq!(rule("", "", '"', &s), Some((0, "«".into())));
        assert_eq!(rule("dijo «hola", "", '"', &s), Some((0, "»".into())));
        assert_eq!(rule("", "", '\'', &s), Some((0, "“".into())));
        assert_eq!(rule("<", "", '<', &s), Some((1, "«".into())));
        assert_eq!(rule(">", "", '>', &s), Some((1, "»".into())));
    }

    #[test]
    fn symbols_and_disabled_rules() {
        let s = WritingSettings::default();
        assert_eq!(rule("(", "", 'c', &s), Some((1, "©".into())));
        assert_eq!(rule("(t", "", 'm', &s), Some((2, "™".into())));
        assert_eq!(rule("(c", "", ')', &s), None);

        let off = WritingSettings {
            smart_quotes: false,
            smart_ellipsis: false,
            smart_symbols: false,
            smart_guillemets: false,
            ..s
        };
        assert_eq!(rule("", "", '"', &off), None);
        assert_eq!(rule("..", "", '.', &off), None);
        assert_eq!(rule("<", "", '<', &off), None);
        assert_eq!(rule("(", "", 'c', &off), None);
    }

    #[test]
    fn new_paragraph_indent_rules() {
        assert_eq!(indent_for_new_line("Some prose", "\t"), Some("\t"));
        assert_eq!(indent_for_new_line("\t", "\t"), None);
        assert_eq!(indent_for_new_line("   ", "\t"), None);
        assert!(should_remove_indent_on_backspace("\t", "\t"));
        assert!(!should_remove_indent_on_backspace("\tword", "\t"));
    }
}
