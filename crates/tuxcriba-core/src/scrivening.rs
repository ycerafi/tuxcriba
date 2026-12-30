//! Multi-scene ("scrivenings") composition and protected-separator reconciliation.
//!
//! Scenes in the active scope are concatenated with a fixed scene-break marker.
//! Scene spans track where each scene's body lives in the composed buffer.
//! Any edit whose replaced byte range lies wholly inside one scene span is a
//! *clean* edit and updates only that scene's `body`. Edits inside separators or
//! crossing a scene break are rejected.

use std::ops::Range;

use crate::model::Project;

pub const SCRIVENING_SEPARATOR: &str = "\n\n***\n\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriveningScope {
    Manuscript,
    Folder(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneSpan {
    pub doc_id: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scrivening {
    pub text: String,
    pub spans: Vec<SceneSpan>,
}

impl Scrivening {
    /// Compose `(doc_id, body)` pairs into a single editable buffer.
    pub fn compose<'a, I>(scenes: I) -> Self
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let items: Vec<(&str, &str)> = scenes.into_iter().collect();
        let mut text = String::new();
        let mut spans = Vec::with_capacity(items.len());
        for (i, (doc_id, body)) in items.iter().enumerate() {
            let start = text.len();
            text.push_str(body);
            let end = text.len();
            spans.push(SceneSpan {
                doc_id: (*doc_id).to_string(),
                start,
                end,
            });
            if i + 1 < items.len() {
                text.push_str(SCRIVENING_SEPARATOR);
            }
        }
        Self { text, spans }
    }

    pub fn compose_from_project(project: &Project, scope: &ScriveningScope) -> Self {
        let docs = project.documents_in_scope(scope);
        Self::compose(docs.into_iter().map(|d| (d.id.as_str(), d.body.as_str())))
    }

    pub fn span_for_doc(&self, doc_id: &str) -> Option<&SceneSpan> {
        self.spans.iter().find(|s| s.doc_id == doc_id)
    }

    /// Which scene owns a cursor sitting at `byte_offset`? Exact scene boundaries
    /// belong to the adjacent scene; inside a separator, the preceding scene is
    /// returned (for status-bar context only).
    pub fn scene_at_offset(&self, byte_offset: usize) -> Option<&SceneSpan> {
        if self.spans.is_empty() {
            return None;
        }
        for span in &self.spans {
            if byte_offset >= span.start && byte_offset <= span.end {
                return Some(span);
            }
        }
        self.spans.iter().rev().find(|s| byte_offset > s.end)
    }

    /// Separator byte ranges in composed order.
    pub fn separator_ranges(&self) -> Vec<Range<usize>> {
        self.spans
            .windows(2)
            .map(|pair| pair[0].end..pair[1].start)
            .collect()
    }
}

impl Project {
    /// Documents covered by a scrivenings scope, in binder order.
    pub fn documents_in_scope(&self, scope: &ScriveningScope) -> Vec<&crate::DocumentNode> {
        match scope {
            ScriveningScope::Manuscript => self.documents().collect(),
            ScriveningScope::Folder(id) => match self.node(id) {
                Some(crate::BinderNode::Folder(folder)) => folder.documents(),
                Some(crate::BinderNode::Document(doc)) => vec![doc],
                None => self.documents().collect(),
            },
        }
    }
}

/// Compute `(del_start, del_end, insert)` such that replacing `before[del_start..del_end]`
/// with `insert` yields `after`. Both byte offsets are guaranteed UTF-8 char boundaries.
pub fn diff_span<'a>(before: &str, after: &'a str) -> (usize, usize, &'a str) {
    if before == after {
        return (before.len(), before.len(), "");
    }
    let b = before.as_bytes();
    let a = after.as_bytes();
    let max_prefix = b.len().min(a.len());
    let mut p = 0;
    while p < max_prefix && b[p] == a[p] {
        p += 1;
    }
    while p > 0 && (!before.is_char_boundary(p) || !after.is_char_boundary(p)) {
        p -= 1;
    }

    let max_suffix = max_prefix - p;
    let mut s = 0;
    while s < max_suffix && b[b.len() - 1 - s] == a[a.len() - 1 - s] {
        s += 1;
    }
    while s > 0 && (!before.is_char_boundary(b.len() - s) || !after.is_char_boundary(a.len() - s)) {
        s -= 1;
    }

    (p, b.len() - s, &after[p..a.len() - s])
}

/// Classify an edit to a composed scrivenings buffer.
///
/// Returns `Some(changes)` with `(doc_id, new_body)` updates (at most one scene
/// is touched; empty `vec![]` when text is unchanged) when the edit is clean.
/// Returns `None` when the edit modifies a scene separator or crosses a scene break.
pub fn reconcile_edit(before: &Scrivening, after_text: &str) -> Option<Vec<(String, String)>> {
    if before.text == after_text {
        return Some(Vec::new());
    }
    let (del_start, del_end, insert) = diff_span(&before.text, after_text);
    if del_end < del_start || del_end > before.text.len() {
        return None;
    }
    if let Some(span) = before
        .spans
        .iter()
        .find(|span| span.start <= del_start && del_end <= span.end)
    {
        if let Some(changes) =
            apply_scene_splice(&before.text, span, del_start, del_end, insert, after_text)
        {
            return Some(changes);
        }
    }

    // Boundary-aligned edits: `diff_span` can align inserted or deleted newlines
    // against the separator's own newlines and shift the computed range across
    // `span.end` (e.g. pressing Enter with indent — or later undoing it — at the
    // exact end of a scene). Search for an equivalent splice `(p, q, ins)` wholly
    // inside one scene span. With `shift = after_len - before_len`, `cp` = longest
    // common prefix and `cs` = longest common suffix, valid `(p, q)` satisfy
    // `p <= cp`, `q >= before_len - cs`, and `p <= q + shift <= before_len + shift`.
    let before_len = before.text.len();
    let after_len = after_text.len();
    let shift = after_len as isize - before_len as isize;
    let b = before.text.as_bytes();
    let a = after_text.as_bytes();
    let mut cp = 0;
    let max_common = before_len.min(after_len);
    while cp < max_common && b[cp] == a[cp] {
        cp += 1;
    }
    let mut cs = 0;
    while cs < before_len && b[before_len - 1 - cs] == a[after_len - 1 - cs] {
        cs += 1;
    }
    let lo = before_len - cs;
    let hi = cp;
    let window = shift.unsigned_abs() + 16;

    let mut spans: Vec<&SceneSpan> = before.spans.iter().collect();
    spans.sort_by_key(|span| {
        let mid = (span.start + span.end) / 2;
        del_start.abs_diff(mid)
    });

    for span in spans {
        let p_start = span
            .start
            .max(del_start.saturating_sub(window))
            .min(span.end);
        let p_end = span.end.min(hi).min(del_start.saturating_add(window));
        if p_start > p_end {
            continue;
        }
        for p in p_start..=p_end {
            if !before.text.is_char_boundary(p) || !after_text.is_char_boundary(p) {
                continue;
            }
            let q_min = lo
                .max(span.start)
                .max(del_end.saturating_sub(window))
                .min(span.end);
            let q_max = span.end.min(del_end.saturating_add(window)).min(before_len);
            if q_min > q_max {
                continue;
            }
            for q in q_min..=q_max {
                let after_end = q as isize + shift;
                if after_end < p as isize || after_end > after_len as isize {
                    continue;
                }
                let after_end = after_end as usize;
                if !before.text.is_char_boundary(q) || !after_text.is_char_boundary(after_end) {
                    continue;
                }
                let local_insert = &after_text[p..after_end];
                if let Some(changes) =
                    apply_scene_splice(&before.text, span, p, q, local_insert, after_text)
                {
                    return Some(changes);
                }
            }
        }
    }

    None
}

fn apply_scene_splice(
    before_text: &str,
    span: &SceneSpan,
    del_start: usize,
    del_end: usize,
    insert: &str,
    after_text: &str,
) -> Option<Vec<(String, String)>> {
    if span.start > del_start || del_end > span.end || del_end > before_text.len() {
        return None;
    }
    let old_body = &before_text[span.start..span.end];
    let local_start = del_start - span.start;
    let local_end = del_end - span.start;
    let mut new_body =
        String::with_capacity(old_body.len() - (local_end - local_start) + insert.len());
    new_body.push_str(&old_body[..local_start]);
    new_body.push_str(insert);
    new_body.push_str(&old_body[local_end..]);
    if new_body.contains('\r') || new_body.contains('\0') {
        return None;
    }

    // Verify that splicing the updated scene body reproduces `after_text` byte-for-byte.
    let mut spliced = String::with_capacity(after_text.len());
    spliced.push_str(&before_text[..span.start]);
    spliced.push_str(&new_body);
    spliced.push_str(&before_text[span.end..]);
    if spliced != after_text {
        return None;
    }

    Some(vec![(span.doc_id.clone(), new_body)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Scrivening {
        Scrivening::compose([
            ("d1", "Alpha scene."),
            ("d2", "β scene — línea dos"),
            ("d3", ""),
        ])
    }

    fn body_of(comp: &Scrivening, id: &str) -> String {
        comp.spans
            .iter()
            .find(|s| s.doc_id == id)
            .map(|s| comp.text[s.start..s.end].to_string())
            .unwrap()
    }

    #[test]
    fn composition_tracks_spans_and_separators() {
        let s = sample();
        assert_eq!(
            s.text,
            "Alpha scene.\n\n***\n\nβ scene — línea dos\n\n***\n\n"
        );
        assert_eq!(s.spans.len(), 3);
        assert_eq!(body_of(&s, "d1"), "Alpha scene.");
        assert_eq!(body_of(&s, "d2"), "β scene — línea dos");
        assert_eq!(body_of(&s, "d3"), "");
        assert_eq!(s.separator_ranges().len(), 2);
        assert_eq!(
            s.scene_at_offset(0).map(|sp| sp.doc_id.as_str()),
            Some("d1")
        );
        assert_eq!(
            s.scene_at_offset(s.text.len()).map(|sp| sp.doc_id.as_str()),
            Some("d3")
        );
    }

    #[test]
    fn clean_insert_and_replace_update_only_target_scene() {
        let s = sample();
        let pos = s.text.find("scene.").unwrap();
        let mut after = s.text.clone();
        after.insert_str(pos, "First ");
        let changes = reconcile_edit(&s, &after).expect("clean edit");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].0, "d1");
        assert_eq!(changes[0].1, "Alpha First scene.");

        // Multi-byte insertion and deletion inside scene 2.
        let marker = "β scene — línea dos";
        let m_start = s.text.find(marker).unwrap();
        let del_a = m_start + "β ".len();
        let del_b = del_a + "scene".len();
        let mut after2 = String::new();
        after2.push_str(&s.text[..del_a]);
        after2.push_str("escena");
        after2.push_str(&s.text[del_b..]);
        let changes2 = reconcile_edit(&s, &after2).unwrap();
        assert_eq!(changes2[0].0, "d2");
        assert_eq!(changes2[0].1, "β escena — línea dos");

        // Typing into an empty scene span (zero-width).
        let empty_pos = s.spans[2].start;
        let mut after3 = s.text.clone();
        after3.insert_str(empty_pos, "End!");
        let changes3 = reconcile_edit(&s, &after3).unwrap();
        assert_eq!(changes3, vec![("d3".to_string(), "End!".to_string())]);
    }

    #[test]
    fn smart_dash_undo_style_diff_is_clean() {
        // Simulate `EditorState` after `typing_actions` turns `"dash-"` + `-` into `"dash—"`:
        // relative to `base`, the final buffer differs by replacing scene 2's trailing
        // `'-'` byte (at `bpos - 1 .. bpos`) with `"—"`.
        let base = Scrivening::compose([("a", "x"), ("b", "dash-"), ("c", "y")]);
        let bpos = base.spans[1].end;
        let mut after_smart = base.text.clone();
        after_smart.replace_range(bpos - 1..bpos, "—");
        assert_eq!(
            &after_smart[base.spans[1].start..bpos + "—".len() - 1],
            "dash—"
        );
        let changes = reconcile_edit(&base, &after_smart).unwrap();
        assert_eq!(changes, vec![("b".to_string(), "dash—".to_string())]);
    }

    #[test]
    fn separator_and_cross_scene_edits_are_rejected() {
        let s = sample();
        // Typing inside the separator's `***` line.
        let star = s.text.find('*').unwrap() + 1;
        let mut after = s.text.clone();
        after.insert(star, 'x');
        assert_eq!(reconcile_edit(&s, &after), None);

        // Deleting the newline + separator boundary between scene 1 and separator.
        let s0_end = s.spans[0].end;
        let mut after2 = s.text.clone();
        after2.replace_range(s0_end - 1..s0_end + 2, "");
        assert_eq!(reconcile_edit(&s, &after2), None);

        // Selection spanning two scenes deleted at once.
        let del_a = s.spans[0].end - 3;
        let del_b = s.spans[1].start + 3;
        let mut after3 = s.text.clone();
        after3.replace_range(del_a..del_b, " merged ");
        assert_eq!(reconcile_edit(&s, &after3), None);

        // Backspace right at start of scene 2 (would eat separator newline).
        let s1_start = s.spans[1].start;
        let mut after4 = s.text.clone();
        after4.replace_range(s1_start - 1..s1_start, "");
        assert_eq!(reconcile_edit(&s, &after4), None);

        // Untouched text is a clean no-op.
        assert_eq!(reconcile_edit(&s, &s.text), Some(Vec::new()));
    }

    /// Mirrors `EditorState`'s text-snapshot undo/redo stacks and asserts that
    /// every transition (forward edits, undos, redos) reconciles cleanly.
    struct SimEditor {
        bodies: Vec<(String, String)>,
        comp: Scrivening,
        undo: Vec<(String, Vec<(String, String)>)>,
        redo: Vec<(String, Vec<(String, String)>)>,
    }

    impl SimEditor {
        fn new() -> Self {
            let bodies = vec![
                ("d1".to_string(), "Alpha scene.".to_string()),
                ("d2".to_string(), "β scene — línea dos".to_string()),
                ("d3".to_string(), String::new()),
            ];
            let comp = Self::compose_bodies(&bodies);
            Self {
                bodies,
                comp,
                undo: Vec::new(),
                redo: Vec::new(),
            }
        }

        fn compose_bodies(bodies: &[(String, String)]) -> Scrivening {
            Scrivening::compose(bodies.iter().map(|(i, b)| (i.as_str(), b.as_str())))
        }

        fn apply_editor_text(&mut self, new_text: &str) {
            let changes = reconcile_edit(&self.comp, new_text).expect("clean forward edit");
            self.undo
                .push((self.comp.text.clone(), self.bodies.clone()));
            self.redo.clear();
            for (id, body) in changes {
                self.bodies.iter_mut().find(|p| p.0 == id).unwrap().1 = body;
            }
            self.comp = Self::compose_bodies(&self.bodies);
            assert_eq!(self.comp.text, new_text);
        }

        fn edit_in_scene(
            &mut self,
            scene_id: &str,
            rel_start: usize,
            rel_end: usize,
            insert: &str,
        ) {
            let span = self.comp.span_for_doc(scene_id).unwrap();
            let mut after = self.comp.text.clone();
            after.replace_range(span.start + rel_start..span.start + rel_end, insert);
            self.apply_editor_text(&after);
        }

        fn undo(&mut self) {
            let (prev_text, prev_bodies) = self.undo.pop().unwrap();
            let current_snapshot = (self.comp.text.clone(), self.bodies.clone());
            let changes =
                reconcile_edit(&self.comp, &prev_text).expect("undo transition reconciles cleanly");
            assert!(changes.len() <= 1);
            for (id, body) in changes {
                self.bodies.iter_mut().find(|p| p.0 == id).unwrap().1 = body;
            }
            assert_eq!(self.bodies, prev_bodies);
            self.comp = Self::compose_bodies(&self.bodies);
            assert_eq!(self.comp.text, prev_text);
            self.redo.push(current_snapshot);
        }

        fn redo(&mut self) {
            let (next_text, next_bodies) = self.redo.pop().unwrap();
            let current_snapshot = (self.comp.text.clone(), self.bodies.clone());
            let changes =
                reconcile_edit(&self.comp, &next_text).expect("redo transition reconciles cleanly");
            assert!(changes.len() <= 1);
            for (id, body) in changes {
                self.bodies.iter_mut().find(|p| p.0 == id).unwrap().1 = body;
            }
            assert_eq!(self.bodies, next_bodies);
            self.comp = Self::compose_bodies(&self.bodies);
            assert_eq!(self.comp.text, next_text);
            self.undo.push(current_snapshot);
        }
    }

    #[test]
    fn typing_and_undo_redo_chain_preserves_cleanliness() {
        let mut sim = SimEditor::new();
        let initial_text = sim.comp.text.clone();
        let initial_bodies = sim.bodies.clone();

        sim.edit_in_scene("d1", 11, 11, "\n\tNew para --");
        // Simulate smart dash `--` -> `—` right after the above.
        let dash_pos = sim.comp.text.find("--").unwrap();
        let mut after_dash = sim.comp.text.clone();
        after_dash.replace_range(dash_pos..dash_pos + 2, "—");
        sim.apply_editor_text(&after_dash);

        sim.edit_in_scene("d2", 0, 0, "Nota: ");
        sim.edit_in_scene("d2", 6, 6, "\n\n\tSegunda línea");
        sim.edit_in_scene("d3", 0, 0, "Cierre final 🦀");
        sim.edit_in_scene("d3", 0, 5, "");
        let after_edits_text = sim.comp.text.clone();

        // Undo 4 steps, branch with a new edit (clears redo), then undo all and redo all.
        sim.undo();
        sim.undo();
        sim.undo();
        sim.undo();
        sim.edit_in_scene("d1", 0, 5, "BETA");
        let branched_text = sim.comp.text.clone();
        let mut steps = 0;
        while !sim.undo.is_empty() {
            sim.undo();
            steps += 1;
            assert!(steps < 50);
        }
        assert_eq!(sim.comp.text, initial_text);
        assert_eq!(sim.bodies, initial_bodies);

        while !sim.redo.is_empty() {
            sim.redo();
        }
        assert_eq!(sim.comp.text, branched_text);

        // Fresh chain undone to start and redone back to `after_edits_text`.
        let mut sim2 = SimEditor::new();
        sim2.edit_in_scene("d1", 11, 11, " only scene 1 changes");
        sim2.edit_in_scene("d2", 0, 0, "Prefix ");
        let target_text = sim2.comp.text.clone();
        assert_ne!(target_text, after_edits_text);
        sim2.undo();
        sim2.undo();
        assert_eq!(sim2.comp.text, initial_text);
        assert_eq!(sim2.bodies, initial_bodies);
        sim2.redo();
        sim2.redo();
        assert_eq!(sim2.comp.text, target_text);
    }

    #[test]
    fn enter_at_scene_end_is_clean_but_separator_deletions_are_not() {
        let s = Scrivening::compose([("a", "First"), ("b", "Second")]);
        let end_a = s.spans[0].end;
        // Enter + 4-space indent at the exact end of scene A.
        let mut after = String::new();
        after.push_str(&s.text[..end_a]);
        after.push_str("\n    ");
        after.push_str(&s.text[end_a..]);
        let changes = reconcile_edit(&s, &after).expect("enter at scene end is clean");
        assert_eq!(changes, vec![("a".to_string(), "First\n    ".to_string())]);

        // Composed result with that edit round-trips back to original on undo,
        // even though the trailing newline aligns with the separator newline.
        let edited = Scrivening::compose([("a", "First\n\t"), ("b", "Second")]);
        let undo_changes = reconcile_edit(&edited, &s.text).expect("undo enter is clean");
        assert_eq!(undo_changes, vec![("a".to_string(), "First".to_string())]);

        // Forward Delete at end of scene A would eat separator newline: rejected.
        let mut del_after = s.text.clone();
        del_after.replace_range(end_a..end_a + 1, "");
        assert_eq!(reconcile_edit(&s, &del_after), None);

        // Backspace at start of scene B would eat separator newline: rejected.
        let start_b = s.spans[1].start;
        let mut bs_after = s.text.clone();
        bs_after.replace_range(start_b - 1..start_b, "");
        assert_eq!(reconcile_edit(&s, &bs_after), None);
    }

    #[test]
    fn diff_span_respects_char_boundaries() {
        let cases = [
            ("", "hola"),
            ("hola", ""),
            ("áé", "àé"),
            ("Café — mundo", "Café — mundo!"),
            ("ab🦀cd", "ab🦊cd"),
            ("same", "same"),
        ];
        for (b, a) in cases {
            let (ds, de, ins) = diff_span(b, a);
            assert!(b.is_char_boundary(ds) && b.is_char_boundary(de) && ds <= de);
            assert_eq!(format!("{}{}{}", &b[..ds], ins, &b[de..]), a);
        }
    }

    #[test]
    fn scope_selects_folder_subtree_or_manuscript() {
        let mut p = Project::new("Scopes");
        let a = crate::DocumentNode::new("A", "a");
        let a_id = a.id.clone();
        let f = crate::FolderNode {
            children: vec![crate::BinderNode::Document(a)],
            ..crate::FolderNode::new("F")
        };
        let fid = f.id.clone();
        p.binder = vec![
            crate::BinderNode::Document(crate::DocumentNode::new("B", "b")),
            crate::BinderNode::Folder(f),
        ];
        assert_eq!(p.documents_in_scope(&ScriveningScope::Manuscript).len(), 2);
        assert_eq!(p.documents_in_scope(&ScriveningScope::Folder(fid)).len(), 1);
        assert_eq!(
            p.documents_in_scope(&ScriveningScope::Folder(a_id))[0].title,
            "A"
        );
        // Missing folder falls back to full manuscript.
        assert_eq!(
            p.documents_in_scope(&ScriveningScope::Folder("gone".into()))
                .len(),
            2
        );
    }
}
