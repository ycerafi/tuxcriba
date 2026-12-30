//! Editor content, cursor context and snapshot-based undo/redo.
//!
//! Smart punctuation, auto-indent and indent-backspace are assembled as a
//! single list of `text_editor::Action`s so each keystroke is one undo step.

use std::sync::Arc;

use iced::widget::text_editor::{Action, Content, Cursor, Edit, Motion, Position};
use tuxcriba_core::{
    indent_for_new_line, position_to_byte_offset, should_remove_indent_on_backspace,
    transform_typed, TextPosition, WritingSettings,
};

pub const MAX_UNDO: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub text: String,
    pub cursor: Position,
}

pub struct EditorState {
    content: Content,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl EditorState {
    pub fn from_text(text: &str) -> Self {
        Self {
            content: Content::with_text(text),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn apply(&mut self, actions: impl IntoIterator<Item = Action>) -> bool {
        let before = self.snapshot();
        for action in actions {
            self.content.perform(action);
        }
        let after = self.snapshot();
        if before.text == after.text {
            return false;
        }
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    /// Apply actions as one undo step, committing them only if `keep` accepts
    /// `(before_text, after_text)`. When rejected, restores the exact previous
    /// text and cursor without touching the undo or redo stacks. Returns `true`
    /// only when a changed edit was kept.
    pub fn apply_if(
        &mut self,
        actions: impl IntoIterator<Item = Action>,
        keep: impl FnOnce(&str, &str) -> bool,
    ) -> bool {
        let before = self.snapshot();
        for action in actions {
            self.content.perform(action);
        }
        let after = self.snapshot();
        if before.text == after.text {
            return false;
        }
        if !keep(&before.text, &after.text) {
            self.restore(before);
            return false;
        }
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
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
    }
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
}
