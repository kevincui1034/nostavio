//! The methods the skeleton serves for real, straight from the store.

use std::sync::Arc;

use std::collections::BTreeMap;

use nv_core::{AppStatus, Application, Device, Grant, Settings, UsageSummary};
use nv_proto::{
    AppFilter, AppIdParams, AppsListParams, AppsPage, BankSnapshot, ChromeStatus, ClaudeStatus,
    HostStatus, PROTO_VERSION, PdfFile, ProtoError, QueueStatus, ROLES_PAGE_SIZE, RolesListParams,
    RolesPage, SettingsSetParams, VersionIdParams,
};

use crate::ctx::{HostCtx, store_err};

pub const DEFAULT_APPS_PAGE: u32 = 100;
pub const DEFAULT_ROLES_PAGE: u32 = ROLES_PAGE_SIZE;
/// `usage.get` covers the last 30 days.
pub const USAGE_WINDOW_SECS: i64 = 30 * 86_400;

pub fn host_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn sys_status(ctx: &Arc<HostCtx>) -> Result<HostStatus, ProtoError> {
    let now = ctx.now();
    let store = ctx.store()?;
    let head_seq = store.head_seq().map_err(store_err)?;
    let queued = store
        .applications_page(&[AppStatus::Queued], 0, 0)
        .map_err(store_err)?
        .1;
    // By the status the user sees: a form waiting for the user's own submit counts.
    let needs_you = store
        .applications_shown_page(filter_statuses(AppFilter::NeedsYou), 0, 0)
        .map_err(store_err)?
        .1;
    let active = store
        .applications_page(&[AppStatus::Working, AppStatus::Submitting], 0, 1)
        .map_err(store_err)?
        .0
        .into_iter()
        .next()
        .map(|a| a.id);
    // Round 5 correction: the host's local day, not UTC's.
    let day_start = crate::local_day::local_day_start(now);
    let usage_today = store.usage_summary(day_start, None).map_err(store_err)?;
    let resume_imported = !store.identity().map_err(store_err)?.name.is_empty();
    drop(store);
    // The demo reports both ready; a real host answers from the system service's cache (probes
    // run in the background, so this never waits).
    let (claude, chrome) = if ctx.demo {
        (
            ClaudeStatus {
                found: true,
                version: Some("demo".into()),
                signed_in: Some(true),
                method: Some(nv_agent::AuthMethod::Subscription.as_str().into()),
                chrome_capable: Some(nv_agent::AuthMethod::Subscription.chrome_capable()),
            },
            ChromeStatus {
                found: true,
                version: Some("demo".into()),
                profile_ready: true,
                browser_agent_note: None,
            },
        )
    } else {
        let sys = &ctx.services.system;
        sys.refresh_soon(ctx);
        let mut chrome = sys.chrome_status(ctx);
        chrome.browser_agent_note = crate::run::agent::browser_agent_note(ctx);
        (sys.claude_status(), chrome)
    };
    let mut status = HostStatus {
        host_name: ctx.host_name.clone(),
        host_version: host_version().into(),
        proto: PROTO_VERSION,
        started_at: ctx.started_at,
        now,
        head_seq,
        queue: QueueStatus {
            paused: ctx.services.queue.is_paused(),
            active,
            queued,
            needs_you,
        },
        claude,
        chrome,
        resume_imported,
        usage_today_tokens: usage_today.total.total_tokens(),
        demo: ctx.demo,
        listen_addrs: ctx.listen_addrs.clone(),
        tailscale_addr: ctx.tailscale_addr.clone(),
        sandbox: ctx.sandbox,
        status_upload: ctx.services.status_upload.state(ctx),
        catalog: ctx.services.jobs.catalog_status(),
        // Round 5: never in the sandbox or the demo (nothing there reaches GitHub).
        gh_signed_in: !ctx.demo && !ctx.sandbox && crate::services::import::gh_signed_in(),
        web_view: ctx.services.web_view.status(ctx),
        claude_install_command: ctx.services.setup.install_command().map(str::to_string),
    };
    // The live listeners (the device listener comes and goes with pairing). Every
    // `sys.status` answer and every `sys.updated` is built here, so all of them carry them.
    ctx.services.net.patch_status(ctx, &mut status);
    Ok(status)
}

pub fn settings_get(ctx: &Arc<HostCtx>) -> Result<Settings, ProtoError> {
    ctx.store()?
        .get_settings()
        .map(with_site_default)
        .map_err(store_err)
}

/// Web view: an empty website address reads as the build's own (`nv_core::DEFAULT_SITE_URL`).
fn with_site_default(mut s: Settings) -> Settings {
    s.site_url = s.site_url_or_default();
    s
}

/// `settings.set`. Round 4: a change to anything the ranking reads (preferences, boards,
/// `match_rules`...) re-ranks the catalog once (the debounced rerank path); a change to
/// `assembly` alone re-ranks nothing and marks nothing stale: it applies from the next
/// tailoring run. A save that changes nothing does neither.
/// `settings.set` refuses these from anyone but the real window on the host PC.
pub const SITE_SETTINGS_HOST_ONLY: &str =
    "Where status is sent is set on that PC only: the website's address and the status address.";
/// Security round (H2): the experimental browser agent (`Claude in Chrome`) is switched on that
/// PC only, by the real window there.
pub const BROWSER_AGENT_HOST_ONLY: &str =
    "The browser agent is set on that PC only, in its own window.";

pub fn settings_set(
    ctx: &Arc<HostCtx>,
    who: &crate::ctx::Principal,
    p: SettingsSetParams,
) -> Result<Settings, ProtoError> {
    // Round 6: a use set to an agent here is checked as `automation.set` checks it (only what
    // changed), so this method is no way around the capability gate.
    let agents = ctx.services.agents.infos(ctx);
    let store = ctx.store()?;
    let before = store.get_settings().map_err(store_err)?;
    crate::services::automation::check_change(&before.automation, &p.settings.automation, &agents)
        .map_err(|m| ProtoError::new(nv_proto::ErrorCode::Conflict, m))?;
    // Web view: the website's address by the status upload's own rule (https; loopback http
    // only under a test configuration).
    let site = p.settings.site_url.trim();
    if site != before.site_url.trim()
        && !site.is_empty()
        && !crate::services::status_upload::url_allowed(
            site,
            crate::services::net::test_overrides(&ctx.data.root).allow_loopback_http,
        )
    {
        return Err(ProtoError::bad_request(
            crate::services::web_view::BAD_ADDRESS,
        ));
    }
    // Web view: while this PC is linked through the website, the status address is Web view's
    // (it is changed by turning Web view off), so a window holding an older copy of the
    // settings never clears or moves it by saving something else.
    let mut next = p.settings;
    let linked = store
        .kv_get(crate::services::web_view::LINK_KV)
        .map_err(store_err)?
        .is_some()
        && store
            .kv_get(crate::services::status_upload::TOKEN_KV)
            .map_err(store_err)?
            .is_some();
    if linked {
        next.status_upload_url = before.status_upload_url.clone();
    }
    // Where status is sent is the host PC's decision alone: a paired device or a bare
    // local-token connection may save everything else, but not a change to these two.
    let same_site = next.site_url_or_default() == before.site_url_or_default();
    let same_upload = next.status_upload_url.as_deref().map(str::trim)
        == before.status_upload_url.as_deref().map(str::trim);
    if *who != crate::ctx::Principal::Local && !(same_site && same_upload) {
        tracing::info!(
            "settings.set changing where status is sent, not from the window on this PC"
        );
        return Err(ProtoError::new(
            nv_proto::ErrorCode::Forbidden,
            SITE_SETTINGS_HOST_ONLY,
        ));
    }
    // Security round (H2): the same for the experimental browser agent, which lets Claude drive
    // the user's own Chrome: only the real window on the host PC switches it, either way.
    if *who != crate::ctx::Principal::Local && next.browser_agent != before.browser_agent {
        tracing::info!("settings.set changing the browser agent, not from the window on this PC");
        return Err(ProtoError::new(
            nv_proto::ErrorCode::Forbidden,
            BROWSER_AGENT_HOST_ONLY,
        ));
    }
    store.set_settings(&next, ctx.now()).map_err(store_err)?;
    let after = with_site_default(store.get_settings().map_err(store_err)?);
    drop(store);
    if settings_rerank(&before, &after) {
        ctx.services.feed.rerank(ctx);
    }
    Ok(after)
}

/// Whether a settings change re-ranks the catalog: anything changed besides `assembly` (and,
/// round 5 addendum, the chat window's `chat` choices, which the ranking never reads).
pub fn settings_rerank(before: &Settings, after: &Settings) -> bool {
    let mut b = before.clone();
    b.assembly = after.assembly;
    b.chat = after.chat.clone();
    // Round 6: which agent runs each use is never read by the ranking either.
    b.automation = after.automation.clone();
    // Web view: the website's address and the GitHub look-up are not read by it either.
    b.site_url = after.site_url.clone();
    b.github_on_connect = after.github_on_connect;
    b != *after
}

/// Shown statuses (`Application::shown_status`) behind each filter chip.
pub fn filter_statuses(filter: AppFilter) -> &'static [AppStatus] {
    match filter {
        AppFilter::All => &[],
        AppFilter::NeedsYou => &[
            AppStatus::NeedsYou,
            AppStatus::ReadyToSubmit,
            AppStatus::Uncertain,
        ],
        AppFilter::Sent => &[AppStatus::Submitting, AppStatus::Submitted],
    }
}

pub fn apps_list(ctx: &Arc<HostCtx>, p: AppsListParams) -> Result<AppsPage, ProtoError> {
    let size = if p.size == 0 {
        DEFAULT_APPS_PAGE
    } else {
        p.size.min(500)
    };
    let store = ctx.store()?;
    let (mut items, total): (Vec<Application>, u32) = store
        .applications_shown_page(filter_statuses(p.filter), p.page, size)
        .map_err(store_err)?;
    let queue: BTreeMap<String, u32> = store
        .queued_ids()
        .map_err(store_err)?
        .into_iter()
        .zip(1u32..)
        .collect();
    let grants: BTreeMap<String, String> = store
        .grants()
        .map_err(store_err)?
        .into_iter()
        .map(|g| (g.id, g.name))
        .collect();
    drop(store);
    for a in &mut items {
        fill_listing(a, &queue, &grants);
    }
    Ok(AppsPage {
        items,
        total,
        page: p.page,
        size,
    })
}

/// The listing-only fields: 1-based queue place while queued, the batch grant's name.
pub fn fill_listing(
    app: &mut Application,
    queue: &BTreeMap<String, u32>,
    grants: &BTreeMap<String, String>,
) {
    app.queue_position = (app.status == AppStatus::Queued)
        .then(|| queue.get(&app.id).copied())
        .flatten();
    app.grant_name = app.grant_id.as_ref().and_then(|g| grants.get(g).cloned());
}

/// `grants.list`, newest first.
pub fn grants_list(ctx: &Arc<HostCtx>) -> Result<Vec<Grant>, ProtoError> {
    ctx.store()?.grants().map_err(store_err)
}

/// `versions.pdf`: the stored PDF of a version, read from inside the data folder only.
pub fn versions_pdf(ctx: &Arc<HostCtx>, p: VersionIdParams) -> Result<PdfFile, ProtoError> {
    let version = ctx
        .store()?
        .version(&p.version_id)
        .map_err(store_err)?
        .ok_or_else(|| ProtoError::not_found(format!("version {}", p.version_id)))?;
    let rel = version
        .pdf_path
        .ok_or_else(|| ProtoError::not_found(format!("no PDF for version {}", p.version_id)))?;
    let path = ctx.data.root.join(&rel);
    let pdf = read_inside(ctx, &path, &format!("version {}", p.version_id))?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("{}.pdf", p.version_id));
    Ok(PdfFile {
        file_name,
        pdf: nv_proto::Bytes(pdf),
    })
}

/// A rendered file's bytes for the window (security round, H9d): only a PDF inside the data
/// folder's `versions/` (rendered versions) or `uploads/` (an application's upload copies),
/// resolved first, so a row naming anything else (the database, `host.json` with the local
/// token, a log, the browser profile, a file outside) is never read.
fn read_inside(
    ctx: &Arc<HostCtx>,
    path: &std::path::Path,
    what: &str,
) -> Result<Vec<u8>, ProtoError> {
    let pdf = |p: &std::path::Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    };
    let inside = pdf(path)
        && match path.canonicalize() {
            Ok(file) => {
                pdf(&file)
                    && [ctx.data.versions(), ctx.data.uploads()]
                        .iter()
                        .filter_map(|d| d.canonicalize().ok())
                        .any(|d| file.starts_with(d))
            }
            Err(_) => false,
        };
    if !inside {
        return Err(ProtoError::not_found(format!(
            "the PDF of {what} is not in the data folder"
        )));
    }
    std::fs::read(path).map_err(|e| {
        tracing::warn!("cannot read the PDF of {what}: {}", e.kind());
        ProtoError::not_found(format!("the PDF of {what} is missing"))
    })
}

/// `apps.resume_pdf`: exactly the résumé this application uploads or uploaded. Its own copy
/// (`uploads/<app>/<Name>_Resume.pdf`, with the posting keywords under `All posting keywords`)
/// when it exists; before that copy is written, the version's PDF. Always under the upload
/// name, the name the employer receives.
pub fn apps_resume_pdf(ctx: &Arc<HostCtx>, p: AppIdParams) -> Result<PdfFile, ProtoError> {
    let store = ctx.store()?;
    let app = store
        .application(&p.application_id)
        .map_err(store_err)?
        .ok_or_else(|| ProtoError::not_found(format!("application {}", p.application_id)))?;
    let ws = store.workspace_view().map_err(store_err)?;
    let version = match &app.version_id {
        Some(id) => store.version(id).map_err(store_err)?,
        None => None,
    };
    drop(store);
    let upload = crate::run::tailor::upload_resume_path(ctx, &app, &ws);
    let file_name = upload
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Resume.pdf".into());
    let what = format!("application {}", p.application_id);
    let pdf = if upload.is_file() {
        read_inside(ctx, &upload, &what)?
    } else {
        let rel = version.and_then(|v| v.pdf_path).ok_or_else(|| {
            ProtoError::not_found(format!(
                "no résumé yet for application {}",
                p.application_id
            ))
        })?;
        read_inside(ctx, &ctx.data.root.join(rel), &what)?
    };
    Ok(PdfFile {
        file_name,
        pdf: nv_proto::Bytes(pdf),
    })
}

/// `roles.list`, served from the catalog (round 3): the open, eligible, scored, not hidden, not
/// duplicate jobs in the catalog's best order (fit, score, newest, key: `rank`'s order), each as
/// the `RankedPosting` the roles view has always had. On the reader connection. The demo
/// workspace keeps its fixed, hand-written ranking.
pub fn roles_list(ctx: &Arc<HostCtx>, p: RolesListParams) -> Result<RolesPage, ProtoError> {
    let size = if p.size == 0 {
        DEFAULT_ROLES_PAGE
    } else {
        p.size.min(200)
    };
    if ctx.demo {
        let store = ctx.store()?;
        let (items, total) = store.ranked_page(p.page, size).map_err(store_err)?;
        let boards = store.get_settings().map_err(store_err)?.boards.len() as u32;
        let updated_at = store.ranking_updated_at().map_err(store_err)?;
        return Ok(RolesPage {
            items,
            total,
            page: p.page,
            size,
            boards,
            updated_at,
        });
    }
    let reader = ctx.reader()?;
    let (rows, total) = reader.top_jobs(p.page, size).map_err(store_err)?;
    let boards = crate::services::feed::board_count(&reader);
    let updated_at = reader.ranking_updated_at().map_err(store_err)?;
    drop(reader);
    let items = rows
        .into_iter()
        .map(|(row, posting)| {
            // Ages as of the score (what `rank` gave when it ran).
            let scored = row.matched.breakdown.scored_at;
            let age_days = posting.posted.map(|t| {
                (scored.secs_since(t).max(0) / 86_400).clamp(0, i64::from(u32::MAX)) as u32
            });
            nv_core::RankedPosting {
                posting,
                fit: row.fit,
                score: row.score,
                reasons: row.matched.reasons,
                overlap: row.matched.overlap,
                flags: row.facts.flags,
                age_days,
            }
        })
        .collect();
    Ok(RolesPage {
        items,
        total,
        page: p.page,
        size,
        boards,
        updated_at,
    })
}

pub fn bank_get(ctx: &Arc<HostCtx>) -> Result<BankSnapshot, ProtoError> {
    let store = ctx.store()?;
    Ok(BankSnapshot {
        view: store.workspace_view().map_err(store_err)?,
        versions: store.versions().map_err(store_err)?,
        repos: store.repos().map_err(store_err)?,
    })
}

pub fn devices_list(ctx: &Arc<HostCtx>) -> Result<Vec<Device>, ProtoError> {
    ctx.store()?.devices().map_err(store_err)
}

pub fn usage_get(ctx: &Arc<HostCtx>) -> Result<UsageSummary, ProtoError> {
    let store = ctx.store()?;
    let budget = store.get_settings().map_err(store_err)?.usage_budget_tokens;
    // The demo clock is fixed; real hosts count back from now.
    let anchor = if ctx.demo {
        nv_core::demo::demo_now()
    } else {
        ctx.now()
    };
    store
        .usage_summary(anchor.add_secs(-USAGE_WINDOW_SECS), budget)
        .map_err(store_err)
}
