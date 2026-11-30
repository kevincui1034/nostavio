//! The read and tailor effects: `ReadPosting`, `PlanTailor`, `RequestGapFill`,
//! `RenderVersion`. Each returns the events to feed back; a failure is an event too
//! (`ReadFailed`, `RenderFailed`), never an error out of the run loop.

use std::sync::Arc;

use nv_agent::{GapFillInput, GapFillOutput, Task, build_prompt, check_gap_fill, parse_output};
use nv_core::{
    AliasTable, AppEvent, Application, GapBullet, ParseHints, Posting, ResumeVersion, TailorInput,
    TailorPlan, TailorStep, Target, WorkspaceView,
};
use nv_render::{Engine, TemplateRef};

use crate::ctx::HostCtx;
use crate::run::agent::{run_task, usage_event};
use crate::run::util::{new_id, sha256_hex};

/// The template the settings name, with the full-line-bullets choice made when it was approved
/// (`bank.approve_template`).
pub fn template_ref(ctx: &HostCtx, id: &str) -> TemplateRef {
    let full_line_bullets = ctx
        .store()
        .ok()
        .and_then(|s| {
            s.kv_get(&format!("{}{id}", crate::services::bank::FULL_LINE_KEY))
                .ok()
                .flatten()
        })
        .is_some_and(|v| v == "1");
    if id.trim().is_empty() || id == "jake" {
        TemplateRef {
            full_line_bullets,
            ..TemplateRef::jake()
        }
    } else {
        TemplateRef {
            id: id.to_string(),
            engine: Engine::Typst,
            source: None,
            full_line_bullets,
        }
    }
}

/// The page the application form is on.
pub fn apply_url(app: &Application, posting: Option<&Posting>) -> String {
    posting
        .map(|p| {
            if p.apply_url.trim().is_empty() {
                p.url.clone()
            } else {
                p.apply_url.clone()
            }
        })
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| app.url.clone())
}

/// A target from a posting: the zero-AI parser plus the portal's real form questions.
pub fn target_of(p: &Posting, now: nv_core::Timestamp) -> Target {
    let hints = ParseHints {
        company: Some(p.company.clone()).filter(|s| !s.trim().is_empty()),
        role: Some(p.role.clone()).filter(|s| !s.trim().is_empty()),
        location: Some(p.location.clone()).filter(|s| !s.trim().is_empty()),
        source: Some(p.url.clone()).filter(|s| !s.trim().is_empty()),
        posted: p.posted,
        comp: p.comp.as_ref().map(|c| c.display.clone()),
        work_mode: p.work_mode,
        posting: Some(p.key.clone()),
        now,
    };
    let mut t = nv_core::parse_posting(&p.description, &hints);
    t.form_questions = p.questions.clone();
    t
}

/// `ReadPosting`: the stored posting when it is complete, else the feed, else (Chrome only)
/// the page text. Builds and stores the target.
pub async fn read_posting(ctx: &Arc<HostCtx>, app: &Application) -> Vec<AppEvent> {
    let now = ctx.now();
    let stored = ctx
        .store()
        .ok()
        .and_then(|s| s.posting(&app.posting).ok().flatten());
    let complete = stored.as_ref().is_some_and(|p| {
        !p.description.trim().is_empty() && (p.questions_known || !p.key.portal.has_public_board())
    });
    let gated = !app.posting.portal.has_public_board() && crate::run::wizard::is_wizard(app);
    let posting = if complete {
        stored
    } else if gated {
        // Round 3: a posting on an account-gated portal is read in the browser (schema.org
        // `JobPosting` JSON-LD when the page has it, else its text); no unofficial endpoint.
        read_in_browser(ctx, app, stored).await
    } else {
        match ctx.deps.feed.fetch_posting(&app.posting).await {
            Ok(p) => {
                if let Ok(s) = ctx.store()
                    && let Err(e) = s.upsert_posting(&p)
                {
                    tracing::warn!(app = %app.id, "storing the posting: {e}");
                }
                Some(p)
            }
            Err(e) => {
                tracing::info!(app = %app.id, posting = %app.posting, "feed read failed: {e}");
                match stored {
                    Some(p) if !p.description.trim().is_empty() => Some(p),
                    _ => read_in_browser(ctx, app, stored).await,
                }
            }
        }
    };
    let Some(posting) = posting else {
        crate::run::note_failure(ctx, app);
        return vec![AppEvent::ReadFailed {
            reason: "Could not read the posting from its board.".into(),
        }];
    };
    // Round 3: on a company site already signed in, its applications list first: a requisition
    // already applied to stops here, before anything is tailored or filled.
    if let Some(dup) = crate::run::wizard::read_stage_check(ctx, app).await {
        return vec![dup];
    }
    let target = target_of(&posting, now);
    if let Ok(s) = ctx.store()
        && let Err(e) = s.upsert_target(&app.posting, &target)
    {
        tracing::warn!(app = %app.id, "storing the target: {e}");
    }
    vec![AppEvent::PostingRead { target }]
}

/// The page's schema.org JSON-LD scripts (drawn by script on some sites: waits up to 3 s).
const JSONLD_JS: &str = "Array.from(document.querySelectorAll('script[type=\"application/ld+json\"]')).map(function (s) { return s.textContent || ''; }).filter(function (t) { return t.length < 2000000; }).slice(0, 8)";

/// A stub posting completed from the page's JSON-LD: the page's title, company, place,
/// description, dates and requisition where the stub has none. The key, the URL and the apply
/// link stay the stub's (a URL inside the JSON is never used).
fn merge_jsonld(mut stub: Posting, read: Posting) -> Posting {
    let keep = |a: &mut String, b: String| {
        if a.trim().is_empty() && !b.trim().is_empty() {
            *a = b;
        }
    };
    if !read.role.trim().is_empty() {
        stub.role = read.role;
    }
    if !read.company.trim().is_empty() {
        stub.company = read.company;
    }
    keep(&mut stub.location, read.location);
    if !read.description.trim().is_empty() {
        stub.description = read.description;
    }
    keep(&mut stub.department, read.department);
    keep(&mut stub.employment_raw, read.employment_raw);
    keep(&mut stub.country_raw, read.country_raw);
    keep(&mut stub.language, read.language);
    if !read.requisition_id.trim().is_empty() {
        stub.requisition_id = read.requisition_id;
    }
    if stub.offices.is_empty() {
        stub.offices = read.offices;
    }
    stub.work_mode = stub.work_mode.or(read.work_mode);
    stub.posted = stub.posted.or(read.posted);
    stub.updated = read.updated.or(stub.updated);
    stub
}

/// The posting page's text, read in the browser (only when Chrome drives it).
async fn read_in_browser(
    ctx: &Arc<HostCtx>,
    app: &Application,
    stored: Option<Posting>,
) -> Option<Posting> {
    let chrome = ctx.services.system.chrome()?;
    let url = app.url.clone();
    let tab = ctx.services.runloop.ensure_tab(ctx, app, &url).await.ok()?;
    if crate::run::wizard::is_wizard(app) {
        // Round 3: schema.org `JobPosting` JSON-LD first (some pages draw it by script).
        let now = ctx.now();
        for _ in 0..12 {
            let found = chrome
                .eval(&tab, JSONLD_JS)
                .await
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str())
                .find_map(|json| nv_core::portal::posting_from_jsonld(json, &url, now));
            if let Some(read) = found {
                let base = stored.clone().unwrap_or_else(|| Posting {
                    key: app.posting.clone(),
                    company: app.company.clone(),
                    role: app.role.clone(),
                    url: url.clone(),
                    ..Posting::default()
                });
                let mut p = merge_jsonld(base, read);
                p.fetched_at = now;
                if let Ok(s) = ctx.store() {
                    let _ = s.upsert_posting(&p);
                }
                tracing::info!(app = %app.id, "read the posting from its JSON-LD");
                return Some(p);
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }
    let text = chrome
        .eval(
            &tab,
            "document.body ? document.body.innerText.slice(0, 60000) : ''",
        )
        .await
        .ok()?;
    let text = text.as_str()?.to_string();
    if text.trim().is_empty() {
        return None;
    }
    let mut p = stored.unwrap_or_else(|| Posting {
        key: app.posting.clone(),
        company: app.company.clone(),
        role: app.role.clone(),
        location: app.location.clone(),
        url: app.url.clone(),
        ..Posting::default()
    });
    p.description = text;
    p.fetched_at = ctx.now();
    if let Ok(s) = ctx.store() {
        let _ = s.upsert_posting(&p);
    }
    Some(p)
}

/// Everything `plan_tailor` reads.
pub fn plan_inputs(
    ctx: &Arc<HostCtx>,
    app: &Application,
) -> Result<(WorkspaceView, Target, Vec<ResumeVersion>, nv_core::Settings), String> {
    let store = ctx.store().map_err(|e| e.message)?;
    let ws = store.workspace_view().map_err(|e| e.to_string())?;
    let target = match store.target(&app.posting).map_err(|e| e.to_string())? {
        Some(t) => t,
        None => store
            .posting(&app.posting)
            .map_err(|e| e.to_string())?
            .map(|p| target_of(&p, ctx.now()))
            .ok_or_else(|| "the posting is not stored".to_string())?,
    };
    let versions = store.versions().map_err(|e| e.to_string())?;
    let settings = store.get_settings().map_err(|e| e.to_string())?;
    // Round 5: the RULES page's skill words count as keyword rules.
    let settings = crate::services::rules::engine_settings(&store, settings);
    Ok((ws, target, versions, settings))
}

/// Run CPU-bound work from inside the run loop: on a multi-threaded runtime the worker hands
/// its other tasks off while it runs (`block_in_place`); elsewhere (a current-thread runtime, no
/// runtime) it runs inline.
fn cpu_bound<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// `PlanTailor`: the cheapest-step ladder on the current workspace. No AI. Round 4: the
/// assembly fills the page by `settings.assembly`, against the renderer's own page count for the
/// active template (`nv_render::page_test`; the line estimate when the renderer cannot
/// measure), at most `nv_core::tailor::max_fit_tests` layouts.
pub fn plan(ctx: &Arc<HostCtx>, app: &Application) -> Vec<AppEvent> {
    match plan_inputs(ctx, app) {
        Ok((ws, target, versions, settings)) => {
            let aliases = AliasTable::with_skills(&ws.skills);
            let template = template_ref(ctx, &settings.template);
            let renderer = ctx.deps.renderer.clone();
            let plan = cpu_bound(|| {
                let fit = nv_render::page_test(renderer.as_ref(), &template);
                nv_core::plan_tailor_fit(
                    &TailorInput {
                        ws: &ws,
                        target: &target,
                        versions: &versions,
                        settings: &settings,
                        aliases: &aliases,
                    },
                    &fit,
                )
            });
            ctx.services.runloop.remember_plan(&app.id, plan.clone());
            vec![AppEvent::Planned { plan }]
        }
        Err(e) => {
            tracing::warn!(app = %app.id, "planning failed: {e}");
            vec![AppEvent::RenderFailed {
                reason: "Could not plan the résumé (the posting or bank could not be read).".into(),
            }]
        }
    }
}

/// `RequestGapFill`: the small model writes at most two bullets for must-have gaps; on any
/// failure the plan goes on without them (an optional AI step never blocks an application).
pub async fn gap_fill(
    ctx: &Arc<HostCtx>,
    app: &Application,
    requests: Vec<nv_core::GapRequest>,
) -> Vec<AppEvent> {
    let Ok((ws, _target, _versions, settings)) = plan_inputs(ctx, app) else {
        return plan(ctx, app)
            .into_iter()
            .map(|e| match e {
                AppEvent::Planned { plan } => AppEvent::GapsFilled { plan },
                other => other,
            })
            .collect();
    };
    let aliases = AliasTable::with_skills(&ws.skills);
    let base = match ctx.services.runloop.plan_for(&app.id) {
        Some(p) => p,
        None => match plan(ctx, app).into_iter().next() {
            Some(AppEvent::Planned { plan }) => plan,
            Some(other) => return vec![other],
            None => return Vec::new(),
        },
    };
    let mut out = Vec::new();
    // The same requests were answered before for this application (a budget stop and
    // continue re-plans): reuse those bullets, no second call.
    let bullets = if let Some(cached) = ctx.services.runloop.cached_gap_bullets(&app.id, &requests)
    {
        cached
    } else if !crate::services::automation::usable_now(ctx, nv_core::AiUseKind::GapFill) {
        tracing::info!(app = %app.id, "gap fill skipped: Claude Code is not available");
        Vec::new()
    } else if !crate::services::ai_use::decide_in_run(
        ctx,
        &app.id,
        crate::services::ai_use::AiCall::GapFill,
        &requests
            .iter()
            .map(|r| r.keyword.as_str())
            .collect::<Vec<_>>()
            .join(", "),
    )
    .await
    {
        // Round 5: held by AI USE (said in the log): the résumé stays as assembled.
        Vec::new()
    } else {
        // The bullet a request would replace on a full page stays on this side.
        let input = GapFillInput {
            requests: requests
                .iter()
                .map(|r| nv_core::GapRequest {
                    replaces: None,
                    ..r.clone()
                })
                .collect(),
            voice: ws.voice.clone(),
        };
        let prompt = build_prompt(Task::GapFill, &input);
        let cancel = ctx.services.runloop.cancel_token(&app.id);
        // Round 6: the use's agent; a blocked choice raises its need (`Continue without it`:
        // the résumé stays as assembled).
        let agent =
            crate::services::automation::agent_in_run(ctx, &app.id, nv_core::AiUseKind::GapFill)
                .await;
        use crate::run::agent::Unusable;
        let parse = |v: &serde_json::Value| {
            parse_output::<GapFillOutput>(Task::GapFill, v).map_err(|e| e.to_string())
        };
        let run = match agent {
            // Claude Code exactly as before round 6 (its structured output is read whatever
            // the result event said).
            Some(nv_core::AgentKind::Claude) => run_task(
                ctx,
                Task::GapFill,
                prompt,
                &settings.small_model,
                None,
                Some(cancel),
            )
            .await
            .map(|r| {
                let parsed = match r.structured.as_ref().map(parse) {
                    Some(Ok(o)) => Ok(o),
                    Some(Err(e)) => Err(Unusable::Invalid(e)),
                    None => Err(Unusable::NoResult),
                };
                crate::run::agent::note_verdict(ctx, Task::GapFill, &parsed);
                (vec![r], parsed)
            }),
            Some(agent) => crate::run::agent::run_checked(
                ctx,
                agent,
                nv_core::AiUseKind::GapFill,
                Task::GapFill,
                prompt,
                &settings.small_model,
                None,
                Some(cancel),
                parse,
            )
            .await
            .map(|c| (c.runs, c.out)),
            None => Err("no agent can write gap bullets now".to_string()),
        };
        match run {
            Ok((runs, parsed)) => {
                for r in &runs {
                    out.push(usage_event(ctx, Some(&app.id), Task::GapFill, r));
                }
                match parsed {
                    Ok(o) => {
                        let checked = check_gap_fill(&input, o);
                        let bullets: Vec<GapBullet> = checked
                            .bullets
                            .into_iter()
                            .map(|b| GapBullet {
                                id: new_id("gap"),
                                keyword: b.keyword,
                                note_id: b.note_id,
                                text: b.text,
                            })
                            .collect();
                        ctx.services
                            .runloop
                            .cache_gap_bullets(&app.id, &requests, &bullets);
                        bullets
                    }
                    Err(Unusable::Invalid(e)) => {
                        tracing::info!(app = %app.id, "gap fill output rejected: {e}");
                        Vec::new()
                    }
                    Err(Unusable::NoResult) => Vec::new(),
                }
            }
            Err(e) => {
                tracing::info!(app = %app.id, "gap fill failed: {e}");
                Vec::new()
            }
        }
    };
    let filled = nv_core::apply_gap_bullets(base, bullets, &ws, &aliases);
    ctx.services.runloop.remember_plan(&app.id, filled.clone());
    // The outcome first, then the usage (a budget need must not swallow the outcome).
    let mut events = vec![AppEvent::GapsFilled { plan: filled }];
    events.extend(out);
    events
}

/// The keywords a version is checked against: the plan's `K`.
fn plan_keywords(plan: &TailorPlan) -> Vec<String> {
    plan.coverage
        .covered
        .iter()
        .chain(&plan.coverage.missing)
        .cloned()
        .collect()
}

/// `RenderVersion`: a reused version keeps its stored PDF; a new one is fitted to one page,
/// verified, written under `versions/` and stored. The per-application keyword overlay is
/// rendered into this application's own upload copy only.
pub async fn render(ctx: &Arc<HostCtx>, app: &Application, plan: TailorPlan) -> Vec<AppEvent> {
    match render_inner(ctx, app, plan).await {
        Ok(e) => vec![e],
        Err(reason) => vec![AppEvent::RenderFailed { reason }],
    }
}

async fn render_inner(
    ctx: &Arc<HostCtx>,
    app: &Application,
    plan: TailorPlan,
) -> Result<AppEvent, String> {
    let (ws, _target, _versions, settings) = plan_inputs(ctx, app)?;
    let aliases = AliasTable::with_skills(&ws.skills);
    let template = template_ref(ctx, &settings.template);
    let keywords = plan_keywords(&plan);
    let renderer = ctx.deps.renderer.clone();

    let (version, is_new) = match (plan.step, plan.version_id.clone()) {
        (TailorStep::Reuse, Some(id)) => {
            let v = ctx
                .store()
                .map_err(|e| e.message)?
                .version(&id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "The reused version is missing.".to_string())?;
            let has_pdf = v
                .pdf_path
                .as_deref()
                .is_some_and(|p| ctx.data.root.join(p).is_file());
            if has_pdf {
                (v, false)
            } else {
                // The stored PDF is gone: render the same doc again (byte-identical input).
                let doc = v.doc.clone();
                let t = template.clone();
                let r = renderer.clone();
                let rendered = tokio::task::spawn_blocking(move || r.render(&doc, &t))
                    .await
                    .map_err(|_| "The renderer stopped.".to_string())?
                    .map_err(|e| format!("Rendering failed: {e}"))?;
                let mut v = v;
                write_version_pdf(ctx, &mut v, &rendered.pdf)?;
                (v, false)
            }
        }
        _ => {
            let doc = plan.doc.clone();
            let t = template.clone();
            let r = renderer.clone();
            let fitted =
                tokio::task::spawn_blocking(move || nv_render::fit_one_page(doc, r.as_ref(), &t))
                    .await
                    .map_err(|_| "The renderer stopped.".to_string())?
                    .map_err(|e| format!("Rendering failed: {e}"))?;
            let (doc, rendered, _left_off) = fitted;
            let mut checks = nv_render::verify(&rendered.pdf, &keywords, &aliases);
            checks.unverified = nv_core::tailor::held_back_unverified(&ws, &doc);
            // Round 4 correction: how the page filled (`RAN OUT OF CONFIRMED MATERIAL`).
            checks.fill = Some(plan.fill.clone());
            if checks.pages != Some(1) {
                return Err(format!(
                    "The résumé is {} pages after trimming; it must be one.",
                    checks.pages.map_or("?".to_string(), |p| p.to_string())
                ));
            }
            if !checks.ats_clean {
                return Err(format!(
                    "The PDF has characters ATS parsers misread ({}).",
                    checks.strays.join(", ")
                ));
            }
            let bullet_ids = doc
                .experience
                .iter()
                .chain(&doc.projects)
                .flat_map(|e| e.bullets.iter().map(|b| b.id.clone()))
                .collect();
            let covered = checks
                .coverage
                .as_ref()
                .map(|c| c.covered.clone())
                .unwrap_or_default();
            let mut v = ResumeVersion {
                id: new_id("v"),
                created: ctx.now(),
                template: settings.template.clone(),
                doc,
                bullet_ids,
                covered,
                approved_at: None,
                stale: false,
                pdf_path: None,
                pdf_sha256: None,
                checks,
                step: plan.step,
            };
            write_version_pdf(ctx, &mut v, &rendered.pdf)?;
            (v, true)
        }
    };

    // This application's upload copy: the version as is, or with the overlay added to the
    // skills section (never stored on the version).
    write_upload_copy(ctx, app, &ws, &version, &plan.overlay, &template).await?;

    let mut checks = version.checks.clone();
    if !is_new {
        // Coverage of THIS posting by the reused version.
        checks.coverage = Some(plan.coverage.clone());
    }
    Ok(AppEvent::Rendered {
        version_id: version.id.clone(),
        checks,
        is_new,
    })
}

/// Write this application's résumé upload copy ([`upload_resume_path`]): the version's PDF as
/// is, or, with posting keywords in `overlay`, the version rendered again with them added to the
/// skills section. The copy stays in `uploads/<app>/` (nothing removes it), so the file the
/// form receives, the proof's `resume_file` and fingerprint, and `apps.resume_pdf` are the same
/// bytes.
pub async fn write_upload_copy(
    ctx: &Arc<HostCtx>,
    app: &Application,
    ws: &WorkspaceView,
    version: &ResumeVersion,
    overlay: &nv_core::KeywordOverlay,
    template: &TemplateRef,
) -> Result<(), String> {
    let upload = upload_resume_path(ctx, app, ws);
    if overlay.added.is_empty() {
        let src = version
            .pdf_path
            .as_deref()
            .map(|p| ctx.data.root.join(p))
            .ok_or_else(|| "The version has no PDF.".to_string())?;
        return copy_into(&src, &upload);
    }
    let doc = nv_core::apply_overlay(&version.doc, overlay);
    let t = template.clone();
    let r = ctx.deps.renderer.clone();
    let rendered = tokio::task::spawn_blocking(move || r.render(&doc, &t))
        .await
        .map_err(|_| "The renderer stopped.".to_string())?
        .map_err(|e| format!("Rendering failed: {e}"))?;
    let aliases = AliasTable::with_skills(&ws.skills);
    let checks = nv_render::verify(&rendered.pdf, &overlay.added, &aliases);
    if checks.pages != Some(1) || !checks.ats_clean {
        return Err(
            "The résumé with the added posting keywords does not fit one clean page.".into(),
        );
    }
    write_file(&upload, &rendered.pdf)
}

fn write_version_pdf(ctx: &Arc<HostCtx>, v: &mut ResumeVersion, pdf: &[u8]) -> Result<(), String> {
    let path = ctx
        .data
        .versions()
        .join(format!("{}.pdf", crate::paths::safe_component(&v.id)));
    write_file(&path, pdf)?;
    v.pdf_path = ctx.data.relative(&path);
    v.pdf_sha256 = Some(sha256_hex(pdf));
    ctx.store()
        .map_err(|e| e.message)?
        .upsert_version(v)
        .map_err(|e| e.to_string())
}

/// `uploads/<app>/<Name>_Resume.pdf` ([`nv_core::Identity::resume_upload_name`]): the file the
/// employer receives.
pub fn upload_resume_path(
    ctx: &Arc<HostCtx>,
    app: &Application,
    ws: &WorkspaceView,
) -> std::path::PathBuf {
    ctx.data
        .uploads_for(&app.id)
        .join(ws.identity.resume_upload_name())
}

/// Round 8 (B1): a file this application uploads, as the browser takes it
/// (`nv_browser::PreparedFile`): only a regular file inside the application's own uploads folder
/// or the rendered versions folder, its path checked as text before any file-system call.
pub fn prepared(
    ctx: &Arc<HostCtx>,
    app: &Application,
    path: &std::path::Path,
) -> nv_browser::Result<nv_browser::PreparedFile> {
    let abs = |p: &std::path::Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let roots = [
        abs(&ctx.data.uploads_for(&app.id)),
        abs(&ctx.data.versions()),
    ];
    nv_browser::PreparedFile::checked(&abs(path), &roots)
}

/// `uploads/<app>/<Name>_Cover_Letter.pdf` ([`nv_core::Identity::letter_upload_name`]).
pub fn upload_letter_path(
    ctx: &Arc<HostCtx>,
    app: &Application,
    ws: &WorkspaceView,
) -> std::path::PathBuf {
    ctx.data
        .uploads_for(&app.id)
        .join(ws.identity.letter_upload_name())
}

pub fn write_file(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Cannot create a folder: {}", e.kind()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("Cannot write a file: {}", e.kind()))
}

fn copy_into(src: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
    let bytes =
        std::fs::read(src).map_err(|e| format!("Cannot read the version PDF: {}", e.kind()))?;
    write_file(dst, &bytes)
}
