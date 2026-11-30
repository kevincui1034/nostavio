//! The work behind the run loop's effects (`services::runloop` decides nothing; it executes the
//! effects `nv_core::flow::step` returns and feeds the outcomes back).
//!
//! | Module | What |
//! |---|---|
//! | [`tailor`] | `ReadPosting`, `PlanTailor`, `RequestGapFill`, `RenderVersion` |
//! | [`fill`] | `FillForm` |
//! | [`agent`] | Claude Code runs, usage, `RunFillAgent` and the host's MCP tools |
//! | [`submit`] | `WriteSubmitIntent`, `AllowSubmit`, the confirmation watch, proofs |
//! | [`confirm`] | the confirmation signal and the proof fingerprint (pure) |
//! | [`pacing`] | pacing and site backoff (pure) |
//! | [`site`] | round 8: the tab's site pin: the off-site need, waiting for the tab to come back |
//! | [`chrome`] | the lazily started Chrome |
//! | [`claude`] | the lazily discovered Claude Code |
//! | [`util`] | ids, kv JSON, publishing |
//! | [`wizard`] | round 3: the wizard driver for multi-step, account-gated portals |

pub mod agent;
pub mod chrome;
pub mod claude;
pub mod confirm;
pub mod fill;
pub mod pacing;
pub mod site;
pub mod submit;
pub mod tailor;
pub mod util;
pub mod wizard;

use std::sync::Arc;

use nv_core::Application;

use crate::ctx::HostCtx;
use crate::run::pacing::{BACKOFF_KEY, BackoffMap};
use crate::run::util::{kv_json, kv_put, site_of};

/// A site failed (read, fill or browser error): back off from it for a while.
pub fn note_failure(ctx: &Arc<HostCtx>, app: &Application) {
    let Ok(store) = ctx.store() else { return };
    let site = site_of(app);
    let mut map: BackoffMap = kv_json(&store, BACKOFF_KEY);
    let next = pacing::after_failure(map.get(&site), ctx.now());
    tracing::info!(site = %site, failures = next.failures, until = %next.until, "site backoff");
    map.insert(site, next);
    let _ = kv_put(&store, BACKOFF_KEY, &map);
}

/// A site worked (a confirmed submission): clear its backoff.
pub fn note_success(ctx: &Arc<HostCtx>, app: &Application) {
    let Ok(store) = ctx.store() else { return };
    let mut map: BackoffMap = kv_json(&store, BACKOFF_KEY);
    if map.remove(&site_of(app)).is_some() {
        let _ = kv_put(&store, BACKOFF_KEY, &map);
    }
}
