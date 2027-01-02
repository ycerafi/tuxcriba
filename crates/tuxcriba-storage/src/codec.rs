//! `.tux` project container and plain-text twin codec.
//!
//! `.tux` is the authoritative ZIP archive:
//! ```text
//! manifest.json   # version, metadata, settings, checksums
//! binder.json     # chapter/scene tree metadata (bodies are stripped)
//! docs/<id>.txt   # clean UTF-8 body of each scene, LF endings
//! ```
//! The sibling `<name>.txt` is the compiled plain-text manuscript. It is written
//! on every save and can always be regenerated from the authoritative `.tux`.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tuxcriba_core::{
    fs_util, normalize_newlines, BinderNode, DocumentNode, FolderNode, PlainTextOptions, Project,
    ProjectSettings, FORMAT_VERSION,
};
use zip::write::SimpleFileOptions;

use crate::error::{Result, StorageError};
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const PROJECT_EXTENSION: &str = "tux";
pub const PLAIN_TEXT_EXTENSION: &str = "txt";

const MANIFEST_ENTRY: &str = "manifest.json";
const BINDER_ENTRY: &str = "binder.json";
const DOCS_PREFIX: &str = "docs/";

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format_version: u32,
    app_version: String,
    id: String,
    title: String,
    author: String,
    created: String,
    modified: String,
    settings: ProjectSettings,
    binder_sha256: String,
    plain_text_sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct BinderMeta {
    nodes: Vec<BinderNodeMeta>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum BinderNodeMeta {
    Folder(FolderMeta),
    Document(DocumentMeta),
}

#[derive(Debug, Serialize, Deserialize)]
struct FolderMeta {
    id: String,
    title: String,
    collapsed: bool,
    children: Vec<BinderNodeMeta>,
}

#[derive(Debug, Serialize, Deserialize)]
struct DocumentMeta {
    id: String,
    title: String,
    synopsis: String,
    status: String,
    label: String,
}

impl From<&Project> for BinderMeta {
    fn from(project: &Project) -> Self {
        fn convert(nodes: &[BinderNode]) -> Vec<BinderNodeMeta> {
            nodes
                .iter()
                .map(|node| match node {
                    BinderNode::Folder(f) => BinderNodeMeta::Folder(FolderMeta {
                        id: f.id.clone(),
                        title: f.title.clone(),
                        collapsed: f.collapsed,
                        children: convert(&f.children),
                    }),
                    BinderNode::Document(d) => BinderNodeMeta::Document(DocumentMeta {
                        id: d.id.clone(),
                        title: d.title.clone(),
                        synopsis: d.synopsis.clone(),
                        status: d.status.clone(),
                        label: d.label.clone(),
                    }),
                })
                .collect()
        }
        Self {
            nodes: convert(&project.binder),
        }
    }
}

fn into_binder(meta: BinderMeta, bodies: &HashMap<String, String>) -> Result<Vec<BinderNode>> {
    fn convert(
        nodes: Vec<BinderNodeMeta>,
        bodies: &HashMap<String, String>,
    ) -> Result<Vec<BinderNode>> {
        nodes
            .into_iter()
            .map(|node| match node {
                BinderNodeMeta::Folder(f) => Ok(BinderNode::Folder(FolderNode {
                    id: f.id,
                    title: f.title,
                    collapsed: f.collapsed,
                    children: convert(f.children, bodies)?,
                })),
                BinderNodeMeta::Document(d) => {
                    let body = bodies.get(&d.id).ok_or_else(|| {
                        StorageError::Format(format!("missing body file for document {:?}", d.id))
                    })?;
                    Ok(BinderNode::Document(DocumentNode {
                        id: d.id,
                        title: d.title,
                        body: body.clone(),
                        synopsis: d.synopsis,
                        status: d.status,
                        label: d.label,
                        spans: Vec::new(),
                    }))
                }
            })
            .collect()
    }
    convert(meta.nodes, bodies)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TwinStatus {
    Missing,
    Stale,
    Match,
}

#[derive(Debug, Clone)]
pub struct SaveSummary {
    pub tux_path: PathBuf,
    pub txt_path: PathBuf,
    pub plain_text_sha256: String,
    pub word_count: usize,
}

#[derive(Debug, Clone)]
pub struct LoadReport {
    pub twin_status: TwinStatus,
    pub twin_path: PathBuf,
    pub word_count: usize,
}

#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub title: String,
    pub format_version: u32,
    pub scenes: usize,
    pub words: usize,
    pub twin_status: TwinStatus,
    pub twin_path: PathBuf,
}

pub fn twin_path_for(tux_path: &Path) -> PathBuf {
    tux_path.with_extension(PLAIN_TEXT_EXTENSION)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Minimal manifest fields needed to identify a project during recovery, even
/// when the archive's content checksums no longer match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestSummary {
    pub format_version: u32,
    pub id: String,
    pub title: String,
    pub modified: String,
    pub settings: ProjectSettings,
}

pub fn read_manifest(tux_path: &Path) -> Result<ManifestSummary> {
    let file = File::open(tux_path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut entry = archive.by_name(MANIFEST_ENTRY)?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .map_err(|e| StorageError::Format(format!("invalid manifest: {e}")))?;
    Ok(ManifestSummary {
        format_version: manifest.format_version,
        id: manifest.id,
        title: manifest.title,
        modified: manifest.modified,
        settings: manifest.settings,
    })
}

/// Atomically write the `.tux` archive and then its `.txt` twin.
///
/// `.tux` is replaced first because it is authoritative: if a crash occurs
/// between the two writes, the twin is stale/missing and can be regenerated
/// from `.tux` without losing any edits.
pub fn save_project(project: &Project, tux_path: &Path) -> Result<SaveSummary> {
    if tux_path.extension().and_then(|e| e.to_str()) != Some(PROJECT_EXTENSION) {
        return Err(StorageError::Format(format!(
            "project path must end with .{PROJECT_EXTENSION}: {}",
            tux_path.display()
        )));
    }
    project.validate()?;

    let plain_text = project.compile_plain_text(&project.settings.plain_text);
    let plain_text_sha256 = sha256_hex(plain_text.as_bytes());
    let binder_bytes = serde_json::to_vec_pretty(&BinderMeta::from(project))
        .map_err(|e| StorageError::Format(format!("could not serialize binder: {e}")))?;

    let manifest = Manifest {
        format_version: FORMAT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        id: project.id.clone(),
        title: project.title.clone(),
        author: project.author.clone(),
        created: project.created.clone(),
        modified: project.modified.clone(),
        settings: project.settings.clone(),
        binder_sha256: sha256_hex(&binder_bytes),
        plain_text_sha256: plain_text_sha256.clone(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| StorageError::Format(format!("could not serialize manifest: {e}")))?;

    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    archive.start_file(MANIFEST_ENTRY, options)?;
    archive.write_all(&manifest_bytes)?;
    archive.start_file(BINDER_ENTRY, options)?;
    archive.write_all(&binder_bytes)?;
    for doc in project.documents() {
        archive.start_file(format!("{DOCS_PREFIX}{}.txt", doc.id), options)?;
        archive.write_all(doc.body.as_bytes())?;
    }
    let archive_bytes = archive.finish()?.into_inner();

    fs_util::atomic_write(tux_path, &archive_bytes)?;
    let txt_path = twin_path_for(tux_path);
    fs_util::atomic_write(&txt_path, plain_text.as_bytes())?;

    Ok(SaveSummary {
        tux_path: tux_path.to_path_buf(),
        txt_path,
        plain_text_sha256,
        word_count: project.word_count(),
    })
}

/// Read and verify a `.tux` project, reporting the state of its `.txt` twin.
pub fn load_project(tux_path: &Path) -> Result<(Project, LoadReport)> {
    let file = File::open(tux_path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| {
        StorageError::Format(format!("{}: invalid .tux archive: {e}", tux_path.display()))
    })?;

    let mut read_entry = |name: &str| -> Result<Vec<u8>> {
        let mut entry = archive.by_name(name).map_err(|e| {
            StorageError::Format(format!(
                "{}: missing archive entry {name:?}: {e}",
                tux_path.display()
            ))
        })?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        Ok(bytes)
    };

    let manifest_bytes = read_entry(MANIFEST_ENTRY)?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| StorageError::Format(format!("invalid manifest: {e}")))?;
    if manifest.format_version != FORMAT_VERSION {
        return Err(StorageError::Format(format!(
            "unsupported .tux format version {} (this build supports {})",
            manifest.format_version, FORMAT_VERSION
        )));
    }

    let binder_bytes = read_entry(BINDER_ENTRY)?;
    if sha256_hex(&binder_bytes) != manifest.binder_sha256 {
        return Err(StorageError::Format(
            "binder checksum mismatch (corrupt file)".into(),
        ));
    }
    let binder_meta: BinderMeta = serde_json::from_slice(&binder_bytes)
        .map_err(|e| StorageError::Format(format!("invalid binder metadata: {e}")))?;

    let mut bodies = HashMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let name = entry.name().to_string();
        if !name.starts_with(DOCS_PREFIX) || !name.ends_with(".txt") {
            continue;
        }
        let id = name[DOCS_PREFIX.len()..name.len() - 4].to_string();
        let mut body = String::new();
        entry.read_to_string(&mut body)?;
        bodies.insert(id, normalize_newlines(&body));
    }

    let binder = into_binder(binder_meta, &bodies)?;
    let project = Project {
        format_version: manifest.format_version,
        id: manifest.id,
        title: manifest.title,
        author: manifest.author,
        created: manifest.created,
        modified: manifest.modified,
        binder,
        settings: manifest.settings,
    };
    project.validate()?;

    let compiled = project.compile_plain_text(&project.settings.plain_text);
    if sha256_hex(compiled.as_bytes()) != manifest.plain_text_sha256 {
        return Err(StorageError::Format(
            "plain-text checksum mismatch (corrupt file)".into(),
        ));
    }

    let twin_path = twin_path_for(tux_path);
    let twin_status = match std::fs::read(&twin_path) {
        Ok(bytes) if sha256_hex(&bytes) == sha256_hex(compiled.as_bytes()) => TwinStatus::Match,
        Ok(_) => TwinStatus::Stale,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => TwinStatus::Missing,
        Err(e) => return Err(e.into()),
    };

    let word_count = project.word_count();
    Ok((
        project,
        LoadReport {
            twin_status,
            twin_path,
            word_count,
        },
    ))
}

pub fn verify_project(tux_path: &Path) -> Result<VerifyReport> {
    let (project, report) = load_project(tux_path)?;
    let scenes = project.scene_count();
    Ok(VerifyReport {
        title: project.title,
        format_version: project.format_version,
        scenes,
        words: report.word_count,
        twin_status: report.twin_status,
        twin_path: report.twin_path,
    })
}

/// Regenerate the `.txt` twin from the authoritative `.tux` project.
pub fn repair_plain_text_twin(tux_path: &Path) -> Result<PathBuf> {
    let (project, report) = load_project(tux_path)?;
    let text = project.compile_plain_text(&project.settings.plain_text);
    fs_util::atomic_write(&report.twin_path, text.as_bytes())?;
    Ok(report.twin_path)
}

pub fn export_plain_text(project: &Project, output_path: &Path) -> Result<()> {
    project.validate()?;
    let text = project.compile_plain_text(&project.settings.plain_text);
    Ok(fs_util::atomic_write(output_path, text.as_bytes())?)
}

/// Import a standalone `.txt`/`.md` file as a single-scene project.
pub fn import_plain_text(txt_path: &Path) -> Result<Project> {
    let text = normalize_newlines(&std::fs::read_to_string(txt_path)?);
    let title = txt_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Untitled".into());

    let mut project = Project::new(&title);
    project.binder = vec![BinderNode::Document(DocumentNode::new(title, text))];
    project.validate()?;
    Ok(project)
}

/// Convenience for compiling with explicit options (used by preview/export UI).
pub fn compile_plain_text(project: &Project, options: &PlainTextOptions) -> String {
    project.compile_plain_text(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample_project() -> Project {
        let mut project = Project::new("The Lighthouse");
        project.author = "A. Writer".into();
        project.settings.plain_text.strip_indent = false;
        project.binder = vec![
            BinderNode::Folder(FolderNode {
                children: vec![
                    BinderNode::Document(DocumentNode::new(
                        "Arrival",
                        "\tThe boat arrived at dawn.\n\n\t—¿Hay alguien? —preguntó.\n",
                    )),
                    BinderNode::Document(DocumentNode::new(
                        "Inside",
                        "\tSand on the stairs.\r\n\tAnd silence.",
                    )),
                ],
                ..FolderNode::new("Chapter One")
            }),
            BinderNode::Document(DocumentNode::new("Epilogue", "The sea kept its secret.")),
        ];
        project.documents_mut().next().unwrap().synopsis = "A quiet arrival".into();
        project.documents_mut().next().unwrap().status = "Revised".into();
        project.touch();
        project
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tuxcriba-codec-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_load_round_trip_and_twin_match() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("lighthouse.tux");
        let project = sample_project();
        let expected_text = project.compile_plain_text(&project.settings.plain_text);

        let summary = save_project(&project, &path).unwrap();
        assert_eq!(summary.txt_path, dir.join("lighthouse.txt"));
        assert_eq!(
            summary.plain_text_sha256,
            sha256_hex(expected_text.as_bytes())
        );
        assert_eq!(
            std::fs::read_to_string(&summary.txt_path).unwrap(),
            expected_text
        );

        let (loaded, report) = load_project(&path).unwrap();
        assert_eq!(loaded, project);
        assert_eq!(report.twin_status, TwinStatus::Match);
        assert_eq!(report.word_count, project.word_count());

        let verify = verify_project(&path).unwrap();
        assert_eq!(verify.title, "The Lighthouse");
        assert_eq!(verify.scenes, 3);
        assert_eq!(verify.words, project.word_count());
        assert_eq!(verify.twin_status, TwinStatus::Match);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn detects_corrupt_archive_and_repairs_twin() {
        let dir = temp_dir("corrupt");
        let path = dir.join("book.tux");
        let project = sample_project();
        save_project(&project, &path).unwrap();

        // Delete the twin, then repair it.
        std::fs::remove_file(twin_path_for(&path)).unwrap();
        assert_eq!(
            load_project(&path).unwrap().1.twin_status,
            TwinStatus::Missing
        );
        let repaired = repair_plain_text_twin(&path).unwrap();
        assert_eq!(repaired, twin_path_for(&path));
        assert_eq!(
            load_project(&path).unwrap().1.twin_status,
            TwinStatus::Match
        );

        // Make the twin stale, then repair it.
        std::fs::write(&repaired, "edited outside tuxcriba\n").unwrap();
        assert_eq!(
            load_project(&path).unwrap().1.twin_status,
            TwinStatus::Stale
        );
        repair_plain_text_twin(&path).unwrap();
        assert_eq!(
            load_project(&path).unwrap().1.twin_status,
            TwinStatus::Match
        );

        // Tamper with a scene body inside the archive while keeping the manifest.
        let tampered = rewrite_doc_body(&path, "Hacked body");
        let err = load_project(&tampered).unwrap_err();
        assert!(
            err.to_string().contains("checksum"),
            "expected checksum error, got {err}"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn rewrite_doc_body(path: &Path, replacement: &str) -> PathBuf {
        let mut archive = ZipArchive::new(File::open(path).unwrap()).unwrap();
        let out = path.with_file_name("tampered.tux");
        let mut writer = ZipWriter::new(File::create(&out).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            let name = entry.name().to_string();
            let bytes = if name.starts_with(DOCS_PREFIX) {
                replacement.as_bytes().to_vec()
            } else {
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf).unwrap();
                buf
            };
            writer.start_file(name, options).unwrap();
            writer.write_all(&bytes).unwrap();
        }
        writer.finish().unwrap();
        out
    }

    #[test]
    fn import_and_export_plain_text() {
        let dir = temp_dir("import");
        let txt = dir.join("draft.txt");
        std::fs::write(&txt, "First line.\r\n\r\nSecond line.\n").unwrap();

        let mut project = import_plain_text(&txt).unwrap();
        assert_eq!(project.title, "draft");
        assert_eq!(project.scene_count(), 1);
        assert_eq!(
            project.documents().next().unwrap().body,
            "First line.\n\nSecond line.\n"
        );

        let tux = dir.join("draft.tux");
        save_project(&project, &tux).unwrap();

        project.settings.plain_text.strip_indent = true;
        let exported = dir.join("clean.txt");
        export_plain_text(&project, &exported).unwrap();
        assert_eq!(
            std::fs::read_to_string(&exported).unwrap(),
            "First line.\n\nSecond line.\n"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rejects_wrong_extension() {
        let dir = temp_dir("ext");
        let err = save_project(&Project::new("Test"), &dir.join("test.md")).unwrap_err();
        assert!(err.to_string().contains(".tux"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
