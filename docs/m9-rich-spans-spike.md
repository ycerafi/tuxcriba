# M9 Design Spike: Per-selection Font Family/Size Rich Spans

Status: design spike (no implementation committed).

## Goal (from roadmap)

M9 (planned) - per-selection font family/size rich spans (design spike first).

User-facing intent (interpreted minimally): allow selecting text and applying a font family and/or font size to that selection (rich spans), while preserving the distraction-free/plain-text workflow where possible.

## Current architecture (why this is a spike)

- Document content is plain text: `tuxcriba_core::DocumentNode.body` is a `String` (`crates/tuxcriba-core/src/model.rs`).
- Editor is plain text: UI uses `iced::widget::text_editor::Content` and stores `EditorState` snapshots as plain `String` (`crates/tuxcriba-ui/src/editor.rs`).
- Editing operations assume plain text: smart typography, tab indent/outdent, replace, search highlights, scrivening composition/reconciliation, and undo/redo all operate on byte/string offsets.
- Persistence/export assumes plain text:
  - `.txt` twin is compiled from plain text (`compile_plain_text`).
  - `.tux` stores the project model (currently plain bodies).
- Iced `text_editor` (0.14) is a plain-text editor widget; it does not expose per-span font family/size styling.

Conclusion: per-selection font family/size spans are not a small UI tweak; they require a text-model + editor + storage design.

## Options

### Option A - Keep plain-text editor, add "block/scene-level" formatting only (not true rich spans)
- Add per-chapter (or per-block) font family/size metadata.
- Pros: small, compatible with current editor/storage.
- Cons: does not satisfy "per-selection" rich spans.

### Option B - Introduce an internal rich-text model, but keep `.txt` twin plain (recommended direction)
- Represent body as plain text + span runs (or a minimal markup) for font family/size.
- Render/edit using a custom rich editor widget (or custom iced widget over cosmic-text) instead of `text_editor`.
- `.txt` twin/export remains prose-only plain text (loses inline font styling by design).
- `.tux` stores rich span data (schema version bump/migration).

Pros:
- Preserves M8 plain `.txt` twin/export contract.
- Keeps project file authoritative.
- Limits scope to two style attributes (family/size).

Cons:
- Requires replacing major editor behaviors (selection, cursor, IME/clipboard, undo/redo, search highlights, tab/indent, scrivenings reconciliation).

### Option C - Use markup in body (Markdown/HTML/custom)
- Store styled text as markup in `body`.
- Pros: single serialized representation.
- Cons: conflicts with "plain text" editing expectations; breaks smart typography/search/offset logic; `.txt` twin would be polluted unless stripped.

## Recommended MVP scope (if/when implemented)

1. **Data model (core/storage)**
   - Add a rich-body representation alongside or replacing `String` body, e.g.:
     - `body_text: String`
     - `spans: Vec<TextSpan>` where `TextSpan { start: usize, end: usize, font_family: Option<String>, font_size_pt: Option<f32> }`
   - Normalize spans (sorted, non-overlapping, merged, clamped to UTF-8 char boundaries).
   - Bump `.tux` format version; migrate old projects (plain body -> empty spans).

2. **Editor (UI) - biggest work**
   - Replace `iced::widget::text_editor` with a custom editor widget capable of styled spans (cosmic-text shaping with per-span attrs).
   - Preserve existing keyboard behavior: typing, selection, undo/redo, smart typography, Tab/Shift+Tab, paste normalization, replace.
   - Search highlights must coexist with font spans.

3. **Scrivenings / All view**
   - All view remains read-only (M8). Composition must map spans with separator offsets or compose per-chapter styled segments.
   - For MVP, consider disabling per-selection styling in All view (already read-only) and only allowing styling in chapter mode.

4. **Export/twin**
   - Keep `.txt` twin/export prose-only plain text (current M8 behavior). Styling is `.tux`-only.

5. **UX**
   - Add minimal controls (e.g. font family picker + font size input) that apply to current selection.
   - Show "mixed" when selection spans multiple values.
   - Provide "Clear formatting" to revert selection to theme/default prose style.

## Risks / open questions

- Iced 0.14 has no built-in rich text editor; custom widget is substantial.
- IME, clipboard (rich paste), accessibility, and bidi/complex scripts need care with cosmic-text.
- Span mapping through smart-quote/dash replacements and multi-step undo must be deterministic.
- Scrivenings reconciliation currently maps plain-text edits back to scene bodies by offsets; rich spans add a second dimension to reconcile.
- Performance: shaping/styling large manuscripts must remain responsive.

## Suggested implementation slices

- **M9a (spike, this):** design doc + data model prototype + format migration sketch (no UI).
- **M9b:** core span model + normalization + serialization/migration tests (no editor yet).
- **M9c:** custom styled editor prototype for a single chapter (no scrivenings, no search highlight integration).
- **M9d:** integrate with undo/redo/smart typography/tab/replace/search.
- **M9e:** scrivenings/all-view span-aware composition and final UX polish.

## Recommendation

Do **not** start by hacking spans into `text_editor::Content`. Start with M9b (span model + `.tux` migration) behind tests, then build a minimal custom cosmic-text editor prototype for single-chapter editing (M9c). Keep `.txt` plain-text twin/export unchanged.