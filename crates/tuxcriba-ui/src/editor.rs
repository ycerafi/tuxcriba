//! Editor content, cursor context and snapshot-based undo/redo.
//!
//! Smart punctuation, auto-indent and indent-backspace are assembled as a
//! single list of `text_editor::Action`s so each keystroke is one undo step.

use std::sync::Arc;

use iced::widget::text_editor::{Action, Content, Cursor, Edit, Motion, Position};
use tuxcriba_core::{
    byte_offset_to_position, indent_for_new_line, position_to_byte_offset,
    should_remove_indent_on_backspace, transform_typed, TextPosition, WritingSettings,
};

pub const MAX_UNDO: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub text: String,
    pub cursor: Position,
    pub scene_bodies: Option<Vec<(String, String)>>,
}

/// A replacement of `start..end` (byte offsets in the original text) with `insert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeEdit {
    pub start: usize,
    pub end: usize,
    pub insert: String,
}

pub struct EditorState {
    content: Content,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    current_scene_bodies: Option<Vec<(String, String)>>,
}

impl EditorState {
    pub fn from_text(text: &str) -> Self {
        Self {
            content: Content::with_text(text),
            undo: Vec::new(),
            redo: Vec::new(),
            current_scene_bodies: None,
        }
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn apply(&mut self, actions: impl IntoIterator<Item = Action>) -> bool {
        self.edit_if(
            |content| {
                for action in actions {
                    content.perform(action);
                }
            },
            |_before, _after| true,
        )
    }

    pub fn apply_if(
        &mut self,
        actions: impl IntoIterator<Item = Action>,
        keep: impl FnOnce(&str, &str) -> bool,
    ) -> bool {
        self.edit_if(
            |content| {
                for action in actions {
                    content.perform(action);
                }
            },
            keep,
        )
    }

    /// Apply an arbitrary content mutation as one undo step, committing only if
    /// `keep(before_text, after_text)` returns true. Rejected or unchanged edits
    /// restore the exact previous text, cursor and scene-body tag.
    pub fn edit_if(
        &mut self,
        apply: impl FnOnce(&mut Content),
        keep: impl FnOnce(&str, &str) -> bool,
    ) -> bool {
        let before = self.snapshot();
        apply(&mut self.content);
        let after_text = self.text();
        if before.text == after_text {
            self.content.move_to(Cursor {
                position: before.cursor,
                selection: None,
            });
            return false;
        }
        if !keep(&before.text, &after_text) {
            self.restore(before);
            return false;
        }
        self.current_scene_bodies = None;
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    /// Apply byte-range replacements in one undo step.
    pub fn apply_range_edits(&mut self, edits: &[RangeEdit]) -> bool {
        self.edit_if(
            |content| apply_range_edits_to_content(content, edits),
            |_before, _after| true,
        )
    }

    /// Apply a precomputed composed Scrivenings text update tagged with exact
    /// `(doc_id, body)` pairs before and after, so undo/redo never needs to guess
    /// how a multi-scene diff maps back onto individual scenes.
    pub fn apply_scene_bodies(
        &mut self,
        new_text: &str,
        before_scenes: Vec<(String, String)>,
        after_scenes: Vec<(String, String)>,
    ) -> bool {
        if self.text() == new_text {
            return false;
        }
        let caret_offset = self.cursor_offset().min(new_text.len());
        let mut before = self.snapshot();
        before.scene_bodies = Some(before_scenes);
        self.content = Content::with_text(new_text);
        let pos = byte_offset_to_position(new_text, caret_offset);
        self.content.move_to(Cursor {
            position: Position {
                line: pos.line,
                column: pos.column,
            },
            selection: None,
        });
        self.current_scene_bodies = Some(after_scenes);
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    pub fn scene_bodies(&self) -> Option<&[(String, String)]> {
        self.current_scene_bodies.as_deref()
    }

    /// Byte range `(min, max)` of the active selection, or `None` when collapsed.
    pub fn selected_byte_range(&self) -> Option<(usize, usize)> {
        let cursor = self.content.cursor();
        let anchor = cursor.selection?;
        let text = self.text();
        let head_off = position_to_byte_offset(
            &text,
            TextPosition {
                line: cursor.position.line,
                column: cursor.position.column,
            },
        );
        let anchor_off = position_to_byte_offset(
            &text,
            TextPosition {
                line: anchor.line,
                column: anchor.column,
            },
        );
        if head_off == anchor_off {
            None
        } else {
            Some((head_off.min(anchor_off), head_off.max(anchor_off)))
        }
    }

    pub fn perform_motion(&mut self, action: Action) {
        self.content.perform(action);
    }

    /// Place the caret at `position` with no active selection, preserving undo
    /// history and shaped buffer state.
    pub fn move_caret(&mut self, position: Position) {
        if self.content.cursor().selection.is_some() {
            self.content.perform(Action::Move(Motion::Right));
        }
        self.content.move_to(Cursor {
            position,
            selection: None,
        });
    }

    /// Select `start..end` with the head (caret) at `start` so the editor scrolls
    /// to the start of the range. Undo/redo stacks are unaffected.
    pub fn select_range(&mut self, start: Position, end: Position) {
        if start == end {
            self.move_caret(start);
            return;
        }
        if self.content.cursor().selection.is_some() {
            self.content.perform(Action::Move(Motion::Right));
        }
        // Moving head to `end` and then to `start` (`start != end`) guarantees
        // `set_cursor` observes a change, setting `cursor_moved = true` so the
        // next layout pass scrolls `start` into view.
        self.content.move_to(Cursor {
            position: end,
            selection: None,
        });
        self.content.move_to(Cursor {
            position: start,
            selection: Some(end),
        });
    }

    /// Byte offset of the caret position from the start of the buffer.
    pub fn cursor_offset(&self) -> usize {
        let pos = self.content.cursor().position;
        position_to_byte_offset(
            &self.text(),
            TextPosition {
                line: pos.line,
                column: pos.column,
            },
        )
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.restore(previous);
        self.redo.push(current);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.restore(next);
        self.undo.push(current);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn text(&self) -> String {
        self.content.text()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text(),
            cursor: self.content.cursor().position,
            scene_bodies: self.current_scene_bodies.clone(),
        }
    }

    pub fn has_selection(&self) -> bool {
        self.content.cursor().selection.is_some()
    }

    /// Text before and after the cursor on the current logical line.
    /// `cursor.position.column` is a byte index into `cosmic_text::BufferLine`.
    pub fn line_context(&self) -> (String, String) {
        let position = self.content.cursor().position;
        let line = self
            .content
            .line(position.line)
            .map(|l| l.text.into_owned())
            .unwrap_or_default();
        let mut column = position.column.min(line.len());
        while column > 0 && !line.is_char_boundary(column) {
            column -= 1;
        }
        let (before, after) = line.split_at(column);
        (before.to_string(), after.to_string())
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.content = Content::with_text(&snapshot.text);
        self.content.move_to(Cursor {
            position: snapshot.cursor,
            selection: None,
        });
        self.current_scene_bodies = snapshot.scene_bodies;
    }
}

fn floor_char_boundary(text: &str, mut offset: usize) -> usize {
    offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Sort and sanitize byte-range edits: clamp to text length and char boundaries
/// and drop overlapping entries (keeping the earliest in document order).
pub fn normalize_range_edits(text: &str, edits: &[RangeEdit]) -> Vec<RangeEdit> {
    let mut normalized: Vec<RangeEdit> = edits
        .iter()
        .map(|edit| {
            let start = floor_char_boundary(text, edit.start);
            let end = floor_char_boundary(text, edit.end).max(start);
            RangeEdit {
                start,
                end,
                insert: edit.insert.clone(),
            }
        })
        .collect();
    normalized.sort_by_key(|edit| (edit.start, edit.end));
    let mut out: Vec<RangeEdit> = Vec::with_capacity(normalized.len());
    for edit in normalized {
        if let Some(last) = out.last() {
            if edit.start < last.end {
                continue;
            }
        }
        out.push(edit);
    }
    out
}

/// Pure string splice applying all non-overlapping range edits in one pass.
pub fn apply_edits_to_string(text: &str, edits: &[RangeEdit]) -> String {
    let normalized = normalize_range_edits(text, edits);
    if normalized.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for edit in &normalized {
        if edit.start < cursor {
            continue;
        }
        out.push_str(&text[cursor..edit.start]);
        out.push_str(&edit.insert);
        cursor = edit.end;
    }
    out.push_str(&text[cursor..]);
    out
}

fn move_content_caret(content: &mut Content, position: Position) {
    if content.cursor().selection.is_some() {
        content.perform(Action::Move(Motion::Right));
    }
    content.move_to(Cursor {
        position,
        selection: None,
    });
}

/// Perform non-overlapping byte-range edits on an `iced` `Content` in reverse
/// document order so original positions stay exact, then place the caret after
/// the first (document-order) edit.
pub fn apply_range_edits_to_content(content: &mut Content, edits: &[RangeEdit]) {
    let before_text = content.text();
    let normalized = normalize_range_edits(&before_text, edits);
    if normalized.is_empty() {
        return;
    }
    for edit in normalized.iter().rev() {
        let s = byte_offset_to_position(&before_text, edit.start);
        let e = byte_offset_to_position(&before_text, edit.end);
        let start = Position {
            line: s.line,
            column: s.column,
        };
        let end = Position {
            line: e.line,
            column: e.column,
        };
        if content.cursor().selection.is_some() {
            content.perform(Action::Move(Motion::Right));
        }
        content.move_to(Cursor {
            position: end,
            selection: None,
        });
        if start != end {
            content.move_to(Cursor {
                position: start,
                selection: Some(end),
            });
        }
        content.perform(Action::Edit(Edit::Paste(Arc::new(edit.insert.clone()))));
    }

    let first = &normalized[0];
    let current_text = content.text();
    let target = (first.start + first.insert.len()).min(current_text.len());
    let p = byte_offset_to_position(&current_text, target);
    move_content_caret(
        content,
        Position {
            line: p.line,
            column: p.column,
        },
    );
}

fn line_start_at(text: &str, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    match text[..offset].rfind('\n') {
        Some(idx) => idx + 1,
        None => 0,
    }
}

/// Line-start byte offsets of every line touched by the selection, or of the
/// caret's line when `selection` is collapsed/None. When `selection` ends right
/// at a line start (`e == line_start`), that trailing unselected line is excluded.
fn selected_line_starts(
    text: &str,
    selection: Option<(usize, usize)>,
    caret_offset: usize,
) -> Vec<usize> {
    let (s, e) = match selection.filter(|(s, e)| s < e) {
        Some((s, e)) => (floor_char_boundary(text, s), floor_char_boundary(text, e)),
        None => {
            let c = floor_char_boundary(text, caret_offset);
            (c, c)
        }
    };
    let first_ls = line_start_at(text, s);
    let last_probe = if e > s && line_start_at(text, e) == e {
        e.saturating_sub(1)
    } else {
        e
    };
    let last_ls = line_start_at(text, last_probe);

    let mut starts = Vec::new();
    let mut pos = first_ls;
    loop {
        starts.push(pos);
        if pos >= last_ls {
            break;
        }
        match text[pos..].find('\n') {
            Some(rel) => pos += rel + 1,
            None => break,
        }
    }
    starts
}

fn line_start_allowed(spans: &[(usize, usize)], pos: usize) -> bool {
    spans
        .iter()
        .any(|&(ss, se)| pos >= ss && (pos < se || (pos == ss && ss == se)))
}

/// Tab edits: with a non-collapsed selection, prepend `unit` at the start of
/// every selected line; with no selection, insert `unit` at `caret_offset`.
/// When `allowed_spans` is given (Scrivenings scene spans), line starts outside
/// scene bodies (separator lines) and carets outside scenes are never touched.
pub fn indent_range_edits(
    text: &str,
    selection: Option<(usize, usize)>,
    caret_offset: usize,
    unit: &str,
    allowed_spans: Option<&[(usize, usize)]>,
) -> Vec<RangeEdit> {
    if unit.is_empty() {
        return Vec::new();
    }
    if selection.is_some_and(|(s, e)| s < e) {
        return selected_line_starts(text, selection, caret_offset)
            .into_iter()
            .filter(|&pos| allowed_spans.is_none_or(|spans| line_start_allowed(spans, pos)))
            .map(|pos| RangeEdit {
                start: pos,
                end: pos,
                insert: unit.to_string(),
            })
            .collect();
    }
    let pos = floor_char_boundary(text, caret_offset);
    let allowed = allowed_spans
        .map(|spans| spans.iter().any(|&(ss, se)| pos >= ss && pos <= se))
        .unwrap_or(true);
    if allowed {
        vec![RangeEdit {
            start: pos,
            end: pos,
            insert: unit.to_string(),
        }]
    } else {
        Vec::new()
    }
}

/// Shift+Tab edits: on selected lines (or the current line when there is no
/// selection), remove one leading `\t` or up to `tab_width` leading spaces.
/// Separator lines in Scrivenings are never modified.
pub fn outdent_range_edits(
    text: &str,
    selection: Option<(usize, usize)>,
    caret_offset: usize,
    tab_width: usize,
    allowed_spans: Option<&[(usize, usize)]>,
) -> Vec<RangeEdit> {
    let max_spaces = tab_width.clamp(1, 16);
    let mut edits = Vec::new();
    for pos in selected_line_starts(text, selection, caret_offset) {
        if !allowed_spans.is_none_or(|spans| line_start_allowed(spans, pos)) {
            continue;
        }
        let rest = &text[pos..];
        if rest.starts_with('\t') {
            edits.push(RangeEdit {
                start: pos,
                end: pos + 1,
                insert: String::new(),
            });
        } else {
            let spaces = rest
                .bytes()
                .take_while(|&b| b == b' ')
                .count()
                .min(max_spaces);
            if spaces > 0 {
                edits.push(RangeEdit {
                    start: pos,
                    end: pos + spaces,
                    insert: String::new(),
                });
            }
        }
    }
    edits
}

/// Actions for a single typed character, applying smart typography when enabled.
pub fn typing_actions(
    before: &str,
    after: &str,
    typed: char,
    settings: &WritingSettings,
) -> Vec<Action> {
    match transform_typed(before, after, typed, settings) {
        Some(edit) => {
            let mut actions = vec![Action::Edit(Edit::Backspace); edit.remove_chars];
            actions.push(Action::Edit(Edit::Paste(Arc::new(edit.insert))));
            actions
        }
        None => vec![Action::Edit(Edit::Insert(typed))],
    }
}

/// Actions for Enter, inserting the literal first-line paragraph indent after
/// a non-blank line.
pub fn enter_actions(line_before_cursor: &str, indent: &str) -> Vec<Action> {
    let mut actions = vec![Action::Edit(Edit::Enter)];
    if let Some(indent) = indent_for_new_line(line_before_cursor, indent) {
        if !indent.is_empty() {
            actions.push(Action::Edit(Edit::Paste(Arc::new(indent.to_string()))));
        }
    }
    actions
}

/// Actions for Backspace, removing a whole auto-inserted indent at once.
pub fn backspace_actions(line_before_cursor: &str, indent: &str) -> Vec<Action> {
    if should_remove_indent_on_backspace(line_before_cursor, indent) {
        vec![Action::Edit(Edit::Backspace); indent.chars().count()]
    } else {
        vec![Action::Edit(Edit::Backspace)]
    }
}

/// Actions for replacing the current selection with typed text when smart
/// typography is disabled or a selection is active.
pub fn plain_insert(typed: char) -> Vec<Action> {
    vec![Action::Edit(Edit::Insert(typed))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_dash_replaces_two_hyphens_in_one_action_group() {
        let settings = WritingSettings::default();
        let actions = typing_actions("He said--", "", '-', &settings);
        assert_eq!(
            actions,
            vec![
                Action::Edit(Edit::Backspace),
                Action::Edit(Edit::Paste(Arc::new("—".into()))),
            ]
        );
        assert_eq!(typing_actions("a-", "", 'b', &settings), plain_insert('b'));
    }

    #[test]
    fn smart_quotes_and_ellipsis() {
        let settings = WritingSettings::default();
        assert_eq!(
            typing_actions("", "hello", '"', &settings),
            vec![Action::Edit(Edit::Paste(Arc::new("“".into())))]
        );
        assert_eq!(
            typing_actions("Wait..", "", '.', &settings),
            vec![
                Action::Edit(Edit::Backspace),
                Action::Edit(Edit::Backspace),
                Action::Edit(Edit::Paste(Arc::new("…".into()))),
            ]
        );
    }

    #[test]
    fn enter_inserts_indent_only_after_non_blank_lines() {
        assert_eq!(
            enter_actions("\tA line of prose", "\t"),
            vec![
                Action::Edit(Edit::Enter),
                Action::Edit(Edit::Paste(Arc::new("\t".into()))),
            ]
        );
        assert_eq!(enter_actions("\t", "\t"), vec![Action::Edit(Edit::Enter)]);
        assert_eq!(enter_actions("", "\t"), vec![Action::Edit(Edit::Enter)]);
    }

    #[test]
    fn backspace_removes_entire_auto_indent() {
        assert_eq!(
            backspace_actions("\t", "\t"),
            vec![Action::Edit(Edit::Backspace)]
        );
        assert_eq!(
            backspace_actions("    ", "    "),
            vec![Action::Edit(Edit::Backspace); 4]
        );
        assert_eq!(
            backspace_actions("\tSome text", "\t"),
            vec![Action::Edit(Edit::Backspace)]
        );
    }

    #[test]
    fn editor_applies_typing_actions_and_undoes_them_as_one_step() {
        let settings = WritingSettings::default();
        let mut editor = EditorState::from_text("");

        for _ in 0..2 {
            let (before, after) = editor.line_context();
            editor.apply(typing_actions(&before, &after, '-', &settings));
        }
        assert_eq!(editor.text(), "—");
        assert_eq!(editor.content.cursor().position.column, "—".len());

        // Single Ctrl+Z undoes the whole smart-dash replacement back to one hyphen.
        assert!(editor.undo());
        assert_eq!(editor.text(), "-");
        assert!(editor.undo());
        assert_eq!(editor.text(), "");
        assert!(editor.redo());
        assert_eq!(editor.text(), "-");
        assert!(editor.redo());
        assert_eq!(editor.text(), "—");
        assert!(!editor.redo());
    }

    #[test]
    fn editor_enter_indent_is_a_single_undo_step_with_unicode_text() {
        let mut editor = EditorState::from_text("Café — línea");
        let end_col = "Café — línea".len();
        editor.content.move_to(Cursor {
            position: Position {
                line: 0,
                column: end_col,
            },
            selection: None,
        });

        let (before, _) = editor.line_context();
        assert_eq!(before, "Café — línea");
        editor.apply(enter_actions(&before, "    "));

        assert_eq!(editor.text(), "Café — línea\n    ");
        assert!(editor.undo());
        assert_eq!(editor.text(), "Café — línea");
        assert_eq!(editor.content.cursor().position.column, end_col);
    }

    #[test]
    fn apply_if_rejects_without_polluting_undo_or_redo() {
        let mut editor = EditorState::from_text("Alpha");
        editor.move_caret(Position { line: 0, column: 5 });
        assert!(editor.apply(vec![Action::Edit(Edit::Paste(Arc::new(" beta".into())))]));
        assert_eq!(editor.text(), "Alpha beta");

        // Rejected edit leaves text, cursor, and undo/redo stacks unchanged.
        let kept = editor.apply_if(
            vec![Action::Edit(Edit::Paste(Arc::new(" REJECTED".into())))],
            |_before, _after| false,
        );
        assert!(!kept);
        assert_eq!(editor.text(), "Alpha beta");
        assert!(editor.can_undo());
        assert!(!editor.can_redo());

        // Undo/redo after a rejected edit still step through only kept states.
        assert!(editor.undo());
        assert_eq!(editor.text(), "Alpha");
        assert!(editor.redo());
        assert_eq!(editor.text(), "Alpha beta");
        assert!(!editor.redo());

        // Accepted edit clears redo and pushes exactly one undo entry.
        assert!(
            editor.apply_if(vec![Action::Edit(Edit::Insert('!'))], |before, after| after
                .starts_with(before)
                && after.ends_with('!'),)
        );
        assert_eq!(editor.text(), "Alpha beta!");
        assert!(editor.undo());
        assert_eq!(editor.text(), "Alpha beta");
    }

    #[test]
    fn select_range_and_move_caret_handle_unicode_and_multiline() {
        let text = "Café — línea\nSegunda ñ line\nThird";
        let mut editor = EditorState::from_text(text);
        let start_offset = text.find("ñ line").unwrap();
        let end_offset = start_offset + "ñ line".len();

        let to_pos = |offset: usize| {
            let p = tuxcriba_core::byte_offset_to_position(text, offset);
            Position {
                line: p.line,
                column: p.column,
            }
        };
        editor.select_range(to_pos(start_offset), to_pos(end_offset));
        let cursor = editor.content.cursor();
        assert_eq!(cursor.position, to_pos(start_offset));
        assert_eq!(cursor.selection, Some(to_pos(end_offset)));
        assert_eq!(editor.cursor_offset(), start_offset);

        // Selection actually replaces text in a subsequent edit, proving exact span.
        editor.apply(vec![Action::Edit(Edit::Paste(Arc::new("X".into())))]);
        assert_eq!(editor.text(), "Café — línea\nSegunda X\nThird");

        // `move_caret` clears an active selection and places the caret precisely.
        editor.select_range(to_pos(0), to_pos(5));
        assert!(editor.has_selection());
        let current_text = editor.text();
        let end = tuxcriba_core::byte_offset_to_position(&current_text, current_text.len());
        editor.move_caret(Position {
            line: end.line,
            column: end.column,
        });
        assert!(!editor.has_selection());
        assert_eq!(editor.cursor_offset(), current_text.len());
    }

    #[test]
    fn range_edits_apply_in_one_undo_step_with_unicode() {
        let text = "cat \u{00e9}cat cat\nlast cat";
        let mut editor = EditorState::from_text(text);
        editor.move_caret(Position { line: 1, column: 5 });

        let edits: Vec<RangeEdit> = tuxcriba_core::find_matches(text, "cat", false)
            .into_iter()
            .map(|(start, end)| RangeEdit {
                start,
                end,
                insert: "dog".to_string(),
            })
            .collect();
        assert_eq!(edits.len(), 4);
        assert!(editor.apply_range_edits(&edits));
        assert_eq!(editor.text(), "dog \u{00e9}dog dog\nlast dog");

        assert!(editor.undo());
        assert_eq!(editor.text(), text);
        assert_eq!(editor.cursor_offset(), text.find("last").unwrap() + 5);
        assert!(!editor.can_undo(), "all replacements are one undo step");
        assert!(editor.redo());
        assert_eq!(editor.text(), "dog \u{00e9}dog dog\nlast dog");
    }

    #[test]
    fn apply_edits_to_string_matches_content_transaction() {
        let text = "\u{03b1}\u{03b2}\u{03b3} one two three";
        let a = text.find("one").unwrap();
        let b = text.find("three").unwrap();
        let edits = vec![
            RangeEdit {
                start: a,
                end: a + 3,
                insert: "1".into(),
            },
            RangeEdit {
                start: b,
                end: b + 5,
                insert: "\u{2014} 3".into(),
            },
        ];
        let expected = apply_edits_to_string(text, &edits);
        assert_eq!(expected, "\u{03b1}\u{03b2}\u{03b3} 1 two \u{2014} 3");

        let mut editor = EditorState::from_text(text);
        // `Position.column` is a byte column: the 3 Greek letters take 6 bytes.
        editor.select_range(
            Position { line: 0, column: 0 },
            Position { line: 0, column: 6 },
        );
        assert_eq!(editor.selected_byte_range(), Some((0, 6)));
        assert!(editor.apply_range_edits(&edits));
        assert_eq!(editor.text(), expected);
        assert!(editor.undo());
        assert_eq!(editor.text(), text);
    }

    #[test]
    fn indent_and_outdent_lines_handle_selection_and_caret() {
        // Collapsed caret inserts unit at caret, not line start.
        let edits = indent_range_edits("ab\ncd", None, 1, "\t", None);
        assert_eq!(apply_edits_to_string("ab\ncd", &edits), "a\tb\ncd");

        // Multi-line selection indents each line once; trailing line-start excluded.
        let text = "one\ntwo\nthree\n";
        let edits = indent_range_edits(text, Some((0, 8)), 0, "  ", None);
        assert_eq!(
            apply_edits_to_string(text, &edits),
            "  one\n  two\nthree\n",
            "offset 8 is start of 'three', excluded when selection ends there"
        );

        let mut editor = EditorState::from_text(text);
        let all = editor.selected_byte_range();
        assert_eq!(all, None);
        let sel = (0, 14);
        let edits = indent_range_edits(text, Some(sel), 0, "  ", None);
        assert!(editor.apply_range_edits(&edits));
        assert_eq!(editor.text(), "  one\n  two\n  three\n");
        assert!(editor.undo());
        assert_eq!(editor.text(), text);
        assert!(!editor.can_undo());

        // Outdent removes a tab or up to tab_width spaces per line.
        let text = "\talpha\n      beta\n   gamma\ndelta";
        let out = outdent_range_edits(text, Some((0, text.len())), 0, 4, None);
        assert_eq!(
            apply_edits_to_string(text, &out),
            "alpha\n  beta\ngamma\ndelta"
        );

        // Outdent on current line with collapsed caret.
        let out = outdent_range_edits("    indented line", None, 7, 2, None);
        assert_eq!(
            apply_edits_to_string("    indented line", &out),
            "  indented line"
        );
    }

    #[test]
    fn indent_and_outdent_never_touch_scrivening_separators() {
        let scriv = tuxcriba_core::Scrivening::compose([("1", "alpha"), ("2", "beta")]);
        assert_eq!(scriv.text, "alpha\n\n***\n\nbeta");
        let span_ranges: Vec<(usize, usize)> =
            scriv.spans.iter().map(|s| (s.start, s.end)).collect();

        let edits = indent_range_edits(
            &scriv.text,
            Some((0, scriv.text.len())),
            0,
            "\t",
            Some(&span_ranges),
        );
        let indented = apply_edits_to_string(&scriv.text, &edits);
        assert_eq!(indented, "\talpha\n\n***\n\n\tbeta");

        let out = outdent_range_edits(
            &indented,
            Some((0, indented.len())),
            0,
            4,
            Some(&span_ranges),
        );
        assert_eq!(apply_edits_to_string(&indented, &out), scriv.text);

        // Caret sitting inside the separator cannot insert into it.
        let star = scriv.text.find('*').unwrap();
        assert!(indent_range_edits(&scriv.text, None, star, "\t", Some(&span_ranges)).is_empty());
        assert!(outdent_range_edits(&scriv.text, None, star + 1, 4, Some(&span_ranges)).is_empty());
    }

    #[test]
    fn scene_body_snapshots_drive_exact_undo_redo_across_mixed_edits() {
        let t0 = "alpha\n\n***\n\nbeta";
        let t1 = "ALPHA\n\n***\n\nBETA";
        let b0 = vec![("1".into(), "alpha".into()), ("2".into(), "beta".into())];
        let b1 = vec![("1".into(), "ALPHA".into()), ("2".into(), "BETA".into())];

        let mut ed = EditorState::from_text(t0);
        assert!(ed.apply_scene_bodies(t1, b0.clone(), b1.clone()));
        assert_eq!(ed.scene_bodies(), Some(b1.as_slice()));

        assert!(ed.undo());
        assert_eq!(ed.text(), t0);
        assert_eq!(ed.scene_bodies(), Some(b0.as_slice()));
        assert!(ed.redo());
        assert_eq!(ed.text(), t1);
        assert_eq!(ed.scene_bodies(), Some(b1.as_slice()));

        // A later ordinary edit clears the scene-body tag on the live state, but
        // the undo snapshots for both t1 and t0 retain exact per-scene bodies.
        ed.move_caret(Position { line: 4, column: 4 });
        assert_eq!(ed.cursor_offset(), t1.len());
        assert!(ed.apply([Action::Edit(Edit::Insert('!'))]));
        assert_eq!(ed.text(), format!("{t1}!"));
        assert!(ed.scene_bodies().is_none());

        assert!(ed.undo());
        assert_eq!(ed.text(), t1);
        assert_eq!(ed.scene_bodies(), Some(b1.as_slice()));

        assert!(ed.undo());
        assert_eq!(ed.text(), t0);
        assert_eq!(ed.scene_bodies(), Some(b0.as_slice()));
    }
}
