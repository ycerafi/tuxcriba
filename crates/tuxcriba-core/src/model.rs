//! In-memory manuscript model: a Scrivener-style binder of folders (chapters)
//! and documents (scenes), plus plain-text compilation.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Version of the `.tux` container format produced by this build.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlainTextOptions {
    /// Remove leading tabs/spaces (literal first-line indents) from each line.
    pub strip_indent: bool,
    /// Emit folder titles as plain-text chapter headings.
    pub include_folder_titles: bool,
    /// Extra line inserted between consecutive scenes, e.g. `***`.
    pub scene_separator: String,
}

impl Default for PlainTextOptions {
    fn default() -> Self {
        Self {
            strip_indent: false,
            include_folder_titles: true,
            scene_separator: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    pub plain_text: PlainTextOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BinderNode {
    Folder(FolderNode),
    Document(DocumentNode),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderNode {
    pub id: String,
    pub title: String,
    pub collapsed: bool,
    pub children: Vec<BinderNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TextSpan {
    /// UTF-8 byte start (inclusive).
    pub start: usize,
    /// UTF-8 byte end (exclusive).
    pub end: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size_pt: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentNode {
    pub id: String,
    pub title: String,
    /// Clean UTF-8 prose with LF line endings (no proprietary markup).
    pub body: String,
    pub synopsis: String,
    pub status: String,
    pub label: String,
    /// M9 (foundation): per-selection rich spans for font family/size.
    /// Kept empty for plain chapters; editor rendering support is a later slice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<TextSpan>,
}

impl FolderNode {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            collapsed: false,
            children: Vec::new(),
        }
    }
}

impl DocumentNode {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            body: normalize_newlines(&body.into()),
            synopsis: String::new(),
            status: "Draft".into(),
            label: String::new(),
            spans: Vec::new(),
        }
    }

    pub fn word_count(&self) -> usize {
        count_words(&self.body)
    }

    /// Normalize rich-text spans: clamp to valid UTF-8 boundaries within body,
    /// drop empty/meaningless spans, sort, and merge adjacent compatible spans.
    pub fn normalize_spans(&mut self) {
        let len = self.body.len();
        let mut spans: Vec<TextSpan> = self
            .spans
            .drain(..)
            .filter_map(|mut s| {
                if s.start > s.end {
                    std::mem::swap(&mut s.start, &mut s.end);
                }
                s.start = s.start.min(len);
                s.end = s.end.min(len);
                // clamp to char boundaries
                while s.start < s.end && !self.body.is_char_boundary(s.start) {
                    s.start += 1;
                }
                while s.end > s.start && !self.body.is_char_boundary(s.end) {
                    s.end -= 1;
                }
                let has_style = s.font_family.as_ref().is_some_and(|v| !v.trim().is_empty())
                    || s.font_size_pt.is_some();
                if s.start >= s.end || !has_style {
                    return None;
                }
                if let Some(f) = &mut s.font_family {
                    let t = f.trim().to_string();
                    if t.is_empty() {
                        *f = String::new();
                    } else {
                        *f = t;
                    }
                }
                if s.font_family.as_ref().is_some_and(|v| v.is_empty()) {
                    s.font_family = None;
                }
                Some(s)
            })
            .collect();
        spans.sort_by(|a, b| a.start.cmp(&b.start).then(a.end.cmp(&b.end)));
        // merge adjacent/overlapping spans with same style
        let mut merged: Vec<TextSpan> = Vec::new();
        for s in spans {
            if let Some(last) = merged.last_mut() {
                if s.start <= last.end
                    && s.font_family == last.font_family
                    && s.font_size_pt == last.font_size_pt
                {
                    last.end = last.end.max(s.end);
                    continue;
                }
            }
            merged.push(s);
        }
        self.spans = merged;
    }
}

impl BinderNode {
    pub fn id(&self) -> &str {
        match self {
            Self::Folder(f) => &f.id,
            Self::Document(d) => &d.id,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Folder(f) => &f.title,
            Self::Document(d) => &d.title,
        }
    }

    pub fn title_mut(&mut self) -> &mut String {
        match self {
            Self::Folder(f) => &mut f.title,
            Self::Document(d) => &mut d.title,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub id: String,
    pub title: String,
    pub author: String,
    /// RFC3339 UTC timestamps.
    pub created: String,
    pub modified: String,
    pub binder: Vec<BinderNode>,
    pub settings: ProjectSettings,
}

impl Project {
    /// Create a new project with a single empty chapter.
    pub fn new(title: impl Into<String>) -> Self {
        let now = now_rfc3339();
        Self {
            format_version: FORMAT_VERSION,
            id: new_id(),
            title: title.into(),
            author: String::new(),
            created: now.clone(),
            modified: now,
            binder: vec![BinderNode::Document(DocumentNode::new("Chapter 1", ""))],
            settings: ProjectSettings::default(),
        }
    }

    pub fn touch(&mut self) {
        self.modified = now_rfc3339();
    }

    /// Flatten binder into a chapters-only list (root-level Document nodes).
    ///
    /// M8: the binder is chapters-only. Existing projects that contain folders
    /// or nested documents are normalized by collecting documents in binder
    /// order and dropping folder containers. If the binder becomes empty, a
    /// single empty "Chapter 1" is created.
    pub fn normalize_chapters_only(&mut self) {
        let mut docs: Vec<DocumentNode> = Vec::new();
        fn collect(nodes: Vec<BinderNode>, out: &mut Vec<DocumentNode>) {
            for node in nodes {
                match node {
                    BinderNode::Document(doc) => out.push(doc),
                    BinderNode::Folder(folder) => collect(folder.children, out),
                }
            }
        }
        collect(std::mem::take(&mut self.binder), &mut docs);
        if docs.is_empty() {
            docs.push(DocumentNode::new("Chapter 1", ""));
        }
        self.binder = docs.into_iter().map(BinderNode::Document).collect();
    }

    /// Depth-first iteration over every scene in binder order.
    pub fn documents(&self) -> impl Iterator<Item = &DocumentNode> {
        fn walk<'a>(nodes: &'a [BinderNode], out: &mut Vec<&'a DocumentNode>) {
            for node in nodes {
                match node {
                    BinderNode::Document(doc) => out.push(doc),
                    BinderNode::Folder(folder) => walk(&folder.children, out),
                }
            }
        }
        let mut docs = Vec::new();
        walk(&self.binder, &mut docs);
        docs.into_iter()
    }

    pub fn documents_mut(&mut self) -> impl Iterator<Item = &mut DocumentNode> {
        fn walk<'a>(nodes: &'a mut [BinderNode], out: &mut Vec<&'a mut DocumentNode>) {
            for node in nodes {
                match node {
                    BinderNode::Document(doc) => out.push(doc),
                    BinderNode::Folder(folder) => walk(&mut folder.children, out),
                }
            }
        }
        let mut docs = Vec::new();
        walk(&mut self.binder, &mut docs);
        docs.into_iter()
    }

    pub fn document(&self, id: &str) -> Option<&DocumentNode> {
        self.documents().find(|d| d.id == id)
    }

    pub fn document_mut(&mut self, id: &str) -> Option<&mut DocumentNode> {
        self.documents_mut().find(|d| d.id == id)
    }

    pub fn word_count(&self) -> usize {
        self.documents().map(DocumentNode::word_count).sum()
    }

    pub fn character_count(&self) -> usize {
        self.documents().map(|d| d.body.chars().count()).sum()
    }

    pub fn scene_count(&self) -> usize {
        self.documents().count()
    }

    /// Compile the binder into a single clean plain-text manuscript.
    ///
    /// M8: prose-only export/twin. Folder titles and scene separators are
    /// intentionally ignored; only document prose bodies are emitted, separated
    /// by a single blank line.
    pub fn compile_plain_text(&self, options: &PlainTextOptions) -> String {
        let mut blocks: Vec<String> = Vec::new();

        fn collect(nodes: &[BinderNode], options: &PlainTextOptions, blocks: &mut Vec<String>) {
            for node in nodes {
                match node {
                    BinderNode::Folder(folder) => {
                        collect(&folder.children, options, blocks);
                    }
                    BinderNode::Document(doc) => {
                        let body = normalize_newlines(&doc.body);
                        let body = body.trim_end_matches('\n');
                        let text = if options.strip_indent {
                            body.lines()
                                .map(|line| line.trim_start_matches(['\t', ' ']))
                                .collect::<Vec<_>>()
                                .join("\n")
                        } else {
                            body.to_string()
                        };
                        if !text.is_empty() {
                            blocks.push(text);
                        }
                    }
                }
            }
        }

        collect(&self.binder, options, &mut blocks);

        let mut output = blocks.join("\n\n");
        if !output.is_empty() {
            output.push('\n');
        }
        output
    }

    pub fn validate(&self) -> Result<()> {
        if self.format_version != FORMAT_VERSION {
            return Err(Error::Format(format!(
                "unsupported format version {} (expected {})",
                self.format_version, FORMAT_VERSION
            )));
        }
        if self.id.is_empty() || self.title.trim().is_empty() {
            return Err(Error::Format(
                "project id and title must not be empty".into(),
            ));
        }

        let mut ids = HashSet::new();
        fn walk(nodes: &[BinderNode], ids: &mut HashSet<String>) -> Result<()> {
            for node in nodes {
                let id = node.id();
                if id.is_empty() {
                    return Err(Error::Format("binder node has an empty id".into()));
                }
                if !ids.insert(id.to_string()) {
                    return Err(Error::Format(format!("duplicate binder id {id:?}")));
                }
                if let BinderNode::Folder(folder) = node {
                    walk(&folder.children, ids)?;
                }
            }
            Ok(())
        }
        walk(&self.binder, &mut ids)?;

        for doc in self.documents() {
            if doc.body.contains('\r') || doc.body.contains('\0') {
                return Err(Error::Format(format!(
                    "document {:?} must use LF line endings and contain no NUL bytes",
                    doc.id
                )));
            }
        }
        Ok(())
    }
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Unicode-aware word count (whitespace-delimited tokens containing a letter
/// or digit), suitable for English, Spanish and other scripts.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_project_has_one_empty_scene_and_validates() {
        let project = Project::new("My Novel");
        assert_eq!(project.scene_count(), 1);
        assert_eq!(project.word_count(), 0);
        project.validate().unwrap();
    }

    #[test]
    fn binder_nested_traversal_and_lookup() {
        let mut project = Project::new("My Novel");
        let scene = DocumentNode::new("Scene 1", "Hello world");
        let scene_id = scene.id.clone();
        project.binder = vec![BinderNode::Folder(FolderNode {
            children: vec![
                BinderNode::Document(scene),
                BinderNode::Document(DocumentNode::new("Scene 2", "Second scene")),
            ],
            ..FolderNode::new("Chapter 1")
        })];

        assert_eq!(project.scene_count(), 2);
        assert_eq!(project.word_count(), 4);
        assert_eq!(project.document(&scene_id).unwrap().title, "Scene 1");
        project.document_mut(&scene_id).unwrap().body = "Changed text".into();
        assert_eq!(project.document(&scene_id).unwrap().body, "Changed text");
    }

    #[test]
    fn compiles_plain_text_prose_only() {
        let mut project = Project::new("My Novel");
        project.binder = vec![
            BinderNode::Folder(FolderNode {
                children: vec![
                    BinderNode::Document(DocumentNode::new("A", "\tFirst paragraph.\n")),
                    BinderNode::Document(DocumentNode::new("B", "Second paragraph.")),
                ],
                ..FolderNode::new("Chapter One")
            }),
            BinderNode::Document(DocumentNode::new("Epilogue", "    The end.\r\n")),
        ];

        // M8: prose-only. Folder titles and scene separators are ignored.
        let default = project.compile_plain_text(&PlainTextOptions::default());
        assert_eq!(
            default,
            "\tFirst paragraph.\n\nSecond paragraph.\n\n    The end.\n"
        );

        let cleaned = project.compile_plain_text(&PlainTextOptions {
            strip_indent: true,
            include_folder_titles: false,
            scene_separator: "***".into(),
        });
        assert_eq!(
            cleaned,
            "First paragraph.\n\nSecond paragraph.\n\nThe end.\n"
        );
    }

    #[test]
    fn detects_duplicate_ids_and_bad_newlines() {
        let mut project = Project::new("Test");
        let id = project.binder[0].id().to_string();
        project.binder.push(BinderNode::Document(DocumentNode {
            id,
            ..DocumentNode::new("Dup", "")
        }));
        assert!(project.validate().is_err());

        let mut project = Project::new("Test");
        let id = project.binder[0].id().to_string();
        project.document_mut(&id).unwrap().body = "a\r\nb".into();
        assert!(project.validate().is_err());
    }

    #[test]
    fn count_words_handles_unicode() {
        assert_eq!(count_words("¡Hola, mundo!   —   café y ángel"), 5);
        assert_eq!(count_words("   \n\t  "), 0);
    }

    #[test]
    fn document_spans_default_and_normalize() {
        let mut doc = DocumentNode::new("A", "Hello world");
        assert!(doc.spans.is_empty());
        doc.spans = vec![
            TextSpan {
                start: 6,
                end: 11,
                font_family: Some(" Serif ".into()),
                font_size_pt: Some(18),
            },
            TextSpan {
                start: 0,
                end: 5,
                font_family: Some("Serif".into()),
                font_size_pt: Some(18),
            },
            TextSpan {
                start: 5,
                end: 6,
                font_family: None,
                font_size_pt: None,
            },
            TextSpan {
                start: 100,
                end: 200,
                font_family: Some("X".into()),
                font_size_pt: Some(12),
            },
        ];
        doc.normalize_spans();
        // 0..5 and 6..11 have same style but a gap at 5..6 (space) remains unstyled.
        assert_eq!(doc.spans.len(), 2);
        assert_eq!(doc.spans[0].start, 0);
        assert_eq!(doc.spans[0].end, 5);
        assert_eq!(doc.spans[1].start, 6);
        assert_eq!(doc.spans[1].end, 11);
        assert_eq!(doc.spans[0].font_family.as_deref(), Some("Serif"));
        assert_eq!(doc.spans[0].font_size_pt, Some(18));
    }

    #[test]
    fn document_spans_serde_default_missing_field() {
        let toml = r#"
id = "1"
title = "T"
body = "Hi"
synopsis = ""
status = "Draft"
label = ""
"#;
        let doc: DocumentNode = toml::from_str(toml).unwrap();
        assert!(doc.spans.is_empty());
    }
}
