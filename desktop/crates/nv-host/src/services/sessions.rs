//! Company-site sessions and trust (round 3, §3, §5.1, §6.5): `sessions.list`,
//! `sessions.set_trust` (host PC only: the authorization table refuses it from a paired device).
//!
//! - One row per company site (`portal`, `tenant`): `SignedIn`, `SignedOut`, `Stale` or
//!   `Unknown`, when it was last seen signed in and last checked, the user's [`TenantTrust`],
//!   and the `shared_endpoint` flag. [`observe`] updates it from `wizard::session_state` on every
//!   step the wizard driver reads (written when the state changes, else at most every 30 s).
//! - [`mark_stale`]: an `AuthFailed` event (a same-site 401 or 403) or a step that stays busy past
//!   8 seconds.
//! - [`flag_shared_endpoint`]: the site saved steps and submitted through one path shape with
//!   nothing to tell them apart; `auto_advance` is switched off and can never be switched on
//!   again (the store refuses it; [`SessionsService::set_trust`] says why).
//! - Supervised first run: a switch is turned on only for a site with a watched run (an
//!   application there submitted with its confirmation captured, [`watched_sites`]); every row
//!   carries `watched_run` so the window can say `AFTER ONE WATCHED RUN`, and [`trust_for`]
//!   gives nothing by itself to a site without one.
//! - [`after_takeover`]: on `TakeoverEnded` with an open `SignIn` need the host re-reads the page
//!   and clears the need when the site shows a signed-in session; an open `StepHelp` need is
//!   cleared at every hand back. Either way the state machine then re-emits `FillForm` and the
//!   driver re-reads the step the tab shows (a step left with an error is filled again and, if
//!   it is still the user's, handed back again).
//! - When a company site turns `SignedIn`, its queued applications go to the front of the queue.
//!
//! Every change publishes `sessions.updated` (the whole list). Nothing here logs a value.
//!
//! Owner: E (host driver).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use nv_core::portal::profile;
use nv_core::wizard::{self, StepKind};
use nv_core::{AppEvent, AppStatus, NeedKind, Portal, PortalSession, SessionState, TenantTrust};
use nv_proto::{Event, ProtoError, SessionTrustParams};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::publish;

/// A known state is written again after this long only to refresh `last_checked`.
const CHECK_WRITE_SECS: i64 = 30;

#[derive(Default)]
pub struct SessionsService {
    /// `portal:tenant` -> when `last_checked` was last written (throttles the writes).
    written: Mutex<HashMap<String, nv_core::Timestamp>>,
}

impl SessionsService {
    /// `sessions.list`, each row with `watched_run` worked out.
    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<PortalSession>, ProtoError> {
        let reader = ctx.reader()?;
        let rows = reader.sessions().map_err(store_err)?;
        let watched = watched_sites(&reader);
        Ok(with_watched(rows, &watched))
    }

    /// `sessions.set_trust` (local only): store, publish `sessions.updated`.
    ///
    /// - A site flagged `shared_endpoint` can never get `auto_advance`: the store refuses it and
    ///   the reason comes back as a `conflict`.
    /// - Supervised first run (decision of 2026-11-21, enforced): a switch may be turned ON only
    ///   on a site where an application was submitted with the site's confirmation captured
    ///   (`watched_run`); otherwise `conflict` with the plain reason. Turning a switch off, or
    ///   keeping one that is already on, is always allowed.
    pub async fn set_trust(
        &self,
        ctx: &Arc<HostCtx>,
        p: SessionTrustParams,
    ) -> Result<PortalSession, ProtoError> {
        let tenant = p.tenant.trim().to_lowercase();
        if tenant.is_empty() {
            return Err(ProtoError::bad_request("a company site is needed"));
        }
        let r = {
            let store = ctx.store()?;
            let current = store
                .session(p.portal, &tenant)
                .map_err(store_err)?
                .map(|s| s.trust)
                .unwrap_or_default();
            let turning_on = (p.trust.auto_advance && !current.auto_advance)
                || (p.trust.auto_submit && !current.auto_submit);
            let watched = watched_sites(&store).contains(&(p.portal, tenant.clone()));
            let shared = store
                .session(p.portal, &tenant)
                .map_err(store_err)?
                .is_some_and(|s| s.shared_endpoint);
            // A shared endpoint keeps its own reason (it can never continue by itself).
            if turning_on && !watched && !(shared && p.trust.auto_advance) {
                return Err(ProtoError::conflict(NOT_WATCHED));
            }
            store.set_trust(p.portal, &tenant, p.trust).map(|mut s| {
                s.watched_run = watched;
                s
            })
        };
        match r {
            Ok(s) => {
                tracing::info!(
                    portal = %p.portal,
                    auto_advance = s.trust.auto_advance,
                    auto_submit = s.trust.auto_submit,
                    "company-site trust changed"
                );
                publish_sessions(ctx);
                Ok(s)
            }
            Err(nv_store::StoreError::Conflict(_)) => Err(ProtoError::conflict(
                "This company site saves each step and submits through the same address, so \
                 Nostavio cannot tell a step from the submission there. It can never continue by \
                 itself; you press Continue on each step.",
            )),
            Err(e) => Err(store_err(e)),
        }
    }
}

/// Why a switch cannot be turned on yet (`sessions.set_trust`).
pub const NOT_WATCHED: &str = "Watch one run on this company site first. After one confirmed \
     application there, it may continue or submit by itself.";

/// The company sites (`portal`, `tenant`) with at least one application submitted with the
/// site's confirmation captured.
pub fn watched_sites(store: &nv_store::Store) -> HashSet<(Portal, String)> {
    match store.confirmed_submissions() {
        Ok(apps) => apps
            .iter()
            .filter(|a| a.status == AppStatus::Submitted && a.proof.is_some())
            .filter_map(|a| {
                crate::run::wizard::tenant_of_app(a).map(|t| (a.posting.portal, t.to_lowercase()))
            })
            .collect(),
        Err(e) => {
            tracing::warn!("reading confirmed submissions: {e}");
            HashSet::new()
        }
    }
}

/// The rows with `watched_run` set from `watched`.
fn with_watched(
    mut rows: Vec<PortalSession>,
    watched: &HashSet<(Portal, String)>,
) -> Vec<PortalSession> {
    for s in &mut rows {
        s.watched_run = watched.contains(&(s.portal, s.tenant.to_lowercase()));
    }
    rows
}

/// Publish `sessions.updated` with every row.
pub fn publish_sessions(ctx: &Arc<HostCtx>) {
    let all = ctx.store().and_then(|s| {
        let rows = s.sessions().map_err(store_err)?;
        Ok(with_watched(rows, &watched_sites(&s)))
    });
    match all {
        Ok(all) => publish(ctx, Event::SessionsUpdated(all)),
        Err(e) => tracing::warn!("sessions for sessions.updated: {}", e.message),
    }
}

fn key(portal: Portal, tenant: &str) -> String {
    format!("{portal}:{tenant}")
}

/// The stored row, or a fresh `Unknown` one.
fn row(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) -> PortalSession {
    ctx.store()
        .ok()
        .and_then(|s| s.session(portal, tenant).ok().flatten())
        .unwrap_or_else(|| PortalSession {
            portal,
            tenant: tenant.to_string(),
            state: SessionState::Unknown,
            ..PortalSession::default()
        })
}

/// What the app may do by itself on this company site: the user's switches, with
/// `auto_advance` off on a site flagged `shared_endpoint` whatever is stored, and both off on a
/// site that has had no watched run (a switch stored before that rule changes nothing).
pub fn trust_for(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) -> TenantTrust {
    let s = row(ctx, portal, tenant);
    if !s.trust.auto_advance && !s.trust.auto_submit {
        return TenantTrust::default();
    }
    let watched = ctx
        .store()
        .map(|st| watched_sites(&st).contains(&(portal, tenant.to_lowercase())))
        .unwrap_or(false);
    TenantTrust {
        auto_advance: watched && s.trust.auto_advance && !s.shared_endpoint,
        auto_submit: watched && s.trust.auto_submit,
    }
}

/// The stored session state of a company site.
pub fn state_of(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) -> SessionState {
    row(ctx, portal, tenant).state
}

/// What a step read says about the session. `Unknown` never overwrites a known state (it only
/// refreshes `last_checked`). A change is stored and published at once; a new `SignedIn` moves
/// the company site's queued applications to the front.
pub fn observe(
    ctx: &Arc<HostCtx>,
    portal: Portal,
    tenant: &str,
    state: SessionState,
    company: &str,
) {
    if tenant.trim().is_empty() {
        return;
    }
    let now = ctx.now();
    let mut s = row(ctx, portal, tenant);
    let next = if state == SessionState::Unknown {
        s.state
    } else {
        state
    };
    let changed = next != s.state;
    let k = key(portal, tenant);
    let due = ctx
        .services
        .sessions
        .written
        .lock()
        .ok()
        .and_then(|w| w.get(&k).copied())
        .is_none_or(|t| now.secs_since(t) >= CHECK_WRITE_SECS);
    if !changed && !due && !(s.company.is_empty() && !company.is_empty()) {
        return;
    }
    let was = s.state;
    s.state = next;
    s.last_checked = Some(now);
    if next == SessionState::SignedIn && (changed || s.last_signed_in.is_none()) {
        s.last_signed_in = Some(now);
    }
    if s.company.is_empty() && !company.trim().is_empty() {
        s.company = company.trim().to_string();
    }
    let stored = ctx.store().map(|st| st.upsert_session(&s));
    if !matches!(stored, Ok(Ok(()))) {
        tracing::warn!(portal = %portal, "storing a company-site session failed");
        return;
    }
    if let Ok(mut w) = ctx.services.sessions.written.lock() {
        w.insert(k, now);
    }
    if changed {
        tracing::info!(portal = %portal, from = ?was, to = ?next, "company-site session");
        publish_sessions(ctx);
        if next == SessionState::SignedIn {
            to_front(ctx, portal, tenant);
        }
    }
}

/// The session is no longer accepted (a same-site 401 or 403, or a step busy past 8 seconds).
pub fn mark_stale(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) {
    if state_of(ctx, portal, tenant) != SessionState::Stale {
        observe(ctx, portal, tenant, SessionState::Stale, "");
    }
}

/// The site saved steps and submitted through one path shape with nothing to tell them apart:
/// flag it `shared_endpoint` and switch `auto_advance` off for good.
pub fn flag_shared_endpoint(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) {
    let mut s = row(ctx, portal, tenant);
    if s.shared_endpoint && !s.trust.auto_advance {
        return;
    }
    s.shared_endpoint = true;
    s.trust.auto_advance = false;
    if let Ok(store) = ctx.store()
        && let Err(e) = store.upsert_session(&s)
    {
        tracing::warn!("flagging a shared endpoint: {e}");
        return;
    }
    tracing::warn!(
        portal = %portal,
        "company site saves steps and submits through one endpoint: flagged, never automatic"
    );
    publish_sessions(ctx);
}

/// Queued applications on this company site go to the front of the queue (oldest first).
fn to_front(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) {
    let Ok(store) = ctx.store() else { return };
    let ids = store.queued_ids().unwrap_or_default();
    let mine: Vec<String> = ids
        .into_iter()
        .filter(|id| {
            store.application(id).ok().flatten().is_some_and(|a| {
                a.posting.portal == portal
                    && crate::run::wizard::tenant_of_app(&a).as_deref() == Some(tenant)
            })
        })
        .collect();
    for (i, id) in mine.iter().enumerate() {
        let pos = u32::try_from(i).unwrap_or(u32::MAX);
        if let Err(e) = store.set_queue_position(id, pos) {
            tracing::debug!(app = %id, "moving to the front: {e}");
        }
    }
    drop(store);
    if !mine.is_empty() {
        ctx.services.queue.poke();
    }
}

/// `TakeoverEnded` with an open `SignIn` or `StepHelp` need: read the page the user left and
/// clear the need when it is done (signed in; on another step). The state machine then re-emits
/// `FillForm`.
pub async fn after_takeover(ctx: &Arc<HostCtx>, app_id: &str) {
    let rl = &ctx.services.runloop;
    let Ok(app) = rl.load(ctx, app_id) else {
        return;
    };
    if app.status != AppStatus::NeedsYou || app.taken_over {
        return;
    }
    let Some(need) = app
        .needs
        .iter()
        .find(|n| matches!(n.kind, NeedKind::SignIn | NeedKind::StepHelp))
        .cloned()
    else {
        return;
    };
    let Some(tab) = rl.tab_for(app_id) else {
        return;
    };
    let Some(tenant) = crate::run::wizard::tenant_of_app(&app) else {
        return;
    };
    let p = profile(app.posting.portal);
    let Ok(o) = ctx.deps.browser.read_step(&tab).await else {
        return;
    };
    let state = wizard::session_state(p, &o);
    observe(ctx, app.posting.portal, &tenant, state, &app.company);
    let done = match need.kind {
        NeedKind::SignIn => {
            state == SessionState::SignedIn && wizard::classify_step(p, &o) != StepKind::AccountGate
        }
        // Step help: the user had the step; the driver reads it again whatever it shows (a
        // step left with an error is filled again and handed back).
        _ => true,
    };
    if !done {
        return;
    }
    let value = if need.kind == NeedKind::SignIn {
        "signed in"
    } else {
        "done"
    };
    let r = rl
        .apply_id(
            ctx,
            app_id,
            AppEvent::NeedAnswered {
                need_id: need.id.clone(),
                value: value.into(),
                save: false,
            },
        )
        .await;
    match r {
        Ok(_) => {
            rl.log_line(
                ctx,
                app_id,
                "need",
                if need.kind == NeedKind::SignIn {
                    "You signed in; carrying on from the step the tab shows."
                } else {
                    "You finished the step; carrying on from the step the tab shows."
                },
            )
            .await;
        }
        Err(e) => tracing::info!(app = %app_id, "clearing a need after hand back: {}", e.message),
    }
}
