//! Custom `text_editor` highlighter that renders search matches even while the
//! prose editor itself is unfocused (e.g. while typing in the search box, where
//! `iced`'s native selection highlight is not drawn).

use std::ops::Range;

use iced::advanced::text::highlighter::{self, Highlighter};
use iced::font::Weight;
use iced::{Color, Font, Theme as IcedTheme};
use tuxcriba_core::find_matches;
use tuxcriba_theme::{Color as ThemeColor, Theme};

use crate::style::iced_color;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHighlightSettings {
    pub query: String,
    pub case_sensitive: bool,
    /// Byte offset in the full buffer where each logical line starts.
    pub line_starts: Vec<usize>,
    /// Global `(start, end)` byte range of the active match, if any.
    pub current: Option<(usize, usize)>,
    pub match_color: Color,
    pub current_color: Color,
    pub font: Font,
    pub current_font: Font,
}

impl SearchHighlightSettings {
    pub fn new(
        text: &str,
        query: &str,
        case_sensitive: bool,
        current: Option<(usize, usize)>,
        theme: &Theme,
        font: Font,
    ) -> Self {
        Self {
            query: query.to_string(),
            case_sensitive,
            line_starts: line_starts(text),
            current,
            match_color: iced_color(theme.colors.accent),
            current_color: iced_color(current_match_color(theme)),
            font,
            current_font: Font {
                weight: Weight::Bold,
                ..font
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchStyle {
    pub color: Color,
    pub font: Font,
}

pub struct SearchHighlighter {
    settings: SearchHighlightSettings,
    next_line: usize,
}

impl Highlighter for SearchHighlighter {
    type Settings = SearchHighlightSettings;
    type Highlight = MatchStyle;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, MatchStyle)>;

    fn new(settings: &Self::Settings) -> Self {
        Self {
            settings: settings.clone(),
            next_line: 0,
        }
    }

    fn update(&mut self, new_settings: &Self::Settings) {
        self.settings = new_settings.clone();
        self.next_line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.next_line = self.next_line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let line_index = self.next_line;
        self.next_line = self.next_line.saturating_add(1);

        if self.settings.query.is_empty() {
            return Vec::new().into_iter();
        }
        let Some(&line_start) = self.settings.line_starts.get(line_index) else {
            return Vec::new().into_iter();
        };

        let out: Vec<(Range<usize>, MatchStyle)> =
            find_matches(line, &self.settings.query, self.settings.case_sensitive)
                .into_iter()
                .map(|(s, e)| {
                    let global = (line_start + s, line_start + e);
                    let is_current = self.settings.current == Some(global);
                    let style = if is_current {
                        MatchStyle {
                            color: self.settings.current_color,
                            font: self.settings.current_font,
                        }
                    } else {
                        MatchStyle {
                            color: self.settings.match_color,
                            font: self.settings.font,
                        }
                    };
                    (s..e, style)
                })
                .collect();
        out.into_iter()
    }

    fn current_line(&self) -> usize {
        // `iced_graphics::text::Editor::highlight` rebuilds `AttrsList` only for
        // lines `current_line()..=last_visible_line` and returns early when
        // `current_line() > last_visible_line`. Returning `usize::MAX` for an
        // empty query therefore skipped rebuilding and left stale highlight
        // spans (colors + Bold) painted after closing search or clearing the
        // query. `highlight_line` emits zero spans when `query` is empty, so
        // returning `next_line` resets every visible line cleanly.
        self.next_line
    }
}

pub fn format_match(style: &MatchStyle, _theme: &IcedTheme) -> highlighter::Format<Font> {
    highlighter::Format {
        color: Some(style.color),
        font: Some(style.font),
    }
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (idx, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn mix(a: ThemeColor, b: ThemeColor, t: f32) -> ThemeColor {
    let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    ThemeColor::rgb(channel(a.r, b.r), channel(a.g, b.g), channel(a.b, b.b))
}

fn contrast_ratio(a: ThemeColor, b: ThemeColor) -> f32 {
    let la = a.relative_luminance();
    let lb = b.relative_luminance();
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Derive a current-match foreground color with WCAG AA contrast against the
/// editor background and a distinct hue from the accent-colored other matches.
fn current_match_color(theme: &Theme) -> ThemeColor {
    let bg = theme.colors.editor_background;
    let base = theme.colors.selection;
    let dark_bg = bg.relative_luminance() < 0.4;
    let target = if dark_bg {
        ThemeColor::rgb(0xff, 0xff, 0xff)
    } else {
        ThemeColor::rgb(0x0a, 0x0a, 0x12)
    };
    for step in 0..=10 {
        let candidate = mix(base, target, step as f32 / 10.0);
        if contrast_ratio(candidate, bg) >= 4.5 {
            return candidate;
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::text_editor::Content;
    use tuxcriba_theme::Theme;

    #[test]
    fn highlighter_matches_content_lines_and_marks_current_bold() {
        let text = "Alpha match\n\nCafé match — α\nLast match\n";
        let content: Content = Content::with_text(text);
        let settings = SearchHighlightSettings::new(
            text,
            "match",
            false,
            None,
            &Theme::default(),
            Font::DEFAULT,
        );
        assert_eq!(settings.line_starts.len(), content.line_count());
        for (i, &start) in settings.line_starts.iter().enumerate() {
            let line = content.line(i).unwrap();
            assert!(text[start..].starts_with(line.text.as_ref()), "line {i}");
            assert!(!line.text.contains('\n'), "BufferLine excludes newline");
        }

        // Current = the third match on line 3.
        let third_match_offset = text.rfind("match").unwrap();
        let settings = SearchHighlightSettings {
            current: Some((third_match_offset, third_match_offset + 5)),
            ..settings
        };
        let mut h = SearchHighlighter::new(&settings);
        assert_eq!(h.current_line(), 0);

        // Mirror `iced_graphics::Editor::highlight`: read `current_line()` once,
        // then feed `lines[current_line..=last]` sequentially into `highlight_line`.
        let last_visible = content.line_count() - 1;
        let start = h.current_line();
        let mut total_spans = 0;
        let mut current_count = 0;
        for line_idx in start..=last_visible {
            let line = content.line(line_idx).unwrap();
            let expected = find_matches(&line.text, "match", false);
            let spans: Vec<_> = h.highlight_line(&line.text).collect();
            assert_eq!(spans.len(), expected.len(), "line {line_idx}");
            for ((range, style), (es, ee)) in spans.iter().zip(&expected) {
                assert_eq!((range.start, range.end), (*es, *ee));
                assert_eq!(&line.text[range.clone()], "match");
                let global = (
                    settings.line_starts[line_idx] + es,
                    settings.line_starts[line_idx] + ee,
                );
                let is_current = Some(global) == settings.current;
                assert_eq!(style.color == settings.current_color, is_current);
                let expected_font = if is_current {
                    settings.current_font
                } else {
                    settings.font
                };
                assert_eq!(style.font, expected_font);
                total_spans += 1;
                if is_current {
                    current_count += 1;
                }
            }
        }
        assert_eq!(total_spans, 3);
        assert_eq!(current_count, 1);
        assert_eq!(h.current_line(), last_visible + 1);
    }

    #[test]
    fn change_line_and_update_reset_cursor_like_iced_lifecycle() {
        let text = "match one\nmatch two\nmatch three";
        let theme = Theme::default();
        let settings =
            SearchHighlightSettings::new(text, "match", true, None, &theme, Font::DEFAULT);
        let mut h = SearchHighlighter::new(&settings);

        // Full pass advances cursor to end.
        let _ = h.highlight_line("match one").collect::<Vec<_>>();
        let _ = h.highlight_line("match two").collect::<Vec<_>>();
        let _ = h.highlight_line("match three").collect::<Vec<_>>();
        assert_eq!(h.current_line(), 3);

        // Buffer edit on line 1 calls `change_line(1)`: next `highlight_line`
        // receives line 1 (slice starts at `current_line()`).
        h.change_line(1);
        assert_eq!(h.current_line(), 1);
        let spans: Vec<_> = h.highlight_line("xx match two").collect();
        assert_eq!(spans[0].0, 3..8);

        // Settings change calls `update`, which must reset line cursor to 0
        // even when the query becomes empty so `iced_graphics` rebuilds
        // `AttrsList` for all visible lines and clears stale highlight spans.
        let new_settings = SearchHighlightSettings {
            query: String::new(),
            current: None,
            ..settings
        };
        h.update(&new_settings);
        assert_eq!(
            h.current_line(),
            0,
            "empty query still rebuilds from line 0"
        );
        assert_eq!(h.highlight_line("anything").count(), 0);
    }

    #[test]
    fn clearing_or_closing_search_resets_attrs_on_all_visible_lines() {
        // Mirror `iced_graphics::text::Editor::highlight`:
        //   let current_line = highlighter.current_line();
        //   if current_line > last_visible_line { return; }
        //   for line in lines[current_line..=last_visible_line] {
        //       let mut list = AttrsList::new(&default_attrs);
        //       for (range, hl) in highlighter.highlight_line(line.text()) { ... }
        //       line.set_attrs_list(list);
        //   }
        fn simulate_draw(h: &mut SearchHighlighter, lines: &[&str]) -> Vec<usize> {
            let last_visible = lines.len() - 1;
            let start = h.current_line();
            if start > last_visible {
                return Vec::new();
            }
            (start..=last_visible)
                .map(|i| h.highlight_line(lines[i]).count())
                .collect()
        }

        let lines = ["the cat sat", "dog and cat", "another cat"];
        let text = lines.join("\n");
        let theme = Theme::default();
        let settings =
            SearchHighlightSettings::new(&text, "cat", false, Some((4, 7)), &theme, Font::DEFAULT);
        let mut h = SearchHighlighter::new(&settings);

        // Initial draw with search open highlights all 3 visible lines.
        let spans_open = simulate_draw(&mut h, &lines);
        assert_eq!(spans_open, vec![1, 1, 1]);

        // Closing search (Esc) or clearing query calls `update` via `diff`.
        let closed_settings = SearchHighlightSettings {
            query: String::new(),
            current: None,
            ..settings.clone()
        };
        h.update(&closed_settings);

        // Draw must visit every visible line (start == 0, NOT skipped) and emit
        // zero spans so every line's `AttrsList` resets to default attributes.
        let spans_closed = simulate_draw(&mut h, &lines);
        assert_eq!(
            spans_closed,
            vec![0, 0, 0],
            "closing search must rebuild every visible line with no spans"
        );

        // Reopen, scroll/change_line, then clear query to empty: lines before
        // `change_line` are untouched by iced's incremental path, so verify the
        // standard update reset (change_line(0) happens via update) covers all.
        h.update(&settings);
        let _ = simulate_draw(&mut h, &lines);
        h.update(&closed_settings);
        assert_eq!(simulate_draw(&mut h, &lines), vec![0, 0, 0]);
    }

    #[test]
    fn current_match_color_is_legible_on_dark_and_light_backgrounds() {
        for bg_hex in [(0x14, 0x15, 0x19), (0xf5, 0xf1, 0xe8)] {
            let mut theme = Theme::default();
            theme.colors.editor_background = ThemeColor::rgb(bg_hex.0, bg_hex.1, bg_hex.2);
            let c = current_match_color(&theme);
            assert!(contrast_ratio(c, theme.colors.editor_background) >= 4.5);
        }
    }
}
