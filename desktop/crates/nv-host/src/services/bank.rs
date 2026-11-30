//! Bank edits: résumé import (the one large AI pass, then the user confirms), patches, skills,
//! connected repositories (scan -> `detect_tech` -> one `SummariseRepo` call -> proposed skills),
//! the answer library, and the template pair (rebuild, approve). Every change publishes
//! `bank.updated`; a changed fact marks the versions built on it stale.
//!
//! What stays unconfirmed until the user says so: skills a résumé import or a repository scan
//! proposes, bullets the import inferred (`(verify)`), and every repository bullet
//! (`NoteBullet::confirmed == false`). The application profile (work authorization,
//! sponsorship, self-identification...) is never filled from an import: those facts are asked
//! of the user.
//!
//! Round 4 (`nostavio-port-fixes.md` §4):
//!
//! * a résumé import **adds** (`nv_core::merge::merge_import`): a job or project that matches a
//!   held note by name (and for a job by overlapping dates) merges into it; nothing is removed
//!   or replaced, and the history row counts what the merge added;
//! * a repository whose folder name or README title matches a held project attaches to it
//!   (`RepoConnectResult::merged_into`); its bullets arrive there unconfirmed. A sync replaces
//!   only that source's still-unconfirmed bullets;
//! * a folder without git, or a repository without commits, is scanned from its files alone
//!   (`head` empty; a sync compares the scan's fingerprint, kept in `kv`);
//! * every `repos.*` failure is a plain sentence ([`NO_FOLDER`], [`NO_PROJECT_FILES`],
//!   [`NOT_A_REPO_LINK`]...); what git or the scan said goes to the log only;
//! * an unconfirmed bullet is never banked (`seed_bank` sees only confirmed bullets, see
//!   [`usable`]), so nothing upstream of the engine can put one in a résumé.
//!
//! Owner: nv-host (core).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nv_agent::{
    ImportResumeInput, ImportResumeOutput, RebuildTemplateInput, RebuildTemplateOutput, RepoScan,
    SummariseRepoInput, SummariseRepoOutput, Task, build_prompt, check_rebuild_template,
    check_summarise_repo, parse_output,
};
use nv_core::merge::{bullet_key, find_project, merge_identity, merge_import, readme_title};
use nv_core::{
    AliasTable, BulletOrigin, LibraryAnswer, NoteBullet, NoteKind, NoteSource, ProjectNote,
    RepoKind, RepoSource, ResumeImport, Settings, Skill, SkillCategory, SkillSource, SourceKind,
    TailorInput, Target,
};
use nv_proto::{
    AnswersSetParams, ApproveTemplateParams, BankPatch, BankSnapshot, BankUpdateParams,
    BulletIdParams, BulletIdsParams, Bytes, Empty, ErrorCode, ImportResumeParams, ProtoError,
    RebuildTemplateParams, RepoConnectParams, RepoConnectResult, RepoIdParams, SkillAddParams,
    SkillConfirmParams, SkillIdParams, SkillIdsParams, TemplatePreview,
};

use crate::ctx::{HostCtx, store_err};
use crate::run::agent::{RunResult, record_usage, run_task};
use crate::run::util::{kv_json, kv_put, new_id, publish_bank};

/// The model for the two large one-time passes (résumé import, template rebuild).
pub const LARGE_MODEL: &str = "sonnet";
/// `kv` key: note id -> skill ids the user dismissed for that repository.
pub const DISMISSED_KEY: &str = "dismissed_skills";
/// `kv` key prefix: a template's full-line-bullets choice.
pub const FULL_LINE_KEY: &str = "template_full_line_bullets:";
/// Pixels per point of the rebuilt template's PNG preview (about 108 dpi).
pub const PREVIEW_SCALE: f32 = 1.5;
/// Round 5: a connected repository's technologies through the one dependency and marker
/// table (`nv_import::deps`, the rules in force: what `Find my projects` reads too), plus its
/// languages from the file counts (`nv_core::detect_tech` with no manifests). Each with its
/// evidence (the manifest paths, `*.rs (42 files)`), strongest first, then by name. The scan
/// and its fingerprint are untouched.
pub fn detect_repo_tech(
    scan: &nv_agent::RepoScan,
    rules: &nv_core::EffectiveRules,
) -> Vec<nv_core::DetectedTech> {
    let mut found: Vec<nv_core::DetectedTech> = nv_core::detect_tech(&[], &scan.extensions);
    let mut add = |name: &str, evidence: &str| {
        let n = name.trim();
        if n.is_empty() {
            return;
        }
        match found.iter_mut().find(|t| t.name.eq_ignore_ascii_case(n)) {
            Some(t) => {
                if !t.evidence.iter().any(|e| e == evidence) {
                    t.evidence.push(evidence.to_string());
                }
            }
            None => found.push(nv_core::DetectedTech {
                name: n.to_string(),
                category: nv_core::lexicon::category_of(n).unwrap_or(SkillCategory::ToolsPlatforms),
                evidence: vec![evidence.to_string()],
            }),
        }
    };
    let mut files: Vec<&nv_core::ManifestFile> = scan.manifests.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for f in &files {
        if let Ok(skills) = nv_import::deps::skills_of_manifest(&f.path, &f.contents, rules) {
            for s in skills {
                add(&s, &f.path);
            }
        }
    }
    let paths: Vec<String> = files.iter().map(|f| f.path.replace('\\', "/")).collect();
    for s in nv_import::deps::skills_of_markers(&paths, rules) {
        let evidence = rules
            .marker_skills
            .iter()
            .find(|m| m.skill == s && nv_import::deps::marker_matches(&m.marker, &paths))
            .map(|m| m.marker.clone())
            .unwrap_or_default();
        add(&s, &evidence);
    }
    let mut out: Vec<(usize, nv_core::DetectedTech)> = found
        .into_iter()
        .map(|mut t| {
            let strength = t.evidence.len();
            t.evidence.truncate(nv_core::repo::MAX_EVIDENCE);
            (strength, t)
        })
        .collect();
    out.sort_by(|(sa, a), (sb, b)| {
        sb.cmp(sa)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out.into_iter().map(|(_, t)| t).collect()
}

/// `kv` key prefix: a repository source's last scan fingerprint (`RepoScan::fingerprint`), what
/// a sync of a folder without history compares.
pub const FINGERPRINT_KEY: &str = "repo_fingerprint:";

// What a `repos.*` call answers when it fails: plain sentences. The detail goes to the log.
pub const NEED_SOURCE: &str = "Choose a folder or paste a repository link.";
pub const NO_FOLDER: &str = "That folder does not exist on this PC.";
pub const NO_PROJECT_FILES: &str = "That folder has no project files we can read.";
pub const NOT_A_REPO_LINK: &str = "That link is not a repository we can read.";
pub const NO_GIT: &str = "Git is not installed on this PC.";
pub const NO_HISTORY_READ: &str = "Git could not read that folder's history.";
pub const NEED_AUTHOR: &str = "Set your git user.email, or import your résumé first.";
pub const NOT_CONNECTED: &str = "That repository is not connected.";
pub const CLONE_MISSING: &str =
    "The copy of that repository on this PC is missing. Remove it and connect it again.";
pub const SCAN_STOPPED: &str = "The folder scan stopped. Try again.";
// The bank's bullet methods.
pub const NO_NOTE: &str = "That job or project is not in the bank.";
pub const NO_BULLET: &str = "That bullet is not in that job or project.";

#[derive(Default)]
pub struct BankOps {
    /// One repository scan at a time.
    repo_lock: tokio::sync::Mutex<()>,
}

fn unavailable(m: impl Into<String>) -> ProtoError {
    ProtoError::new(ErrorCode::Unavailable, m)
}

fn need_claude(ctx: &Arc<HostCtx>) -> Result<(), ProtoError> {
    ctx.services
        .system
        .claude_ready()
        .map(|_| ())
        .ok_or_else(|| {
            unavailable("Claude Code is not available on this PC; install it and sign in.")
        })
}

fn file_arg(path: &str) -> Result<PathBuf, ProtoError> {
    let p = PathBuf::from(path.trim());
    if path.trim().is_empty() || !p.is_file() {
        return Err(ProtoError::bad_request(
            "that file does not exist on this PC",
        ));
    }
    Ok(p)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A résumé's text, read in a child process with limits (security round, H3).
async fn extract(ctx: &HostCtx, path: PathBuf) -> Result<String, ProtoError> {
    crate::services::import::resume_text_in_child(ctx, &path).await
}

fn add_source(skill: &mut Skill, source: SkillSource) {
    if !skill.sources.contains(&source) {
        skill.sources.push(source);
    }
}

/// A note as the engine may use it: only its confirmed bullets. Everything banked goes through
/// this, so a proposed bullet is never banked (and never reaches a résumé from the bank).
pub fn usable(note: &ProjectNote) -> ProjectNote {
    let mut n = note.clone();
    n.bullets.retain(|b| b.confirmed);
    n
}

/// `text` without its `(verify)` markers (any case), whitespace collapsed.
pub fn strip_verify(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(i) = out.to_ascii_lowercase().find("(verify)") {
        out.replace_range(i..i + "(verify)".len(), " ");
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_verify(text: &str) -> bool {
    text.to_ascii_lowercase().contains("(verify)")
}

/// Every bullet id any note uses (bank bullets seeded from notes share them).
fn bullet_ids(notes: &[ProjectNote]) -> BTreeSet<String> {
    notes
        .iter()
        .flat_map(|n| n.bullets.iter().map(|b| b.id.clone()))
        .collect()
}

/// Bank the note's confirmed bullets (and its theme), after dropping the bank bullets of
/// `gone` (bullets removed, edited or no longer confirmed: by id, or by text within the note,
/// unless the same text is still a confirmed bullet of the note).
fn rebank(
    s: &nv_store::Store,
    note: &ProjectNote,
    gone: &[NoteBullet],
) -> Result<(), nv_store::StoreError> {
    let mut bank = s.bank()?;
    if !gone.is_empty() {
        let live: BTreeSet<String> = note
            .bullets
            .iter()
            .filter(|b| b.confirmed)
            .map(|b| bullet_key(&b.text))
            .collect();
        let ids: BTreeSet<&str> = gone.iter().map(|b| b.id.as_str()).collect();
        let keys: BTreeSet<String> = gone
            .iter()
            .map(|b| bullet_key(&b.text))
            .filter(|k| !live.contains(k))
            .collect();
        bank.bullets.retain(|b| {
            !(ids.contains(b.id.as_str())
                || (b.project == note.id && keys.contains(&bullet_key(&b.text))))
        });
    }
    let bank = nv_core::bank::seed_bank(&bank, std::slice::from_ref(&usable(note)));
    s.set_bank(&bank)
}

/// Round 4 correction (item 2): keep the job notes and the identity's jobs list paired. Every
/// bank write that can add, change or remove a note or the identity ends with this, inside its
/// transaction (`import_resume`, `update` for every patch, `repos.connect` and `repos.sync`,
/// the bullet methods), and the host runs it on every database it opens ([`repair_bank`]): a
/// job note with no line in `identity.experiences` gets one made from its own facts
/// (`nv_core::merge::pair_experiences`: company, title, dates, link), so a job in the bank can
/// always reach a résumé. Returns how many lines were added.
pub fn keep_jobs_paired(
    s: &nv_store::Store,
    now: nv_core::Timestamp,
) -> Result<usize, nv_store::StoreError> {
    let mut id = s.identity()?;
    let notes = s.notes()?;
    let added = nv_core::merge::pair_experiences(&mut id, &notes);
    if !added.is_empty() {
        s.set_identity(&id, now)?;
    }
    Ok(added.len())
}

/// What [`repair_bank`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BankRepair {
    /// Job lines added for job notes that had none.
    pub jobs_paired: usize,
    /// Proposed skills withdrawn because they are topics, not skills (`lexicon::TOPICS`).
    pub topics_withdrawn: usize,
    /// Round 6: list items folded away by the round 5 list rule (coursework by words; fields
    /// of study and the order lists by equality only).
    pub list_items_folded: usize,
}

/// Round 4 correction: the repair a database from an earlier version gets when the host opens
/// it, in one transaction, idempotent (a second run changes nothing): job notes paired with the
/// identity's jobs ([`keep_jobs_paired`]; a database whose second résumé import replaced the
/// identity holds job notes without one), and proposed (never confirmed) skills that are topics
/// withdrawn (a topic is never offered as a skill to confirm). Logged as counts only.
pub fn repair_bank(
    store: &mut nv_store::Store,
    now: nv_core::Timestamp,
) -> Result<BankRepair, nv_store::StoreError> {
    let r = store.transaction(|s| {
        let jobs_paired = keep_jobs_paired(s, now)?;
        let mut topics_withdrawn = 0;
        for sk in s.skills()? {
            if !sk.confirmed && nv_core::lexicon::is_topic(&sk.name) {
                s.remove_skill(&sk.id)?;
                topics_withdrawn += 1;
            }
        }
        // Round 6: lists written before the round 5 list rule, folded by it once.
        let mut id = s.identity()?;
        let mut profile = s.profile()?;
        let list_items_folded = nv_core::import_review::fold_bank_lists(&mut id, &mut profile);
        if list_items_folded > 0 {
            s.set_identity(&id, now)?;
            s.set_profile(&profile, now)?;
        }
        Ok(BankRepair {
            jobs_paired,
            topics_withdrawn,
            list_items_folded,
        })
    })?;
    if r != BankRepair::default() {
        tracing::info!(
            jobs_paired = r.jobs_paired,
            topics_withdrawn = r.topics_withdrawn,
            list_items_folded = r.list_items_folded,
            "bank repaired"
        );
    }
    Ok(r)
}

/// Bullets of `prev` that `next` no longer holds as they were (removed, text edited, or no
/// longer confirmed).
fn gone_bullets(prev: &ProjectNote, next: &ProjectNote) -> Vec<NoteBullet> {
    prev.bullets
        .iter()
        .filter(|b| b.confirmed)
        .filter(|b| {
            !next
                .bullets
                .iter()
                .any(|n| n.id == b.id && n.text == b.text && n.confirmed)
        })
        .cloned()
        .collect()
}

/// A note the user sent through `bank.update` (`UpsertNote`): a bullet that is new or whose
/// text changed is the user's (`origin: User`, `confirmed: true`, verified unless it carries
/// `(verify)`); an unchanged bullet keeps its origin, and marking a proposed bullet verified in
/// place confirms it. A bullet without an id gets one.
fn user_note(
    prev: Option<&ProjectNote>,
    mut note: ProjectNote,
    taken: &mut BTreeSet<String>,
) -> ProjectNote {
    let note_id = note.id.clone();
    taken.extend(note.bullets.iter().map(|b| b.id.clone()));
    for b in &mut note.bullets {
        let old = prev.and_then(|p| p.bullets.iter().find(|x| x.id == b.id));
        match old {
            Some(old) if old.text == b.text => {
                b.origin = old.origin.clone();
                if !old.verified && b.verified && !has_verify(&b.text) {
                    b.confirmed = true;
                }
            }
            _ => {
                b.origin = BulletOrigin::User;
                b.confirmed = true;
                b.verified = !has_verify(&b.text);
            }
        }
        if b.id.trim().is_empty() {
            b.id = nv_core::merge::next_bullet_id(&note_id, taken);
        }
    }
    note
}

impl BankOps {
    pub async fn import_resume(
        &self,
        ctx: &Arc<HostCtx>,
        p: ImportResumeParams,
    ) -> Result<Empty, ProtoError> {
        let path = file_arg(&p.path)?;
        // Round 5: the one AI gate (the press of the button is the yes).
        crate::services::ai_use::request_gate(
            ctx,
            crate::services::ai_use::AiCall::BankImportResume,
            false,
        )?;
        let name = file_name(&path);
        let text = extract(ctx, path).await?;
        // Round 6: the use's agent (a blocked choice answers with its sentence).
        let agent = crate::services::automation::agent_for_request(
            ctx,
            nv_core::AiUseKind::ImportFallback,
        )?;
        if agent == nv_core::AgentKind::Claude {
            need_claude(ctx)?;
        }
        let input = ImportResumeInput {
            file_name: name.clone(),
            text,
        };
        let prompt = build_prompt(Task::ImportResume, &input);
        let out: ImportResumeOutput = if agent == nv_core::AgentKind::Claude {
            let r = run_task(ctx, Task::ImportResume, prompt, LARGE_MODEL, None, None)
                .await
                .map_err(unavailable)?;
            record_usage(ctx, None, Task::ImportResume, &r);
            r.structured
                .as_ref()
                .filter(|_| !r.is_error)
                .ok_or_else(|| unavailable("Claude Code returned no résumé data."))
                .and_then(|v| {
                    parse_output(Task::ImportResume, v).map_err(|e| {
                        ProtoError::new(
                            ErrorCode::Internal,
                            format!("the résumé data was rejected: {e}"),
                        )
                    })
                })?
        } else {
            other_agent_output(
                ctx,
                agent,
                nv_core::AiUseKind::ImportFallback,
                Task::ImportResume,
                prompt,
                LARGE_MODEL,
                "résumé data",
                |v| {
                    parse_output(Task::ImportResume, v)
                        .map_err(|e| format!("the résumé data was rejected: {e}"))
                },
            )
            .await
            .map_err(|(code, m)| ProtoError::new(code, m))?
        };
        let now = ctx.now();
        let merged = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    // Adds, never replaces: held facts stay, empty ones are filled, every
                    // distinct bullet is kept.
                    let old = s.identity()?;
                    let (mut id, kept_identity) = merge_identity(&old, &out.identity);
                    let held = s.notes()?;
                    let m = merge_import(
                        &held,
                        &old.experiences,
                        &out.notes,
                        &out.identity.experiences,
                        &name,
                    );
                    id.experiences = m.experiences.clone();
                    s.set_identity(&id, now)?;
                    for n in &m.notes {
                        s.upsert_note(n, now)?;
                    }
                    if !m.changed.is_empty() {
                        s.mark_versions_stale(&m.changed)?;
                    }
                    for field in kept_identity {
                        tracing::info!(
                            field,
                            "the imported résumé differs; the bank keeps its own"
                        );
                    }
                    for line in &m.kept {
                        tracing::info!(
                            fact = %line,
                            "the imported résumé differs; the bank keeps its own"
                        );
                    }
                    // Every job note has its line in the identity's jobs.
                    keep_jobs_paired(s, now)?;
                    for sk in &out.skills {
                        match s.skill(&sk.id)? {
                            Some(mut e) => {
                                add_source(&mut e, SkillSource::Resume);
                                for a in &sk.aliases {
                                    if !e.aliases.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                                        e.aliases.push(a.clone());
                                    }
                                }
                                s.upsert_skill(&e)?;
                            }
                            // A topic (`infrastructure`) is not a skill: never proposed.
                            None if nv_core::lexicon::is_topic(&sk.name) => {}
                            // Proposed: the user confirms each one.
                            None => s.upsert_skill(&Skill {
                                confirmed: false,
                                ..sk.clone()
                            })?,
                        }
                    }
                    let banked: Vec<ProjectNote> = m.notes.iter().map(usable).collect();
                    let bank = nv_core::bank::seed_bank(&s.bank()?, &banked);
                    s.set_bank(&bank)?;
                    // What the merge added, not what the import gave.
                    s.add_resume_import(&ResumeImport {
                        file_name: name.clone(),
                        imported_at: now,
                        notes_added: m.notes_added,
                        bullets_added: m.bullets_added,
                    })?;
                    Ok(m)
                })
                .map_err(store_err)?
        };
        tracing::info!(
            notes_added = merged.notes_added,
            bullets_added = merged.bullets_added,
            notes_merged = merged.changed.len(),
            skills = out.skills.len(),
            "résumé imported"
        );
        publish_bank(ctx);
        ctx.services.feed.rerank(ctx);
        Ok(Empty {})
    }

    pub async fn update(
        &self,
        ctx: &Arc<HostCtx>,
        p: BankUpdateParams,
    ) -> Result<BankSnapshot, ProtoError> {
        let now = ctx.now();
        let paired = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    match p.patch {
                        BankPatch::Identity { identity } => {
                            let old = s.identity()?;
                            // A job's facts changed: versions built on it are stale.
                            let changed: Vec<String> = identity
                                .experiences
                                .iter()
                                .filter(|e| !old.experiences.contains(e))
                                .map(|e| e.id.clone())
                                .chain(
                                    old.experiences
                                        .iter()
                                        .filter(|e| {
                                            !identity.experiences.iter().any(|n| n.id == e.id)
                                        })
                                        .map(|e| e.id.clone()),
                                )
                                .collect();
                            s.set_identity(&identity, now)?;
                            if !changed.is_empty() {
                                s.mark_versions_stale(&changed)?;
                            }
                        }
                        BankPatch::Profile { profile } => s.set_profile(&profile, now)?,
                        BankPatch::Voice { voice } => s.set_voice(&voice, now)?,
                        BankPatch::UpsertNote { note } => {
                            let prev = s.note(&note.id)?;
                            let mut taken = bullet_ids(&s.notes()?);
                            let note = user_note(prev.as_ref(), note, &mut taken);
                            s.upsert_note(&note, now)?;
                            if prev.as_ref().is_some_and(|p| p != &note) {
                                s.mark_versions_stale(std::slice::from_ref(&note.id))?;
                            }
                            let gone = prev
                                .as_ref()
                                .map(|p| gone_bullets(p, &note))
                                .unwrap_or_default();
                            rebank(s, &note, &gone)?;
                        }
                        BankPatch::RemoveNote { note_id } => {
                            let was_job =
                                s.note(&note_id)?.is_some_and(|n| n.kind == NoteKind::Job);
                            s.remove_note(&note_id)?;
                            s.mark_versions_stale(std::slice::from_ref(&note_id))?;
                            // A removed job leaves the jobs list with its note.
                            let mut id = s.identity()?;
                            if was_job && id.experiences.iter().any(|e| e.id == note_id) {
                                id.experiences.retain(|e| e.id != note_id);
                                s.set_identity(&id, now)?;
                            }
                        }
                        BankPatch::UpsertCoverPoint { point } => s.upsert_cover_point(&point)?,
                        BankPatch::RemoveCoverPoint { point_id } => {
                            s.remove_cover_point(&point_id)?
                        }
                    }
                    // Every job note keeps its line in the identity's jobs, whatever the patch.
                    keep_jobs_paired(s, now)
                })
                .map_err(store_err)?
        };
        publish_bank(ctx);
        if paired > 0 {
            // The years of experience the ranking reads may have changed.
            ctx.services.feed.rerank(ctx);
        }
        crate::reads::bank_get(ctx)
    }

    /// `bank.rebuild_template` (host PC only: the path is on its disk): extract the file's text,
    /// one `RebuildTemplate` run, `check_rebuild_template`, then the user's own résumé rendered
    /// through the new layout. The template is stored under a fresh id but not activated.
    ///
    /// `rebuilt_png` is the first page of the user's résumé in the new layout (Typst draws it;
    /// empty with a renderer that cannot). `original_png` stays empty: there is no PDF
    /// rasteriser in the build, so a PDF or DOCX original cannot be drawn. Both files are named
    /// instead (`original_path`, and `preview_path`, the rendered preview PDF written beside the
    /// template as `templates/<id>.preview.pdf`) so a window on this PC can open them.
    pub async fn rebuild_template(
        &self,
        ctx: &Arc<HostCtx>,
        p: RebuildTemplateParams,
    ) -> Result<TemplatePreview, ProtoError> {
        let path = file_arg(&p.path)?;
        // Round 5: the one AI gate; under `Ask` the window asks first and sends `confirm`.
        crate::services::ai_use::request_gate(
            ctx,
            crate::services::ai_use::AiCall::TemplateRebuild,
            p.confirm,
        )?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let text = if matches!(ext.as_str(), "tex" | "typ" | "txt" | "md") {
            std::fs::read_to_string(&path).map_err(|e| {
                ProtoError::bad_request(format!("cannot read the file: {}", e.kind()))
            })?
        } else {
            extract(ctx, path.clone()).await?
        };
        let agent = crate::services::automation::agent_for_request(
            ctx,
            nv_core::AiUseKind::TemplateRebuild,
        )?;
        if agent == nv_core::AgentKind::Claude {
            need_claude(ctx)?;
        }
        let input = RebuildTemplateInput { resume_text: text };
        let prompt = build_prompt(Task::RebuildTemplate, &input);
        let out = if agent == nv_core::AgentKind::Claude {
            let r = run_task(ctx, Task::RebuildTemplate, prompt, LARGE_MODEL, None, None)
                .await
                .map_err(unavailable)?;
            record_usage(ctx, None, Task::RebuildTemplate, &r);
            let out: RebuildTemplateOutput = r
                .structured
                .as_ref()
                .filter(|_| !r.is_error)
                .ok_or_else(|| unavailable("Claude Code returned no template."))
                .and_then(|v| {
                    parse_output(Task::RebuildTemplate, v).map_err(|e| {
                        ProtoError::bad_request(format!("the template was rejected: {e}"))
                    })
                })?;
            check_rebuild_template(&input, out)
                .map_err(|e| ProtoError::bad_request(e.to_string()))?
        } else {
            // Another agent: the honesty check is part of the answer's check, so a template
            // that copies the résumé is retried once, then refused.
            other_agent_output(
                ctx,
                agent,
                nv_core::AiUseKind::TemplateRebuild,
                Task::RebuildTemplate,
                prompt,
                LARGE_MODEL,
                "template",
                |v| {
                    let o: RebuildTemplateOutput = parse_output(Task::RebuildTemplate, v)
                        .map_err(|e| format!("the template was rejected: {e}"))?;
                    check_rebuild_template(&input, o).map_err(|e| e.to_string())
                },
            )
            .await
            .map_err(|(code, m)| {
                ProtoError::new(
                    if code == ErrorCode::Internal {
                        ErrorCode::BadRequest
                    } else {
                        code
                    },
                    m,
                )
            })?
        };
        let id = new_id("tpl");
        let file = ctx.data.templates().join(format!("{id}.typ"));
        crate::run::tailor::write_file(&file, out.typst_source.as_bytes())
            .map_err(ProtoError::internal)?;

        // H3: the agent-written Typst is laid out in a child process with a time and memory
        // limit, never in the host (a hostile template could otherwise exhaust it).
        use crate::services::import::child;
        if out.typst_source.len() > child::MAX_TEMPLATE_SOURCE {
            let _ = std::fs::remove_file(&file);
            return Err(ProtoError::bad_request(child::sentence(
                child::Job::TemplatePreview,
                &child::ChildError::TooLarge,
            )));
        }
        let input = child::PreviewIn {
            doc: sample_doc(ctx)?,
            source: out.typst_source,
            scale: PREVIEW_SCALE,
        };
        let input = serde_json::to_vec(&input).map_err(|e| ProtoError::internal(e.to_string()))?;
        let job = child::Job::TemplatePreview;
        let caps = child::caps_for(ctx, job);
        let drawn = tokio::task::spawn_blocking(move || child::run(job, &input, caps))
            .await
            .map_err(|_| ProtoError::internal("the renderer stopped"))?
            .and_then(|o| {
                serde_json::from_slice::<child::PreviewOut>(&o)
                    .map_err(|_| child::ChildError::Failed)
            });
        let rendered = match drawn {
            Ok(r) => r,
            Err(e) => {
                let _ = std::fs::remove_file(&file);
                return Err(ProtoError::bad_request(child::sentence(job, &e)));
            }
        };
        let preview = ctx.data.templates().join(format!("{id}.preview.pdf"));
        crate::run::tailor::write_file(&preview, &rendered.pdf.0).map_err(ProtoError::internal)?;
        tracing::info!(template = %id, pages = rendered.pages, "template rebuilt");
        Ok(TemplatePreview {
            template_id: id,
            original_png: Bytes(Vec::new()),
            rebuilt_png: rendered.png,
            original_path: Some(path.to_string_lossy().into_owned()),
            preview_path: Some(preview.to_string_lossy().into_owned()),
        })
    }

    /// `bank.approve_template`: make a stored rebuilt template active (`Settings::template`),
    /// with its full-line-bullets choice; versions on the old template stop being reused.
    pub async fn approve_template(
        &self,
        ctx: &Arc<HostCtx>,
        p: ApproveTemplateParams,
    ) -> Result<Settings, ProtoError> {
        let id = p.template_id.trim().to_string();
        if id != "jake" {
            let safe = crate::paths::safe_component(&id);
            if safe != id || !ctx.data.templates().join(format!("{id}.typ")).is_file() {
                return Err(ProtoError::not_found(format!("template {id}")));
            }
        }
        let store = ctx.store()?;
        let mut settings = store.get_settings().map_err(store_err)?;
        settings.template = id.clone();
        store
            .set_settings(&settings, ctx.now())
            .map_err(store_err)?;
        store
            .kv_set(
                &format!("{FULL_LINE_KEY}{id}"),
                if p.full_line_bullets { "1" } else { "0" },
            )
            .map_err(store_err)?;
        store.get_settings().map_err(store_err)
    }

    pub async fn skill_add(
        &self,
        ctx: &Arc<HostCtx>,
        p: SkillAddParams,
    ) -> Result<Skill, ProtoError> {
        let name = p.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(ProtoError::bad_request("a skill needs a short name"));
        }
        let id = nv_core::skills::skill_id(&name);
        if id.is_empty() {
            return Err(ProtoError::bad_request("a skill needs a name"));
        }
        let category = p
            .category
            .or_else(|| nv_core::lexicon::category_of(&name))
            .unwrap_or(SkillCategory::ToolsPlatforms);
        let skill = {
            let store = ctx.store()?;
            let mut s = store
                .skill(&id)
                .map_err(store_err)?
                .unwrap_or_else(|| Skill {
                    id: id.clone(),
                    name: name.clone(),
                    aliases: Vec::new(),
                    category,
                    sources: Vec::new(),
                    confirmed: true,
                });
            add_source(&mut s, SkillSource::User);
            s.confirmed = true;
            if p.category.is_some() {
                s.category = category;
            }
            for a in p.aliases.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
                if !s.aliases.iter().any(|x| x.eq_ignore_ascii_case(a))
                    && !a.eq_ignore_ascii_case(&s.name)
                {
                    s.aliases.push(a.to_string());
                }
            }
            store.upsert_skill(&s).map_err(store_err)?;
            s
        };
        publish_bank(ctx);
        ctx.services.feed.rerank(ctx);
        Ok(skill)
    }

    pub async fn skill_remove(
        &self,
        ctx: &Arc<HostCtx>,
        p: SkillIdParams,
    ) -> Result<Empty, ProtoError> {
        ctx.store()?.remove_skill(&p.skill_id).map_err(store_err)?;
        publish_bank(ctx);
        ctx.services.feed.rerank(ctx);
        Ok(Empty {})
    }

    pub async fn skill_confirm(
        &self,
        ctx: &Arc<HostCtx>,
        p: SkillConfirmParams,
    ) -> Result<Skill, ProtoError> {
        let s = ctx
            .store()?
            .set_skill_confirmed(&p.skill_id, p.confirmed)
            .map_err(store_err)?;
        publish_bank(ctx);
        ctx.services.feed.rerank(ctx);
        Ok(s)
    }

    /// `skills.dismiss`: remove an unconfirmed repository-proposed skill and remember the
    /// dismissal (per repository note), so the next `repos.sync` does not propose it again.
    pub async fn skill_dismiss(
        &self,
        ctx: &Arc<HostCtx>,
        p: SkillIdParams,
    ) -> Result<Empty, ProtoError> {
        {
            let store = ctx.store()?;
            let skill = store
                .skill(&p.skill_id)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::not_found(format!("skill {}", p.skill_id)))?;
            if skill.confirmed {
                return Err(ProtoError::conflict(
                    "that skill is confirmed; remove it with skills.remove",
                ));
            }
            let mut dismissed: BTreeMap<String, Vec<String>> = kv_json(&store, DISMISSED_KEY);
            remember_dismissal(&mut dismissed, &skill);
            kv_put(&store, DISMISSED_KEY, &dismissed)?;
            store.remove_skill(&skill.id).map_err(store_err)?;
        }
        publish_bank(ctx);
        Ok(Empty {})
    }

    /// `repos.connect`: a local folder (with or without git history) or a clone. When the
    /// folder or link name, or the README's title, matches a held project, the source attaches
    /// to that note and `merged_into` names it; otherwise a new project is made. Either way the
    /// repository's bullets arrive unconfirmed.
    pub async fn repo_connect(
        &self,
        ctx: &Arc<HostCtx>,
        p: RepoConnectParams,
    ) -> Result<RepoConnectResult, ProtoError> {
        let _g = self.repo_lock.lock().await;
        let source = p.source.trim().to_string();
        if source.is_empty() {
            return Err(ProtoError::bad_request(NEED_SOURCE));
        }
        let id = new_id("repo");
        let (path, clone_dir) = match p.kind {
            RepoKind::Local => {
                let path = PathBuf::from(&source);
                if !path.is_dir() {
                    tracing::info!(path = %path.display(), "repos.connect: not a folder");
                    return Err(ProtoError::bad_request(NO_FOLDER));
                }
                (path, None)
            }
            RepoKind::Github => {
                let dir = ctx.data.repos().join(&id);
                clone(&source, &dir).await?;
                (dir.clone(), Some(dir))
            }
        };
        let remove_clone = || {
            if let Some(d) = &clone_dir {
                let _ = std::fs::remove_dir_all(d);
            }
        };
        let scan = match scan_folder(ctx, &path).await {
            Ok(s) if s.has_project_files() => s,
            Ok(_) => {
                tracing::info!(path = %path.display(), "repos.connect: no project files");
                remove_clone();
                return Err(ProtoError::bad_request(NO_PROJECT_FILES));
            }
            Err(e) => {
                remove_clone();
                return Err(e);
            }
        };
        let name = repo_name(&source);
        let title = readme_title(&scan.readme).unwrap_or_default();
        let (note_id, merged_into) = {
            let notes = ctx.store()?.notes().map_err(store_err)?;
            note_for(&notes, &name, &title)
        };
        if let Some(n) = &merged_into {
            tracing::info!(note = %n, "repos.connect: attached to a held project");
        }
        let repo = RepoSource {
            id,
            source: source.clone(),
            kind: p.kind,
            note_id,
            added: ctx.now(),
            last_synced: None,
            head: String::new(),
        };
        let source = match self.build_repo(ctx, repo, &name, scan).await {
            Ok(s) => s,
            Err(e) => {
                remove_clone();
                return Err(e);
            }
        };
        Ok(RepoConnectResult {
            source,
            merged_into,
        })
    }

    /// `bank.confirm_skills`: confirm the given proposed skills (`ids` empty: every proposed
    /// one) in one change, then the bank. Ids that are unknown or already confirmed are
    /// passed over. One re-rank when anything changed.
    pub async fn confirm_skills(
        &self,
        ctx: &Arc<HostCtx>,
        p: SkillIdsParams,
    ) -> Result<BankSnapshot, ProtoError> {
        let pick: BTreeSet<String> = p.ids.iter().map(|i| i.trim().to_string()).collect();
        let n = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let mut n = 0u32;
                    for mut sk in s.skills()? {
                        if !sk.confirmed && (pick.is_empty() || pick.contains(&sk.id)) {
                            sk.confirmed = true;
                            s.upsert_skill(&sk)?;
                            n += 1;
                        }
                    }
                    Ok(n)
                })
                .map_err(store_err)?
        };
        tracing::info!(confirmed = n, "skills confirmed");
        publish_bank(ctx);
        if n > 0 {
            ctx.services.feed.rerank(ctx);
        }
        crate::reads::bank_get(ctx)
    }

    /// `bank.dismiss_skills`: dismiss the given proposed skills (`ids` empty: every proposed
    /// one) as `skills.dismiss` does for one (a repository's proposal is remembered and not
    /// proposed again), then the bank. Confirmed and unknown ids are passed over.
    pub async fn dismiss_skills(
        &self,
        ctx: &Arc<HostCtx>,
        p: SkillIdsParams,
    ) -> Result<BankSnapshot, ProtoError> {
        let pick: BTreeSet<String> = p.ids.iter().map(|i| i.trim().to_string()).collect();
        let n = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let mut dismissed: BTreeMap<String, Vec<String>> = kv_json(s, DISMISSED_KEY);
                    let mut n = 0u32;
                    for sk in s.skills()? {
                        if sk.confirmed || !(pick.is_empty() || pick.contains(&sk.id)) {
                            continue;
                        }
                        remember_dismissal(&mut dismissed, &sk);
                        s.remove_skill(&sk.id)?;
                        n += 1;
                    }
                    if n > 0 {
                        s.kv_set(DISMISSED_KEY, &serde_json::to_string(&dismissed)?)?;
                    }
                    Ok(n)
                })
                .map_err(store_err)?
        };
        tracing::info!(dismissed = n, "skills dismissed");
        publish_bank(ctx);
        if n > 0 {
            ctx.services.feed.rerank(ctx);
        }
        crate::reads::bank_get(ctx)
    }

    /// `bank.confirm_bullets`: confirm proposed bullets of one note (`bullet_ids` empty: every
    /// proposed one in it), then the bank. A confirmed bullet is the user's word: it loses its
    /// `(verify)` marker and becomes eligible for résumés (and is banked). Versions built on
    /// the note go stale.
    pub async fn confirm_bullets(
        &self,
        ctx: &Arc<HostCtx>,
        p: BulletIdsParams,
    ) -> Result<BankSnapshot, ProtoError> {
        let pick: BTreeSet<String> = p.bullet_ids.iter().map(|i| i.trim().to_string()).collect();
        let now = ctx.now();
        let n = {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let mut note = s.note(p.note_id.trim())?.ok_or_else(|| {
                        nv_store::StoreError::NotFound {
                            kind: "note",
                            id: p.note_id.clone(),
                        }
                    })?;
                    let mut n = 0u32;
                    for b in &mut note.bullets {
                        if !b.confirmed && (pick.is_empty() || pick.contains(&b.id)) {
                            b.confirmed = true;
                            b.text = strip_verify(&b.text);
                            b.verified = true;
                            n += 1;
                        }
                    }
                    if n > 0 {
                        s.upsert_note(&note, now)?;
                        s.mark_versions_stale(std::slice::from_ref(&note.id))?;
                        rebank(s, &note, &[])?;
                    }
                    keep_jobs_paired(s, now)?;
                    Ok(n)
                })
                .map_err(|e| note_err(e, NO_NOTE))?
        };
        tracing::info!(note = %p.note_id, confirmed = n, "bullets confirmed");
        publish_bank(ctx);
        crate::reads::bank_get(ctx)
    }

    /// `bank.remove_bullet`: remove one bullet (confirmed or proposed) from a note, and its
    /// banked copy, then the bank. Versions built on the note go stale when it was in use.
    pub async fn remove_bullet(
        &self,
        ctx: &Arc<HostCtx>,
        p: BulletIdParams,
    ) -> Result<BankSnapshot, ProtoError> {
        let now = ctx.now();
        {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let mut note = s.note(p.note_id.trim())?.ok_or_else(|| {
                        nv_store::StoreError::NotFound {
                            kind: "note",
                            id: p.note_id.clone(),
                        }
                    })?;
                    let i = note
                        .bullets
                        .iter()
                        .position(|b| b.id == p.bullet_id)
                        .ok_or_else(|| nv_store::StoreError::NotFound {
                            kind: "bullet",
                            id: p.bullet_id.clone(),
                        })?;
                    let gone = note.bullets.remove(i);
                    s.upsert_note(&note, now)?;
                    if gone.confirmed {
                        s.mark_versions_stale(std::slice::from_ref(&note.id))?;
                    }
                    rebank(s, &note, std::slice::from_ref(&gone))?;
                    keep_jobs_paired(s, now)?;
                    Ok(())
                })
                .map_err(|e| match e {
                    nv_store::StoreError::NotFound { kind: "bullet", .. } => {
                        ProtoError::not_found(NO_BULLET)
                    }
                    e => note_err(e, NO_NOTE),
                })?;
        }
        publish_bank(ctx);
        crate::reads::bank_get(ctx)
    }

    /// `repos.sync`: a repository whose HEAD is unchanged, or a folder without history whose
    /// files read the same (its fingerprint), is not read again and no AI runs. Otherwise the
    /// scan and summary run again; only this source's still-unconfirmed bullets are replaced.
    pub async fn repo_sync(
        &self,
        ctx: &Arc<HostCtx>,
        p: RepoIdParams,
    ) -> Result<RepoSource, ProtoError> {
        let _g = self.repo_lock.lock().await;
        let (repo, fingerprint) = {
            let store = ctx.store()?;
            let repo = store
                .repo(&p.repo_id)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::not_found(NOT_CONNECTED))?;
            let fp = store
                .kv_get(&format!("{FINGERPRINT_KEY}{}", repo.id))
                .map_err(store_err)?
                .unwrap_or_default();
            (repo, fp)
        };
        let path = match repo.kind {
            RepoKind::Local => PathBuf::from(&repo.source),
            RepoKind::Github => {
                let dir = ctx
                    .data
                    .repos()
                    .join(crate::paths::safe_component(&repo.id));
                pull(&dir).await;
                dir
            }
        };
        if !path.is_dir() {
            tracing::info!(repo = %repo.id, path = %path.display(), "repos.sync: the folder is gone");
            return Err(ProtoError::bad_request(match repo.kind {
                RepoKind::Local => NO_FOLDER,
                RepoKind::Github => CLONE_MISSING,
            }));
        }
        let p2 = path.clone();
        let head = tokio::task::spawn_blocking(move || nv_agent::history_head(&p2))
            .await
            .map_err(|_| ProtoError::internal(SCAN_STOPPED))?;
        if let Some(h) = &head
            && *h == repo.head
        {
            // Unchanged: nothing is read again and no AI runs.
            return Ok(repo);
        }
        let scan = scan_folder(ctx, &path).await?;
        if scan.head.is_empty()
            && repo.head.is_empty()
            && !fingerprint.is_empty()
            && scan.fingerprint == fingerprint
        {
            // A folder without history that reads the same: no AI.
            return Ok(repo);
        }
        if !scan.has_project_files() {
            tracing::info!(repo = %repo.id, "repos.sync: no project files");
            return Err(ProtoError::bad_request(NO_PROJECT_FILES));
        }
        // The folder or link name: what a project made from it is named after (round 4
        // correction: a project still named by it alone gets a readable name; one the user
        // renamed keeps theirs).
        let name = repo_name(&repo.source);
        let mut repo = repo;
        if repo.note_id.trim().is_empty() {
            // Its note was removed (the source was detached): find or make one again.
            let notes = ctx.store()?.notes().map_err(store_err)?;
            let title = readme_title(&scan.readme).unwrap_or_default();
            repo.note_id = note_for(&notes, &name, &title).0;
        }
        self.build_repo(ctx, repo, &name, scan).await
    }

    /// Propose skills, one summary, write the note and the source. The note is the source's
    /// own (made by it: rebuilt from the scan as before) or a held project it attached to (its
    /// facts stay; empty ones are filled, the detected tech is added). In both, the bullets
    /// this source proposed before and the user has not confirmed are replaced by the new
    /// proposals; every other bullet stays as it is.
    async fn build_repo(
        &self,
        ctx: &Arc<HostCtx>,
        mut repo: RepoSource,
        name: &str,
        scan: RepoScan,
    ) -> Result<RepoSource, ProtoError> {
        let detected = detect_repo_tech(&scan, &crate::services::rules::effective(ctx));
        let settings = ctx.store()?.get_settings().map_err(store_err)?;

        // Round 5: the one AI gate; held, the repository connects without a summary.
        let allowed =
            crate::services::ai_use::gate_now(ctx, crate::services::ai_use::AiCall::RepoSummary)
                == nv_core::AiGate::Run;
        if !allowed {
            tracing::info!(repo = %repo.id, "repository summary held by AI USE");
        }
        // Round 6: the use's agent. A blocked choice connects without a summary and says why
        // in the log (the connection itself never waits on an agent).
        let agent = if allowed {
            match crate::services::automation::agent_quiet(ctx, nv_core::AiUseKind::DraftBullets) {
                Ok(a) => a,
                Err(sentence) => {
                    tracing::info!(repo = %repo.id, "repository summary skipped: {sentence}");
                    None
                }
            }
        } else {
            None
        };
        // One summary from the README, the manifests and the commit subjects; never the code.
        let summary: Option<SummariseRepoOutput> = match agent {
            Some(agent) if agent != nv_core::AgentKind::Claude => {
                let input = SummariseRepoInput {
                    readme: scan.readme.clone(),
                    manifests: scan.manifests.clone(),
                    commit_subjects: scan
                        .commits
                        .iter()
                        .map(|c| c.subject.clone())
                        .take(200)
                        .collect(),
                    detected: detected.clone(),
                };
                let prompt = build_prompt(Task::SummariseRepo, &input);
                match crate::run::agent::run_checked(
                    ctx,
                    agent,
                    nv_core::AiUseKind::DraftBullets,
                    Task::SummariseRepo,
                    prompt,
                    &settings.small_model,
                    None,
                    None,
                    |v| {
                        parse_output::<SummariseRepoOutput>(Task::SummariseRepo, v)
                            .map(check_summarise_repo)
                            .map_err(|e| e.to_string())
                    },
                )
                .await
                {
                    Ok(c) => {
                        for r in &c.runs {
                            record_usage(ctx, None, Task::SummariseRepo, r);
                        }
                        c.out.ok()
                    }
                    Err(e) => {
                        tracing::info!(repo = %repo.id, "repository summary skipped: {e}");
                        None
                    }
                }
            }
            Some(_) => {
                let input = SummariseRepoInput {
                    readme: scan.readme.clone(),
                    manifests: scan.manifests.clone(),
                    commit_subjects: scan
                        .commits
                        .iter()
                        .map(|c| c.subject.clone())
                        .take(200)
                        .collect(),
                    detected: detected.clone(),
                };
                let prompt = build_prompt(Task::SummariseRepo, &input);
                match run_task(
                    ctx,
                    Task::SummariseRepo,
                    prompt,
                    &settings.small_model,
                    None,
                    None,
                )
                .await
                {
                    Ok(r) => {
                        record_usage(ctx, None, Task::SummariseRepo, &r);
                        summary_of(&r)
                    }
                    Err(e) => {
                        tracing::info!(repo = %repo.id, "repository summary skipped: {e}");
                        None
                    }
                }
            }
            None => None,
        };

        let now = ctx.now();
        repo.head = scan.head.clone();
        repo.last_synced = Some(now);
        {
            let mut store = ctx.store()?;
            store
                .transaction(|s| {
                    let prev = s.note(&repo.note_id)?;
                    let taken = bullet_ids(&s.notes()?);
                    let note = repo_note(
                        &repo,
                        prev.as_ref(),
                        name,
                        &scan,
                        &detected,
                        summary.as_ref(),
                        taken,
                        now,
                    );
                    s.upsert_note(&note, now)?;
                    // Only what a résumé can use counts as a change: new proposals alone
                    // leave the versions built on the note as they are.
                    if prev.as_ref().is_some_and(|p| usable(p) != usable(&note)) {
                        s.mark_versions_stale(std::slice::from_ref(&note.id))?;
                    }
                    let gone = prev
                        .as_ref()
                        .map(|p| gone_bullets(p, &note))
                        .unwrap_or_default();
                    rebank(s, &note, &gone)?;
                    s.kv_set(&format!("{FINGERPRINT_KEY}{}", repo.id), &scan.fingerprint)?;
                    let dismissed: BTreeMap<String, Vec<String>> = kv_json(s, DISMISSED_KEY);
                    let skip = dismissed.get(&note.id).cloned().unwrap_or_default();
                    for t in &detected {
                        let sid = nv_core::skills::skill_id(&t.name);
                        if sid.is_empty() || skip.contains(&sid) {
                            continue;
                        }
                        let source = SkillSource::Repo {
                            note_id: note.id.clone(),
                        };
                        match s.skill(&sid)? {
                            Some(mut e) => {
                                add_source(&mut e, source);
                                s.upsert_skill(&e)?;
                            }
                            // A manifest proves a dependency, not the user's work: proposed.
                            None => s.upsert_skill(&Skill {
                                id: sid,
                                name: t.name.clone(),
                                aliases: Vec::new(),
                                category: t.category,
                                sources: vec![source],
                                confirmed: false,
                            })?,
                        }
                    }
                    s.upsert_repo(&repo)?;
                    keep_jobs_paired(s, now)?;
                    Ok(())
                })
                .map_err(store_err)?;
        }
        publish_bank(ctx);
        Ok(repo)
    }

    pub async fn repo_remove(
        &self,
        ctx: &Arc<HostCtx>,
        p: RepoIdParams,
    ) -> Result<Empty, ProtoError> {
        let repo = {
            let store = ctx.store()?;
            let repo = store
                .repo(&p.repo_id)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::not_found(NOT_CONNECTED))?;
            store.remove_repo(&repo.id).map_err(store_err)?;
            store
                .kv_delete(&format!("{FINGERPRINT_KEY}{}", repo.id))
                .map_err(store_err)?;
            repo
        };
        if repo.kind == RepoKind::Github {
            let dir = ctx
                .data
                .repos()
                .join(crate::paths::safe_component(&repo.id));
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(dir)).await;
        }
        publish_bank(ctx);
        Ok(Empty {})
    }

    pub async fn answer_set(
        &self,
        ctx: &Arc<HostCtx>,
        p: AnswersSetParams,
    ) -> Result<LibraryAnswer, ProtoError> {
        let out = {
            let store = ctx.store()?;
            if p.remove {
                let a = store
                    .answer(&p.answer.id)
                    .map_err(store_err)?
                    .ok_or_else(|| ProtoError::not_found(format!("answer {}", p.answer.id)))?;
                store.remove_answer(&a.id).map_err(store_err)?;
                a
            } else {
                let mut a = p.answer;
                if a.question.trim().is_empty() || a.answer.trim().is_empty() {
                    return Err(ProtoError::bad_request(
                        "an answer needs its question and its text",
                    ));
                }
                if a.id.trim().is_empty() {
                    a.id = new_id("ans");
                }
                a.question = a.question.trim().to_string();
                a.answer = a.answer.trim().to_string();
                a.question_norm = nv_core::answers::normalize_question(&a.question);
                store.upsert_answer(&a).map_err(store_err)?;
                a
            }
        };
        publish_bank(ctx);
        Ok(out)
    }
}

/// Remember a repository-proposed skill the user dismissed (per repository note), so the next
/// `repos.sync` does not propose it again.
fn remember_dismissal(dismissed: &mut BTreeMap<String, Vec<String>>, skill: &Skill) {
    for src in &skill.sources {
        if let SkillSource::Repo { note_id } = src {
            let list = dismissed.entry(note_id.clone()).or_default();
            if !list.contains(&skill.id) {
                list.push(skill.id.clone());
            }
        }
    }
}

/// The note a repository feeds: a held project whose name matches the folder or link name or
/// the README title (`(id, Some(id))`), else a fresh project id from the name (`(id, None)`).
fn note_for(notes: &[ProjectNote], name: &str, title: &str) -> (String, Option<String>) {
    if let Some(n) = find_project(notes, &[name, title]) {
        return (n.id.clone(), Some(n.id.clone()));
    }
    let base = match nv_core::jd::slug(name) {
        s if s.is_empty() => "repository".to_string(),
        s => s,
    };
    let mut nid = base.clone();
    let mut n = 2;
    while notes.iter().any(|x| x.id == nid) {
        nid = format!("{base}-{n}");
        n += 1;
    }
    (nid, None)
}

/// A missing note as a sentence; every other store error as usual.
fn note_err(e: nv_store::StoreError, missing: &str) -> ProtoError {
    match e {
        nv_store::StoreError::NotFound { .. } => ProtoError::not_found(missing),
        e => store_err(e),
    }
}

/// Scan a folder (with or without git history). The author is looked up only when there is
/// history to read. Failures are sentences; what git said is logged.
async fn scan_folder(ctx: &Arc<HostCtx>, path: &Path) -> Result<RepoScan, ProtoError> {
    let p = path.to_path_buf();
    let history = tokio::task::spawn_blocking(move || nv_agent::history_head(&p))
        .await
        .map_err(|_| ProtoError::internal(SCAN_STOPPED))?;
    let author = match history {
        Some(_) => git_author(ctx, path).await?,
        None => String::new(),
    };
    let p = path.to_path_buf();
    tokio::task::spawn_blocking(move || nv_agent::scan_repo(&p, &author))
        .await
        .map_err(|_| ProtoError::internal(SCAN_STOPPED))?
        .map_err(|e| {
            tracing::info!(path = %path.display(), "repository scan failed: {e}");
            ProtoError::bad_request(if path.is_dir() {
                NO_HISTORY_READ
            } else {
                NO_FOLDER
            })
        })
}

/// The project note a repository source writes: the source's own (built from the scan), or a
/// held project it attached to (facts kept, empty ones filled, tech added). Either way the
/// bullets this source proposed earlier and the user has not confirmed are replaced by the new
/// proposals (`confirmed: false`, `origin: Repo`); a proposal whose text the note already holds
/// is not added again.
#[allow(clippy::too_many_arguments)]
fn repo_note(
    repo: &RepoSource,
    prev: Option<&ProjectNote>,
    name: &str,
    scan: &RepoScan,
    detected: &[nv_core::DetectedTech],
    summary: Option<&SummariseRepoOutput>,
    mut taken: BTreeSet<String>,
    now: nv_core::Timestamp,
) -> ProjectNote {
    let source_kind = match repo.kind {
        RepoKind::Github => SourceKind::Github,
        RepoKind::Local => SourceKind::Local,
    };
    let own_source = NoteSource {
        kind: source_kind,
        reference: repo.source.clone(),
        last_synced: Some(now),
    };
    let tech: Vec<String> = detected.iter().map(|d| d.name.clone()).collect();
    // Round 4 correction (item 7): dates from the user's commits when the folder has them,
    // else from its files' first and last change; the name from the README's first heading,
    // else the folder name made readable; a description from the README or a manifest when
    // the summary gives none.
    let dates = if scan.commits.is_empty() {
        nv_core::repo::change_dates(scan.first_change, scan.last_change, now)
    } else {
        commit_dates(&scan.commits, now)
    };
    let display = nv_core::repo::project_name(name, &scan.readme);
    let description = nv_core::repo::readme_description(&scan.readme)
        .or_else(|| nv_core::repo::manifest_description(&scan.manifests))
        .unwrap_or_default();
    let summary_text = summary
        .map(|s| s.summary.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(description);
    let link = if repo.kind == RepoKind::Github {
        repo.source.clone()
    } else {
        String::new()
    };
    let mine = |b: &NoteBullet| {
        matches!(&b.origin, BulletOrigin::Repo { source_id } if *source_id == repo.id)
            && !b.confirmed
    };
    let mut note = match prev {
        // A project this source made: rebuilt from the scan, as before.
        Some(p) if p.source.kind == source_kind && p.source.reference == repo.source => {
            let mut n = p.clone();
            if let Some(s) = summary {
                n.role = s.role.clone();
                n.domains = s.domains.clone();
            }
            if summary.is_some() || n.summary.trim().is_empty() {
                n.summary = summary_text;
            }
            // A project an earlier version named by its folder alone gets its readable name.
            if n.name == name {
                n.name = display;
            }
            if !dates.is_empty() {
                n.dates = dates;
            }
            if !link.is_empty() {
                n.link = link;
            }
            n.tech = tech;
            n.source = own_source;
            n
        }
        // A held project (from a résumé, by hand, or another source): it keeps its facts.
        Some(p) => {
            let mut n = p.clone();
            let fill = |held: &mut String, new: &str| {
                if held.trim().is_empty() {
                    *held = new.trim().to_string();
                }
            };
            fill(&mut n.summary, &summary_text);
            if let Some(s) = summary {
                fill(&mut n.role, &s.role);
                for d in &s.domains {
                    if !n.domains.iter().any(|x| x.eq_ignore_ascii_case(d)) {
                        n.domains.push(d.clone());
                    }
                }
            }
            fill(&mut n.dates, &dates);
            fill(&mut n.link, &link);
            for t in tech {
                if !n.tech.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                    n.tech.push(t);
                }
            }
            n
        }
        None => ProjectNote {
            id: repo.note_id.clone(),
            name: display,
            kind: NoteKind::Project,
            role: summary.map(|s| s.role.clone()).unwrap_or_default(),
            dates,
            link,
            summary: summary_text,
            skills: Vec::new(),
            tech,
            domains: summary.map(|s| s.domains.clone()).unwrap_or_default(),
            bullets: Vec::new(),
            source: own_source,
        },
    };
    note.bullets.retain(|b| !mine(b));
    let mut keys: BTreeSet<String> = note.bullets.iter().map(|b| bullet_key(&b.text)).collect();
    for text in summary.map(|s| s.bullets.as_slice()).unwrap_or_default() {
        if !keys.insert(bullet_key(text)) {
            continue;
        }
        let base = format!("{}-r{}", note.id, now.unix());
        let id = nv_core::merge::next_bullet_id(&base, &mut taken);
        note.bullets.push(NoteBullet {
            id,
            text: text.clone(),
            verified: !has_verify(text),
            confirmed: false,
            origin: BulletOrigin::Repo {
                source_id: repo.id.clone(),
            },
        });
    }
    note
}

/// Round 6: a request-style task on an agent other than Claude Code ([`crate::run::agent::
/// run_checked`]): every run's usage recorded, the validated answer, or the error to answer
/// with (`unavailable` when it gave nothing or could not run; `internal` with the check's own
/// message when the answer failed twice, which the caller may map).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn other_agent_output<O, F>(
    ctx: &Arc<HostCtx>,
    agent: nv_core::AgentKind,
    use_: nv_core::AiUseKind,
    task: Task,
    prompt: String,
    claude_model: &str,
    what: &str,
    check: F,
) -> Result<O, (ErrorCode, String)>
where
    F: Fn(&serde_json::Value) -> Result<O, String>,
{
    let c = crate::run::agent::run_checked(
        ctx,
        agent,
        use_,
        task,
        prompt,
        claude_model,
        None,
        None,
        check,
    )
    .await
    .map_err(|e| (ErrorCode::Unavailable, e))?;
    for r in &c.runs {
        record_usage(ctx, None, task, r);
    }
    match c.out {
        Ok(o) => Ok(o),
        Err(crate::run::agent::Unusable::NoResult) => Err((
            ErrorCode::Unavailable,
            format!("{} returned no {what}.", agent.short_name()),
        )),
        Err(crate::run::agent::Unusable::Invalid(m)) => Err((ErrorCode::Internal, m)),
    }
}

fn summary_of(r: &RunResult) -> Option<SummariseRepoOutput> {
    let v = r.structured.as_ref().filter(|_| !r.is_error)?;
    match parse_output::<SummariseRepoOutput>(Task::SummariseRepo, v) {
        Ok(o) => Some(check_summarise_repo(o)),
        Err(e) => {
            tracing::info!("repository summary rejected: {e}");
            None
        }
    }
}

/// The user's own résumé for a template preview: the newest version, else one assembled from
/// confirmed material (no posting).
fn sample_doc(ctx: &Arc<HostCtx>) -> Result<nv_core::ResumeDoc, ProtoError> {
    let store = ctx.store()?;
    if let Some(v) = store.versions().map_err(store_err)?.into_iter().next() {
        return Ok(v.doc);
    }
    let ws = store.workspace_view().map_err(store_err)?;
    let settings = store.get_settings().map_err(store_err)?;
    drop(store);
    let aliases = AliasTable::with_skills(&ws.skills);
    let target = Target::default();
    let plan = nv_core::plan_tailor(&TailorInput {
        ws: &ws,
        target: &target,
        versions: &[],
        settings: &settings,
        aliases: &aliases,
    });
    Ok(plan.doc)
}

fn repo_name(source: &str) -> String {
    let s = source.trim().trim_end_matches(['/', '\\']);
    let last = s.rsplit(['/', '\\', ':']).next().unwrap_or(s);
    last.trim_end_matches(".git").to_string()
}

/// `Mar 2024 – Present` from the user's own commits (newest first).
fn commit_dates(commits: &[nv_agent::CommitInfo], now: nv_core::Timestamp) -> String {
    const M: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let label = |t: nv_core::Timestamp| {
        let d = t.inner().date();
        format!(
            "{} {}",
            M[(u8::from(d.month()) as usize).saturating_sub(1) % 12],
            d.year()
        )
    };
    let (Some(newest), Some(oldest)) = (commits.first(), commits.last()) else {
        return String::new();
    };
    let end = if now.secs_since(newest.at) < 60 * 86_400 {
        "Present".to_string()
    } else {
        label(newest.at)
    };
    let start = label(oldest.at);
    if start == end {
        start
    } else {
        format!("{start} \u{2013} {end}")
    }
}

/// `git` (`nv_agent::repo::git_program`); `None` on a Mac without a git that runs without the
/// developer-tools dialog (always `Some` elsewhere).
fn git_command() -> Option<tokio::process::Command> {
    let mut c = tokio::process::Command::new(nv_agent::repo::git_program()?);
    c.args(["-c", "core.fsmonitor=false"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Some(c)
}

/// The user's git email (or name) as `git` sees it in that repository; else the résumé's.
async fn git_author(ctx: &Arc<HostCtx>, path: &Path) -> Result<String, ProtoError> {
    for key in ["user.email", "user.name"] {
        let Some(mut git) = git_command() else {
            break;
        };
        let out = git
            .arg("-C")
            .arg(path)
            .args(["config", "--get", key])
            .output()
            .await;
        if let Ok(o) = out
            && o.status.success()
        {
            let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !v.is_empty() && !v.contains('\n') {
                return Ok(v);
            }
        }
    }
    let id = ctx.store()?.identity().map_err(store_err)?;
    [id.email, id.name]
        .into_iter()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
        .ok_or_else(|| ProtoError::bad_request(NEED_AUTHOR))
}

/// Clone a repository the user can already clone into the data folder. Failures are
/// sentences; git's own words go to the log.
async fn clone(url: &str, dir: &Path) -> Result<(), ProtoError> {
    let ok_scheme =
        url.starts_with("https://") || url.starts_with("ssh://") || url.starts_with("git@");
    if !ok_scheme || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        tracing::info!("repos.connect: not a clone URL (https://, ssh:// or git@)");
        return Err(ProtoError::bad_request(NOT_A_REPO_LINK));
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            tracing::warn!(path = %parent.display(), "cannot create the repos folder: {e}");
            ProtoError::internal("The repository could not be copied to this PC.")
        })?;
    }
    let mut git = git_command().ok_or_else(|| ProtoError::new(ErrorCode::Unavailable, NO_GIT))?;
    let out = git
        .args(["clone", "--quiet", "--no-tags", "--", url])
        .arg(dir)
        .output()
        .await
        .map_err(|e| {
            tracing::info!("cannot run git: {e}");
            ProtoError::new(ErrorCode::Unavailable, NO_GIT)
        })?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(dir);
        let err = String::from_utf8_lossy(&out.stderr);
        tracing::info!(
            "git clone failed: {}",
            err.lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect::<String>()
        );
        return Err(ProtoError::bad_request(NOT_A_REPO_LINK));
    }
    Ok(())
}

/// Bring a clone up to date (fast-forward only); a failure leaves it as it was.
async fn pull(dir: &Path) {
    let Some(mut git) = git_command() else {
        tracing::info!("no git to pull with; syncing the clone as it is");
        return;
    };
    let out = git
        .arg("-C")
        .arg(dir)
        .args(["pull", "--quiet", "--ff-only", "--no-tags"])
        .output()
        .await;
    if !matches!(&out, Ok(o) if o.status.success()) {
        tracing::info!("git pull failed; syncing the clone as it is");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round 6: the repair at open folds list values written before the round 5 list rule,
    /// once (a second open changes nothing).
    #[test]
    fn the_repair_folds_old_list_values_once() {
        let mut store = nv_store::Store::open_in_memory().unwrap_or_else(|e| panic!("{e}"));
        let now = nv_core::Timestamp::from_unix(1);
        let id = nv_core::Identity {
            coursework: vec!["Databases".into(), "Databases and Systems".into()],
            ..nv_core::Identity::default()
        };
        store
            .set_identity(&id, now)
            .unwrap_or_else(|e| panic!("{e}"));
        let profile = nv_core::ApplicationProfile {
            location_order: vec!["Remote".into(), "remote".into()],
            ..nv_core::ApplicationProfile::default()
        };
        store
            .set_profile(&profile, now)
            .unwrap_or_else(|e| panic!("{e}"));
        let r = repair_bank(&mut store, now).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(r.list_items_folded, 2);
        let id = store.identity().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(id.coursework, ["Databases and Systems"]);
        let p = store.profile().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.location_order, ["Remote"]);
        let again = repair_bank(&mut store, now).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(again, BankRepair::default());
    }

    #[test]
    fn repository_tech_comes_from_the_one_dependency_and_marker_table() {
        let scan = nv_agent::RepoScan {
            head: String::new(),
            manifests: vec![
                nv_core::ManifestFile {
                    path: "package.json".into(),
                    contents:
                        r#"{"dependencies":{"next":"15.0.0","pg":"8.0.0","tidewatch-kit":"1.0.0"}}"#
                            .into(),
                },
                nv_core::ManifestFile {
                    path: "Dockerfile".into(),
                    contents: "FROM node:22\n".into(),
                },
            ],
            extensions: [("ts".to_string(), 12u32)].into_iter().collect(),
            commits: Vec::new(),
            readme: String::new(),
            fingerprint: "files-0000000000000000".into(),
            first_change: None,
            last_change: None,
        };
        let builtin = crate::services::rules::builtin();
        let names = |t: &[nv_core::DetectedTech]| -> Vec<String> {
            t.iter().map(|d| d.name.clone()).collect()
        };
        let t = detect_repo_tech(&scan, &builtin);
        let n = names(&t);
        for want in ["Next.js", "PostgreSQL", "Docker", "TypeScript"] {
            assert!(n.iter().any(|x| x == want), "{want} not in {n:?}");
        }
        assert!(!n.iter().any(|x| x == "Tidewatch Kit"));
        let pg = t.iter().find(|d| d.name == "PostgreSQL").unwrap();
        assert_eq!(pg.evidence, ["package.json"]);
        // A rule the user adds to the table is read by a repository connect too.
        let set = nv_core::RuleSet {
            dependency_skills: nv_core::TableEdits {
                add: vec![nv_core::DependencySkill {
                    ecosystem: nv_core::Ecosystem::Npm,
                    pattern: "tidewatch-kit".into(),
                    skill: "Tidewatch Kit".into(),
                }],
                remove: Vec::new(),
            },
            ..nv_core::RuleSet::default()
        };
        let n = names(&detect_repo_tech(&scan, &set.effective(&builtin)));
        assert!(n.iter().any(|x| x == "Tidewatch Kit"), "{n:?}");
    }
}
