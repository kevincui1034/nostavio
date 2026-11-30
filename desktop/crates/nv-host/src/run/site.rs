//! Round 8 (B3): the application's tab stays on the posting's site.
//!
//! When an application's tab is opened (`RunLoop::ensure_tab`) the host records its pin
//! ([`pin_for`]: the apply link's site, the posting page's, and the portal family's own hosts,
//! `nv_core::portal::SitePin`). The browser then checks the tab's top-level URL, as DevTools
//! reports it, before every read, fill, press and upload, and refuses off it
//! (`BrowserError::OffSite`): nothing is typed or read there.
//!
//! What the host does with that refusal is here, the same everywhere:
//!
//! - the fill pass and the wizard driver end their pass with one plain need
//!   ([`moved_need`]: `The form moved to <host>. Take over to check it, or stop.`) and a watcher
//!   ([`watch_back`]) that answers it as soon as the tab is back on the site, so the pass runs
//!   again by itself;
//! - the agent's tools and the submit wait in place ([`wait_on_site`]): the same need, cleared
//!   when the tab is back, and the call goes on there.
//!
//! A sign-in that leaves the site (an identity provider) is covered by the same rule: the user
//! signs in there in the takeover view; Nostavio does nothing on that page.
//!
//! Owner: nv-host (run).

use std::sync::Arc;
use std::time::Duration;

use nv_browser::{BrowserError, SitePin, TabId};
use nv_core::{AppEvent, Application, Need, NeedKind};
use tokio::sync::watch;

use crate::ctx::HostCtx;
use crate::run::util::new_id;

/// How often a waiting application looks at its tab again.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How long a watcher waits for its need to be recorded before it gives up.
const RECORDED_WITHIN: Duration = Duration::from_secs(60);

/// The need's prompt for a tab off its site.
pub fn moved_prompt(host: &str, insecure: bool) -> String {
    if insecure {
        format!(
            "The form moved to a page on {host} that is not encrypted. Take over to check it, or stop."
        )
    } else {
        format!("The form moved to {host}. Take over to check it, or stop.")
    }
}

/// The sites an application's tab may show: its apply link's and its posting page's (each by
/// `SitePin::for_apply`), with the portal family's own hosts.
pub fn pin_for(app: &Application, apply_url: &str) -> SitePin {
    let portal = app.posting.portal;
    let mut pin = SitePin::for_apply(apply_url, portal);
    let page = SitePin::for_apply(&app.url, portal);
    for s in page.sites {
        if !pin.sites.contains(&s) {
            pin.sites.push(s);
        }
    }
    for h in page.hosts {
        if !pin.hosts.contains(&h) {
            pin.hosts.push(h);
        }
    }
    pin
}

/// `Some((host, insecure))` when `e` is the browser's off-site refusal.
pub fn off_site(e: &BrowserError) -> Option<(String, bool)> {
    match e {
        BrowserError::OffSite { host, insecure } => Some((host.clone(), *insecure)),
        _ => None,
    }
}

fn need_for(ctx: &Arc<HostCtx>, host: &str, insecure: bool) -> Need {
    Need {
        id: new_id("need"),
        kind: NeedKind::StepHelp,
        prompt: moved_prompt(host, insecure),
        field_label: None,
        options: Vec::new(),
        created: ctx.now(),
        version_id: None,
        required: false,
        suggestion: None,
        remember: None,
    }
}

/// The fill pass's (and the wizard driver's) answer to a tab off its site: the need, and a
/// watcher that answers it once the tab is back (the pass then runs again by itself).
pub fn moved_need(ctx: &Arc<HostCtx>, app_id: &str, host: &str, insecure: bool) -> AppEvent {
    let need = need_for(ctx, host, insecure);
    tracing::info!(app = %app_id, host, "the tab left the application's site; waiting");
    let c = ctx.clone();
    let (app, id) = (app_id.to_string(), need.id.clone());
    let h = tokio::spawn(async move { watch_back(&c, &app, &id).await });
    ctx.services.runloop.track(h);
    AppEvent::NeedRaised { need }
}

/// [`moved_need`] for a browser error, when it is the off-site refusal.
pub fn moved(ctx: &Arc<HostCtx>, app_id: &str, e: &BrowserError) -> Option<AppEvent> {
    off_site(e).map(|(host, insecure)| moved_need(ctx, app_id, &host, insecure))
}

/// Answer the off-site need `need_id` once the application's tab is back on its site. Ends when
/// the need is answered by someone else, the application's tab is released, or the need was
/// never recorded.
pub async fn watch_back(ctx: &Arc<HostCtx>, app_id: &str, need_id: &str) {
    let rl = &ctx.services.runloop;
    let cancel = rl.cancel_token(app_id);
    let start = tokio::time::Instant::now();
    let mut seen = false;
    loop {
        tokio::time::sleep(LOOK_EVERY).await;
        if *cancel.borrow() {
            return;
        }
        let Ok(app) = rl.load(ctx, app_id) else {
            return;
        };
        if !app.needs.iter().any(|n| n.id == need_id) {
            if seen || start.elapsed() > RECORDED_WITHIN {
                return;
            }
            continue;
        }
        seen = true;
        let Some(tab) = rl.tab_for(app_id) else {
            return;
        };
        if ctx.deps.browser.site_check(&tab).await.is_ok() {
            back(ctx, app_id, need_id).await;
            return;
        }
    }
}

/// The tab is back: the need is answered and the log says so.
async fn back(ctx: &Arc<HostCtx>, app_id: &str, need_id: &str) {
    let rl = &ctx.services.runloop;
    rl.log_line(
        ctx,
        app_id,
        "fill",
        "The form is back on the posting's site; going on.",
    )
    .await;
    if let Err(e) = rl
        .apply_id(
            ctx,
            app_id,
            AppEvent::NeedAnswered {
                need_id: need_id.to_string(),
                value: "back on the site".into(),
                save: false,
            },
        )
        .await
    {
        tracing::debug!(app = %app_id, "answering the off-site need: {}", e.message);
    }
}

/// The application was stopped while it waited for its tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped;

/// Wait in place until the tab is on the application's site (the agent's tools, the submit):
/// at once when it is; otherwise one need, and the wait goes on until the tab is back (the need
/// is then answered) or the application is stopped. Any other browser error is left to the call
/// that follows.
pub async fn wait_on_site(
    ctx: &Arc<HostCtx>,
    app_id: &str,
    tab: &TabId,
    cancel: watch::Receiver<bool>,
) -> Result<(), Stopped> {
    let b = &ctx.deps.browser;
    let (host, insecure) = match b.site_check(tab).await {
        Ok(()) => return Ok(()),
        Err(e) => match off_site(&e) {
            Some(x) => x,
            None => return Ok(()),
        },
    };
    let rl = &ctx.services.runloop;
    let need = need_for(ctx, &host, insecure);
    tracing::info!(app = %app_id, host = %host, "the tab left the application's site; waiting");
    let id = need.id.clone();
    if let Err(e) = rl
        .apply_id(ctx, app_id, AppEvent::NeedRaised { need })
        .await
    {
        tracing::debug!(app = %app_id, "raising the off-site need: {}", e.message);
    }
    loop {
        if *cancel.borrow() {
            return Err(Stopped);
        }
        tokio::time::sleep(LOOK_EVERY).await;
        if *cancel.borrow() {
            return Err(Stopped);
        }
        match b.site_check(tab).await {
            Ok(()) => break,
            Err(e) if off_site(&e).is_some() => continue,
            // The tab is gone or the browser with it: the call that follows says so.
            Err(_) => return Ok(()),
        }
    }
    let open = rl
        .load(ctx, app_id)
        .is_ok_and(|a| a.needs.iter().any(|n| n.id == id));
    if open {
        back(ctx, app_id, &id).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_need_says_where_the_form_went() {
        assert_eq!(
            moved_prompt("login.idp.example", false),
            "The form moved to login.idp.example. Take over to check it, or stop."
        );
        assert!(moved_prompt("a.example", true).contains("not encrypted"));
    }

    #[test]
    fn the_pin_holds_the_apply_link_and_the_posting_page() {
        let app = Application {
            url: "https://careers.halden.example/jobs/12".into(),
            posting: nv_core::PostingKey::new(nv_core::Portal::Greenhouse, "halden", "12"),
            ..Application::default()
        };
        let pin = pin_for(
            &app,
            "https://boards.greenhouse.io/embed/job_app?for=halden&token=12",
        );
        assert!(pin.allows("https://apply.halden.example/form"));
        assert!(pin.allows("https://boards.greenhouse.io/halden/jobs/12"));
        assert!(pin.allows("https://job-boards.greenhouse.io/halden/jobs/12"));
        assert!(!pin.allows("https://login.idp.example/authorize"));
        assert!(!pin.allows("http://careers.halden.example/jobs/12"));
    }
}
