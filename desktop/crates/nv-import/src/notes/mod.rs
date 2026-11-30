//! A folder of notes (`nostavio-import-simplify.md` §2.6, §7.3; round 5 §3 A).
//!
//! Known layouts are recognised by their files and named in the batch's source
//! (`ImportSource::NotesFolder { layout }`). The first is the `resume-tailor` workspace
//! ([`tailor`]): the identity file (contact and standing answers), the bank file's JSON block
//! (bullets with their projects and themes, cover points, skill fragments), per-project notes,
//! the applications file (a JSON block, a table, or a CSV beside it), the voice file. All by
//! parsing; anything not understood is listed in `not_imported` with its file name and why,
//! never guessed, and the rest still imports.
//!
//! Safety: only the folder's own files are read (the top level and `projects/`, nothing
//! deeper), each within [`Limits::max_file_bytes`] (a larger one is listed, not read). A link
//! (symlink or junction) that leaves the folder, or a link loop, refuses the whole read
//! ([`ImportError::Refused`]): the folder is not what it seems.
//!
//! Owner: round 5, area A.

mod md;
mod tailor;

/// LaTeX-flavoured text made plain, as the notes reader copies it (the one transformation it
/// makes; the "never invents" tests normalise both sides with it).
pub use md::plain_latex;
pub use tailor::{BULLET_MAX_CHARS, BULLET_MAX_SENTENCES};

use std::path::{Path, PathBuf};

use nv_core::{EffectiveRules, ImportBatch, ImportSource, NotesLayout, ReaderReport, Skipped};

use crate::{ImportError, Limits};

/// The files that mark a `resume-tailor` workspace (compared ignoring case).
pub const TAILOR_FILES: &[&str] = &[
    "identity.md",
    "bank.md",
    "projects",
    "applications.md",
    "applications.csv",
    "voice.md",
];

/// One entry of a folder, checked.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    /// The name as on disk.
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub len: u64,
}

/// The entries of `dir` (not recursive), each checked against `root`: a link is followed only
/// when it stays inside `root`. `budget`: files left to look at.
pub(crate) fn list(dir: &Path, root: &Path, budget: &mut u32) -> Result<Vec<Found>, ImportError> {
    let mut out = Vec::new();
    let rd = std::fs::read_dir(dir)?;
    for ent in rd {
        let ent = ent?;
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let path = ent.path();
        let name = ent.file_name().to_string_lossy().into_owned();
        let meta = std::fs::symlink_metadata(&path)?;
        let (is_dir, len) = if meta.file_type().is_symlink() || is_reparse(&meta) {
            let target = std::fs::canonicalize(&path).map_err(|_| {
                ImportError::Refused(format!("{name} is a link loop or a broken link"))
            })?;
            if !target.starts_with(root) {
                return Err(ImportError::Refused(format!(
                    "{name} is a link that leaves the folder"
                )));
            }
            if target == root || root.starts_with(&target) {
                return Err(ImportError::Refused(format!("{name} is a link loop")));
            }
            let m = std::fs::metadata(&target)?;
            (m.is_dir(), m.len())
        } else {
            (meta.is_dir(), meta.len())
        };
        out.push(Found {
            name,
            path,
            is_dir,
            len,
        });
    }
    out.sort_by_key(|f| f.name.to_lowercase());
    Ok(out)
}

/// A Windows junction or other reparse point (not reported as a symlink by every API).
#[cfg(windows)]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Read one file as text, within the size limit: `Ok(None)` (and a note) when it is too large
/// or not text.
pub(crate) fn read_file(
    f: &Found,
    shown: &str,
    limits: &Limits,
    skipped: &mut Vec<Skipped>,
) -> Result<Option<String>, ImportError> {
    if f.len > limits.max_file_bytes {
        skipped.push(Skipped {
            what: shown.to_string(),
            why: "larger than a notes file can be; not read".into(),
        });
        return Ok(None);
    }
    let bytes = std::fs::read(&f.path)?;
    if bytes.len() as u64 > limits.max_file_bytes {
        skipped.push(Skipped {
            what: shown.to_string(),
            why: "larger than a notes file can be; not read".into(),
        });
        return Ok(None);
    }
    let text = crate::text::decode(&bytes);
    if !crate::text::looks_like_text(&text) {
        skipped.push(Skipped {
            what: shown.to_string(),
            why: "not a text file".into(),
        });
        return Ok(None);
    }
    Ok(Some(text))
}

fn has(entries: &[Found], name: &str) -> bool {
    entries.iter().any(|e| e.name.eq_ignore_ascii_case(name))
}

fn layout_of(entries: &[Found]) -> Option<NotesLayout> {
    let present = TAILOR_FILES.iter().filter(|f| has(entries, f)).count();
    let anchor = has(entries, "identity.md") || has(entries, "bank.md");
    (anchor && present >= 2).then_some(NotesLayout::ResumeTailor)
}

/// The layout a folder has, by its files; `None` when no known layout matches (or the folder
/// cannot be read).
pub fn detect(folder: &Path) -> Option<NotesLayout> {
    let root = std::fs::canonicalize(folder).ok()?;
    let mut budget = Limits::DEFAULT_MAX_SCAN_FILES;
    let entries = list(&root, &root, &mut budget).ok()?;
    layout_of(&entries)
}

/// Read a notes folder on this PC.
pub fn read(
    folder: &Path,
    rules: &EffectiveRules,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    let root = std::fs::canonicalize(folder)
        .map_err(|_| ImportError::NotFound(folder.display().to_string()))?;
    if !root.is_dir() {
        return Err(ImportError::NotFound(folder.display().to_string()));
    }
    let mut budget = limits.max_scan_files;
    let entries = list(&root, &root, &mut budget)?;
    let layout = layout_of(&entries);
    let source = ImportSource::NotesFolder {
        path: folder.display().to_string(),
        layout,
    };
    match layout {
        Some(NotesLayout::ResumeTailor) => {
            let mut batch = tailor::read(&root, &entries, rules, limits, &mut budget)?;
            batch.source = source;
            if budget == 0 {
                batch.not_imported.push(Skipped {
                    what: "the folder".into(),
                    why: "more files than one read looks at; the rest were not read".into(),
                });
            }
            Ok(batch)
        }
        None => Ok(ImportBatch {
            source,
            not_imported: vec![Skipped {
                what: folder.display().to_string(),
                why: "not a layout we read (looked for identity.md, bank.md, projects/, applications.md, voice.md)".into(),
            }],
            reader: ReaderReport {
                reader: "notes".into(),
                score: 0,
                unplaced: Vec::new(),
                poor: false,
            },
            ..ImportBatch::default()
        }),
    }
}
