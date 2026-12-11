//! Round 5, "Bring your work in" (`nostavio-round5-build.md` §2.1, §2.3, §2.5, §3 C):
//! `import.read`, `import.read_with_ai`, `import.review`, `import.apply`,
//! `import.find_projects`, `import.github`, `import.draft_bullets`, `history.list`,
//! `history.remove`.
//!
//! * `import.read` runs the `nv-import` reader for the source with the rules in force
//!   (`services::rules::effective`) and `nv_import::Limits`, on a blocking thread with a
//!   timeout. Never AI. A host path must be a regular file (a folder for a notes folder); a
//!   paired device sends the bytes (the router refuses its host paths).
//! * `import.read_with_ai` is round 4's Claude Code résumé import (the same extraction, the
//!   same `ImportResume` task) returning an `ImportBatch`, behind the `importFallback` switch
//!   (`services::ai_use::request_gate`, `confirm`).
//! * `import.find_projects` (host PC only) scans by the stored `ScanRules` and reads each
//!   project's fact card on up to [`CARD_THREADS`] threads; a card for a project the bank already
//!   holds is kept at once in `fact_cards` (the rest when the review is applied).
//!   `import.github` reads a user's repositories (public API, cached under the data folder,
//!   rate limits said as a sentence with the wait; private ones only through the PC's `gh`).
//! * `import.review` merges batches against the bank (`nv_core::import_review::build_review`);
//!   `import.apply` writes the selected rows in one transaction
//!   (`nv_core::import_review::plan_apply`), then pairs the jobs, re-ranks once, marks stale
//!   versions, records the import and publishes `bank.updated`. Applying a review twice changes
//!   nothing.
//! * `import.draft_bullets`: fact cards and names only, one batched small-model run, proposals
//!   `(verify)` and unconfirmed, behind the `draftBullets` switch.
//!
//! The authorization table (`rpc::ACCESS`) already refuses a paired device's host paths
//! (`PairedUploadOnly`) and its `import.find_projects` (`LocalOnly`).
//!
//! Security round (H3): a résumé PDF's text (the rules reader's and the AI import's) is read in
//! a short-lived child process of the host's own executable with a time and memory limit
//! ([`child`]); the host never runs the PDF parser itself.
//!
//! Owner: round 5, area C.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod child;

use nv_agent::{
    DraftBulletsInput, DraftBulletsOutput, DraftProject, ImportResumeOutput, Task, build_prompt,
    check_draft_bullets, parse_output,
};
use nv_core::import_review::{
    ApplyInputs, ReviewInputs, TrackedApplication, build_review, plan_apply,
};
use nv_core::merge::bullet_key;
use nv_core::{
    BulletOrigin, EffectiveRules, EntryKind, FactCard, FoundBullet, FoundEntry, FoundFact,
    FoundSkill, ImportBatch, ImportReview, ImportSource, NoteBullet, NoteKind, PastApplication,
    ReaderReport, ResumeImport,
};
use nv_import::{ImportError, Limits, Stop, StopWhy};
use nv_proto::{
    BankSnapshot, DraftBulletsParams, Empty, ErrorCode, HistoryIdParams, ImportAiParams,
    ImportApplied, ImportApplyParams, ImportGithubParams, ImportReadParams, ImportReviewParams,
    ProtoError,
};

use crate::ctx::{HostCtx, store_err};
use crate::run::agent::{record_usage, run_task};
use crate::run::util::{publish_bank, uuid};
use crate::services::ai_use::{AiCall, request_gate};

/// How long one reader may run (the method's own timeout is longer).
pub const READ_TIMEOUT: Duration = Duration::from_secs(240);
/// How long the project finder may run before it is asked to stop.
pub const FIND_TIMEOUT: Duration = Duration::from_secs(270);
/// How long a finder asked to stop has to hand back what it found (it stops between folders
/// and between projects; with [`FIND_TIMEOUT`] this stays under the method's own 300 seconds).
pub const FIND_GRACE: Duration = Duration::from_secs(20);
/// How long a GitHub read may run.
pub const GITHUB_TIMEOUT: Duration = Duration::from_secs(160);
/// Fact cards read at once.
pub const CARD_THREADS: usize = 4;
/// The most batches one review takes.
pub const MAX_BATCHES: usize = 20;
/// The model for the résumé fallback (round 4's import model).
pub const IMPORT_MODEL: &str = crate::services::bank::LARGE_MODEL;

/// Sentences `import.*` answers with.
pub const NO_FILE: &str = "That file is not on this PC.";
pub const NO_NOTES_FOLDER: &str = "That folder is not on this PC.";
pub const NEED_FILE: &str = "Choose a file, or drop one here.";
pub const NOT_A_READ_SOURCE: &str =
    "Projects on this PC and GitHub are read with Find my projects and the GitHub door.";
pub const NO_GITHUB_HERE: &str =
    "GitHub is not reached from a sandbox or test host; point it at a stand-in first.";
pub const NO_CARDS: &str = "None of these projects has a fact card (Find my projects or GitHub make one); type their bullets instead.";

#[derive(Default)]
pub struct ImportService {
    /// Test seam: the GitHub API base (a loopback stand-in); `None`: the public API.
    github_base: Mutex<Option<String>>,
    /// Test seam: the `gh` program; `None`: `gh` on the PATH.
    gh_program: Mutex<Option<PathBuf>>,
    /// Test seam: the profile folder the usual places are under; `None`: the user's profile.
    profile_root: Mutex<Option<PathBuf>>,
    /// One project scan at a time. Held by the scanning thread itself until it has really
    /// ended, so a scan that outlives its request never runs beside the next one.
    scan_lock: Arc<tokio::sync::Mutex<()>>,
    /// The scan that is running, for `import.stop_find`.
    scan_stop: Mutex<Option<Stop>>,
    /// One apply at a time.
    apply_lock: tokio::sync::Mutex<()>,
}

/// A reader's refusal as a wire error (its message is a sentence that never quotes the file).
pub fn import_err(e: ImportError) -> ProtoError {
    match e {
        ImportError::RateLimited { retry_after_secs } => {
            let wait = match retry_after_secs {
                Some(s) if s >= 90 => format!(" Try again in about {} minutes.", s.div_ceil(60)),
                Some(s) => format!(" Try again in about {s} seconds."),
                None => " Try again in an hour.".to_string(),
            };
            ProtoError::new(
                ErrorCode::RateLimited,
                format!("GitHub asked us to wait before reading more.{wait}"),
            )
            .with_data(serde_json::json!({ "retryAfterSecs": retry_after_secs }))
        }
        ImportError::NotFound(_) => ProtoError::not_found(e.to_string()),
        ImportError::Network(_) => ProtoError::new(ErrorCode::Unavailable, e.to_string()),
        ImportError::NotBuilt(_) => ProtoError::not_implemented("this reader"),
        other => ProtoError::bad_request(other.to_string()),
    }
}

/// Run `f` on a blocking thread, at most `timeout`.
async fn blocking<T: Send + 'static>(
    timeout: Duration,
    f: impl FnOnce() -> Result<T, ImportError> + Send + 'static,
) -> Result<T, ProtoError> {
    let h = tokio::task::spawn_blocking(f);
    match tokio::time::timeout(timeout, h).await {
        Err(_) => Err(ProtoError::new(
            ErrorCode::Unavailable,
            "Reading took too long and was stopped.",
        )),
        Ok(Err(_)) => Err(ProtoError::internal("the reader stopped")),
        Ok(Ok(r)) => r.map_err(import_err),
    }
}

/// Run a scan `f` on a blocking thread. At `timeout` it is asked to stop (`stop`, the one `f`
/// looks at) and has `grace` to hand back what it has so far, which is then the answer; only a
/// scan that does not come back in that time is an error.
async fn blocking_until<T: Send + 'static>(
    timeout: Duration,
    grace: Duration,
    stop: &Stop,
    f: impl FnOnce() -> Result<T, ImportError> + Send + 'static,
) -> Result<T, ProtoError> {
    let mut h = tokio::task::spawn_blocking(f);
    let joined = match tokio::time::timeout(timeout, &mut h).await {
        Ok(joined) => joined,
        Err(_) => {
            stop.request(StopWhy::TimeLimit);
            match tokio::time::timeout(grace, &mut h).await {
                Ok(joined) => joined,
                Err(_) => {
                    return Err(ProtoError::new(
                        ErrorCode::Unavailable,
                        "Reading took too long and was stopped.",
                    ));
                }
            }
        }
    };
    match joined {
        Err(_) => Err(ProtoError::internal("the reader stopped")),
        Ok(r) => r.map_err(import_err),
    }
}

fn file_name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The file's bytes: a regular file on this PC, or the upload. Over the size limit is refused.
fn file_bytes(
    path: Option<&str>,
    upload: Option<&nv_proto::Bytes>,
    limits: &Limits,
) -> Result<(Vec<u8>, Option<PathBuf>), ProtoError> {
    if let Some(p) = path.map(str::trim).filter(|p| !p.is_empty()) {
        let pb = PathBuf::from(p);
        let meta = std::fs::metadata(&pb).map_err(|_| ProtoError::not_found(NO_FILE))?;
        if !meta.is_file() {
            return Err(ProtoError::bad_request(NO_FILE));
        }
        if meta.len() > limits.max_file_bytes {
            return Err(import_err(ImportError::TooLarge(
                "the file is over the size limit",
            )));
        }
        let bytes = std::fs::read(&pb).map_err(|_| ProtoError::bad_request(NO_FILE))?;
        return Ok((bytes, Some(pb)));
    }
    match upload {
        Some(b) if b.0.len() as u64 > limits.max_file_bytes => Err(import_err(
            ImportError::TooLarge("the file is over the size limit"),
        )),
        Some(b) => Ok((b.0.clone(), None)),
        None => Err(ProtoError::bad_request(NEED_FILE)),
    }
}

/// A PDF's raw text from a child process ([`child::Job::PdfText`]); a limit or a failure is the
/// child's plain sentence.
fn pdf_text_in_child(bytes: &[u8], caps: child::Caps) -> Result<String, ImportError> {
    child::run(child::Job::PdfText, bytes, caps)
        .map(|out| String::from_utf8_lossy(&out).into_owned())
        .map_err(|e| ImportError::Stopped(child::sentence(child::Job::PdfText, &e)))
}

/// The AI import's résumé text (`nv_agent::extract_resume_text`) from a child process: the
/// file's size is checked first, then the child reads it within its limits.
pub async fn resume_text_in_child(ctx: &HostCtx, path: &Path) -> Result<String, ProtoError> {
    let job = child::Job::ResumeText;
    let too_large = || {
        ProtoError::bad_request(format!(
            "That file is too large to read: at most {} MB.",
            nv_agent::MAX_RESUME_BYTES / (1024 * 1024)
        ))
    };
    let meta = std::fs::metadata(path).map_err(|_| ProtoError::bad_request(NO_FILE))?;
    if meta.len() > nv_agent::MAX_RESUME_BYTES {
        return Err(too_large());
    }
    let abs = std::path::absolute(path).map_err(|_| ProtoError::bad_request(NO_FILE))?;
    let caps = child::caps_for(ctx, job);
    let input = abs.to_string_lossy().into_owned().into_bytes();
    tokio::task::spawn_blocking(move || child::run(job, &input, caps))
        .await
        .map_err(|_| ProtoError::internal("text extraction stopped"))?
        .map(|out| String::from_utf8_lossy(&out).into_owned())
        .map_err(|e| ProtoError::bad_request(child::sentence(job, &e)))
}

/// The name a source's file is shown by: the one it names, else the path's.
fn shown_name(named: &str, path: Option<&Path>) -> String {
    let n = named.trim();
    if !n.is_empty() {
        // A name only, never a path.
        return n.rsplit(['/', '\\']).next().unwrap_or(n).to_string();
    }
    path.map(file_name_of).unwrap_or_else(|| "file".into())
}

/// Sent applications the tracker holds (company, role, day sent).
fn tracked(store: &nv_store::Store) -> Result<Vec<TrackedApplication>, ProtoError> {
    Ok(store
        .confirmed_submissions()
        .map_err(store_err)?
        .into_iter()
        .map(|a| TrackedApplication {
            company: a.company,
            role: a.role,
            date: a.proof.map(|p| p.submitted_at.date_string()),
        })
        .collect())
}

/// Past applications (the history) and sent ones (the tracker), for the applied-before mark.
pub fn applied_index(
    store: &nv_store::Store,
) -> Result<nv_core::import_review::AppliedIndex, ProtoError> {
    let history = store.history().map_err(store_err)?;
    let tracked = tracked(store)?;
    Ok(nv_core::import_review::AppliedIndex::new(
        &history, &tracked,
    ))
}

/// A card's applied-before mark (none for a job the user already has an application on: its
/// own state says so).
pub fn mark_applied(card: &mut nv_core::JobCard, ix: &nv_core::import_review::AppliedIndex) {
    card.applied_before = if card.application_id.is_some() || ix.is_empty() {
        None
    } else {
        ix.find(&card.company, &card.role)
    };
}

/// The fact cards the bank holds for its projects.
fn held_cards(
    store: &nv_store::Store,
    notes: &[nv_core::ProjectNote],
) -> Result<BTreeMap<String, FactCard>, ProtoError> {
    let mut out = BTreeMap::new();
    for n in notes.iter().filter(|n| n.kind == NoteKind::Project) {
        if let Some(c) = store.fact_card(&n.id).map_err(store_err)? {
            out.insert(n.id.clone(), c);
        }
    }
    Ok(out)
}

/// Whether the GitHub CLI is on this PC and signed in to github.com, read from its own files
/// only (the `gh` program on the PATH and its `hosts.yml` naming github.com with a user): no
/// command is run and nothing is sent. Cached for a minute (`sys.status` asks often).
pub fn gh_signed_in() -> bool {
    static CACHE: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);
    if let Ok(c) = CACHE.lock()
        && let Some((at, v)) = *c
        && at.elapsed() < Duration::from_secs(60)
    {
        return v;
    }
    let v = gh_on_path() && gh_hosts_file().is_some_and(|t| gh_hosts_has_github(&t));
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((std::time::Instant::now(), v));
    }
    v
}

fn gh_on_path() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let names: &[&str] = if cfg!(windows) { &["gh.exe"] } else { &["gh"] };
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .any(|d| names.iter().any(|n| d.join(n).is_file()))
}

/// `gh`'s `hosts.yml` (`GH_CONFIG_DIR`, else `%APPDATA%\GitHub CLI` on Windows, else
/// `~/.config/gh`), at most 64 KB.
fn gh_hosts_file() -> Option<String> {
    let dir = std::env::var_os("GH_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            if cfg!(windows) {
                std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("GitHub CLI"))
            } else {
                user_profile().map(|h| h.join(".config").join("gh"))
            }
        })?;
    let f = dir.join("hosts.yml");
    let meta = std::fs::metadata(&f).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    std::fs::read_to_string(f).ok()
}

/// A `hosts.yml` with a `github.com:` block naming a user (or holding a token).
pub fn gh_hosts_has_github(text: &str) -> bool {
    let mut inside = false;
    for line in text.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            inside = line.trim_end() == "github.com:";
            continue;
        }
        let l = line.trim();
        if inside
            && (l.starts_with("user:") || l.starts_with("oauth_token:"))
            && l.split_once(':').is_some_and(|(_, v)| !v.trim().is_empty())
        {
            return true;
        }
    }
    false
}

/// The usual places' profile folder: the user's own (`USERPROFILE`, `HOME`).
fn user_profile() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// This PC's git identity (`git config --global user.name / user.email`), for the share of
/// commits. Read-only; nothing is changed.
fn git_identity() -> Option<nv_import::projects::GitIdentity> {
    // macOS: never Apple's stub without the developer tools (it would open a dialog).
    let git = nv_import::projects::git::git_program()?;
    let get = |key: &str| -> Option<String> {
        let mut c = std::process::Command::new(&git);
        c.args(["config", "--global", "--get", key])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let (ok, out) = nv_import::projects::git::run_command(c, Duration::from_secs(5))?;
        let v = String::from_utf8_lossy(&out).trim().to_string();
        (ok && !v.is_empty() && !v.contains('\n')).then_some(v)
    };
    let (name, email) = (get("user.name"), get("user.email"));
    if name.is_none() && email.is_none() {
        return None;
    }
    Some(nv_import::projects::GitIdentity {
        name: name.unwrap_or_default(),
        email: email.unwrap_or_default(),
    })
}

/// Project folders' fact cards, at most [`CARD_THREADS`] at once, as the finder's batch.
fn read_projects(
    folders: Vec<PathBuf>,
    rules: &EffectiveRules,
    me: Option<&nv_import::projects::GitIdentity>,
    limits: &Limits,
    stop: &Stop,
) -> ImportBatch {
    let now = nv_import::projects::clock_now();
    let per = folders.len().div_ceil(CARD_THREADS).max(1);
    let chunks: Vec<Vec<PathBuf>> = folders.chunks(per).map(<[PathBuf]>::to_vec).collect();
    let parts: Vec<(ImportBatch, usize)> = std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|c| {
                s.spawn(move || {
                    nv_import::projects::read_folders_until(&c, rules, me, limits, now, stop)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut batch = ImportBatch {
        source: ImportSource::Projects,
        ..ImportBatch::default()
    };
    let mut unread = 0;
    for (p, left) in parts {
        batch.entries.extend(p.entries);
        batch.not_imported.extend(p.not_imported);
        unread += left;
    }
    // A stopped scan: one line for the projects it found and did not get to.
    if let (Some(why), true) = (stop.why(), unread > 0) {
        batch
            .not_imported
            .push(nv_import::projects::unread_line(unread, why));
    }
    batch.skills = nv_import::projects::skills_of_entries(&batch.entries);
    batch.reader = ReaderReport {
        reader: "projects".into(),
        score: if batch.not_imported.is_empty() {
            100
        } else {
            80
        },
        unplaced: Vec::new(),
        poor: false,
    };
    batch
}

/// Round 4's `ImportResume` output as a batch (the review shows it like any reader's).
fn batch_of_import(out: ImportResumeOutput, file: &str) -> ImportBatch {
    let id = &out.identity;
    let from = "résumé, read with Claude";
    let mut identity: Vec<FoundFact> = [
        ("name", &id.name),
        ("email", &id.email),
        ("phone", &id.phone),
        ("location", &id.location),
        ("linkedin", &id.linkedin),
        ("github", &id.github),
        ("website", &id.website),
        ("selfIntro", &id.self_intro),
    ]
    .into_iter()
    .filter(|(_, v)| !v.trim().is_empty())
    .map(|(f, v)| FoundFact {
        field: f.into(),
        value: v.trim().to_string(),
        from: from.into(),
    })
    .collect();
    identity.extend(id.coursework.iter().map(|c| FoundFact {
        field: "coursework".into(),
        value: c.clone(),
        from: from.into(),
    }));
    let origin = BulletOrigin::Resume {
        file: file.to_string(),
    };
    let mut entries: Vec<FoundEntry> = id
        .education
        .iter()
        .map(|e| FoundEntry {
            kind: EntryKind::Education,
            name: e.school.clone(),
            role: e.degree.clone(),
            dates: e.dates.clone(),
            location: e.location.clone(),
            confidence: 80,
            ..FoundEntry::default()
        })
        .collect();
    for n in &out.notes {
        let job = id.experiences.iter().find(|x| x.id == n.id);
        entries.push(FoundEntry {
            kind: if n.kind == NoteKind::Job {
                EntryKind::Job
            } else {
                EntryKind::Project
            },
            name: n.name.clone(),
            role: n.role.clone(),
            summary: n.summary.clone(),
            dates: if n.dates.trim().is_empty() {
                job.map(|j| j.dates.clone()).unwrap_or_default()
            } else {
                n.dates.clone()
            },
            location: job.map(|j| j.location.clone()).unwrap_or_default(),
            link: n.link.clone(),
            bullets: n
                .bullets
                .iter()
                .map(|b| FoundBullet {
                    text: b.text.clone(),
                    origin: origin.clone(),
                    ..FoundBullet::default()
                })
                .collect(),
            skills: n.skills.iter().chain(&n.tech).cloned().collect(),
            facts: None,
            confidence: 80,
        });
    }
    let skills = out
        .skills
        .iter()
        .map(|s| FoundSkill {
            name: s.name.clone(),
            category: Some(s.category),
            seen_in: vec!["résumé".into()],
            ..FoundSkill::default()
        })
        .collect();
    ImportBatch {
        source: ImportSource::Resume {
            file: file.to_string(),
        },
        identity,
        entries,
        skills,
        reader: ReaderReport {
            reader: "resume (Claude)".into(),
            score: 100,
            unplaced: Vec::new(),
            poor: false,
        },
        ..ImportBatch::default()
    }
}

impl ImportService {
    /// Test seam: read GitHub from `base` (a loopback stand-in).
    pub fn use_github_api(&self, base: &str) {
        if let Ok(mut b) = self.github_base.lock() {
            *b = Some(base.to_string());
        }
    }

    /// Test seam: the `gh` program to run for private repositories.
    pub fn use_gh(&self, program: PathBuf) {
        if let Ok(mut g) = self.gh_program.lock() {
            *g = Some(program);
        }
    }

    /// Test seam: the profile folder the usual places are looked for under.
    pub fn use_profile_root(&self, root: PathBuf) {
        if let Ok(mut r) = self.profile_root.lock() {
            *r = Some(root);
        }
    }

    fn profile_root(&self) -> Option<PathBuf> {
        self.profile_root.lock().ok().and_then(|r| r.clone())
    }

    /// `import.read`: one source through its reader, rules only.
    pub async fn read(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportReadParams,
    ) -> Result<ImportBatch, ProtoError> {
        let rules = crate::services::rules::effective(ctx);
        let limits = Limits::default();
        let mut batch = match p.source.clone() {
            ImportSource::Projects | ImportSource::GitHub { .. } => {
                return Err(ProtoError::bad_request(NOT_A_READ_SOURCE));
            }
            ImportSource::NotesFolder { path, .. } => {
                if p.upload.is_some() {
                    return Err(ProtoError::bad_request(NO_NOTES_FOLDER));
                }
                let folder = p
                    .path
                    .clone()
                    .filter(|x| !x.trim().is_empty())
                    .unwrap_or(path);
                let folder = PathBuf::from(folder.trim());
                if !std::fs::metadata(&folder).is_ok_and(|m| m.is_dir()) {
                    return Err(ProtoError::not_found(NO_NOTES_FOLDER));
                }
                blocking(READ_TIMEOUT, move || {
                    nv_import::notes::read(&folder, &rules, &limits)
                })
                .await?
            }
            ImportSource::Resume { file } => {
                let (bytes, path) = file_bytes(p.path.as_deref(), p.upload.as_ref(), &limits)?;
                let name = shown_name(&file, path.as_deref());
                // H3: the PDF's text comes from a child process with limits.
                let caps = child::caps_for(ctx, child::Job::PdfText);
                blocking(READ_TIMEOUT, move || {
                    let pdf = move |b: &[u8]| pdf_text_in_child(b, caps);
                    nv_import::resume::read_with(&bytes, &name, &rules, &limits, &pdf)
                })
                .await?
            }
            ImportSource::LinkedIn { file } => {
                let (bytes, path) = file_bytes(p.path.as_deref(), p.upload.as_ref(), &limits)?;
                let name = shown_name(&file, path.as_deref());
                blocking(READ_TIMEOUT, move || {
                    nv_import::linkedin::read(&bytes, &name, &rules, &limits)
                })
                .await?
            }
            ImportSource::Applications { file } => {
                let (bytes, path) = file_bytes(p.path.as_deref(), p.upload.as_ref(), &limits)?;
                let name = shown_name(&file, path.as_deref());
                let columns = p.columns.clone();
                blocking(READ_TIMEOUT, move || {
                    nv_import::applications::read(&bytes, &name, columns.as_ref(), &rules, &limits)
                })
                .await?
            }
        };
        // The one poor-read threshold (`ReaderReport::POOR_BELOW`): the window reads the flag.
        batch.reader = batch.reader.marked();
        tracing::info!(
            reader = %batch.reader.reader,
            score = batch.reader.score,
            entries = batch.entries.len(),
            skills = batch.skills.len(),
            applications = batch.applications.len(),
            "import read"
        );
        Ok(batch)
    }

    /// `import.read_with_ai`: the résumé fallback, gated.
    pub async fn read_with_ai(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportAiParams,
    ) -> Result<ImportBatch, ProtoError> {
        request_gate(ctx, AiCall::ReadWithAi, p.confirm)?;
        let limits = Limits::default();
        let (bytes, path) = file_bytes(p.path.as_deref(), p.upload.as_ref(), &limits)?;
        let name = shown_name(&p.file, path.as_deref());
        // Round 6: the use's agent (a blocked choice answers with its sentence).
        let agent = crate::services::automation::agent_for_request(
            ctx,
            nv_core::AiUseKind::ImportFallback,
        )?;
        if agent == nv_core::AgentKind::Claude && ctx.services.system.claude_ready().is_none() {
            return Err(ProtoError::new(
                ErrorCode::Unavailable,
                "Claude Code is not available on this PC; install it and sign in.",
            ));
        }
        // Round 4's extraction reads a file: an upload is written to a run folder first and
        // removed after.
        let (file, temp) = match path {
            Some(pb) => (pb, None),
            None => {
                let dir = ctx.data.runs().join(uuid());
                std::fs::create_dir_all(&dir)
                    .map_err(|_| ProtoError::internal("the run folder could not be made"))?;
                let safe = crate::paths::safe_component(&name);
                let f = dir.join(if safe.is_empty() {
                    "resume".into()
                } else {
                    safe
                });
                std::fs::write(&f, &bytes)
                    .map_err(|_| ProtoError::internal("the file could not be kept"))?;
                (f, Some(dir))
            }
        };
        // H3: in a child process with limits.
        let text = resume_text_in_child(ctx, &file).await;
        if let Some(d) = temp {
            let _ = std::fs::remove_dir_all(d);
        }
        let text = text?;
        let input = nv_agent::ImportResumeInput {
            file_name: name.clone(),
            text,
        };
        let prompt = build_prompt(Task::ImportResume, &input);
        if agent != nv_core::AgentKind::Claude {
            let out: ImportResumeOutput = crate::services::bank::other_agent_output(
                ctx,
                agent,
                nv_core::AiUseKind::ImportFallback,
                Task::ImportResume,
                prompt,
                IMPORT_MODEL,
                "résumé data",
                |v| {
                    parse_output(Task::ImportResume, v)
                        .map_err(|e| format!("the résumé data was rejected: {e}"))
                },
            )
            .await
            .map_err(|(code, m)| ProtoError::new(code, m))?;
            return Ok(batch_of_import(out, &name));
        }
        let r = run_task(ctx, Task::ImportResume, prompt, IMPORT_MODEL, None, None)
            .await
            .map_err(|e| ProtoError::new(ErrorCode::Unavailable, e))?;
        record_usage(ctx, None, Task::ImportResume, &r);
        let out: ImportResumeOutput = r
            .structured
            .as_ref()
            .filter(|_| !r.is_error)
            .ok_or_else(|| {
                ProtoError::new(
                    ErrorCode::Unavailable,
                    "Claude Code returned no résumé data.",
                )
            })
            .and_then(|v| {
                parse_output(Task::ImportResume, v)
                    .map_err(|e| ProtoError::internal(format!("the résumé data was rejected: {e}")))
            })?;
        Ok(batch_of_import(out, &name))
    }

    /// `import.review`: batches merged against the bank.
    pub async fn review(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportReviewParams,
    ) -> Result<ImportReview, ProtoError> {
        if p.batches.len() > MAX_BATCHES {
            return Err(ProtoError::bad_request(format!(
                "One review takes at most {MAX_BATCHES} sources."
            )));
        }
        let rules = crate::services::rules::effective(ctx);
        let (ws, history, tracked, cards) = {
            let store = ctx.store()?;
            let ws = store.workspace_view().map_err(store_err)?;
            let history = store.history().map_err(store_err)?;
            let tracked = tracked(&store)?;
            let cards = held_cards(&store, &ws.notes)?;
            (ws, history, tracked, cards)
        };
        let batches = p.batches;
        tokio::task::spawn_blocking(move || {
            build_review(
                &batches,
                &ReviewInputs {
                    ws: &ws,
                    history: &history,
                    tracked: &tracked,
                    aliases: &rules.aliases,
                    topics: &rules.topics,
                    fact_cards: &cards,
                },
            )
        })
        .await
        .map_err(|_| ProtoError::internal("the review stopped"))
    }

    /// `import.apply`: the selected rows only, in one transaction; publishes `bank.updated`
    /// when anything was written (`ImportApplied::changed`), and names the note each applied
    /// job or project row landed in (`ImportApplied::notes`).
    pub async fn apply(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportApplyParams,
    ) -> Result<ImportApplied, ProtoError> {
        let _g = self.apply_lock.lock().await;
        let now = ctx.now();
        let review = p.review;
        let files: Vec<String> = review
            .sources
            .iter()
            .map(nv_core::import_review::source_name)
            .collect();
        let plan = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let ws = s.workspace_view()?;
                    let history = s.history()?;
                    let mut cards = BTreeMap::new();
                    for n in ws.notes.iter().filter(|n| n.kind == NoteKind::Project) {
                        if let Some(c) = s.fact_card(&n.id)? {
                            cards.insert(n.id.clone(), c);
                        }
                    }
                    let plan = plan_apply(
                        &review,
                        &ApplyInputs {
                            ws: &ws,
                            history: &history,
                            fact_cards: &cards,
                            now,
                        },
                    );
                    if plan.is_empty() {
                        return Ok(plan);
                    }
                    if let Some(id) = &plan.identity {
                        s.set_identity(id, now)?;
                    }
                    if let Some(pr) = &plan.profile {
                        s.set_profile(pr, now)?;
                    }
                    if let Some(v) = &plan.voice {
                        s.set_voice(v, now)?;
                    }
                    for n in &plan.notes {
                        s.upsert_note(n, now)?;
                    }
                    if !plan.changed.is_empty() {
                        s.mark_versions_stale(&plan.changed)?;
                    }
                    for (nid, card) in &plan.fact_cards {
                        s.set_fact_card(nid, card, now)?;
                    }
                    for sk in &plan.skills {
                        s.upsert_skill(sk)?;
                    }
                    for a in &plan.library {
                        s.upsert_answer(a)?;
                    }
                    for c in &plan.cover {
                        s.upsert_cover_point(c)?;
                    }
                    for h in &plan.history {
                        s.upsert_history(h)?;
                    }
                    crate::services::bank::keep_jobs_paired(s, now)?;
                    // Only confirmed bullets are ever banked.
                    let banked: Vec<nv_core::ProjectNote> = plan
                        .notes
                        .iter()
                        .map(crate::services::bank::usable)
                        .collect();
                    let mut bank = nv_core::bank::seed_bank(&s.bank()?, &banked);
                    // A bullet a notes folder's bank gave keeps its themes (first, then any
                    // the seeding found).
                    for b in bank.bullets.iter_mut() {
                        let key = nv_core::merge::bullet_key(&b.text);
                        if let Some((_, themes)) = plan
                            .bullet_themes
                            .iter()
                            .find(|(t, _)| nv_core::merge::bullet_key(t) == key)
                        {
                            let mut all = themes.clone();
                            for t in &b.themes {
                                if !all.contains(t) {
                                    all.push(t.clone());
                                }
                            }
                            b.themes = all;
                        }
                    }
                    s.set_bank(&bank)?;
                    s.add_resume_import(&ResumeImport {
                        file_name: files.join(", "),
                        imported_at: now,
                        notes_added: plan.notes_added,
                        bullets_added: plan.bullets_added,
                    })?;
                    Ok(plan)
                })
                .map_err(store_err)?
        };
        if !plan.is_empty() {
            tracing::info!(
                notes = plan.notes.len(),
                notes_added = plan.notes_added,
                bullets_added = plan.bullets_added,
                skills = plan.skills.len(),
                skills_confirmed = plan.skills_confirmed,
                history = plan.history.len(),
                "import applied"
            );
            publish_bank(ctx);
            if plan.affects_ranking() {
                ctx.services.feed.rerank(ctx);
            }
            if !plan.history.is_empty() {
                ctx.services.jobs.bump_rev();
            }
        }
        Ok(ImportApplied {
            bank: crate::reads::bank_get(ctx)?,
            changed: !plan.is_empty(),
            notes: plan.entry_notes,
        })
    }

    /// `import.stop_find` (host PC only): ask the project scan that is running to stop. It
    /// answers its own call with what it found so far and says what it left out. Nothing
    /// running: nothing happens.
    pub async fn stop_find(&self, _ctx: &Arc<HostCtx>) -> Result<Empty, ProtoError> {
        let running = self
            .scan_stop
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(stop) = running {
            stop.request(StopWhy::Asked);
        }
        Ok(Empty {})
    }

    /// The scan `stop` belongs to has answered: forget it, unless the next scan already put
    /// its own in place.
    fn clear_scan_stop(&self, stop: &Stop) {
        let mut slot = self.scan_stop.lock().unwrap_or_else(|p| p.into_inner());
        if slot.as_ref().is_some_and(|s| s.same(stop)) {
            *slot = None;
        }
    }

    /// `import.find_projects` (host PC only), by the stored `ScanRules`. A scan stopped by the
    /// user (`import.stop_find`) or by the time limit answers with what it found so far.
    pub async fn find_projects(&self, ctx: &Arc<HostCtx>) -> Result<ImportBatch, ProtoError> {
        let scanning = self.scan_lock.clone().lock_owned().await;
        let rules = crate::services::rules::effective(ctx);
        let limits = Limits::default();
        // The usual places only under a known profile; a sandbox, the demo or a test host scans
        // only the folders the user picked unless it was given a profile folder.
        let home = self
            .profile_root()
            .or_else(|| (!ctx.sandbox && !ctx.demo).then(user_profile).flatten());
        let mut scan = rules.scan.clone();
        let no_home = home.is_none() && scan.mode == nv_core::ScanMode::UsualPlaces;
        if no_home {
            scan.mode = nv_core::ScanMode::PickedFolders;
        }
        let roots = nv_import::projects::roots(home.as_deref().unwrap_or(Path::new("")), &scan);
        let me = if self.profile_root().is_some() {
            None
        } else {
            tokio::task::spawn_blocking(git_identity)
                .await
                .ok()
                .flatten()
        };
        let r2 = rules.clone();
        let stop = Stop::new();
        *self.scan_stop.lock().unwrap_or_else(|p| p.into_inner()) = Some(stop.clone());
        let seen = stop.clone();
        let found = blocking_until(FIND_TIMEOUT, FIND_GRACE, &stop, move || {
            // Released when this thread ends, not when its caller stops waiting.
            let _scanning = scanning;
            let stop = seen;
            let report = nv_import::projects::scan_until(&roots, &r2, &limits, &stop);
            let mut b = read_projects(report.projects, &r2, me.as_ref(), &limits, &stop);
            for m in &report.missing {
                b.not_imported.push(nv_core::Skipped {
                    what: m.display().to_string(),
                    why: "not a folder on this PC".into(),
                });
            }
            if let Some(why) = report.stopped {
                b.not_imported.push(nv_core::Skipped {
                    what: "the rest of the scan".into(),
                    why,
                });
                b.reader.score = b.reader.score.min(70);
            }
            Ok(b)
        })
        .await;
        self.clear_scan_stop(&stop);
        let mut batch = found?;
        if no_home {
            batch.not_imported.push(nv_core::Skipped {
                what: "the usual places".into(),
                why:
                    "this host has no profile folder to look in; only the picked folders were read"
                        .into(),
            });
        }
        self.keep_held_cards(ctx, &batch)?;
        tracing::info!(projects = batch.entries.len(), "projects found");
        Ok(batch)
    }

    /// A found project the bank already holds keeps its fact card now (`import.draft_bullets`
    /// reads it); the others get theirs when their row is applied.
    fn keep_held_cards(&self, ctx: &Arc<HostCtx>, batch: &ImportBatch) -> Result<(), ProtoError> {
        let store = ctx.store()?;
        let notes = store.notes().map_err(store_err)?;
        for e in &batch.entries {
            let Some(card) = &e.facts else { continue };
            if let Some(n) = nv_core::merge::find_project(&notes, &[e.name.as_str()]) {
                store
                    .set_fact_card(&n.id, card, ctx.now())
                    .map_err(store_err)?;
            }
        }
        Ok(())
    }

    /// `import.github`.
    pub async fn github(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportGithubParams,
    ) -> Result<ImportBatch, ProtoError> {
        let batch = self.read_github(ctx, p).await?;
        self.keep_held_cards(ctx, &batch)?;
        Ok(batch)
    }

    /// Web view: a GitHub stand-in was given (tests), so a host under test may read GitHub.
    pub(crate) fn has_github_stand_in(&self) -> bool {
        self.github_base.lock().ok().is_some_and(|b| b.is_some())
    }

    /// The GitHub read itself, rules only, writing nothing (`import.github` then keeps the cards
    /// of projects the bank already holds; Web view's own look-up writes nothing at all, so
    /// everything waits for the review).
    pub(crate) async fn read_github(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportGithubParams,
    ) -> Result<ImportBatch, ProtoError> {
        let rules = crate::services::rules::effective(ctx);
        let limits = Limits::default();
        let base = self.github_base.lock().ok().and_then(|b| b.clone());
        let user = p.user.trim().to_string();
        let batch = if p.private {
            let gh = self
                .gh_program
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or_else(|| PathBuf::from("gh"));
            if (ctx.sandbox || ctx.demo) && base.is_none() {
                return Err(ProtoError::new(ErrorCode::Unavailable, NO_GITHUB_HERE));
            }
            blocking(GITHUB_TIMEOUT, move || {
                nv_import::github::read_with_gh_at(&gh, &user, &rules, &limits)
            })
            .await?
        } else {
            let base = match base {
                Some(b) => b,
                None if ctx.sandbox || ctx.demo => {
                    return Err(ProtoError::new(ErrorCode::Unavailable, NO_GITHUB_HERE));
                }
                None => nv_import::github::PUBLIC_API.to_string(),
            };
            let cache = ctx.data.root.join("github-cache");
            blocking(GITHUB_TIMEOUT, move || {
                nv_import::github::GithubClient::new(&base, Some(cache))
                    .read_user(&user, &rules, &limits)
            })
            .await?
        };
        Ok(batch)
    }

    /// `import.draft_bullets`: one batched run, gated.
    pub async fn draft_bullets(
        &self,
        ctx: &Arc<HostCtx>,
        p: DraftBulletsParams,
    ) -> Result<BankSnapshot, ProtoError> {
        request_gate(ctx, AiCall::DraftBullets, p.confirm)?;
        let (projects, sources, settings) = {
            let store = ctx.store()?;
            let mut projects: Vec<DraftProject> = Vec::new();
            let mut skipped: Vec<String> = Vec::new();
            let mut seen = BTreeSet::new();
            for id in p.note_ids.iter().map(|i| i.trim()) {
                if !seen.insert(id.to_string()) {
                    continue;
                }
                let Some(note) = store.note(id).map_err(store_err)? else {
                    skipped.push(format!("{id}: not in the bank"));
                    continue;
                };
                if note.kind != NoteKind::Project {
                    skipped.push(format!("{id}: a job, not a project"));
                    continue;
                }
                match store.fact_card(id).map_err(store_err)? {
                    Some(card) => projects.push(DraftProject::from_card(id, &note.name, &card)),
                    None => skipped.push(format!("{id}: no fact card")),
                }
            }
            for s in &skipped {
                tracing::info!(project = %s, "draft bullets: skipped");
            }
            if projects.is_empty() {
                return Err(ProtoError::bad_request(NO_CARDS));
            }
            projects.truncate(nv_agent::MAX_DRAFT_PROJECTS);
            let sources: BTreeMap<String, String> = store
                .repos()
                .map_err(store_err)?
                .into_iter()
                .map(|r| (r.note_id, r.id))
                .collect();
            (projects, sources, store.get_settings().map_err(store_err)?)
        };
        let agent =
            crate::services::automation::agent_for_request(ctx, nv_core::AiUseKind::DraftBullets)?;
        if agent == nv_core::AgentKind::Claude && ctx.services.system.claude_ready().is_none() {
            return Err(ProtoError::new(
                ErrorCode::Unavailable,
                "Claude Code is not available on this PC; install it and sign in.",
            ));
        }
        let input = DraftBulletsInput { projects };
        let prompt = build_prompt(Task::DraftBullets, &input);
        let out = if agent != nv_core::AgentKind::Claude {
            let out: DraftBulletsOutput = crate::services::bank::other_agent_output(
                ctx,
                agent,
                nv_core::AiUseKind::DraftBullets,
                Task::DraftBullets,
                prompt,
                &settings.small_model,
                "bullets",
                |v| {
                    parse_output(Task::DraftBullets, v)
                        .map_err(|e| format!("the bullets were rejected: {e}"))
                },
            )
            .await
            .map_err(|(code, m)| ProtoError::new(code, m))?;
            out
        } else {
            self.draft_on_claude(ctx, prompt, &settings.small_model)
                .await?
        };
        let out = check_draft_bullets(&input, out);
        self.keep_drafts(ctx, out, &sources).await
    }

    /// `import.draft_bullets` on Claude Code: one run, exactly as before round 6.
    async fn draft_on_claude(
        &self,
        ctx: &Arc<HostCtx>,
        prompt: String,
        model: &str,
    ) -> Result<DraftBulletsOutput, ProtoError> {
        let r = run_task(ctx, Task::DraftBullets, prompt, model, None, None)
            .await
            .map_err(|e| ProtoError::new(ErrorCode::Unavailable, e))?;
        record_usage(ctx, None, Task::DraftBullets, &r);
        r.structured
            .as_ref()
            .filter(|_| !r.is_error)
            .ok_or_else(|| {
                ProtoError::new(ErrorCode::Unavailable, "Claude Code returned no bullets.")
            })
            .and_then(|v| {
                parse_output(Task::DraftBullets, v)
                    .map_err(|e| ProtoError::internal(format!("the bullets were rejected: {e}")))
            })
    }

    /// The checked drafts into the bank, proposed and unconfirmed.
    async fn keep_drafts(
        &self,
        ctx: &Arc<HostCtx>,
        out: DraftBulletsOutput,
        sources: &BTreeMap<String, String>,
    ) -> Result<BankSnapshot, ProtoError> {
        let now = ctx.now();
        let added = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let mut taken: BTreeSet<String> = s
                        .notes()?
                        .iter()
                        .flat_map(|n| n.bullets.iter().map(|b| b.id.clone()))
                        .collect();
                    let mut added = 0u32;
                    for d in &out.projects {
                        let Some(mut note) = s.note(&d.note_id)? else {
                            continue;
                        };
                        let mut keys: BTreeSet<String> =
                            note.bullets.iter().map(|b| bullet_key(&b.text)).collect();
                        let origin = match sources.get(&note.id) {
                            Some(sid) => BulletOrigin::Repo {
                                source_id: sid.clone(),
                            },
                            None => BulletOrigin::User,
                        };
                        let mut changed = false;
                        for text in &d.bullets {
                            if !keys.insert(bullet_key(text)) {
                                continue;
                            }
                            note.bullets.push(NoteBullet {
                                id: nv_core::merge::next_bullet_id(&note.id, &mut taken),
                                text: text.clone(),
                                verified: false,
                                confirmed: false,
                                origin: origin.clone(),
                            });
                            added += 1;
                            changed = true;
                        }
                        if changed {
                            s.upsert_note(&note, now)?;
                        }
                    }
                    crate::services::bank::keep_jobs_paired(s, now)?;
                    Ok(added)
                })
                .map_err(store_err)?
        };
        tracing::info!(added, "bullets drafted");
        if added > 0 {
            publish_bank(ctx);
        }
        crate::reads::bank_get(ctx)
    }

    /// `history.list`: newest import first (`Store::history`).
    pub async fn history_list(
        &self,
        ctx: &Arc<HostCtx>,
    ) -> Result<Vec<PastApplication>, ProtoError> {
        ctx.store()?.history().map_err(store_err)
    }

    /// `history.remove` (`Store::remove_history`).
    pub async fn history_remove(
        &self,
        ctx: &Arc<HostCtx>,
        p: HistoryIdParams,
    ) -> Result<Empty, ProtoError> {
        ctx.store()?
            .remove_history(p.id.trim())
            .map_err(|e| match e {
                nv_store::StoreError::NotFound { .. } => {
                    ProtoError::not_found("That past application is not in the history.")
                }
                e => store_err(e),
            })?;
        ctx.services.jobs.bump_rev();
        Ok(Empty {})
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(150);

    /// A stand-in scan: works until it is asked to stop, then hands back what it has.
    fn scan_that_obeys(stop: Stop) -> impl FnOnce() -> Result<&'static str, ImportError> {
        move || {
            while stop.why().is_none() {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok("what it found so far")
        }
    }

    #[tokio::test]
    async fn a_scan_at_its_time_limit_is_asked_to_stop_and_answers_with_what_it_has() {
        let stop = Stop::new();
        let out = blocking_until(SHORT, SHORT * 20, &stop, scan_that_obeys(stop.clone())).await;
        assert_eq!(out.ok(), Some("what it found so far"));
        assert_eq!(stop.why(), Some(StopWhy::TimeLimit));
    }

    #[tokio::test]
    async fn a_scan_the_user_stops_answers_at_once_and_keeps_that_reason() {
        let stop = Stop::new();
        let asked = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SHORT / 3).await;
            asked.request(StopWhy::Asked);
        });
        let out = blocking_until(SHORT * 40, SHORT, &stop, scan_that_obeys(stop.clone())).await;
        assert_eq!(out.ok(), Some("what it found so far"));
        assert_eq!(stop.why(), Some(StopWhy::Asked));
    }

    #[tokio::test]
    async fn a_scan_that_does_not_come_back_is_an_error_and_still_holds_the_lock() {
        let service = ImportService::default();
        let scanning = service.scan_lock.clone().lock_owned().await;
        let stop = Stop::new();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let out = blocking_until(SHORT, SHORT, &stop, move || {
            // Ignores the request for a while, as one large project's walk would.
            let _scanning = scanning;
            let _ = wait.recv();
            Ok(())
        })
        .await;
        assert_eq!(
            out.unwrap_err().message,
            "Reading took too long and was stopped."
        );
        // The thread is still at it: the next scan may not start beside it.
        assert!(service.scan_lock.clone().try_lock_owned().is_err());
        let _ = done.send(());
        let _next = tokio::time::timeout(SHORT * 40, service.scan_lock.clone().lock_owned())
            .await
            .expect("the lock is released when the scanning thread ends");
    }

    #[tokio::test]
    async fn a_finished_scan_does_not_forget_the_next_scans_stop() {
        let service = ImportService::default();
        let (first, second) = (Stop::new(), Stop::new());
        *service.scan_stop.lock().unwrap() = Some(second.clone());
        service.clear_scan_stop(&first);
        assert!(service.scan_stop.lock().unwrap().is_some());
        service.clear_scan_stop(&second);
        assert!(service.scan_stop.lock().unwrap().is_none());
    }
}
