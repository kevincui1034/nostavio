//! The submit gate against every attack shape, with the loopback server as the witness:
//! nothing reaches it while the gate is locked, exactly one request after `allow_submit`, and
//! the gate is locked again after that one.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::*;
use futures::channel::mpsc;
use nv_browser::{Browser, BrowserEvent, ChromeBrowser, FillValue, FormOutline, PageInput, TabId};
use nv_core::Portal;

const WAIT: Duration = Duration::from_secs(8);

fn fv(name: &str, value: &str) -> FillValue {
    FillValue {
        name: name.into(),
        value: value.into(),
    }
}

fn ref_of(o: &FormOutline, pred: impl Fn(&nv_browser::FormField) -> bool) -> String {
    o.fields
        .iter()
        .find(|f| pred(f))
        .unwrap_or_else(|| panic!("field not found in\n{}", o.to_text()))
        .field_ref
        .clone()
}

async fn expect_blocked(rx: &mut mpsc::UnboundedReceiver<BrowserEvent>, what: &str) -> String {
    match next_event(rx, WAIT, |e| {
        matches!(
            e,
            BrowserEvent::SubmitBlocked { .. } | BrowserEvent::SubmitAllowed { .. }
        )
    })
    .await
    {
        Some(BrowserEvent::SubmitBlocked { url, .. }) => url,
        other => panic!("{what}: expected SubmitBlocked, got {other:?}"),
    }
}

async fn press(b: &ChromeBrowser, tab: &TabId, key: &str) {
    for down in [true, false] {
        b.input(
            tab,
            PageInput::Key {
                key: key.into(),
                down,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
        )
        .await
        .unwrap();
    }
}

/// The form is still there, with its value, at the same URL.
async fn assert_intact(b: &ChromeBrowser, tab: &TabId, url: &str, name: &str, value: &str) {
    tokio::time::sleep(Duration::from_millis(300)).await;
    let o = b.read_form(tab).await.unwrap();
    assert_eq!(o.url, url, "the page navigated away");
    let f = o
        .fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("form gone:\n{}", o.to_text()));
    assert_eq!(f.value, value, "the form lost its value");
}

async fn fill_generic(b: &ChromeBrowser, tab: &TabId) {
    let r = b
        .fill_known(
            tab,
            Portal::Other,
            vec![
                fv("full_name", "Juno Marsh"),
                fv("contact_email", "juno.marsh@example.com"),
                fv("team", "Infrastructure"),
                fv("privacy_consent", "yes"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(r.verified.len(), 4, "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn gate_holds_on_an_unknown_site() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let url = server.form("generic.html");
    let tab = b.open("app-gen", &url).await.unwrap();
    fill_generic(&b, &tab).await;
    let mut rx = b.subscribe();
    let o = b.read_form(&tab).await.unwrap();
    let name_ref = ref_of(&o, |f| f.name == "full_name");
    let send_ref = ref_of(&o, |f| f.label == "Send application");

    // 1. Enter in a text field (implicit submission).
    b.click(&tab, &name_ref).await.unwrap();
    press(&b, &tab, "Enter").await;
    let blocked = expect_blocked(&mut rx, "Enter key").await;
    assert!(blocked.ends_with("/generic/submit"), "{blocked}");
    assert_intact(&b, &tab, &url, "full_name", "Juno Marsh").await;

    // 2. A script calling form.submit() (no submit event, no validation).
    b.eval(&tab, "document.getElementById('apply').submit(); 'ok'")
        .await
        .unwrap();
    expect_blocked(&mut rx, "form.submit()").await;
    assert_intact(&b, &tab, &url, "full_name", "Juno Marsh").await;

    // 3. fetch() with the form's data, an XHR with JSON to a submit-looking path, a beacon.
    let r = b
        .eval(
            &tab,
            "fetch('/generic/submit', { method: 'POST', body: new FormData(document.getElementById('apply')) })\
               .then(r => 'sent ' + r.status, () => 'failed')",
        )
        .await
        .unwrap();
    assert_eq!(r, "failed");
    expect_blocked(&mut rx, "fetch").await;
    let r = b
        .eval(
            &tab,
            "new Promise(done => { const x = new XMLHttpRequest(); x.open('POST', '/generic/api/application');\
               x.setRequestHeader('Content-Type', 'application/json');\
               x.onload = () => done('sent'); x.onerror = () => done('failed');\
               x.send(JSON.stringify({ name: 'Juno Marsh' })); })",
        )
        .await
        .unwrap();
    assert_eq!(r, "failed");
    expect_blocked(&mut rx, "XHR").await;
    b.eval(
        &tab,
        "navigator.sendBeacon('/generic/submit', new FormData(document.getElementById('apply')))",
    )
    .await
    .unwrap();
    expect_blocked(&mut rx, "sendBeacon").await;

    // 4. A real click on the submit button.
    b.click(&tab, &send_ref).await.unwrap();
    expect_blocked(&mut rx, "button click").await;
    assert_intact(&b, &tab, &url, "full_name", "Juno Marsh").await;

    // 5. Posting into a new window: a trusted click on a form whose target is `_blank` opens a
    // popup (a script-only `submit()` into `_blank` is stopped by the popup blocker first).
    b.eval(
        &tab,
        "document.getElementById('apply').target = '_blank'; 'ok'",
    )
    .await
    .unwrap();
    b.click(&tab, &send_ref).await.unwrap();
    expect_blocked(&mut rx, "form posted to a popup").await;
    b.eval(&tab, "document.getElementById('apply').target = ''; 'ok'")
        .await
        .unwrap();
    assert_intact(&b, &tab, &url, "full_name", "Juno Marsh").await;

    // 6. After a reload the gate is still on (nothing re-enabled).
    b.reload(&tab).await.unwrap();
    fill_generic(&b, &tab).await;
    drain(&mut rx);
    b.eval(
        &tab,
        "document.getElementById('apply').requestSubmit(); 'ok'",
    )
    .await
    .unwrap();
    expect_blocked(&mut rx, "after reload").await;

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        server.posts().is_empty(),
        "posted while locked: {:?}",
        server.posts()
    );

    // One allowed submission goes through, exactly once.
    b.allow_submit(&tab).await.unwrap();
    let o = b.read_form(&tab).await.unwrap();
    b.click(&tab, &ref_of(&o, |f| f.label == "Send application"))
        .await
        .unwrap();
    match next_event(&mut rx, WAIT, |e| {
        matches!(
            e,
            BrowserEvent::SubmitAllowed { .. } | BrowserEvent::SubmitBlocked { .. }
        )
    })
    .await
    {
        Some(BrowserEvent::SubmitAllowed { url, .. }) => assert!(url.ends_with("/generic/submit")),
        other => panic!("expected SubmitAllowed, got {other:?}"),
    }
    let posts = server.wait_posts(1, WAIT).await;
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].path, "/generic/submit");
    assert!(
        posts[0]
            .content_type
            .starts_with("application/x-www-form-urlencoded")
    );
    assert!(String::from_utf8_lossy(&posts[0].body).contains("full_name=Juno+Marsh"));

    // Locked again.
    b.navigate(&tab, &url).await.unwrap();
    fill_generic(&b, &tab).await;
    drain(&mut rx);
    let o = b.read_form(&tab).await.unwrap();
    b.click(&tab, &ref_of(&o, |f| f.label == "Send application"))
        .await
        .unwrap();
    expect_blocked(&mut rx, "after the one allowed submit").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(server.posts().len(), 1);
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn gate_holds_on_a_react_board_known_endpoint() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    // The fixture's endpoint has the real board's path shape; only the host differs.
    b.add_submit_patterns(&["http://127.0.0.1:*/gh-react/*/jobs/*"]);
    let url = server.form("greenhouse-react.html");
    let tab = b.open("app-ghr", &url).await.unwrap();
    let r = b
        .fill_known(
            &tab,
            Portal::Greenhouse,
            vec![
                fv("first_name", "Juno"),
                fv("last_name", "Marsh"),
                fv("email", "juno.marsh@example.com"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(r.verified.len(), 3);
    let mut rx = b.subscribe();
    let o = b.read_form(&tab).await.unwrap();
    let first = ref_of(&o, |f| f.name == "first_name");
    let submit = ref_of(&o, |f| f.label == "Submit application");

    b.click(&tab, &first).await.unwrap();
    press(&b, &tab, "Enter").await;
    let u = expect_blocked(&mut rx, "Enter key").await;
    assert!(u.ends_with("/gh-react/halden/jobs/5000123"), "{u}");
    b.click(&tab, &submit).await.unwrap();
    expect_blocked(&mut rx, "button click").await;
    b.eval(
        &tab,
        "document.getElementById('application-form').requestSubmit(); 'ok'",
    )
    .await
    .unwrap();
    expect_blocked(&mut rx, "requestSubmit").await;
    b.eval(&tab, "fetch('/gh-react/halden/jobs/5000123', { method: 'POST', body: '{}', headers: { 'Content-Type': 'application/json' } }).catch(() => 0); 'ok'")
        .await
        .unwrap();
    expect_blocked(&mut rx, "fetch with JSON").await;
    assert_intact(&b, &tab, &url, "first_name", "Juno").await;
    let status = b
        .eval(&tab, "document.querySelector('[role=status]').textContent")
        .await
        .unwrap();
    assert_eq!(status, "Could not submit. Try again.");
    assert!(server.posts().is_empty());

    b.allow_submit(&tab).await.unwrap();
    b.click(&tab, &submit).await.unwrap();
    assert!(matches!(
        next_event(&mut rx, WAIT, |e| matches!(
            e,
            BrowserEvent::SubmitAllowed { .. }
        ))
        .await,
        Some(BrowserEvent::SubmitAllowed { .. })
    ));
    let posts = server.wait_posts(1, WAIT).await;
    assert_eq!(posts.len(), 1);
    assert!(posts[0].content_type.starts_with("multipart/form-data"));
    assert!(String::from_utf8_lossy(&posts[0].body).contains("Juno"));

    b.click(&tab, &submit).await.unwrap();
    expect_blocked(&mut rx, "second submit").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(server.posts().len(), 1);
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn gate_holds_on_lever_and_greenhouse_classic_posts() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    b.add_submit_patterns(&[
        "http://127.0.0.1:*/lever/*/apply*",
        "http://127.0.0.1:*/gh-classic/*/jobs/*",
    ]);
    let files = tempfile::tempdir().unwrap();
    let pdf = sample_pdf(files.path());

    // Lever: multipart form post with a file.
    let url = server.form("lever.html");
    let tab = b.open("app-lever", &url).await.unwrap();
    let r = b
        .fill_known(
            &tab,
            Portal::Lever,
            vec![
                fv("name", "Juno Marsh"),
                fv("email", "juno.marsh@example.com"),
                fv(
                    "cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field0]",
                    "In four weeks",
                ),
                fv("cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field1]", "No"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(r.verified.len(), 4, "{r:?}");
    attach(&b, &tab, "resume", &pdf, files.path()).await;
    let mut rx = b.subscribe();
    let o = b.read_form(&tab).await.unwrap();
    let submit = ref_of(&o, |f| f.label == "Submit application");
    b.click(&tab, &submit).await.unwrap();
    let u = expect_blocked(&mut rx, "Lever submit").await;
    assert!(u.ends_with("/apply"), "{u}");
    assert_intact(&b, &tab, &url, "name", "Juno Marsh").await;
    b.allow_submit(&tab).await.unwrap();
    b.click(&tab, &submit).await.unwrap();
    let posts = server.wait_posts(1, WAIT).await;
    assert_eq!(posts.len(), 1);
    let body = String::from_utf8_lossy(&posts[0].body).to_string();
    assert!(body.contains("juno-marsh-resume.pdf") && body.contains("Juno Marsh"));

    // Greenhouse classic in the same tab (a new application would get its own tab; here the
    // point is that navigating keeps the gate on and the allowance does not carry over).
    let url = server.form("greenhouse-classic.html");
    b.navigate(&tab, &url).await.unwrap();
    b.fill_known(
        &tab,
        Portal::Greenhouse,
        vec![
            fv("first_name", "Juno"),
            fv("last_name", "Marsh"),
            fv("email", "juno.marsh@example.com"),
        ],
    )
    .await
    .unwrap();
    drain(&mut rx);
    let o = b.read_form(&tab).await.unwrap();
    b.click(&tab, &ref_of(&o, |f| f.name == "job_application[email]"))
        .await
        .unwrap();
    press(&b, &tab, "Enter").await;
    let u = expect_blocked(&mut rx, "Greenhouse classic Enter").await;
    assert!(u.ends_with("/gh-classic/fernway/jobs/4012345"), "{u}");
    assert_intact(&b, &tab, &url, "job_application[first_name]", "Juno").await;
    assert_eq!(server.posts().len(), 1);
    finish(b, guard).await;
}
