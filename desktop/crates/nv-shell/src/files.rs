//! Files and links the page may hand to Windows, and nothing else.
//!
//! - `pick_file`: the native open dialog; the page gets the chosen path (it names a file on
//!   this PC for `bank.import_resume`, `bank.rebuild_template`, `repos.connect`; a folder for
//!   `pick_folder`'s uses).
//! - `pick_files` (round 5): the native open dialog for several files of the kinds the page
//!   names from a fixed list (`importable`: PDF, DOCX, ZIP, CSV, XLSX; `any`; `rules`: one
//!   `.json`, whose text comes back with its path for `rules.import`), optionally starting in
//!   a folder (the chat's). Paths only; nothing is read but a rules file.
//! - `open_pdf`: fetches a PDF from the host (`apps.resume_pdf`, or `versions.pdf`), writes it
//!   to this window's own temp folder and opens it. The PDFs this window wrote there are removed
//!   when it closes; leftovers from an earlier run, at start ([`clear_stale`]).
//! - `open_path`: only inside that temp folder, or a path the host itself returned for a
//!   template preview (`bank.rebuild_template`'s `originalPath` / `previewPath`), and only when
//!   that host is THIS PC (a paired PC's paths name its own disk; a hostile one could name a
//!   network share or a program). Only a PDF, Word or TeX file ([`openable_kind`]), never a
//!   program or a shortcut.
//! - `open_url`: `https:` and `http:` links (a link the user clicks in a chat), nothing else.
//!
//! Every path string the page or a host names is checked by its shape BEFORE any file-system
//! call ([`local_path_ok`]): an absolute path on a local drive, no network (UNC) path, no `\\?\`
//! or `\\.\` prefix, no device name, no `..`. Resolving a network path would already make
//! Windows offer the user's sign-in to that server.
//! - `save_file`: the native Save dialog for the applications export (`apps.export`, a `.csv`)
//!   and the rules export (`rules.export`, a `.json`), nothing else: under a name the page
//!   suggests (cleaned) and a path only the user picks.
//!
//! Debug builds only, for live walkthroughs (never a native dialog driven by a script):
//! `NOSTAVIO_DEBUG_PICK` names a text file whose lines (paths, read again at every pick) answer
//! `pick_file` (the first line) and `pick_files` without the dialog, still checked against the
//! kinds; `NOSTAVIO_DEBUG_SAVE_DIR` makes `save_file` write the cleaned name into that folder
//! without the dialog. Release builds ignore both.
//!
//! No filesystem or shell access is exposed to the page beyond these.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nv_proto::{Bytes, ErrorCode, PdfFile};
use serde_json::json;
use tauri_plugin_dialog::DialogExt;

use crate::state::{BridgeError, Shell};

/// Paths `open_path` accepts.
pub struct Allowed {
    out_dir: PathBuf,
    paths: Mutex<HashSet<PathBuf>>,
    /// The PDFs this window wrote into `out_dir` (removed when it closes).
    written: Mutex<HashSet<PathBuf>>,
}

/// The document types `open_path` hands to the system: the template preview (PDF) and the
/// original layout the user picked (PDF, Word, TeX). Nothing else, so never a program, a script
/// or a shortcut.
pub const OPENABLE: &[&str] = &["pdf", "docx", "tex"];

/// How long a PDF in the output folder is kept at start: one another window of this user wrote
/// just now stays; anything older is a leftover.
pub const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(600);

/// Names Windows keeps for devices (any part of a path, with or without an extension).
const DEVICE_NAMES: &[&str] = &[
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "CONIN$",
    "CONOUT$",
    "COM0",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{B9}",
    "COM\u{B2}",
    "COM\u{B3}",
    "LPT0",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{B9}",
    "LPT\u{B2}",
    "LPT\u{B3}",
];

/// [`local_path_ok_for`] for the system this build runs on.
pub fn local_path_ok(s: &str) -> bool {
    local_path_ok_for(s, cfg!(windows))
}

/// Whether a path string is an absolute path on a local disk, judged by the string alone (no
/// file-system call). Windows: a drive letter, `:` and a separator first (`C:\...`, `C:/...`);
/// no `\\server` (UNC), no `\\?\`, `\\.\` or `\??\` prefix, no drive-relative (`C:x`) or
/// root-relative (`\x`) path, no empty, `.` or `..` part, no `:` after the drive (alternate
/// streams), no device name (`CON`, `NUL`, `COM1`...) as a part, no part ending in a dot or a
/// space, none of `< > " | ? *`. Elsewhere: starting with one `/`, no `.` or `..` part. Never a
/// control character.
pub fn local_path_ok_for(s: &str, windows: bool) -> bool {
    if s.is_empty() || s.chars().any(char::is_control) {
        return false;
    }
    if !windows {
        return s.starts_with('/')
            && !s.starts_with("//")
            && s.split('/').skip(1).all(|p| p != "." && p != "..");
    }
    let w = s.replace('/', "\\");
    let b = w.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return false;
    }
    // One trailing separator is a folder written as such (`C:\x\`).
    let rest = w[3..].strip_suffix('\\').unwrap_or(&w[3..]);
    if rest.is_empty() {
        return true;
    }
    rest.split('\\').all(|part| {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return false;
        }
        if part.contains([':', '<', '>', '"', '|', '?', '*']) {
            return false;
        }
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_uppercase();
        !DEVICE_NAMES.contains(&stem.as_str())
    })
}

/// The last part's extension is one of [`OPENABLE`] (`cv.pdf.exe` is an `exe`).
pub fn openable_kind(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| OPENABLE.contains(&e.to_ascii_lowercase().as_str()))
}

/// The path as Windows resolved it, without the `\\?\` prefix `canonicalize` adds (a resolved
/// network path, `\\?\UNC\...`, keeps a shape [`local_path_ok`] refuses).
fn plain(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.strip_prefix(r"\\?\")
        .filter(|r| !r.starts_with("UNC\\"))
        .map(str::to_string)
        .unwrap_or_else(|| s.into_owned())
}

/// Leftover PDFs in the output folder, older than `older_than`, are removed (anything else is
/// left alone; a file in use stays).
pub fn clear_stale(dir: &Path, older_than: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let is_pdf = p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("pdf"));
        let Ok(meta) = e.metadata() else { continue };
        if !is_pdf || !meta.is_file() {
            continue;
        }
        let age = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .unwrap_or_default();
        if age >= older_than {
            let _ = std::fs::remove_file(&p);
        }
    }
}

impl Allowed {
    pub fn new() -> Allowed {
        Allowed::in_dir(std::env::temp_dir().join("Nostavio-window"))
    }

    /// An output folder of its own (tests).
    pub fn in_dir(out_dir: PathBuf) -> Allowed {
        Allowed {
            out_dir,
            paths: Mutex::new(HashSet::new()),
            written: Mutex::new(HashSet::new()),
        }
    }

    /// The window's own output folder (PDFs it fetched).
    pub fn out_dir(&self) -> &Path {
        &self.out_dir
    }

    /// A path the host returned (template preview files), when its shape and type are right.
    pub fn allow(&self, path: PathBuf) {
        let Some(s) = path.to_str() else { return };
        if !local_path_ok(s) || !openable_kind(&path) {
            tracing::warn!("a host named a file the window will not open");
            return;
        }
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        self.paths
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(path);
    }

    /// `bank.rebuild_template`'s answer: its `originalPath` and `previewPath` may be opened,
    /// only when the host that answered is this PC.
    pub fn allow_from_host(&self, result: &serde_json::Value, this_pc: bool) {
        if !this_pc {
            return;
        }
        for key in ["originalPath", "previewPath"] {
            if let Some(p) = result.get(key).and_then(serde_json::Value::as_str) {
                self.allow(PathBuf::from(p));
            }
        }
    }

    /// The window wrote `p` into its output folder.
    pub fn wrote(&self, p: &Path) {
        self.written
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(p.to_path_buf());
    }

    /// The window closes: the PDFs it wrote go (one still open in a viewer may stay).
    pub fn remove_written(&self) {
        let written: Vec<PathBuf> = self
            .written
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .collect();
        for p in written {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Whether `open_path` may hand `path` to the system: a local document of an openable type
    /// by its shape first, then (resolved) inside the output folder or named by this PC's host,
    /// and still of a good shape and type once resolved.
    pub fn is_allowed(&self, path: &Path) -> bool {
        let Some(s) = path.to_str() else {
            return false;
        };
        if !local_path_ok(s) || !openable_kind(path) {
            return false;
        }
        let Ok(resolved) = std::fs::canonicalize(path) else {
            return false;
        };
        if !local_path_ok(&plain(&resolved)) || !openable_kind(&resolved) {
            return false;
        }
        if let Ok(out) = std::fs::canonicalize(&self.out_dir)
            && resolved.starts_with(&out)
        {
            return true;
        }
        self.paths
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(&resolved)
    }
}

impl Default for Allowed {
    fn default() -> Self {
        Allowed::new()
    }
}

/// What `pick_file` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickKind {
    /// PDF or DOCX.
    Resume,
    /// PDF, DOCX or TeX.
    Template,
    /// A folder (a local repository).
    Folder,
}

/// The native open dialog. `None` when cancelled.
pub async fn pick(shell: &Shell, kind: PickKind) -> Result<Option<String>, BridgeError> {
    if let Some(paths) = debug_picks() {
        let Some(p) = paths.into_iter().next() else {
            return Ok(None);
        };
        let ok = match kind {
            PickKind::Folder => p.is_dir(),
            PickKind::Resume => kind_ok(&[FileKind::Pdf, FileKind::Docx], &p) && p.is_file(),
            PickKind::Template => {
                p.is_file()
                    && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        ["pdf", "docx", "tex"].contains(&e.to_ascii_lowercase().as_str())
                    })
            }
        };
        if !ok {
            return Err(refused("That is not a file of the kind asked for"));
        }
        return Ok(Some(p.display().to_string()));
    }
    let (tx, rx) = futures::channel::oneshot::channel();
    let dialog = shell.app.dialog().file();
    match kind {
        PickKind::Resume => dialog
            .set_title("Choose your résumé")
            .add_filter("Résumé", &["pdf", "docx"])
            .pick_file(move |p| {
                let _ = tx.send(p);
            }),
        PickKind::Template => dialog
            .set_title("Choose a résumé layout")
            .add_filter("Layout", &["pdf", "docx", "tex"])
            .pick_file(move |p| {
                let _ = tx.send(p);
            }),
        PickKind::Folder => dialog
            .set_title("Choose a repository folder")
            .pick_folder(move |p| {
                let _ = tx.send(p);
            }),
    }
    let picked = rx.await.unwrap_or(None);
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string()))
}

/// One kind of file `pick_files` offers (a fixed list; the page names kinds, never patterns).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Pdf,
    Docx,
    Zip,
    Csv,
    Xlsx,
    /// A rules file (`rules.import`): one `.json`, read and returned with its path.
    Json,
    /// Any file (the chat's `+`). Alone only.
    Any,
}

impl FileKind {
    fn ext(self) -> Option<&'static str> {
        Some(match self {
            FileKind::Pdf => "pdf",
            FileKind::Docx => "docx",
            FileKind::Zip => "zip",
            FileKind::Csv => "csv",
            FileKind::Xlsx => "xlsx",
            FileKind::Json => "json",
            FileKind::Any => return None,
        })
    }
}

/// `pick_files`' arguments, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickFiles {
    pub kinds: Vec<FileKind>,
    pub multiple: bool,
    pub dir: Option<PathBuf>,
}

/// One file `pick_files` returns: its path, and a rules file's text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedFile {
    pub path: String,
    pub text: Option<String>,
}

/// The longest rules file `pick_files` reads.
const RULES_MAX: u64 = 8 * 1024 * 1024;
/// The most files one pick returns.
const PICK_MAX: usize = 50;

/// Check `pick_files`' arguments: one to six known kinds; `any` alone; `json` alone and never
/// several at once; a starting folder only as an absolute path to a folder that exists (else
/// none).
pub fn pick_files_args(
    kinds: &[FileKind],
    multiple: bool,
    dir: Option<&str>,
) -> Result<PickFiles, BridgeError> {
    let mut k: Vec<FileKind> = Vec::new();
    for x in kinds {
        if !k.contains(x) {
            k.push(*x);
        }
    }
    if k.is_empty() || k.len() > 6 {
        return Err(refused("Name the kinds of file to pick"));
    }
    if k.len() > 1 && (k.contains(&FileKind::Any) || k.contains(&FileKind::Json)) {
        return Err(refused("Any file and a rules file are picked on their own"));
    }
    if k == [FileKind::Json] && multiple {
        return Err(refused("One rules file at a time"));
    }
    // The folder's shape first: a chat's folder can come from a paired host.
    let dir = dir
        .map(str::trim)
        .filter(|d| !d.is_empty() && local_path_ok(d))
        .map(PathBuf::from)
        .filter(|d| d.is_absolute() && d.is_dir());
    Ok(PickFiles {
        kinds: k,
        multiple,
        dir,
    })
}

/// A chosen path is one of the kinds asked for (`any`: any file).
fn kind_ok(kinds: &[FileKind], path: &Path) -> bool {
    if kinds.contains(&FileKind::Any) {
        return path.file_name().is_some();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    kinds.iter().filter_map(|k| k.ext()).any(|e| e == ext)
}

/// The chosen paths as `pick_files` returns them: each of a kind asked for (else refused), a
/// rules file read (at most 8 MB of UTF-8).
pub fn picked(args: &PickFiles, paths: Vec<PathBuf>) -> Result<Vec<PickedFile>, BridgeError> {
    if paths.len() > PICK_MAX || (!args.multiple && paths.len() > 1) {
        return Err(refused("Too many files"));
    }
    let mut out = Vec::new();
    for p in paths {
        if !kind_ok(&args.kinds, &p) || !p.is_file() {
            return Err(refused("That is not a file of the kind asked for"));
        }
        let text = if args.kinds == [FileKind::Json] {
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(u64::MAX);
            if len > RULES_MAX {
                return Err(refused("That rules file is too large"));
            }
            let bytes = std::fs::read(&p)
                .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))?;
            Some(String::from_utf8(bytes).map_err(|_| refused("That is not a rules file"))?)
        } else {
            None
        };
        out.push(PickedFile {
            path: p.display().to_string(),
            text,
        });
    }
    Ok(out)
}

/// `pick_files`: the native open dialog for the kinds asked for (`[]` when cancelled).
pub async fn pick_many(shell: &Shell, args: PickFiles) -> Result<Vec<PickedFile>, BridgeError> {
    if let Some(paths) = debug_picks() {
        return picked(&args, paths);
    }
    let (tx, rx) = futures::channel::oneshot::channel();
    let mut dialog = shell.app.dialog().file();
    let exts: Vec<&str> = args.kinds.iter().filter_map(|k| k.ext()).collect();
    dialog = match args.kinds.as_slice() {
        [FileKind::Any] => dialog.set_title("Add files"),
        [FileKind::Json] => dialog
            .set_title("Choose a rules file")
            .add_filter("Rules", &exts),
        _ => dialog
            .set_title("Choose files to bring in")
            .add_filter("Résumés, exports and trackers", &exts),
    };
    if let Some(d) = &args.dir {
        dialog = dialog.set_directory(d);
    }
    if args.multiple {
        dialog.pick_files(move |p| {
            let _ = tx.send(p.unwrap_or_default());
        });
    } else {
        dialog.pick_file(move |p| {
            let _ = tx.send(p.into_iter().collect());
        });
    }
    let chosen: Vec<PathBuf> = rx
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    picked(&args, chosen)
}

/// Debug builds only: `NOSTAVIO_DEBUG_PICK` (a text file of paths, one per line, read at each
/// pick) answers a pick without the dialog.
fn debug_picks() -> Option<Vec<PathBuf>> {
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var_os("NOSTAVIO_DEBUG_PICK") {
        tracing::warn!("NOSTAVIO_DEBUG_PICK: answering a pick without the dialog");
        let text = std::fs::read_to_string(PathBuf::from(v)).unwrap_or_default();
        return Some(
            text.lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect(),
        );
    }
    None
}

/// What `save_file` writes: the applications export (`.csv`) and the rules export (`.json`),
/// nothing else.
const SAVE_TYPES: &[(&str, &str, &str)] = &[
    ("csv", "text/csv", "nostavio-applications"),
    ("json", "application/json", "nostavio-rules"),
];
/// Longest file `save_file` writes (an export of thousands of applications is well under 1 MB).
const SAVE_MAX: usize = 32 * 1024 * 1024;
/// Longest suggested name, extension included.
const SAVE_NAME_MAX: usize = 120;
/// Names Windows keeps for devices, with or without an extension.
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn refused(message: &str) -> BridgeError {
    BridgeError::new(ErrorCode::BadRequest, message)
}

/// The name the Save dialog suggests for a file the page asks to save: its last path segment
/// only, characters Windows refuses (and anything outside `[A-Za-z0-9-_. ]`) as `_`, no
/// leading dots, no trailing dots or spaces, no device name, at most 120 characters, ending in
/// `.csv` or `.json`. Anything but a `.csv` file of type `text/csv` or a `.json` file of type
/// `application/json` is refused.
pub fn save_name(file_name: &str, mime: &str) -> Result<String, BridgeError> {
    let essence = mime.split(';').next().unwrap_or_default().trim();
    let Some(&(save_ext, _, fallback)) = SAVE_TYPES
        .iter()
        .find(|(_, m, _)| essence.eq_ignore_ascii_case(m))
    else {
        return Err(refused("Only a CSV or a rules file can be saved"));
    };
    let wrong = || refused(&format!("Only a .{save_ext} file can be saved"));
    let last = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim();
    let Some((stem, ext)) = last.rsplit_once('.') else {
        return Err(wrong());
    };
    if !ext.eq_ignore_ascii_case(save_ext) {
        return Err(wrong());
    }
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_. ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_string();
    let mut stem = if clean.is_empty() {
        fallback.to_string()
    } else {
        clean
    };
    let device = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if RESERVED.contains(&device.as_str()) {
        stem = format!("_{stem}");
    }
    let room = SAVE_NAME_MAX - save_ext.len() - 1;
    if stem.len() > room {
        // ASCII only by now, so any byte is a character boundary.
        stem.truncate(room);
        stem = stem.trim_end_matches(['.', ' ']).to_string();
    }
    Ok(format!("{stem}.{save_ext}"))
}

/// The path the user chose must still be a file of the extension saved (the dialog adds the
/// extension to a bare name; a name typed with another one is refused, not rewritten).
fn save_path_ok(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        && path.file_name().is_some()
}

/// `save_file`: the native Save dialog with the cleaned name; writes the bytes where the user
/// chose. `None` when the dialog was cancelled.
pub async fn save(
    shell: &Shell,
    file_name: &str,
    mime: &str,
    data: Bytes,
) -> Result<Option<String>, BridgeError> {
    let name = save_name(file_name, mime)?;
    if data.0.len() > SAVE_MAX {
        return Err(refused("The file is too large to save"));
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or("csv")
        .to_string();
    let path = match debug_save_dir() {
        Some(dir) => dir.join(&name),
        None => {
            let (tx, rx) = futures::channel::oneshot::channel();
            let (title, filter) = if ext == "json" {
                ("Save the rules", "Rules")
            } else {
                ("Save the applications", "CSV")
            };
            shell
                .app
                .dialog()
                .file()
                .set_title(title)
                .set_file_name(name)
                .add_filter(filter, &[ext.as_str()])
                .save_file(move |p| {
                    let _ = tx.send(p);
                });
            let Some(chosen) = rx.await.unwrap_or(None) else {
                return Ok(None);
            };
            chosen
                .into_path()
                .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))?
        }
    };
    if !save_path_ok(&path, &ext) {
        return Err(refused(&format!("Save it as a .{ext} file")));
    }
    std::fs::write(&path, data.as_slice())
        .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))?;
    Ok(Some(path.display().to_string()))
}

/// Debug builds only: `NOSTAVIO_DEBUG_SAVE_DIR` (an existing folder) takes the Save dialog's
/// place.
fn debug_save_dir() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var_os("NOSTAVIO_DEBUG_SAVE_DIR") {
        let d = PathBuf::from(v);
        if d.is_absolute() && d.is_dir() {
            tracing::warn!("NOSTAVIO_DEBUG_SAVE_DIR: saving without the dialog");
            return Some(d);
        }
    }
    None
}

/// A file name safe to write in the output folder.
fn safe_name(name: &str) -> String {
    let base: String = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("resume.pdf")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_. ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    let base = base.trim_start_matches('.').trim().to_string();
    let base = if base.is_empty() {
        "resume".to_string()
    } else {
        base
    };
    if base.to_ascii_lowercase().ends_with(".pdf") {
        base
    } else {
        format!("{base}.pdf")
    }
}

/// Fetch a PDF from the host, write it to the output folder and open it. Returns the path.
pub async fn open_pdf(
    shell: &Shell,
    application_id: Option<String>,
    version_id: Option<String>,
) -> Result<String, BridgeError> {
    let value = match (application_id, version_id) {
        (Some(id), _) => {
            shell
                .call("apps.resume_pdf", json!({ "applicationId": id }))
                .await?
        }
        (None, Some(v)) => {
            shell
                .call("versions.pdf", json!({ "versionId": v }))
                .await?
        }
        (None, None) => {
            return Err(BridgeError::new(
                ErrorCode::BadRequest,
                "Name an application or a version",
            ));
        }
    };
    let pdf: PdfFile = serde_json::from_value(value)
        .map_err(|e| BridgeError::new(ErrorCode::Internal, format!("PDF result: {e}")))?;
    let dir = shell.files.out_dir().to_path_buf();
    std::fs::create_dir_all(&dir)
        .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))?;
    let path = dir.join(safe_name(&pdf.file_name));
    std::fs::write(&path, pdf.pdf.as_slice())
        .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))?;
    shell.files.wrote(&path);
    open_path(shell, &path)?;
    Ok(path.display().to_string())
}

pub fn open_path(shell: &Shell, path: &Path) -> Result<(), BridgeError> {
    if !shell.files.is_allowed(path) {
        return Err(BridgeError::new(
            ErrorCode::Forbidden,
            "Only a PDF, Word or TeX file this window wrote, or this PC's host named, can be opened",
        ));
    }
    if suppressed("file", &path.display().to_string()) {
        return Ok(());
    }
    tauri_plugin_opener::open_path(path, None::<&str>)
        .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))
}

/// Debug builds only: with `NOSTAVIO_DEBUG_NO_OPEN` set, files and links are checked, written and
/// logged but never handed to the system (a live walkthrough opens no viewer or browser on the
/// desktop). Release builds always open.
fn suppressed(what: &str, target: &str) -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("NOSTAVIO_DEBUG_NO_OPEN").is_some() {
        tracing::warn!("NOSTAVIO_DEBUG_NO_OPEN: not opening {what} {target}");
        return true;
    }
    let _ = (what, target);
    false
}

/// A link the page may open: `https:` or `http:` (a link the user clicks in a chat) with a
/// host, nothing else (no `file:`, `javascript:`, custom schemes, or credentials in the link).
pub fn url_ok(url: &str) -> Option<url::Url> {
    url::Url::parse(url.trim()).ok().filter(|u| {
        matches!(u.scheme(), "https" | "http")
            && u.host_str().is_some_and(|h| !h.is_empty())
            && u.username().is_empty()
            && u.password().is_none()
    })
}

/// `https:` and `http:` links only, opened in the default browser.
pub fn open_url(url: &str) -> Result<(), BridgeError> {
    let Some(u) = url_ok(url) else {
        return Err(BridgeError::new(
            ErrorCode::Forbidden,
            "Only web links open",
        ));
    };
    if suppressed("link", u.as_str()) {
        return Ok(());
    }
    tauri_plugin_opener::open_url(u.as_str(), None::<&str>)
        .map_err(|e| BridgeError::new(ErrorCode::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_the_folder() {
        assert_eq!(safe_name("Juno_Marsh_Resume.pdf"), "Juno_Marsh_Resume.pdf");
        assert_eq!(safe_name("..\\..\\evil.exe"), "evil.exe.pdf");
        assert_eq!(safe_name("../x/y.pdf"), "y.pdf");
        assert_eq!(safe_name(""), "resume.pdf");
    }

    /// H4: a path string a host or the page names is refused by its shape before any file
    /// system call (so a network path never reaches Windows, which would send the user's
    /// sign-in hash to it), and only the document types the feature needs are opened.
    #[test]
    fn hostile_path_shapes_are_refused_before_the_file_system() {
        for bad in [
            r"\\attacker.example\share\cv.pdf",
            r"//attacker.example/share/cv.pdf",
            r"\\?\C:\Users\demo\cv.pdf",
            r"\\?\UNC\attacker.example\share\cv.pdf",
            r"\\.\C:\Users\demo\cv.pdf",
            r"\\.\pipe\x",
            r"\??\C:\x\cv.pdf",
            r"cv.pdf",
            r"Users\demo\cv.pdf",
            r"..\..\cv.pdf",
            r"\Users\demo\cv.pdf",
            r"C:cv.pdf",
            r"C:\Users\demo\..\..\Windows\cv.pdf",
            r"C:\Users\demo\.\cv.pdf",
            r"C:\Users\demo\\cv.pdf",
            r"C:\Users\demo\cv.pdf:stream",
            r"C:\Users\demo\CON",
            r"C:\Users\demo\nul.pdf",
            r"C:\Users\demo\COM1.pdf",
            r"C:\Users\demo\lpt9.tex",
            r"C:\Users\demo\cv.pdf.",
            r"C:\Users\demo\cv.pdf ",
            "C:\\Users\\demo\\cv\u{0}.pdf",
            "C:\\Users\\demo\\cv\n.pdf",
            r"C:\Users\demo\c?v.pdf",
            r"C:\Users\demo\c*v.pdf",
            r"C:\Users\demo\c<v>.pdf",
            r"C:\Users\demo\c|v.pdf",
            "",
        ] {
            assert!(!local_path_ok_for(bad, true), "Windows took {bad:?}");
        }
        for good in [
            r"C:\Users\demo\Documents\cv.pdf",
            r"D:/layouts/My Layout (2).docx",
            r"C:\Users\demo\AppData\Local\Temp\Nostavio-window\Juno_Marsh_Resume.pdf",
        ] {
            assert!(local_path_ok_for(good, true), "Windows refused {good:?}");
        }
        for bad in [
            "cv.pdf",
            "../cv.pdf",
            "/Users/robin/../x/cv.pdf",
            "//server/x.pdf",
            "/a/\u{7}.pdf",
            "",
        ] {
            assert!(!local_path_ok_for(bad, false), "Unix took {bad:?}");
        }
        assert!(local_path_ok_for("/Users/robin/Documents/cv.pdf", false));
        // Only the document types the feature needs; never a program or a shortcut.
        for ok in ["a.pdf", "a.PDF", "a.docx", "a.tex"] {
            assert!(openable_kind(Path::new(ok)), "{ok}");
        }
        for bad in [
            "a.exe",
            "a.lnk",
            "a.url",
            "a.bat",
            "a.cmd",
            "a.ps1",
            "a.js",
            "a.vbs",
            "a.msi",
            "a.scr",
            "a.com",
            "a.html",
            "a.pdf.exe",
            "a.pdf.lnk",
            "a",
            "a.typ",
            "a.txt",
        ] {
            assert!(!openable_kind(Path::new(bad)), "{bad}");
        }
    }

    /// H4: what a host names is honoured only when the host is this PC, and only for a path of
    /// a good shape and type (a remote host's `bank.rebuild_template` answer is ignored).
    #[test]
    fn host_named_paths_are_allowed_only_from_this_pc_and_only_documents() {
        let d = std::env::temp_dir().join(format!("nv-allow-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let pdf = d.join("preview.pdf");
        let exe = d.join("tool.exe");
        std::fs::write(&pdf, b"%PDF").unwrap();
        std::fs::write(&exe, b"MZ").unwrap();
        let a = Allowed::new();
        let result = |p: &Path| json!({ "originalPath": p.display().to_string(), "previewPath": exe.display().to_string() });
        a.allow_from_host(&result(&pdf), false);
        assert!(!a.is_allowed(&pdf), "a remote host named it");
        a.allow_from_host(&result(&pdf), true);
        assert!(a.is_allowed(&pdf), "this PC named it");
        assert!(
            !a.is_allowed(&exe),
            "never a program, even named by this PC"
        );
        a.allow_from_host(
            &json!({ "originalPath": r"\\attacker.example\share\cv.pdf" }),
            true,
        );
        assert!(!a.is_allowed(Path::new(r"\\attacker.example\share\cv.pdf")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// H9f: the PDFs this window wrote are removed when it closes; leftovers older than a few
    /// minutes (a crash) are removed at start; nothing but PDFs is touched.
    #[test]
    fn written_pdfs_are_removed() {
        let d = std::env::temp_dir().join(format!("nv-out-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let a = Allowed::in_dir(d.clone());
        let mine = d.join("mine.pdf");
        std::fs::write(&mine, b"%PDF").unwrap();
        a.wrote(&mine);
        let other = d.join("note.txt");
        std::fs::write(&other, b"x").unwrap();
        a.remove_written();
        assert!(!mine.exists(), "removed at close");
        assert!(other.exists(), "only PDFs");
        let old = d.join("old.pdf");
        let fresh = d.join("fresh.pdf");
        std::fs::write(&old, b"%PDF").unwrap();
        std::fs::write(&fresh, b"%PDF").unwrap();
        clear_stale(&d, std::time::Duration::ZERO);
        assert!(!old.exists() && !fresh.exists(), "every leftover PDF");
        std::fs::write(&fresh, b"%PDF").unwrap();
        clear_stale(&d, std::time::Duration::from_secs(600));
        assert!(fresh.exists(), "one another window just wrote stays");
        assert!(other.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn paths_outside_are_refused() {
        let a = Allowed::new();
        assert!(!a.is_allowed(Path::new("C:\\Windows\\notepad.exe")));
        std::fs::create_dir_all(a.out_dir()).ok();
        let inside = a.out_dir().join("test-allowed.pdf");
        std::fs::write(&inside, b"%PDF").ok();
        assert!(a.is_allowed(&inside));
        let _ = std::fs::remove_file(&inside);
    }

    fn name(file_name: &str) -> Result<String, String> {
        save_name(file_name, "text/csv").map_err(|e| e.message)
    }

    #[test]
    fn a_rules_file_saves_as_json_and_nothing_else_new() {
        let ok = |n: &str| save_name(n, "application/json").map_err(|e| e.message);
        assert_eq!(
            ok("nostavio-rules-2026-11-25.json").as_deref(),
            Ok("nostavio-rules-2026-11-25.json")
        );
        assert_eq!(ok("..\\x\\CON.json").as_deref(), Ok("_CON.json"));
        assert_eq!(ok(".json").as_deref(), Ok("nostavio-rules.json"));
        assert!(ok("rules.csv").is_err(), "the type decides the extension");
        assert!(save_name("rules.json", "text/csv").is_err());
        assert!(save_name("rules.json", "application/javascript").is_err());
        assert!(save_name("x.exe", "application/json").is_err());
        assert!(save_path_ok(Path::new("C:\\x\\r.json"), "json"));
        assert!(!save_path_ok(Path::new("C:\\x\\r.csv"), "json"));
    }

    #[test]
    fn pick_files_takes_known_kinds_and_returns_only_those() {
        use FileKind::*;
        let import = pick_files_args(&[Pdf, Docx, Zip, Csv, Xlsx], true, None).unwrap();
        assert!(import.multiple && import.dir.is_none());
        assert!(pick_files_args(&[], true, None).is_err());
        assert!(
            pick_files_args(&[Any, Pdf], true, None).is_err(),
            "any alone"
        );
        assert!(
            pick_files_args(&[Json, Csv], false, None).is_err(),
            "json alone"
        );
        assert!(
            pick_files_args(&[Json], true, None).is_err(),
            "one rules file"
        );
        // A starting folder only when it is an absolute folder that exists.
        let t = std::env::temp_dir();
        let with_dir = pick_files_args(&[Any], true, Some(&t.display().to_string())).unwrap();
        assert_eq!(with_dir.dir.as_deref(), Some(t.as_path()));
        assert!(
            pick_files_args(&[Any], true, Some("relative\\x"))
                .unwrap()
                .dir
                .is_none()
        );
        assert!(
            pick_files_args(&[Any], true, Some("C:\\no\\such\\folder-nv"))
                .unwrap()
                .dir
                .is_none()
        );
        // What comes back: each of a kind asked for; a rules file with its text.
        let d = std::env::temp_dir().join(format!("nv-pick-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let cv = d.join("cv.PDF");
        let exe = d.join("x.exe");
        let rules = d.join("r.json");
        std::fs::write(&cv, b"%PDF").unwrap();
        std::fs::write(&exe, b"MZ").unwrap();
        std::fs::write(&rules, br#"{"nostavio":"rules"}"#).unwrap();
        let got = picked(&import, vec![cv.clone()]).unwrap();
        assert_eq!(got[0].text, None);
        assert!(picked(&import, vec![cv.clone(), exe.clone()]).is_err());
        let one = pick_files_args(&[Pdf], false, None).unwrap();
        assert!(
            picked(&one, vec![cv.clone(), cv.clone()]).is_err(),
            "one only"
        );
        let any = pick_files_args(&[Any], true, None).unwrap();
        assert_eq!(picked(&any, vec![exe.clone()]).unwrap().len(), 1);
        let r = pick_files_args(&[Json], false, None).unwrap();
        let got = picked(&r, vec![rules.clone()]).unwrap();
        assert_eq!(got[0].text.as_deref(), Some(r#"{"nostavio":"rules"}"#));
        assert!(picked(&r, vec![cv.clone()]).is_err());
        assert!(
            picked(&any, vec![d.clone()]).is_err(),
            "a folder is not a file"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_suggested_name_is_cleaned() {
        let ok = |s: &str| name(s).unwrap_or_else(|e| panic!("{s}: {e}"));
        assert_eq!(
            ok("nostavio-applications-2026-11-21.csv"),
            "nostavio-applications-2026-11-21.csv"
        );
        // Only the last segment, whichever separator.
        assert_eq!(ok("..\\..\\Windows\\System32\\x.csv"), "x.csv");
        assert_eq!(ok("../../etc/x.csv"), "x.csv");
        assert_eq!(ok("C:\\Users\\demo\\x.csv"), "x.csv");
        // Characters Windows refuses, and anything else unusual, become `_`.
        assert_eq!(ok("a:b*c?d\"e<f>g|h.csv"), "a_b_c_d_e_f_g_h.csv");
        assert_eq!(ok("Résumé run.csv"), "R_sum_ run.csv");
        // No leading dots, no trailing dots or spaces, never empty, the extension lower case.
        assert_eq!(ok("...hidden.csv"), "hidden.csv");
        assert_eq!(ok("name. . .csv"), "name.csv");
        assert_eq!(ok(".csv"), "nostavio-applications.csv");
        assert_eq!(ok("REPORT.CSV"), "REPORT.csv");
        // Device names are never a file name on Windows.
        assert_eq!(ok("CON.csv"), "_CON.csv");
        assert_eq!(ok("nul.backup.csv"), "_nul.backup.csv");
        assert_eq!(ok("console.csv"), "console.csv");
        // At most 120 characters, the extension kept.
        let long = ok(&format!("{}.csv", "a".repeat(400)));
        assert_eq!(long.len(), 120);
        assert!(long.ends_with("a.csv"));
    }

    #[test]
    fn anything_but_a_csv_is_refused() {
        for bad in [
            "x.exe",
            "x.csv.exe",
            "x.csv.",
            "x",
            "csv",
            "x.txt",
            "x.csv/",
            "x.csv\\",
            "",
        ] {
            assert!(name(bad).is_err(), "{bad:?} was accepted");
        }
        // Surrounding spaces are not part of the name.
        assert_eq!(name(" x.csv ").ok().as_deref(), Some("x.csv"));
        for mime in ["text/plain", "application/octet-stream", "text/html", ""] {
            assert!(save_name("x.csv", mime).is_err(), "{mime:?} was accepted");
        }
        assert!(save_name("x.csv", "text/csv; charset=utf-8").is_ok());
        assert!(save_name("x.csv", "TEXT/CSV").is_ok());
    }

    #[test]
    fn the_chosen_path_must_be_a_csv() {
        assert!(save_path_ok(
            Path::new("C:\\Users\\demo\\Documents\\x.csv"),
            "csv"
        ));
        assert!(save_path_ok(Path::new("C:\\Users\\demo\\x.CSV"), "csv"));
        assert!(!save_path_ok(Path::new("C:\\Users\\demo\\x.txt"), "csv"));
        assert!(!save_path_ok(Path::new("C:\\Users\\demo\\x"), "csv"));
        assert!(!save_path_ok(
            Path::new("C:\\Users\\demo\\x.csv.lnk"),
            "csv"
        ));
    }

    #[test]
    fn links_must_be_web_links() {
        // http and https (a chat's links), checked without opening anything.
        assert!(url_ok("http://example.com/a").is_some());
        assert!(url_ok("https://example.com").is_some());
        // Refused before anything opens.
        assert!(open_url("file:///C:/Windows").is_err());
        assert!(open_url("javascript:alert(1)").is_err());
        assert!(open_url("ftp://example.com").is_err());
        assert!(open_url("http://user:pw@example.com").is_err());
        assert!(open_url("http://").is_err());
        assert!(open_url("ms-settings:privacy").is_err());
    }
}
