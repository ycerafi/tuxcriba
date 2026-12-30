//! Manuscript search with byte-accurate offsets, Unicode-aware case folding,
//! snippet extraction and editor position conversion.

use crate::model::{DocumentNode, Project};

/// A single non-overlapping match inside a scene's `body`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub doc_id: String,
    pub doc_title: String,
    /// Inclusive byte offset into `DocumentNode::body` (always a char boundary).
    pub start: usize,
    /// Exclusive byte offset into `DocumentNode::body` (always a char boundary).
    pub end: usize,
    pub snippet: String,
}

/// A cursor position compatible with `iced::widget::text_editor::Position`:
/// 0-based logical line index and byte `column` within that line (excluding `\n`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextPosition {
    pub line: usize,
    pub column: usize,
}

/// Find non-overlapping byte ranges `(start, end)` of `query` in `body`.
///
/// Case-insensitive matching lowercases each original character individually
/// (so expanding folds like `İ` → `i` + combining dot are handled correctly)
/// and maps matches back to original character boundaries in `body`.
pub fn find_matches(body: &str, query: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return body
            .match_indices(query)
            .map(|(s, m)| (s, s + m.len()))
            .collect();
    }

    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }

    let chars: Vec<(usize, char)> = body.char_indices().collect();
    let lowered: Vec<Vec<char>> = chars
        .iter()
        .map(|(_, c)| c.to_lowercase().collect())
        .collect();

    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut matched_chars = 0;
        let mut stream_idx = 0;
        while stream_idx < needle.len() {
            let Some(part) = lowered.get(i + matched_chars) else {
                break;
            };
            if part.is_empty() {
                matched_chars += 1;
                continue;
            }
            if needle[stream_idx..].starts_with(part.as_slice()) {
                stream_idx += part.len();
                matched_chars += 1;
            } else {
                break;
            }
        }
        if stream_idx == needle.len() && matched_chars > 0 {
            let start = chars[i].0;
            let end_index = i + matched_chars;
            let end = chars.get(end_index).map(|(b, _)| *b).unwrap_or(body.len());
            out.push((start, end));
            i += matched_chars;
        } else {
            i += 1;
        }
    }
    out
}

/// Build a single-line context snippet around `body[start..end]`.
pub fn snippet(body: &str, start: usize, end: usize, context_chars: usize) -> String {
    let mut start = start.min(body.len());
    while start > 0 && !body.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = end.clamp(start, body.len());
    while end > start && !body.is_char_boundary(end) {
        end -= 1;
    }

    let prefix = &body[..start];
    let suffix = &body[end..];

    let prefix_chars: Vec<char> = prefix.chars().collect();
    let before: String = prefix_chars[prefix_chars.len().saturating_sub(context_chars)..]
        .iter()
        .collect();
    let after: String = suffix.chars().take(context_chars).collect();

    let before_trimmed = before.trim_start_matches(|c: char| c.is_whitespace());
    let after_trimmed = after.trim_end_matches(|c: char| c.is_whitespace());

    let mut text = String::new();
    if prefix_chars.len() > context_chars {
        text.push('…');
    }
    text.push_str(before_trimmed);
    text.push_str(&body[start..end]);
    text.push_str(after_trimmed);
    if suffix.chars().count() > context_chars {
        text.push('…');
    }

    // Flatten newlines/tabs into spaces so snippets render on one row.
    text.chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn hit_from(doc: &DocumentNode, start: usize, end: usize) -> SearchHit {
    SearchHit {
        doc_id: doc.id.clone(),
        doc_title: doc.title.clone(),
        start,
        end,
        snippet: snippet(&doc.body, start, end, 32),
    }
}

/// Search every scene's body in binder order.
pub fn search_project(project: &Project, query: &str, case_sensitive: bool) -> Vec<SearchHit> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for doc in project.documents() {
        for (start, end) in find_matches(&doc.body, query, case_sensitive) {
            hits.push(hit_from(doc, start, end));
        }
    }
    hits
}

/// Convert a byte offset into `text` into a line/byte-column `TextPosition`.
pub fn byte_offset_to_position(text: &str, offset: usize) -> TextPosition {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let slice = &text[..offset];
    let line = slice.bytes().filter(|&b| b == b'\n').count();
    let column = slice
        .rfind('\n')
        .map(|idx| offset - idx - 1)
        .unwrap_or(offset);
    TextPosition { line, column }
}

/// Inverse of [`byte_offset_to_position`], clamping line/column to valid text
/// boundaries (and never landing inside a multi-byte character).
pub fn position_to_byte_offset(text: &str, position: TextPosition) -> usize {
    let mut line_start = 0;
    let mut remaining = position.line;
    while remaining > 0 && line_start < text.len() {
        match text.as_bytes()[line_start..]
            .iter()
            .position(|&b| b == b'\n')
        {
            Some(rel) => {
                line_start += rel + 1;
                remaining -= 1;
            }
            None => {
                line_start = text.len();
                remaining = 0;
            }
        }
    }
    let rest = &text[line_start..];
    let line_end = line_start + rest.find('\n').unwrap_or(rest.len());
    let mut offset = (line_start + position.column).min(line_end);
    while offset > line_start && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_sensitive_offsets_on_multibyte_text() {
        let body = "Café — sol. Café, luna.";
        let hits = find_matches(body, "Café", true);
        let first_start = 0;
        let second_start = body.rfind("Café").unwrap();
        assert_eq!(
            hits,
            vec![
                (first_start, "Café".len()),
                (second_start, second_start + "Café".len())
            ]
        );
        assert!(find_matches(body, "café", true).is_empty());
        assert!(find_matches(body, "", true).is_empty());
    }

    #[test]
    fn case_insensitive_handles_accents_ñ_and_expanding_lowercase() {
        let body = "¡ÁNGEL! Un ángel cayó sobre el Ángel y el CAFÉ.";
        let hits = find_matches(body, "ángel", false);
        assert_eq!(hits.len(), 3);
        for &(s, e) in &hits {
            assert!(body.is_char_boundary(s) && body.is_char_boundary(e));
            assert_eq!(body[s..e].to_lowercase(), "ángel");
        }
        assert_eq!(&body[hits[0].0..hits[0].1], "ÁNGEL");
        assert_eq!(&body[hits[1].0..hits[1].1], "ángel");
        assert_eq!(&body[hits[2].0..hits[2].1], "Ángel");

        assert_eq!(find_matches("CAFÉ y café", "café", false).len(), 2);
        assert_eq!(find_matches("niño NIÑO niña", "niño", false).len(), 2);

        // 'İ' lowercases to two chars ('i' + U+0307): offsets must still be exact.
        let dotted = "aİb i\u{307} c";
        let dotted_hits = find_matches(dotted, "i\u{307}", false);
        assert_eq!(dotted_hits.len(), 2);
        assert_eq!(&dotted[dotted_hits[0].0..dotted_hits[0].1], "İ");
        assert_eq!(&dotted[dotted_hits[1].0..dotted_hits[1].1], "i\u{307}");
    }

    #[test]
    fn matches_are_non_overlapping_and_multiline_positions_round_trip() {
        assert_eq!(find_matches("aaaa", "aa", true), vec![(0, 2), (2, 4)]);

        let text = "Línea uno\nSegunda — línea\n\nCuarta αβγ";
        for offset in 0..=text.len() {
            let pos = byte_offset_to_position(text, offset);
            if text.is_char_boundary(offset) {
                assert_eq!(
                    position_to_byte_offset(text, pos),
                    offset,
                    "offset {offset}"
                );
            }
        }
        let pos = byte_offset_to_position(text, text.find('α').unwrap());
        assert_eq!(pos.line, 3);
        assert_eq!(position_to_byte_offset(text, pos), text.find('α').unwrap());

        // Non-boundary byte offsets are backed up safely; huge positions clamp.
        let inside = position_to_byte_offset("áé", TextPosition { line: 0, column: 2 });
        assert_eq!(inside, 2);
        assert_eq!(
            position_to_byte_offset(
                text,
                TextPosition {
                    line: 99,
                    column: 99
                }
            ),
            text.len()
        );
        assert_eq!(
            position_to_byte_offset(
                "línea\nsegunda",
                TextPosition {
                    line: 0,
                    column: 99
                }
            ),
            "línea".len()
        );
    }

    #[test]
    fn snippet_is_single_line_char_boundary_safe() {
        let body = format!("{}ángel{}", "ñ".repeat(80), "ü".repeat(80));
        let start = body.find("ángel").unwrap();
        let s = snippet(&body, start, start + "ángel".len(), 10);
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert!(s.contains("ángel"));
        assert!(s.chars().count() < 30);

        let multi = "line one\nline two target\nline three";
        let ts = multi.find("target").unwrap();
        let s2 = snippet(multi, ts, ts + 6, 30);
        assert!(!s2.contains('\n'));
        assert!(s2.contains("target"));

        let search_p = Project::new("Search");
        assert_eq!(search_project(&search_p, "", false), Vec::new());
    }

    #[test]
    fn search_project_walks_binder_order() {
        let mut p = Project::new("Search");
        p.binder = vec![
            crate::BinderNode::Folder(crate::FolderNode {
                children: vec![crate::BinderNode::Document(DocumentNode::new(
                    "Inner", "find me",
                ))],
                ..crate::FolderNode::new("Ch")
            }),
            crate::BinderNode::Document(DocumentNode::new("Outer", "FIND ME")),
        ];
        let hits = search_project(&p, "find me", false);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].doc_title, "Inner");
        assert_eq!(hits[1].doc_title, "Outer");
    }
}
