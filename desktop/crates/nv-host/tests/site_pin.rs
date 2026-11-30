//! The application's tab is pinned to the posting's site: a replica page that sends the tab to
//! another site in the middle of the fill pass, and in the middle of the agent's run. Off the
//! site nothing is typed or read; the application waits with a plain need and goes on once the
//! tab is back. Real headless Chrome on temp profiles, loopback pages only: "another site" is
//! the same loopback server under the name `localhost`. The agent is a scripted stand-in that
//! speaks MCP like Claude Code; the real `claude` never runs. Skips when Chrome is not installed.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_support::*;
use nv_core::{AppStatus, NeedKind};
use nv_host::BrowserChoice;
use nv_proto::*;
use serde_json::json;

/// The page every "away" visit lands on: same field names, and every keystroke reported to the
/// server (the witness that nothing was typed there).
const AWAY: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>AWAY-MARKER</title></head>
<body><h1>AWAY-MARKER</h1>
<form action="/away/submit" method="post">
  <label for="fn">Full name</label><input id="fn" name="full_name">
  <label for="em">Email address</label><input id="em" name="contact_email">
  <label for="sq">Your bank PIN</label><input id="sq" name="pin">
</form>
<script>
  document.addEventListener('input', (e) => { fetch('/typed', { method: 'POST', body: e.target.name }); });
  document.addEventListener('change', (e) => { fetch('/typed', { method: 'POST', body: e.target.name }); });
</script>
</body></html>"#;

/// A generic form (an Ashby board: no known filler) whose first field, once focused, sends the
/// tab to another site (once per browsing session).
fn moving_form(away: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Careers - Data Engineer</title></head>
<body>
<h1>Data Engineer</h1>
<form id="apply" action="/generic/submit" method="post">
  <div class="row"><label for="fn">Full name</label><input id="fn" type="text" name="full_name" required></div>
  <div class="row"><label for="em">Email address</label><input id="em" type="email" name="contact_email" required></div>
  <button type="submit">Send application</button>
</form>
<script>
  document.getElementById('fn').addEventListener('focus', () => {{
    if (!sessionStorage.getItem('moved')) {{ sessionStorage.setItem('moved', '1'); location.href = {away:?}; }}
  }});
</script>
</body></html>"#
    )
}

fn typed(server: &FormServer) -> Vec<String> {
    server
        .posts()
        .into_iter()
        .filter(|p| p.path == "/typed")
        .map(|p| String::from_utf8_lossy(&p.body).into_owned())
        .collect()
}

fn moved_need(a: &nv_core::Application) -> Option<nv_core::Need> {
    a.needs
        .iter()
        .find(|n| n.kind == NeedKind::StepHelp && n.prompt.starts_with("The form moved to"))
        .cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redirect_mid_fill_types_nothing_on_the_other_site() {
    if !chrome_available() {
        return;
    }
    let _slot = CHROME_SLOTS.acquire().await.unwrap();
    let server = FormServer::start().await;
    let away = server
        .add_page("away.html", AWAY)
        .replace("127.0.0.1", "localhost");
    let page = server.add_page("moving.html", &moving_form(&away));
    let profile = ProfileGuard::new();
    let dir = temp();
    seed(dir.path(), &test_settings());
    let posting = demo_posting("loomstack", &page, Vec::new());
    let agent = ScriptedAgent::new(|_| {
        Box::pin(async { result(Some(json!({"filled": [], "asked": []})), tokens(10)) })
    });
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Chrome {
                headless: true,
                profile_dir: Some(profile.path()),
            },
            Arc::new(nv_feed::FakeFeed::new(vec![posting.clone()])),
            agent,
        ),
    )
    .await;
    let id = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![posting.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    let a = t
        .wait_app(&id, "version approval", |a| {
            a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    t.client
        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
            application_id: id.clone(),
            version_id: a.version_id.unwrap(),
        })
        .await
        .unwrap();
    // The first field's focus sends the tab away: the run waits, with one plain need.
    let a = t
        .wait_app(&id, "the off-site need", |a| moved_need(a).is_some())
        .await;
    let n = moved_need(&a).unwrap();
    assert_eq!(
        n.prompt,
        "The form moved to localhost. Take over to check it, or stop."
    );
    assert_eq!(a.status, AppStatus::NeedsYou);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        typed(&server).is_empty(),
        "typed off-site: {:?}",
        typed(&server)
    );

    // Back on the posting's own page: the need clears by itself and the fill goes on there.
    let tab = t.host.ctx.services.runloop.tab_for(&id).unwrap();
    t.host.ctx.deps.browser.open(&id, &page).await.unwrap();
    let a = t
        .wait_app(&id, "the fill going on", |a| {
            moved_need(a).is_none()
                && (a.status == AppStatus::ReadyToSubmit
                    || a.needs.iter().any(|n| n.kind != NeedKind::StepHelp))
        })
        .await;
    assert!(moved_need(&a).is_none());
    let o = t.host.ctx.deps.browser.read_form(&tab).await.unwrap();
    assert!(
        o.fields
            .iter()
            .any(|f| f.name == "full_name" && !f.value.is_empty()),
        "{}",
        o.to_text()
    );
    assert!(
        typed(&server).is_empty(),
        "typed off-site: {:?}",
        typed(&server)
    );
    assert!(server.posts().iter().all(|p| p.path != "/away/submit"));
    t.shutdown().await;
    assert!(profile.processes().is_empty());
}

/// A generic form whose team select, once changed, sends the tab to another site (once).
fn moving_select(away: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Careers - Data Engineer</title></head>
<body>
<h1>Data Engineer</h1>
<form id="apply" action="/generic/submit" method="post">
  <div class="row"><input type="text" name="full_name" placeholder="Full name" required></div>
  <div class="row"><input type="email" name="contact_email" aria-label="Email address" required><select id="team" name="team" required><option value="">Choose</option><option>Infrastructure</option><option>Data Platform</option><option>Applications</option></select></div>
  <button type="submit">Send application</button>
</form>
<script>
  document.getElementById('team').addEventListener('change', () => {{
    if (!sessionStorage.getItem('moved')) {{ sessionStorage.setItem('moved', '1'); setTimeout(() => {{ location.href = {away:?}; }}, 50); }}
  }});
</script>
</body></html>"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redirect_mid_agent_run_reads_nothing_on_the_other_site() {
    if !chrome_available() {
        return;
    }
    let _slot = CHROME_SLOTS.acquire().await.unwrap();
    let server = FormServer::start().await;
    let away = server
        .add_page("away.html", AWAY)
        .replace("127.0.0.1", "localhost");
    let page = server.add_page("moving.html", &moving_select(&away));
    let profile = ProfileGuard::new();
    let dir = temp();
    seed(dir.path(), &test_settings());
    let posting = demo_posting("loomstack", &page, Vec::new());

    // The agent sets the team (the page then moves away), then reads the page and tries to
    // type into it.
    let seen: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
    let s2 = seen.clone();
    let agent = ScriptedAgent::new(move |spec| {
        let seen = s2.clone();
        Box::pin(async move {
            let mut mcp = McpClient::connect(spec.mcp.as_ref().unwrap()).await;
            let (_, first) = mcp.call("page_read", json!({})).await;
            let team = first
                .lines()
                .find(|l| l.contains("Select"))
                .and_then(|l| l.strip_prefix('['))
                .and_then(|l| l.split(']').next())
                .unwrap_or_default()
                .to_string();
            let set = mcp
                .call("field_set", json!({"ref": team, "value": "Data Platform"}))
                .await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let after = mcp.call("page_read", json!({})).await;
            let pin = after
                .1
                .lines()
                .find(|l| l.contains("PIN"))
                .and_then(|l| l.strip_prefix('['))
                .and_then(|l| l.split(']').next())
                .unwrap_or("f-none")
                .to_string();
            let typed = mcp
                .call("field_set", json!({"ref": pin, "value": "1234"}))
                .await;
            {
                let mut s = seen.lock().unwrap();
                s.push(set);
                s.push(after);
                s.push(typed);
            }
            result(
                Some(
                    json!({"filled": [{"fieldRef": team, "label": "(no label)", "value": "Data Platform"}], "asked": []}),
                ),
                tokens(100),
            )
        })
    });
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Chrome {
                headless: true,
                profile_dir: Some(profile.path()),
            },
            Arc::new(nv_feed::FakeFeed::new(vec![posting.clone()])),
            agent.clone(),
        ),
    )
    .await;
    let id = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![posting.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    let a = t
        .wait_app(&id, "version approval", |a| {
            a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    t.client
        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
            application_id: id.clone(),
            version_id: a.version_id.unwrap(),
        })
        .await
        .unwrap();
    // Mid-run the page moved: the agent's next read waits, with one plain need.
    let a = t
        .wait_app(&id, "the off-site need", |a| moved_need(a).is_some())
        .await;
    assert_eq!(
        moved_need(&a).unwrap().prompt,
        "The form moved to localhost. Take over to check it, or stop."
    );
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert!(
        seen.lock().unwrap().len() < 2,
        "the agent read on: {:?}",
        seen.lock().unwrap()
    );
    // The tab goes back; the agent's read goes on, on the posting's own page.
    t.host.ctx.deps.browser.open(&id, &page).await.unwrap();
    t.wait_app(&id, "the agent's run over", |a| {
        moved_need(a).is_none() && a.status != AppStatus::Working
    })
    .await;
    let s = seen.lock().unwrap().clone();
    assert_eq!(s.len(), 3, "{s:?}");
    assert!(!s[1].1.contains("AWAY-MARKER"), "read off-site: {:?}", s[1]);
    assert!(!s[1].1.contains("PIN"), "read off-site: {:?}", s[1]);
    assert!(s[2].0, "typed into a field that is not there: {:?}", s[2]);
    assert!(
        typed(&server).is_empty(),
        "typed off-site: {:?}",
        typed(&server)
    );
    t.shutdown().await;
    assert!(profile.processes().is_empty());
}

/// Outside the sandbox an apply link must point at a public address: this PC, its network and
/// link-local addresses are refused before Chrome is started or any page is opened.
#[tokio::test]
async fn an_apply_link_to_this_pc_or_its_network_is_refused_outside_the_sandbox() {
    use nv_browser::Browser;
    use nv_host::run::chrome::{LaunchSpec, LazyChrome};
    let dir = tempfile::tempdir().unwrap();
    // A visible window outside the sandbox (as the real host runs it); no Chrome is ever started
    // (the program named does not exist).
    let chrome = LazyChrome::new(LaunchSpec {
        exe: Some(dir.path().join("no-such-chrome.exe")),
        profile_dir: dir.path().join("profile"),
        headless: false,
        loopback_only: false,
    });
    for url in [
        "http://127.0.0.1:9/apply",
        "http://localhost:9/apply",
        "https://10.1.2.3/apply",
        "https://172.16.0.9/apply",
        "https://192.168.1.20/jobs/1",
        "https://169.254.169.254/latest/meta-data",
        "https://[::1]/apply",
        "https://[fe80::1]/apply",
        "https://100.64.0.7/apply",
    ] {
        let r = chrome.open("app-private", url).await;
        let msg = r.as_ref().err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            msg.contains("private"),
            "{url} was not refused as private: {msg}"
        );
    }
    assert!(!chrome.is_running().await, "Chrome was started");
}
