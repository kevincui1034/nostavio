//! Projects on this PC (`nostavio-import-simplify.md` §2.2, §7.2; round 5 §3 B).
//!
//! The finder looks from the scan roots ([`roots`]: the usual places, or the picked folders,
//! by `ScanRules`) `ScanRules::depth` levels deep, skipping dependency, build, cache, hidden and
//! system folders (a built-in list, [`files::SKIP_DIRS`], plus `ScanRules::skip`) and never
//! following a link or a junction. A folder is a project when it has a marker at its top level:
//! a `.git` folder or a manifest (`package.json`, `pyproject.toml`, `requirements.txt`,
//! `setup.py`, `Pipfile`, `environment.yml`, `Cargo.toml`, `go.mod`, `*.csproj` / `*.sln` /
//! `*.fsproj`, `pom.xml`, `build.gradle(.kts)`, `Gemfile`, `pubspec.yaml`, `composer.json`,
//! `mix.exs`, `Package.swift`, `CMakeLists.txt`, `*.ipynb`, R's `DESCRIPTION`). The finder never
//! descends into a project it found (a monorepo's packages, a project inside a project, belong to
//! it), lists folders only (no file is opened), and stops at `Limits::max_scan_files` entries
//! with the partial result said ([`FindReport::stopped`]).
//!
//! Each project's [`FactCard`] is read with plain code ([`fact_card`]): name and one line (the
//! README's first heading and first paragraph, else the manifest's name and description, else
//! the folder name made readable), languages by file count (generated, vendored, minified and
//! lock files excluded), the stack through [`crate::deps`] (manifests and marker files), text
//! files and their lines (capped), first and last change, with git the commit count and this
//! PC's identity's share, the remote with credentials stripped. Git is not required. Nothing
//! but the manifests, the README's top and line counts is read; a secret-looking file
//! ([`files::is_secret_looking`]) is never opened; no file's contents go into a card.
//!
//! Owner: round 5, area B.

pub mod files;
pub mod git;
pub mod walk;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nv_core::repo::{change_dates, project_name, readme_description};
use nv_core::{
    EffectiveRules, EntryKind, FactCard, FoundEntry, FoundSkill, ImportBatch, ImportSource,
    LanguageShare, ReaderReport, ScanMode, ScanRules, Skipped, Timestamp,
};

use crate::deps::{dependencies_of, manifest_info, skills_of_markers, skills_of_packages};
use crate::{ImportError, Limits};

/// This PC's git identity (`git config user.name` / `user.email`), for "yours: 92% of 345
/// commits". Read by the host; the finder never runs a command that changes anything.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
}

/// The usual places under the user's profile, relative to it.
#[rustfmt::skip]
pub const USUAL_PLACES: &[&str] = &[
    "Documents", "Desktop", "OneDrive/Documents", "OneDrive/Desktop",
    "source", "src", "code", "dev", "projects", "repos", "git", "GitHub", "Developer", "workspace",
    // JetBrains IDEs' and Android Studio's default project folders.
    "IdeaProjects", "PycharmProjects", "WebstormProjects", "GolandProjects", "RiderProjects",
    "CLionProjects", "PhpstormProjects", "RubymineProjects", "DataSpellProjects",
    "AndroidStudioProjects", "StudioProjects",
];

/// macOS (the port): OneDrive keeps each account in `~/Library/CloudStorage/OneDrive-<account>`
/// (`OneDrive-Personal`, `OneDrive-<organisation>`), and its Documents and Desktop are usual
/// places as `OneDrive/Documents` is on Windows. `cloud_entries`: the folder names in
/// `~/Library/CloudStorage`. In name order, Documents before Desktop. Pure.
pub fn mac_onedrive_places(home: &Path, cloud_entries: &[String]) -> Vec<PathBuf> {
    let base = home.join("Library").join("CloudStorage");
    let mut names: Vec<&String> = cloud_entries
        .iter()
        .filter(|n| n.starts_with("OneDrive") && !n.contains(['/', '\\']))
        .collect();
    names.sort();
    names
        .into_iter()
        .flat_map(|n| ["Documents", "Desktop"].map(|d| base.join(n).join(d)))
        .collect()
}

/// A language seen in fewer files than this is not proposed as a skill (a stray script), unless
/// it is the project's main language.
pub const MIN_LANGUAGE_FILES: u32 = 3;

/// A key that names the same folder however it was reached (case and `\\?\` aside).
fn folder_key(p: &Path) -> String {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = c.to_string_lossy().replace('\\', "/");
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn real_dir(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_dir())
}

/// The folders to scan: with `UsualPlaces`, the usual places under `home` that exist (Documents,
/// Desktop, their OneDrive copies, the common source folders, the JetBrains and Android Studio
/// project folders, each Visual Studio version's `Projects`) plus `scan.folders`; with
/// `PickedFolders`, `scan.folders` only. Each folder once.
pub fn roots(home: &Path, scan: &ScanRules) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if scan.mode == ScanMode::UsualPlaces {
        for rel in USUAL_PLACES {
            let p = rel
                .split('/')
                .fold(home.to_path_buf(), |acc, part| acc.join(part));
            if real_dir(&p) {
                out.push(p);
            }
        }
        if cfg!(target_os = "macos") {
            let cloud = home.join("Library").join("CloudStorage");
            let names: Vec<String> = std::fs::read_dir(&cloud)
                .map(|rd| {
                    rd.filter_map(Result::ok)
                        .filter(walk::enterable_dir)
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            out.extend(
                mac_onedrive_places(home, &names)
                    .into_iter()
                    .filter(|p| real_dir(p)),
            );
        }
        // `Documents\Visual Studio 2022\Projects` sits three levels down: its own root.
        for docs in ["Documents", "OneDrive/Documents"] {
            let d = docs
                .split('/')
                .fold(home.to_path_buf(), |acc, part| acc.join(part));
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            let mut vs: Vec<PathBuf> = rd
                .filter_map(Result::ok)
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("visual studio ")
                        && walk::enterable_dir(e)
                })
                .map(|e| e.path().join("Projects"))
                .filter(|p| real_dir(p))
                .collect();
            vs.sort();
            out.extend(vs);
        }
    }
    out.extend(
        scan.folders
            .iter()
            .map(|f| f.trim())
            .filter(|f| !f.is_empty())
            .map(PathBuf::from),
    );
    let mut seen = Vec::new();
    out.retain(|p| {
        let k = folder_key(p);
        if seen.contains(&k) {
            false
        } else {
            seen.push(k);
            true
        }
    });
    out
}

/// What [`scan`] found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindReport {
    /// Project folders, in path order, each once.
    pub projects: Vec<PathBuf>,
    /// Roots that are not folders on this PC.
    pub missing: Vec<PathBuf>,
    /// Set when the scan file limit stopped the scan: what was left unread.
    pub stopped: Option<String>,
    /// Files and folders listed.
    pub entries_seen: u32,
}

/// One folder's top level, listed once.
struct Listing {
    marker: bool,
    venv: bool,
    subdirs: Vec<(String, PathBuf)>,
}

fn list(dir: &Path, seen: &mut u32, max: u32) -> Option<Listing> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut l = Listing {
        marker: false,
        venv: false,
        subdirs: Vec::new(),
    };
    for e in rd.filter_map(Result::ok) {
        *seen = seen.saturating_add(1);
        if *seen > max {
            return None;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if name == ".git" && !ft.is_symlink() {
            l.marker = true; // a folder, or a worktree's or submodule's `.git` file
            continue;
        }
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            if files::is_project_marker_file(&name) {
                l.marker = true;
            } else if name.eq_ignore_ascii_case("pyvenv.cfg") {
                l.venv = true;
            }
        } else if ft.is_dir() && walk::enterable_dir(&e) {
            l.subdirs.push((name, e.path()));
        }
    }
    l.subdirs.sort();
    Some(l)
}

/// Every project folder under `roots`, by the rules' scan settings, with what stopped it. A
/// root listed in `ScanRules::folders` (a picked folder) may itself be a project; a usual place
/// (Documents, Desktop...) never is.
pub fn scan(roots: &[PathBuf], rules: &EffectiveRules, limits: &Limits) -> FindReport {
    scan_until(roots, rules, limits, &crate::Stop::new())
}

/// [`scan`], stopping between folders when `stop` is requested: the projects found so far are
/// returned, and [`FindReport::stopped`] says where it stopped.
pub fn scan_until(
    roots: &[PathBuf],
    rules: &EffectiveRules,
    limits: &Limits,
    stop: &crate::Stop,
) -> FindReport {
    let depth = usize::from(rules.scan.depth.min(ScanRules::MAX_DEPTH));
    let picked: Vec<String> = rules
        .scan
        .folders
        .iter()
        .map(|f| folder_key(Path::new(f.trim())))
        .collect();
    let mut report = FindReport::default();
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut seen = 0u32;
    'roots: for root in roots {
        if !real_dir(root) {
            report.missing.push(root.clone());
            continue;
        }
        let root_may_be_project = picked.contains(&folder_key(root));
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];
        while let Some((dir, level)) = stack.pop() {
            if let Some(why) = stop.why() {
                report.stopped = Some(format!(
                    "{}; {} and what follows were not looked at",
                    why.words(),
                    dir.display()
                ));
                break 'roots;
            }
            let Some(listing) = list(&dir, &mut seen, limits.max_scan_files) else {
                if seen > limits.max_scan_files {
                    report.stopped = Some(format!(
                        "stopped after {} files and folders (the scan limit); {} and what \
                         follows were not looked at",
                        limits.max_scan_files,
                        dir.display()
                    ));
                    break 'roots;
                }
                continue;
            };
            if listing.marker && (level > 0 || root_may_be_project) {
                found.entry(folder_key(&dir)).or_insert(dir);
                continue;
            }
            if listing.venv || level >= depth {
                continue;
            }
            for (name, path) in listing.subdirs.into_iter().rev() {
                if !files::finder_skips(&name, &rules.scan.skip) {
                    stack.push((path, level + 1));
                }
            }
        }
    }
    report.entries_seen = seen;
    let mut projects: Vec<PathBuf> = found.into_values().collect();
    projects.sort();
    report.projects = projects;
    report
}

/// Every project folder under `roots`, by the rules' scan settings and markers ([`scan`]
/// without its report).
pub fn find(
    roots: &[PathBuf],
    rules: &EffectiveRules,
    limits: &Limits,
) -> Result<Vec<PathBuf>, ImportError> {
    Ok(scan(roots, rules, limits).projects)
}

/// A project as read: its card and what the entry shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectRead {
    pub card: FactCard,
    /// README title, else the manifest's name made readable, else the folder name made readable.
    pub name: String,
    /// README line, else the manifest's description.
    pub summary: String,
    /// The file limit stopped the walk (the card is partial).
    pub partial: bool,
}

/// Read one project folder: the card, a name and a line.
pub fn read_project(
    folder: &Path,
    rules: &EffectiveRules,
    me: Option<&GitIdentity>,
    limits: &Limits,
) -> Result<ProjectRead, ImportError> {
    let meta = std::fs::metadata(folder)
        .map_err(|_| ImportError::NotFound(folder.display().to_string()))?;
    if !meta.is_dir() {
        return Err(ImportError::NotFound(folder.display().to_string()));
    }
    let w = walk::walk(folder, &rules.scan.skip, limits.max_scan_files);

    let readme = w
        .readme
        .as_deref()
        .and_then(|p| walk::read_capped(p, walk::MAX_README_BYTES, None))
        .unwrap_or_default();
    let readme_title = nv_core::merge::readme_title(&readme);
    let readme_line = readme_description(&readme);

    let mut stack: Vec<String> = Vec::new();
    let mut manifests: Vec<String> = Vec::new();
    let mut info_name: Option<String> = None;
    let mut info_desc: Option<String> = None;
    for (depth, rel, path) in w.manifests.iter().take(walk::MAX_MANIFESTS) {
        let Some(text) = walk::read_capped(
            path,
            walk::MAX_MANIFEST_BYTES,
            Some(walk::MAX_MANIFEST_BYTES),
        ) else {
            continue;
        };
        manifests.push(rel.clone());
        if *depth == 0 {
            let info = manifest_info(rel, &text);
            if info_name.is_none() {
                info_name = info.name;
            }
            if info_desc.is_none() {
                info_desc = info.description;
            }
        }
        // A broken manifest names no skills; it is still listed.
        if let Ok(pkgs) = dependencies_of(rel, &text) {
            for s in skills_of_packages(&pkgs, &rules.dependency_skills) {
                if !stack.contains(&s) {
                    stack.push(s);
                }
            }
        }
    }
    for s in skills_of_markers(&w.paths, rules) {
        if !stack.contains(&s) {
            stack.push(s);
        }
    }

    let mut languages: Vec<LanguageShare> = w
        .languages
        .iter()
        .map(|(l, n)| LanguageShare {
            language: (*l).to_string(),
            files: *n,
        })
        .collect();
    languages.sort_by(|a, b| {
        b.files
            .cmp(&a.files)
            .then_with(|| a.language.cmp(&b.language))
    });

    let has_git = std::fs::symlink_metadata(folder.join(".git")).is_ok();
    let history = if has_git {
        git::history(folder, me)
    } else {
        None
    };
    let (first, last) = match &history {
        Some(h) => (h.first, h.last),
        None => (w.first, w.last),
    };
    let remote = if has_git {
        git::remote_of(folder)
    } else {
        None
    };

    let folder_name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match (&readme_title, &info_name) {
        (Some(t), _) => t.clone(),
        (None, Some(n)) => project_name(n, ""),
        (None, None) => project_name(&folder_name, ""),
    };
    let summary = readme_line.clone().or(info_desc).unwrap_or_default();

    let card = FactCard {
        languages,
        stack,
        files: w.files,
        lines: w.lines,
        first_change: first.map(Timestamp::from_unix),
        last_change: last.map(Timestamp::from_unix),
        commits: history.as_ref().map(|h| h.commits),
        your_share: history
            .as_ref()
            .and_then(|h| h.mine.map(|m| git::share(m, h.commits))),
        readme_title,
        readme_line,
        manifests,
        remote,
        folder: Some(folder.display().to_string()),
    };
    Ok(ProjectRead {
        card,
        name,
        summary,
        partial: w.stopped,
    })
}

/// One project's fact card.
pub fn fact_card(
    folder: &Path,
    rules: &EffectiveRules,
    me: Option<&GitIdentity>,
    limits: &Limits,
) -> Result<FactCard, ImportError> {
    read_project(folder, rules, me, limits).map(|r| r.card)
}

/// The skills a card proposes: its stack, then its languages that are vocabulary terms (with at
/// least [`MIN_LANGUAGE_FILES`] files, or the main one).
pub fn card_skills(card: &FactCard) -> Vec<String> {
    let mut out = card.stack.clone();
    for (i, l) in card.languages.iter().enumerate() {
        if (i == 0 || l.files >= MIN_LANGUAGE_FILES)
            && nv_core::lexicon::is_skill_term(&l.language)
            && !out.iter().any(|s| s.eq_ignore_ascii_case(&l.language))
        {
            out.push(l.language.clone());
        }
    }
    out
}

/// The review entry for a read project: kind project, the name and line, dates as month and
/// year, the remote's page as the link, the card, no bullets.
pub fn entry_of(read: &ProjectRead, now: Timestamp) -> FoundEntry {
    let card = &read.card;
    let link = card
        .remote
        .as_deref()
        .and_then(git::browse_link)
        .unwrap_or_default();
    let confidence = if card.readme_title.is_some() || !card.manifests.is_empty() {
        90
    } else {
        60
    };
    FoundEntry {
        kind: EntryKind::Project,
        name: read.name.clone(),
        role: String::new(),
        summary: read.summary.clone(),
        dates: change_dates(card.first_change, card.last_change, now),
        location: String::new(),
        link,
        bullets: Vec::new(),
        skills: card_skills(card),
        facts: Some(card.clone()),
        confidence: if read.partial {
            confidence.min(60)
        } else {
            confidence
        },
    }
}

/// The skills of several entries, each once with the entries it was seen in (most seen first,
/// then by name), categorised by the vocabulary.
pub fn skills_of_entries(entries: &[FoundEntry]) -> Vec<FoundSkill> {
    let mut by: BTreeMap<String, FoundSkill> = BTreeMap::new();
    for e in entries {
        for s in &e.skills {
            let k = s.to_lowercase();
            let fs = by.entry(k).or_insert_with(|| FoundSkill {
                name: s.clone(),
                category: nv_core::lexicon::category_of(s),
                seen_in: Vec::new(),
                ..FoundSkill::default()
            });
            if !fs.seen_in.contains(&e.name) {
                fs.seen_in.push(e.name.clone());
            }
        }
    }
    let mut out: Vec<FoundSkill> = by.into_values().collect();
    out.sort_by(|a, b| {
        b.seen_in
            .len()
            .cmp(&a.seen_in.len())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Chosen project folders as a batch (`ImportSource::Projects`): one project entry per folder,
/// the skills with the projects they were seen in, and what could not be read.
pub fn read_folders(
    folders: &[PathBuf],
    rules: &EffectiveRules,
    me: Option<&GitIdentity>,
    limits: &Limits,
    now: Timestamp,
) -> ImportBatch {
    read_folders_until(folders, rules, me, limits, now, &crate::Stop::new()).0
}

/// The `not_imported` line for `left` projects a stopped scan found but did not read.
pub fn unread_line(left: usize, why: crate::StopWhy) -> Skipped {
    Skipped {
        what: if left == 1 {
            "1 project that was found".to_string()
        } else {
            format!("{left} projects that were found")
        },
        why: format!("not read: the scan {}", why.words()),
    }
}

/// [`read_folders`], stopping between projects when `stop` is requested: the batch holds the
/// projects read so far, and the number beside it counts the ones left unread (the caller says
/// so with [`unread_line`]; several callers reading in parallel add their counts up first).
pub fn read_folders_until(
    folders: &[PathBuf],
    rules: &EffectiveRules,
    me: Option<&GitIdentity>,
    limits: &Limits,
    now: Timestamp,
    stop: &crate::Stop,
) -> (ImportBatch, usize) {
    let mut entries = Vec::new();
    let mut not_imported = Vec::new();
    let mut unread = 0;
    for (i, f) in folders.iter().enumerate() {
        if stop.why().is_some() {
            unread = folders.len() - i;
            break;
        }
        match read_project(f, rules, me, limits) {
            Ok(r) => {
                if r.partial {
                    not_imported.push(Skipped {
                        what: r.name.clone(),
                        why: format!(
                            "only the first {} files and folders were read (the scan limit)",
                            limits.max_scan_files
                        ),
                    });
                }
                entries.push(entry_of(&r, now));
            }
            Err(e) => not_imported.push(Skipped {
                what: f.display().to_string(),
                why: e.to_string(),
            }),
        }
    }
    let skills = skills_of_entries(&entries);
    let score = if not_imported.is_empty() { 100 } else { 80 };
    let batch = ImportBatch {
        source: ImportSource::Projects,
        entries,
        skills,
        not_imported,
        reader: ReaderReport {
            reader: "projects".to_string(),
            score,
            unplaced: Vec::new(),
            poor: false,
        },
        ..ImportBatch::default()
    };
    (batch, unread)
}

/// The current time, for the entries' `Present` (the frozen entry points take no `now`).
pub fn clock_now() -> Timestamp {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    Timestamp::from_unix(secs)
}

/// [`find`] then [`fact_card`] for each: the batch `import.find_projects` returns
/// (`ImportSource::Projects`). A stopped scan and missing folders are listed in `not_imported`.
pub fn read(
    roots: &[PathBuf],
    rules: &EffectiveRules,
    me: Option<&GitIdentity>,
    limits: &Limits,
) -> Result<ImportBatch, ImportError> {
    let report = scan(roots, rules, limits);
    let mut batch = read_folders(&report.projects, rules, me, limits, clock_now());
    for m in &report.missing {
        batch.not_imported.push(Skipped {
            what: m.display().to_string(),
            why: "not a folder on this PC".to_string(),
        });
    }
    if let Some(why) = report.stopped {
        batch.not_imported.push(Skipped {
            what: "the rest of the scan".to_string(),
            why,
        });
        batch.reader.score = batch.reader.score.min(70);
    }
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onedrive_on_a_mac_is_a_usual_place() {
        let home = Path::new("/Users/robin");
        let names: Vec<String> = [
            "OneDrive-Personal",
            "iCloud Drive",
            "OneDrive-Fernway Ltd",
            "Dropbox",
            "GoogleDrive-robin@example.com",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        let base = home.join("Library").join("CloudStorage");
        assert_eq!(
            mac_onedrive_places(home, &names),
            [
                base.join("OneDrive-Fernway Ltd").join("Documents"),
                base.join("OneDrive-Fernway Ltd").join("Desktop"),
                base.join("OneDrive-Personal").join("Documents"),
                base.join("OneDrive-Personal").join("Desktop"),
            ]
        );
        assert!(mac_onedrive_places(home, &[]).is_empty());
        assert!(mac_onedrive_places(home, &["OneDrive/../x".to_string()]).is_empty());
    }
}
