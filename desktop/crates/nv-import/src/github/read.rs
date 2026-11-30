//! The GitHub reader, the same over HTTP and `gh`: the repository list (paged), then for each
//! owned repository that is not a fork, in the order GitHub lists them (most recently pushed
//! first): the file tree at the default branch (one request: languages by file count, markers,
//! which manifests exist), the README's top, and up to a few root manifests from a fixed set of
//! well-known names. Every request counts against the run's cap and the repository's cap; when
//! a cap or GitHub's limit is reached the remaining repositories are still listed, from the
//! repository list alone, and the batch says so.

use serde::Deserialize;

use nv_core::repo::{project_name, readme_description};
use nv_core::{
    EffectiveRules, FactCard, FoundEntry, ImportBatch, ImportSource, LanguageShare, ReaderReport,
    Skipped, Timestamp,
};

use super::transport::{Reply, Transport};
use crate::deps::{dependencies_of, skills_of_markers, skills_of_packages};
use crate::projects::{ProjectRead, entry_of, files, git, skills_of_entries};
use crate::{ImportError, Limits};

/// The most pages of the repository list read (100 repositories a page).
pub const MAX_PAGES: u32 = 5;
/// How much of a README is kept.
const MAX_README_BYTES: usize = 16 * 1024;

/// Root manifests fetched for the stack, most telling first. Only those the tree shows exist
/// are asked for.
pub const WELL_KNOWN_MANIFESTS: &[&str] = &[
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "Cargo.toml",
    "go.mod",
    "pom.xml",
    "build.gradle.kts",
    "build.gradle",
    "gradle/libs.versions.toml",
    "Gemfile",
    "composer.json",
    "pubspec.yaml",
    "mix.exs",
    "Pipfile",
    "setup.py",
    "environment.yml",
];

/// The caps for one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub run: u32,
    pub per_repo: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Owner {
    login: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Repo {
    name: String,
    owner: Owner,
    fork: bool,
    description: Option<String>,
    language: Option<String>,
    topics: Vec<String>,
    created_at: Option<String>,
    pushed_at: Option<String>,
    html_url: Option<String>,
    clone_url: Option<String>,
    default_branch: Option<String>,
    size: u64,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct TreeItem {
    path: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Tree {
    tree: Vec<TreeItem>,
    truncated: bool,
}

/// A GitHub login or repository name: letters, digits and `-` (`.` and `_` too for a
/// repository), never a path.
fn safe_name(s: &str, repo: bool) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || (repo && (c == '.' || c == '_')))
}

/// A user name as typed (`@juno-marsh`, `https://github.com/juno-marsh`) made a login, or
/// [`ImportError::Refused`].
pub fn login_of(typed: &str) -> Result<String, ImportError> {
    let t = typed.trim().trim_end_matches('/');
    let t = t
        .strip_prefix("https://github.com/")
        .or_else(|| t.strip_prefix("http://github.com/"))
        .or_else(|| t.strip_prefix("github.com/"))
        .unwrap_or(t);
    let t = t.trim_start_matches('@');
    if t.len() > 39 || !safe_name(t, false) || t.starts_with('-') {
        return Err(ImportError::Refused(
            "that is not a GitHub user name (letters, digits and hyphens)".to_string(),
        ));
    }
    Ok(t.to_string())
}

/// Percent-encoding for a path part or a query value (`/` kept in a path when `keep_slash`).
fn encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'.' | b'_' | b'~')
            || (keep_slash && b == b'/')
        {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A raw file body, or a contents answer's base64 `content` decoded.
fn file_text(body: &[u8]) -> String {
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body)
        && v.get("encoding").and_then(|e| e.as_str()) == Some("base64")
        && let Some(c) = v.get("content").and_then(|c| c.as_str())
    {
        use base64::Engine;
        let clean: String = c.chars().filter(|ch| !ch.is_whitespace()).collect();
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(clean) {
            return String::from_utf8_lossy(&bytes).into_owned();
        }
    }
    String::from_utf8_lossy(body).into_owned()
}

fn cut(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut c = max;
        while !s.is_char_boundary(c) {
            c -= 1;
        }
        s.truncate(c);
    }
    s
}

fn timestamp(s: &Option<String>) -> Option<Timestamp> {
    s.as_deref().and_then(|t| Timestamp::parse(t).ok())
}

/// A topic that is a vocabulary skill, spelled as the vocabulary spells it (`nextjs` →
/// Next.js). Words that are also English words (`go`, `rest`) are passed over.
fn topic_skill(topic: &str) -> Option<String> {
    let t = topic.trim().to_lowercase();
    if t.is_empty() || nv_core::lexicon::case_sensitive_form(&t).is_some() {
        return None;
    }
    if let Some((term, _)) =
        nv_core::lexicon::all_terms().find(|(term, _)| term.to_lowercase() == t)
    {
        return Some(term.to_string());
    }
    nv_core::lexicon::SPELLINGS
        .iter()
        .find(|(spelled, _)| spelled.to_lowercase() == t)
        .map(|(_, term)| (*term).to_string())
}

/// Why the reading stopped early.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stop {
    Limited(Option<u64>),
    Cap,
}

struct Reader<'a, T: Transport> {
    t: &'a mut T,
    caps: Caps,
    stop: Option<Stop>,
}

impl<T: Transport> Reader<'_, T> {
    /// One GET within the run's cap; `None` once stopped (and from now on).
    fn get(&mut self, path: &str, raw: bool) -> Option<Result<Reply, ImportError>> {
        if self.stop.is_some() {
            return None;
        }
        if self.t.sent() >= self.caps.run {
            self.stop = Some(Stop::Cap);
            return None;
        }
        match self.t.get(path, raw) {
            Ok(r) if r.is_rate_limited() => {
                self.stop = Some(Stop::Limited(r.wait_secs()));
                None
            }
            other => Some(other),
        }
    }
}

fn wait_words(secs: Option<u64>) -> String {
    match secs {
        Some(s) if s < 90 => "in about a minute".to_string(),
        Some(s) => format!("in about {} minutes", s.div_ceil(60)),
        None => "later".to_string(),
    }
}

/// Read a user's repositories. `list_path(page)` is the list endpoint for one page.
pub fn read_repos<T: Transport>(
    t: &mut T,
    user: &str,
    list_path: &dyn Fn(u32) -> String,
    rules: &EffectiveRules,
    limits: &Limits,
    caps: Caps,
    now: Timestamp,
) -> Result<ImportBatch, ImportError> {
    let mut r = Reader {
        t,
        caps,
        stop: None,
    };
    let mut repos: Vec<Repo> = Vec::new();
    let mut not_imported: Vec<Skipped> = Vec::new();
    let mut page = 1;
    loop {
        let Some(reply) = r.get(&list_path(page), false) else {
            if page == 1 {
                return Err(match r.stop {
                    Some(Stop::Limited(secs)) => ImportError::RateLimited {
                        retry_after_secs: secs,
                    },
                    _ => ImportError::Refused("the request cap is zero".to_string()),
                });
            }
            not_imported.push(Skipped {
                what: format!("repositories after page {} of the list", page - 1),
                why: match r.stop {
                    Some(Stop::Limited(secs)) => format!(
                        "GitHub's hourly limit for reading without signing in was reached; try \
                         again {}",
                        wait_words(secs)
                    ),
                    _ => format!(
                        "the reader's cap of {} requests a run was reached",
                        caps.run
                    ),
                },
            });
            break;
        };
        let reply = match reply {
            Ok(rep) => rep,
            Err(e) if page == 1 => return Err(e),
            Err(e) => {
                not_imported.push(Skipped {
                    what: format!("page {page} of the repository list"),
                    why: e.to_string(),
                });
                break;
            }
        };
        match reply.status {
            200 => {}
            404 if page == 1 => {
                return Err(ImportError::NotFound(format!("a GitHub user named {user}")));
            }
            s if page == 1 => {
                return Err(ImportError::Network(format!("GitHub answered {s}")));
            }
            s => {
                not_imported.push(Skipped {
                    what: format!("page {page} of the repository list"),
                    why: format!("GitHub answered {s}"),
                });
                break;
            }
        }
        let list: Vec<Repo> = serde_json::from_slice(&reply.body)
            .map_err(|_| ImportError::Unreadable("GitHub's repository list".to_string()))?;
        let empty = list.is_empty();
        repos.extend(list);
        if !reply.has_next || empty || page >= MAX_PAGES {
            break;
        }
        page += 1;
    }

    let mut entries: Vec<FoundEntry> = Vec::new();
    let mut listed_only: Vec<String> = Vec::new();
    for repo in repos {
        if !safe_name(&repo.name, true) || !safe_name(&repo.owner.login, false) {
            not_imported.push(Skipped {
                what: repo.name.chars().take(100).collect(),
                why: "a repository name we do not read".to_string(),
            });
            continue;
        }
        if repo.fork {
            not_imported.push(Skipped {
                what: repo.name.clone(),
                why: "a fork: whose commits are whose cannot be told without signing in"
                    .to_string(),
            });
            continue;
        }
        let (read, deep) = read_repo(&mut r, &repo, rules, limits);
        if !deep && repo.size > 0 {
            listed_only.push(repo.name.clone());
        }
        let mut entry = entry_of(&read, now);
        if let Some(url) = repo
            .html_url
            .as_deref()
            .filter(|u| u.starts_with("https://"))
        {
            entry.link = url.to_string();
        }
        for topic in &repo.topics {
            if let Some(s) = topic_skill(topic)
                && !entry
                    .skills
                    .iter()
                    .any(|have| have.eq_ignore_ascii_case(&s))
            {
                entry.skills.push(s);
            }
        }
        entries.push(entry);
    }

    let mut score = 100u8;
    if let Some(stop) = &r.stop
        && !listed_only.is_empty()
    {
        let why = match stop {
            Stop::Limited(secs) => format!(
                "GitHub's hourly limit for reading without signing in was reached; these are \
                 listed from the repository list only (no stack or file counts); try again {}",
                wait_words(*secs)
            ),
            Stop::Cap => format!(
                "the reader's cap of {} requests a run was reached; these are listed from the \
                 repository list only (no stack or file counts)",
                r.caps.run
            ),
        };
        not_imported.push(Skipped {
            what: listed_only.join(", "),
            why,
        });
        score = 60;
    }
    let skills = skills_of_entries(&entries);
    Ok(ImportBatch {
        source: ImportSource::GitHub {
            user: user.to_string(),
        },
        entries,
        skills,
        not_imported,
        reader: ReaderReport {
            reader: "github".to_string(),
            score,
            unplaced: Vec::new(),
            poor: false,
        },
        ..ImportBatch::default()
    })
}

/// One repository: its card from the list alone, deepened by its tree, README and manifests
/// while the caps allow. The flag says whether the tree was read.
fn read_repo<T: Transport>(
    r: &mut Reader<'_, T>,
    repo: &Repo,
    rules: &EffectiveRules,
    limits: &Limits,
) -> (ProjectRead, bool) {
    let mut card = FactCard {
        first_change: timestamp(&repo.created_at),
        last_change: timestamp(&repo.pushed_at),
        remote: repo.clone_url.as_deref().map(git::strip_credentials),
        ..FactCard::default()
    };
    if let Some(l) = repo.language.as_deref().filter(|l| !l.trim().is_empty()) {
        card.languages = vec![LanguageShare {
            language: l.to_string(),
            files: 0,
        }];
    }
    let mut out = ProjectRead {
        name: project_name(&repo.name, ""),
        summary: repo.description.clone().unwrap_or_default(),
        card,
        partial: false,
    };
    let base = format!(
        "/repos/{}/{}",
        encode(&repo.owner.login, false),
        encode(&repo.name, false)
    );
    let branch = repo
        .default_branch
        .clone()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| "HEAD".to_string());
    if repo.size == 0 {
        return (out, false); // an empty repository has no tree
    }
    let mut used = 0u32;
    let per_repo = r.caps.per_repo;

    // 1. The tree.
    if used >= per_repo {
        return (out, false);
    }
    used += 1;
    let Some(Ok(reply)) = r.get(
        &format!("{base}/git/trees/{}?recursive=1", encode(&branch, true)),
        false,
    ) else {
        return (out, false);
    };
    let tree: Tree = if reply.status == 200 {
        serde_json::from_slice(&reply.body).unwrap_or_default()
    } else {
        return (out, false);
    };
    out.partial = tree.truncated;
    let mut paths: Vec<String> = Vec::new();
    let mut langs: std::collections::BTreeMap<&'static str, u32> = Default::default();
    let mut text_files = 0u32;
    for item in tree
        .tree
        .iter()
        .take(usize::try_from(limits.max_scan_files).unwrap_or(usize::MAX))
    {
        let p = item.path.trim_matches('/');
        let segs: Vec<&str> = p.split('/').collect();
        let (dirs, name) = match item.kind.as_str() {
            "tree" => (&segs[..], ""),
            _ => (
                &segs[..segs.len().saturating_sub(1)],
                segs.last().copied().unwrap_or(""),
            ),
        };
        if dirs.iter().any(|d| files::card_skips(d, &rules.scan.skip)) {
            continue;
        }
        if item.kind == "tree" {
            paths.push(format!("{p}/"));
            continue;
        }
        if item.kind != "blob" || files::is_secret_looking(name) {
            continue;
        }
        paths.push(p.to_string());
        if files::is_generated(name) || !files::is_text(name) {
            continue;
        }
        text_files += 1;
        if let Some(l) = files::language_of(name) {
            *langs.entry(l).or_insert(0) += 1;
        }
    }
    let mut languages: Vec<LanguageShare> = langs
        .into_iter()
        .map(|(l, n)| LanguageShare {
            language: l.to_string(),
            files: n,
        })
        .collect();
    languages.sort_by(|a, b| {
        b.files
            .cmp(&a.files)
            .then_with(|| a.language.cmp(&b.language))
    });
    if !languages.is_empty() {
        out.card.languages = languages;
    }
    out.card.files = text_files;

    // 2. The README's top.
    if used < per_repo {
        used += 1;
        if let Some(Ok(reply)) = r.get(&format!("{base}/readme"), true)
            && reply.status == 200
        {
            let readme = cut(file_text(&reply.body), MAX_README_BYTES);
            out.card.readme_title = nv_core::merge::readme_title(&readme);
            out.card.readme_line = readme_description(&readme);
        }
    }
    if let Some(t) = &out.card.readme_title {
        out.name = t.clone();
    }
    if out.summary.trim().is_empty()
        && let Some(l) = &out.card.readme_line
    {
        out.summary = l.clone();
    }

    // 3. Root manifests that exist, most telling first.
    let mut stack: Vec<String> = Vec::new();
    for m in WELL_KNOWN_MANIFESTS {
        if !paths.iter().any(|p| p.eq_ignore_ascii_case(m)) {
            continue;
        }
        if used >= per_repo || r.stop.is_some() {
            break;
        }
        used += 1;
        let Some(Ok(reply)) = r.get(
            &format!(
                "{base}/contents/{}?ref={}",
                encode(m, true),
                encode(&branch, false)
            ),
            true,
        ) else {
            continue;
        };
        if reply.status != 200 {
            continue;
        }
        out.card.manifests.push((*m).to_string());
        let text = file_text(&reply.body);
        if let Ok(pkgs) = dependencies_of(m, &text) {
            for s in skills_of_packages(&pkgs, &rules.dependency_skills) {
                if !stack.contains(&s) {
                    stack.push(s);
                }
            }
        }
    }
    for s in skills_of_markers(&paths, rules) {
        if !stack.contains(&s) {
            stack.push(s);
        }
    }
    out.card.stack = stack;
    (out, true)
}
