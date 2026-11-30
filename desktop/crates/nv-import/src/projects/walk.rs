//! One project's files, walked once: languages by file count, text files and their lines, the
//! paths the marker table looks at, the manifests and the README. Reads nothing but line counts
//! (text files, capped), and only the manifests and the README's top through [`read_capped`].
//! Never follows a link, never opens a secret-looking file, never opens a cloud placeholder
//! (it would download).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::files;
use crate::deps::is_manifest_name;

/// The deepest folder level the walk enters inside a project.
pub const MAX_DEPTH: usize = 24;
/// A file larger than this is counted but its lines are not (data, not code).
pub const MAX_LINE_COUNT_FILE: u64 = 2 * 1024 * 1024;
/// The most bytes read for line counts in one project; beyond it lines stop growing.
pub const MAX_LINE_COUNT_TOTAL: u64 = 64 * 1024 * 1024;
/// The most manifests read in one project, shallow first.
pub const MAX_MANIFESTS: usize = 40;
/// The largest manifest read.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
/// How much of the README is read: its top.
pub const MAX_README_BYTES: u64 = 16 * 1024;

/// What the walk saw.
#[derive(Debug, Default)]
pub struct Walked {
    /// Language -> text files in it.
    pub languages: BTreeMap<&'static str, u32>,
    pub files: u32,
    pub lines: u32,
    /// Relative paths (`/` separated) of every file seen outside skipped folders, secrets
    /// excepted, and of every folder (with a trailing `/`): what the marker table matches.
    pub paths: Vec<String>,
    /// Manifests: (depth, relative path, full path), shallow first after [`Walked::sort`].
    pub manifests: Vec<(usize, String, PathBuf)>,
    pub readme: Option<PathBuf>,
    /// Oldest and newest modification time of a counted file (seconds since 1970).
    pub first: Option<i64>,
    pub last: Option<i64>,
    /// The file limit stopped the walk.
    pub stopped: bool,
}

#[cfg(windows)]
fn is_reparse_or_placeholder(meta: &std::fs::Metadata) -> (bool, bool) {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    let a = meta.file_attributes();
    (
        a & REPARSE_POINT != 0,
        a & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0,
    )
}

/// macOS's `SF_DATALESS` (`sys/stat.h`): the entry's contents are not on this Mac (an iCloud
/// Drive or File Provider placeholder: OneDrive, Dropbox, Google Drive); opening it, or listing
/// a folder marked so, makes the provider download it.
pub const SF_DATALESS: u32 = 0x4000_0000;

/// Whether `st_flags` mark a placeholder ([`SF_DATALESS`]). Pure.
pub fn is_dataless(st_flags: u32) -> bool {
    st_flags & SF_DATALESS != 0
}

/// macOS (the port): a dataless entry is neither entered (a folder) nor opened (a file); links
/// are already caught by their file type. Unverified on a Mac.
#[cfg(target_os = "macos")]
fn is_reparse_or_placeholder(meta: &std::fs::Metadata) -> (bool, bool) {
    use std::os::macos::fs::MetadataExt;
    let dataless = is_dataless(meta.st_flags());
    (dataless, dataless)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn is_reparse_or_placeholder(_meta: &std::fs::Metadata) -> (bool, bool) {
    (false, false)
}

/// Whether a folder entry may be entered: a real folder, not a link, junction or other
/// reparse point (on Windows a junction can look like a folder).
pub fn enterable_dir(entry: &std::fs::DirEntry) -> bool {
    let Ok(ft) = entry.file_type() else {
        return false;
    };
    if ft.is_symlink() || !ft.is_dir() {
        return false;
    }
    match entry.metadata() {
        Ok(m) => !is_reparse_or_placeholder(&m).0,
        Err(_) => false,
    }
}

/// The first `max` bytes of a file as text (lossy UTF-8, cut on a character boundary). `None`
/// for a link, a secret-looking name, a cloud placeholder or a file larger than `refuse_over`.
pub fn read_capped(path: &Path, max: u64, refuse_over: Option<u64>) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if files::is_secret_looking(&name) {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || is_reparse_or_placeholder(&meta).1 {
        return None;
    }
    if refuse_over.is_some_and(|limit| meta.len() > limit) {
        return None;
    }
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max)
        .read_to_end(&mut buf)
        .ok()?;
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if s.len() as u64 > max {
        let mut cut = usize::try_from(max).unwrap_or(usize::MAX).min(s.len());
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    Some(s)
}

/// Lines in a file (newlines, plus one for a last line without one), reading at most `budget`
/// bytes; the bytes read are taken off `budget`. A file with a NUL byte is not text: 0.
fn count_lines(path: &Path, budget: &mut u64) -> u32 {
    let Ok(mut f) = std::fs::File::open(path) else {
        return 0;
    };
    let mut buf = [0u8; 16 * 1024];
    let mut lines = 0u32;
    let mut last = b'\n';
    let mut any = false;
    while *budget > 0 {
        let want = usize::try_from((*budget).min(buf.len() as u64)).unwrap_or(buf.len());
        let n = match f.read(&mut buf[..want]) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        *budget = budget.saturating_sub(n as u64);
        let chunk = &buf[..n];
        if chunk.contains(&0) {
            return 0;
        }
        any = true;
        lines = lines.saturating_add(
            u32::try_from(chunk.iter().filter(|b| **b == b'\n').count()).unwrap_or(u32::MAX),
        );
        last = chunk[n - 1];
    }
    if any && last != b'\n' {
        lines = lines.saturating_add(1);
    }
    lines
}

fn readme_rank(name: &str) -> usize {
    const ORDER: [&str; 6] = [
        "readme.md",
        "readme.markdown",
        "readme.rst",
        "readme.txt",
        "readme.adoc",
        "readme",
    ];
    let n = name.to_ascii_lowercase();
    ORDER.iter().position(|o| *o == n).unwrap_or(ORDER.len())
}

/// Walk `root` (a project folder), skipping folders by [`files::card_skips`] and `skip`, and
/// stopping after `max_files` entries.
pub fn walk(root: &Path, skip: &[String], max_files: u32) -> Walked {
    let mut w = Walked::default();
    let mut line_budget = MAX_LINE_COUNT_TOTAL;
    let mut seen: u32 = 0;
    let mut readme_best: Option<(usize, PathBuf)> = None;
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    'walk: while let Some((dir, rel, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<std::fs::DirEntry> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        let mut subdirs = Vec::new();
        for e in entries {
            seen = seen.saturating_add(1);
            if seen > max_files {
                w.stopped = true;
                break 'walk;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if depth < MAX_DEPTH && !files::card_skips(&name, skip) && enterable_dir(&e) {
                    w.paths.push(format!("{child_rel}/"));
                    subdirs.push((e.path(), child_rel, depth + 1));
                }
                continue;
            }
            if !ft.is_file() || files::is_secret_looking(&name) {
                continue;
            }
            w.paths.push(child_rel.clone());
            if depth == 0 && files::is_readme(&name) {
                let rank = readme_rank(&name);
                if readme_best.as_ref().is_none_or(|(r, _)| rank < *r) {
                    readme_best = Some((rank, e.path()));
                }
            }
            if is_manifest_name(&child_rel) {
                w.manifests.push((depth, child_rel.clone(), e.path()));
            }
            if files::is_generated(&name) || !files::is_text(&name) {
                continue;
            }
            let meta = e.metadata().ok();
            w.files = w.files.saturating_add(1);
            if let Some(lang) = files::language_of(&name) {
                *w.languages.entry(lang).or_insert(0) += 1;
            }
            if let Some(m) = &meta {
                if let Some(t) = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_secs()).ok())
                {
                    w.first = Some(w.first.map_or(t, |f| f.min(t)));
                    w.last = Some(w.last.map_or(t, |l| l.max(t)));
                }
                let placeholder = is_reparse_or_placeholder(m).1;
                if !placeholder && m.len() <= MAX_LINE_COUNT_FILE && line_budget > 0 {
                    w.lines = w
                        .lines
                        .saturating_add(count_lines(&e.path(), &mut line_budget));
                }
            }
        }
        // Depth first in name order: push reversed so the first name is walked first.
        stack.extend(subdirs.into_iter().rev());
    }
    w.readme = readme_best.map(|(_, p)| p);
    w.manifests
        .sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dataless_flag_marks_a_placeholder() {
        assert_eq!(SF_DATALESS, 0x4000_0000, "sys/stat.h");
        assert!(is_dataless(SF_DATALESS));
        assert!(is_dataless(SF_DATALESS | 0x20)); // UF_COMPRESSED set too
        assert!(!is_dataless(0));
        assert!(!is_dataless(0x8000)); // UF_HIDDEN alone
        assert!(!is_dataless(0x20 | 0x8000 | 0x0001)); // compressed, hidden, nodump
    }
}
