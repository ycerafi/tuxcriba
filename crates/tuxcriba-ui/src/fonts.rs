//! Font discovery, family-name extraction, and custom font importing (M5).
//!
//! Custom fonts live in the per-user `fonts/` directory next to `config.toml`.
//! System families are enumerated once per process (they do not change during a
//! normal editing session), while custom `fonts/` files are re-read on every
//! catalog refresh so newly added files appear immediately.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use fontdb::{Database, Source};
use tuxcriba_core::fs_util;

/// Generic CSS-style family names resolved by `cosmic-text` on every platform.
pub const GENERIC_FAMILIES: [&str; 3] = ["serif", "sans-serif", "monospace"];

const MAX_MATCHES_SHOWN: usize = 60;

/// Number of matching rows shown in the family picker before filtering.
pub const FAMILY_LIST_LIMIT: usize = MAX_MATCHES_SHOWN;

pub fn is_generic_family(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    GENERIC_FAMILIES.contains(&lower.as_str()) || lower == "sans" || lower == "mono"
}

/// True for TrueType/OpenType font and collection extensions (case-insensitive).
pub fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc"
            )
        })
        .unwrap_or(false)
}

/// Sorted font files directly inside `dir` (non-recursive).
pub fn font_file_paths(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_font_file(path))
        .collect();
    paths.sort();
    paths
}

/// Extract family names from font bytes (supports `.ttc`/`.otc` collections).
/// Returns an empty vector for empty or invalid font data.
pub fn family_names_from_bytes(bytes: &[u8]) -> Vec<String> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut db = Database::new();
    let ids = db.load_font_source(Source::Binary(Arc::new(bytes.to_vec())));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if let Some(face) = db.face(id) {
            if let Some((name, _)) = face.families.first() {
                let trimmed = name.trim();
                if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
                    out.push(trimmed.to_string());
                }
            }
        }
    }
    out
}

fn system_families() -> &'static [String] {
    static SYSTEM: OnceLock<Vec<String>> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        let mut by_lower: BTreeMap<String, String> = BTreeMap::new();
        for face in db.faces() {
            if let Some((name, _)) = face.families.first() {
                let trimmed = name.trim();
                if trimmed.is_empty() || is_generic_family(trimmed) {
                    continue;
                }
                by_lower
                    .entry(trimmed.to_ascii_lowercase())
                    .or_insert_with(|| trimmed.to_string());
            }
        }
        by_lower.into_values().collect()
    })
}

/// Generic families first, then custom `fonts/` families, then system families,
/// deduplicated case-insensitively in that priority order.
pub fn font_catalog(fonts_dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for generic in GENERIC_FAMILIES {
        seen.insert(generic.to_ascii_lowercase());
        out.push(generic.to_string());
    }

    for path in font_file_paths(fonts_dir) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        for family in family_names_from_bytes(&bytes) {
            if seen.insert(family.to_ascii_lowercase()) {
                out.push(family);
            }
        }
    }

    for family in system_families() {
        if seen.insert(family.to_ascii_lowercase()) {
            out.push(family.clone());
        }
    }

    out
}

/// Case-insensitive substring filter over `catalog`.
/// Returns `(shown_rows, total_matching)` so the UI can say "Showing N of M".
pub fn matching_families(catalog: &[String], filter: &str, limit: usize) -> (Vec<String>, usize) {
    let needle = filter.trim().to_ascii_lowercase();
    let mut shown = Vec::new();
    let mut total = 0usize;
    for family in catalog {
        if needle.is_empty() || family.to_ascii_lowercase().contains(&needle) {
            total += 1;
            if shown.len() < limit {
                shown.push(family.clone());
            }
        }
    }
    (shown, total)
}

#[derive(Debug, Clone)]
pub struct ImportedFont {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub families: Vec<String>,
    pub reused_existing: bool,
}

/// Import a user-picked font file into `fonts_dir`.
///
/// Validation happens before any write: wrong extensions or unparseable font
/// bytes are rejected without touching `fonts_dir`. Re-importing identical bytes
/// reuses the existing file; a different file with the same name gets a `-2`,
/// `-3`, … suffix. Writes are atomic.
pub fn import_font_file(src: &Path, fonts_dir: &Path) -> Result<ImportedFont, String> {
    if !is_font_file(src) {
        return Err("Choose a font file with extension .ttf, .otf, .ttc or .otc".to_string());
    }
    let bytes = std::fs::read(src).map_err(|e| format!("Could not read {}: {e}", src.display()))?;
    let families = family_names_from_bytes(&bytes);
    if families.is_empty() {
        return Err(format!(
            "{} is not a valid font file",
            src.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Selected file".into())
        ));
    }

    std::fs::create_dir_all(fonts_dir)
        .map_err(|e| format!("Could not create fonts folder: {e}"))?;

    for existing in font_file_paths(fonts_dir) {
        if let Ok(existing_bytes) = std::fs::read(&existing) {
            if existing_bytes == bytes {
                return Ok(ImportedFont {
                    path: existing,
                    bytes,
                    families,
                    reused_existing: true,
                });
            }
        }
    }

    let raw_stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "font".into());
    let cleaned: String = raw_stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = cleaned.trim();
    let stem = if stem.is_empty() { "font" } else { stem };
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("ttf")
        .to_ascii_lowercase();

    for n in 0usize.. {
        let file_name = if n == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{}.{ext}", n + 1)
        };
        let candidate = fonts_dir.join(file_name);
        if candidate.exists() {
            continue;
        }
        fs_util::atomic_write(&candidate, &bytes)
            .map_err(|e| format!("Could not copy font into fonts folder: {e}"))?;
        return Ok(ImportedFont {
            path: candidate,
            bytes,
            families,
            reused_existing: false,
        });
    }

    unreachable!("font filename search is unbounded")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tuxcriba-fonts-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Locate a real system font file and its bytes for cross-platform tests.
    fn sample_system_fonts() -> Vec<(PathBuf, Vec<u8>, String)> {
        let mut db = Database::new();
        db.load_system_fonts();
        let mut out = Vec::new();
        let mut seen_bytes = HashSet::new();
        for face in db.faces() {
            if face.index != 0 {
                continue;
            }
            if let Source::File(path) = &face.source {
                if !is_font_file(path) {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(path) {
                    let names = family_names_from_bytes(&bytes);
                    if let Some(first) = names.first() {
                        if seen_bytes.insert(bytes.len()) {
                            out.push((path.clone(), bytes, first.clone()));
                        }
                    }
                }
            }
            if out.len() >= 8 {
                break;
            }
        }
        out
    }

    #[test]
    fn font_extension_detection_is_case_insensitive() {
        assert!(is_font_file(Path::new("a.ttf")));
        assert!(is_font_file(Path::new("a.TTF")));
        assert!(is_font_file(Path::new("b.OTF")));
        assert!(is_font_file(Path::new("c.TTC")));
        assert!(is_font_file(Path::new("d.otc")));
        assert!(!is_font_file(Path::new("e.txt")));
        assert!(!is_font_file(Path::new("f.woff2")));
        assert!(!is_font_file(Path::new("noext")));
    }

    #[test]
    fn font_catalog_lists_generics_first_and_filters() {
        let root = temp_dir("catalog");
        let fonts_dir = root.join("fonts");
        let catalog = font_catalog(&fonts_dir);
        assert_eq!(&catalog[..3], &GENERIC_FAMILIES);
        let mut lower: Vec<String> = catalog.iter().map(|s| s.to_ascii_lowercase()).collect();
        let count = lower.len();
        lower.sort();
        lower.dedup();
        assert_eq!(count, lower.len(), "catalog must dedupe case-insensitively");

        let (shown, total) = matching_families(&catalog, "SERIF", 10);
        assert!(total >= 1);
        assert_eq!(shown.first(), Some(&"serif".to_string()));
        assert!(shown
            .iter()
            .all(|f| f.to_ascii_lowercase().contains("serif")));

        let (shown, total) = matching_families(&catalog, "zzz-no-such-family-xyz", 10);
        assert_eq!(total, 0);
        assert!(shown.is_empty());

        let (shown, total) = matching_families(&catalog, "e", 2);
        assert!(total >= shown.len());
        assert!(shown.len() <= 2);
        if total > 2 {
            assert_eq!(shown.len(), 2);
        }

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_rejects_invalid_fonts_without_writing_files() {
        let root = temp_dir("reject");
        let src_dir = root.join("src");
        let fonts_dir = root.join("fonts");
        std::fs::create_dir_all(&src_dir).unwrap();

        let bad_ext = src_dir.join("notes.txt");
        std::fs::write(&bad_ext, b"hello").unwrap();
        assert!(import_font_file(&bad_ext, &fonts_dir).is_err());

        let bad_ttf = src_dir.join("broken.ttf");
        std::fs::write(&bad_ttf, b"this is definitely not a truetype font").unwrap();
        let err = import_font_file(&bad_ttf, &fonts_dir).unwrap_err();
        assert!(err.contains("not a valid font"), "unexpected error: {err}");

        assert!(
            !fonts_dir.exists() || std::fs::read_dir(&fonts_dir).unwrap().count() == 0,
            "invalid imports must never write files into fonts/"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn import_copies_reuses_and_resolves_collisions() {
        let fonts = sample_system_fonts();
        if fonts.len() < 2 {
            eprintln!("skipping: fewer than 2 system fonts available");
            return;
        }
        let root = temp_dir("import");
        let src_a = root.join("a");
        let src_b = root.join("b");
        let fonts_dir = root.join("fonts");
        std::fs::create_dir_all(&src_a).unwrap();
        std::fs::create_dir_all(&src_b).unwrap();

        // Pick two distinct byte payloads for same-named source files.
        let f1 = &fonts[0];
        let f2 = fonts
            .iter()
            .find(|f| f.1 != f1.1)
            .expect("distinct font bytes");

        let path_a = src_a.join("My Custom Font.ttf");
        let path_b = src_b.join("My Custom Font.ttf");
        std::fs::write(&path_a, &f1.1).unwrap();
        std::fs::write(&path_b, &f2.1).unwrap();

        let first = import_font_file(&path_a, &fonts_dir).unwrap();
        assert!(!first.reused_existing);
        assert_eq!(first.families.first(), Some(&f1.2));
        assert_eq!(first.path.file_name().unwrap(), "My Custom Font.ttf");
        assert_eq!(std::fs::read(&first.path).unwrap(), f1.1);

        // Identical bytes from another folder reuse the existing copy.
        let dup_src = src_b.join("copy-renamed.ttf");
        std::fs::write(&dup_src, &f1.1).unwrap();
        let reused = import_font_file(&dup_src, &fonts_dir).unwrap();
        assert!(reused.reused_existing);
        assert_eq!(reused.path, first.path);

        // Same filename, different bytes -> suffixed name, original untouched.
        let second = import_font_file(&path_b, &fonts_dir).unwrap();
        assert!(!second.reused_existing);
        assert_ne!(second.path, first.path);
        assert_eq!(
            second.path.file_name().unwrap().to_string_lossy(),
            "My Custom Font-2.ttf"
        );
        assert_eq!(std::fs::read(&first.path).unwrap(), f1.1);
        assert_eq!(std::fs::read(&second.path).unwrap(), f2.1);
        assert_eq!(font_file_paths(&fonts_dir).len(), 2);

        // Custom font family appears in catalog and matching filter.
        let catalog = font_catalog(&fonts_dir);
        assert!(catalog.iter().any(|f| f == &first.families[0]));
        let (shown, total) = matching_families(&catalog, &first.families[0], 60);
        assert!(total >= 1);
        assert!(shown
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&first.families[0])));

        let _ = std::fs::remove_dir_all(root);
    }
}
