//! Custom `text_editor` highlighter that renders search matches even while the
//! prose editor itself is unfocused (e.g. while typing in the search box, where
//! `iced`'s native selection highlight is not drawn), plus focus-mode dimming
//! of non-active lines.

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
    /// Inclusive `(first, last)` buffer line range kept at full opacity in
    /// focus mode; `None` disables focus-mode dimming.
    pub focus_active: Option<(usize, usize)>,
    pub match_color: Color,
    pub current_color: Color,
    /// Precomputed dimmed text color: `colors.text` at `ui.focus_dim` opacity
    /// composited over `colors.editor_background`.
    pub dim_color: Color,
    pub font: Font,
    pub current_font: Font,
}

impl SearchHighlightSettings {
    pub fn new(
        text: &str,
        query: &str,
        case_sensitive: bool,
        current: Option<(usize, usize)>,
        focus_active: Option<(usize, usize)>,
        theme: &Theme,
        font: Font,
    ) -> Self {
        Self {
            query: query.to_string(),
            case_sensitive,
            line_starts: line_starts(text),
            current,
            focus_active,
            match_color: iced_color(theme.colors.accent),
            current_color: iced_color(current_match_color(theme)),
            dim_color: focus_dim_color(theme),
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

        let mut out: Vec<(Range<usize>, MatchStyle)> = Vec::new();

        // Dim span first (normal font so glyph metrics and wrapping never
        // change). Search match spans are appended after it: `cosmic-text`'s
        // `AttrsList::add_span` removes earlier overlapping parts of spans,
        // so search matches stay fully legible on dimmed lines.
        if let Some((active_start, active_end)) = self.settings.focus_active {
            let is_active = line_index >= active_start && line_index <= active_end;
            if !is_active && !line.is_empty() {
                out.push((
                    0..line.len(),
                    MatchStyle {
                        color: self.settings.dim_color,
                        font: self.settings.font,
                    },
                ));
            }
        }

        if self.settings.query.is_empty() {
            return out.into_iter();
        }
        let Some(&line_start) = self.settings.line_starts.get(line_index) else {
            return out.into_iter();
        };

        out.extend(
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
                }),
        );
        out.into_iter()
    }

    fn current_line(&self) -> usize {
        // `iced_graphics::text::Editor::highlight` rebuilds `AttrsList` only for
        // lines `current_line()..=last_visible_line` and returns early when
        // `current_line() > last_visible_line`. Returning `usize::MAX` for an
        // empty query or inactive focus mode would skip rebuilding and leave
        // stale spans behind. `update` resets `next_line` to 0 (and `focus_active`
        // changes whenever the caret's line range changes), so `highlight_line`
        // cleanly rebuilds every visible line.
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

/// Non-active line color: `colors.text` composited at `ui.focus_dim` opacity
/// (`0.0` = invisible against background, `1.0` = full text color).
fn focus_dim_color(theme: &Theme) -> Color {
    let opacity = theme.ui.focus_dim.clamp(0.0, 1.0);
    iced_color(mix(
        theme.colors.text,
        theme.colors.editor_background,
        1.0 - opacity,
    ))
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
            SearchHighlightSettings::new(text, "match", true, None, None, &theme, Font::DEFAULT);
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
        let settings = SearchHighlightSettings::new(
            &text,
            "cat",
            false,
            Some((4, 7)),
            None,
            &theme,
            Font::DEFAULT,
        );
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

    fn simulate_draw_spans(
        h: &mut SearchHighlighter,
        lines: &[&str],
    ) -> Vec<Vec<(Range<usize>, MatchStyle)>> {
        let last_visible = lines.len() - 1;
        let start = h.current_line();
        if start > last_visible {
            return Vec::new();
        }
        (start..=last_visible)
            .map(|i| h.highlight_line(lines[i]).collect())
            .collect()
    }

    #[test]
    fn focus_mode_dims_inactive_lines_only_and_handles_empty_lines() {
        let lines = ["first", "", "third", "fourth"];
        let text = lines.join("\n");
        let mut theme = Theme::default();
        theme.ui.focus_dim = 0.45;
        let expected_dim = iced_color(mix(theme.colors.text, theme.colors.editor_background, 0.55));

        let settings = SearchHighlightSettings::new(
            &text,
            "",
            false,
            None,
            Some((2, 2)),
            &theme,
            Font::DEFAULT,
        );
        let mut h = SearchHighlighter::new(&settings);
        let spans = simulate_draw_spans(&mut h, &lines);
        assert_eq!(spans.len(), 4);

        // Line 0 dimmed over its full byte range with normal (non-bold) font.
        assert_eq!(spans[0].len(), 1);
        assert_eq!(spans[0][0].0, 0..5);
        assert_eq!(spans[0][0].1.color, expected_dim);
        assert_eq!(spans[0][0].1.font, settings.font);
        assert_eq!(spans[0][0].1.font.weight, Weight::Normal);

        // Empty inactive line emits no invalid 0..0 span.
        assert!(spans[1].is_empty());

        // Active caret line is untouched.
        assert!(spans[2].is_empty());

        // Line below caret is dimmed.
        assert_eq!(spans[3].len(), 1);
        assert_eq!(spans[3][0].0, 0..6);
    }

    #[test]
    fn focus_active_selection_range_and_opacity_extremes() {
        let lines = ["l0", "l1", "l2", "l3", "l4"];
        let text = lines.join("\n");

        for theme_name in ["Ink", "Paper"] {
            let mut theme = tuxcriba_theme::ThemeRegistry::builtin()
                .get_or_default(theme_name)
                .clone();
            theme.ui.focus_dim = 0.45;
            let text_color = theme.colors.text;
            let bg = theme.colors.editor_background;

            // Non-active dim color has strictly less contrast than full text
            // on both dark and light themes, and stays distinguishable.
            let dim_theme_color = mix(text_color, bg, 0.55);
            assert_eq!(focus_dim_color(&theme), iced_color(dim_theme_color));
            let full_c = contrast_ratio(text_color, bg);
            let dim_c = contrast_ratio(dim_theme_color, bg);
            assert!(
                dim_c < full_c && dim_c > 1.2,
                "{theme_name}: dim contrast {dim_c} must sit between bg and {full_c}"
            );

            // Selection spanning lines 1..=3 leaves 1, 2, 3 undimmed.
            let settings = SearchHighlightSettings::new(
                &text,
                "",
                false,
                None,
                Some((1, 3)),
                &theme,
                Font::DEFAULT,
            );
            let mut h = SearchHighlighter::new(&settings);
            let spans = simulate_draw_spans(&mut h, &lines);
            let dimmed: Vec<bool> = spans.iter().map(|s| !s.is_empty()).collect();
            assert_eq!(dimmed, vec![true, false, false, false, true]);

            // Opacity extremes: 0.0 -> background color, 1.0 -> text color.
            theme.ui.focus_dim = 0.0;
            assert_eq!(
                focus_dim_color(&theme),
                iced_color(theme.colors.editor_background)
            );
            theme.ui.focus_dim = 1.0;
            assert_eq!(focus_dim_color(&theme), iced_color(theme.colors.text));
        }
    }

    #[test]
    fn search_matches_override_dimming_and_toggling_focus_off_resets_all() {
        let lines = ["alpha cat", "beta cat", "gamma"];
        let text = lines.join("\n");
        let theme = Theme::default();
        // "alpha cat" is 9 bytes + '\n' = 10; line 1's "cat" is local 5..8,
        // so its global range is (15, 18).
        let settings = SearchHighlightSettings::new(
            &text,
            "cat",
            false,
            Some((15, 18)),
            Some((2, 2)),
            &theme,
            Font::DEFAULT,
        );
        let mut h = SearchHighlighter::new(&settings);
        let spans = simulate_draw_spans(&mut h, &lines);

        // Line 0: dim span covers whole line first, then match span 6..9 on top.
        assert_eq!(spans[0].len(), 2);
        assert_eq!(spans[0][0].0, 0..9);
        assert_eq!(spans[0][0].1.color, settings.dim_color);
        assert_eq!(spans[0][1].0, 6..9);
        assert_eq!(spans[0][1].1.color, settings.match_color);

        // Line 1 has the active match (bold + current_color) after dim span.
        assert_eq!(spans[1].len(), 2);
        assert_eq!(spans[1][1].0, 5..8);
        assert_eq!(spans[1][1].1.color, settings.current_color);
        assert_eq!(spans[1][1].1.font, settings.current_font);

        // Line 2 is active: only search spans if matched (no match -> empty).
        assert!(spans[2].is_empty());

        // Moving caret to line 0 updates settings -> `update` resets to line 0.
        let moved = SearchHighlightSettings {
            focus_active: Some((0, 0)),
            ..settings.clone()
        };
        h.update(&moved);
        assert_eq!(h.current_line(), 0);
        let spans_moved = simulate_draw_spans(&mut h, &lines);
        assert_eq!(spans_moved.len(), 3);
        assert_eq!(spans_moved[0].len(), 1, "line 0 active: only search match");
        assert_eq!(spans_moved[0][0].1.color, settings.match_color);
        assert_eq!(
            spans_moved[1].len(),
            2,
            "line 1 now dimmed under search match"
        );

        // Turning focus mode off with search closed rebuilds every line clean.
        let off = SearchHighlightSettings {
            query: String::new(),
            current: None,
            focus_active: None,
            ..settings
        };
        h.update(&off);
        assert_eq!(h.current_line(), 0);
        let cleared = simulate_draw_spans(&mut h, &lines);
        assert_eq!(cleared.len(), 3);
        assert!(cleared.iter().all(|s| s.is_empty()));
    }
}
