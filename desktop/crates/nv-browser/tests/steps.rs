//! Round 3 (`nostavio-jobs-portals-build.md` §5.2): `read_step` on a fictional wizard step, the
//! password refusal, the nested picker, and the step gate live, with the loopback server as the
//! witness of what got through. Headless Chrome on temp profiles; nothing real is touched.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::*;
use futures::channel::mpsc;
use nv_browser::{Browser, BrowserError, BrowserEvent, ChromeBrowser, GatePolicy, TabId};
use nv_core::wizard::{RepeaterKind, StepFieldKind, StepOutline};

const WAIT: Duration = Duration::from_secs(8);
const QUIET: Duration = Duration::from_millis(700);

fn field<'a>(o: &'a StepOutline, name: &str) -> &'a nv_core::wizard::StepField {
    o.fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field `{name}` in {o:#?}"))
}

fn control<'a>(o: &'a StepOutline, label: &str) -> &'a nv_core::wizard::StepControl {
    o.controls
        .iter()
        .find(|c| c.label == label)
        .unwrap_or_else(|| panic!("no control `{label}` in {:#?}", o.controls))
}

/// `nvSend(method, url, body, type)` in the page: "sent <status>" or "failed".
async fn send(b: &ChromeBrowser, tab: &TabId, method: &str, path: &str, body: &str) -> String {
    let expr = format!(
        "nvSend({}, {}, {}, 'application/json')",
        serde_json::json!(method),
        serde_json::json!(path),
        serde_json::json!(body)
    );
    b.eval(tab, &expr)
        .await
        .unwrap()
        .as_str()
        .unwrap_or("")
        .to_string()
}

/// The next gate event (passed, blocked, allowed) within `WAIT`.
async fn gate_event(rx: &mut mpsc::UnboundedReceiver<BrowserEvent>) -> Option<BrowserEvent> {
    next_event(rx, WAIT, |e| {
        matches!(
            e,
            BrowserEvent::StepPassed { .. }
                | BrowserEvent::StepBlocked { .. }
                | BrowserEvent::SubmitBlocked { .. }
                | BrowserEvent::SubmitAllowed { .. }
        )
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn read_step_reports_the_whole_step() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-step", &server.form("wizard-sample.html"))
        .await
        .unwrap();
    let o = b.read_step(&tab).await.unwrap();
    assert_eq!(o.progress, Some((2, 7)));
    assert!(
        o.headings.iter().any(|h| h == "My Experience"),
        "{:?}",
        o.headings
    );
    assert!(o.title.contains("Tallowind"));

    // Kinds.
    assert_eq!(field(&o, "title_1").kind, StepFieldKind::Text);
    assert!(field(&o, "title_1").required);
    assert_eq!(field(&o, "from_1").kind, StepFieldKind::Date);
    assert_eq!(
        field(&o, "start_date").kind,
        StepFieldKind::Date,
        "by placeholder"
    );
    assert_eq!(field(&o, "password").kind, StepFieldKind::Password);
    assert_eq!(field(&o, "degree_1").kind, StepFieldKind::Select);
    assert_eq!(field(&o, "terms").kind, StepFieldKind::Checkbox);
    let src = field(&o, "source");
    assert_eq!(src.kind, StepFieldKind::Combobox);
    assert_eq!(src.label, "How did you hear about us?");
    assert!(src.required);
    assert!(
        src.options.iter().any(|x| x == "Company Website"),
        "nested options are listed: {:?}",
        src.options
    );
    // The same-origin iframe's field.
    let essay = field(&o, "essay");
    assert_eq!(essay.kind, StepFieldKind::Textarea);
    assert_eq!(essay.group, "Questions");
    // The hidden template row is not there.
    assert!(o.fields.iter().all(|f| f.name != "title_tpl"));

    // Groups and repeaters.
    assert_eq!(field(&o, "title_2").group, "Work Experience 2");
    let work = o
        .repeaters
        .iter()
        .find(|r| r.kind == RepeaterKind::Experience)
        .unwrap_or_else(|| panic!("{:#?}", o.repeaters));
    assert_eq!(work.heading, "Work Experience");
    assert_eq!(work.rows, 2, "template row ignored");
    assert_eq!(work.delete_refs.len(), 2);
    assert_eq!(
        work.add_ref.as_deref(),
        Some(control(&o, "Add Another").field_ref.as_str())
    );
    assert_eq!(
        field(&o, "company_2").repeater.as_deref(),
        Some(work.id.as_str())
    );
    assert_eq!(field(&o, "company_2").row, Some(1));
    assert_eq!(field(&o, "company_1").row, Some(0));
    let edu = o
        .repeaters
        .iter()
        .find(|r| r.kind == RepeaterKind::Education)
        .unwrap();
    assert_eq!((edu.rows, edu.heading.as_str()), (1, "Education"));
    assert_eq!(field(&o, "school_1").row, Some(0));
    assert!(field(&o, "start_date").repeater.is_none());

    // Controls: label, state, whether inside the form.
    let save = control(&o, "Save and Continue");
    assert!(save.enabled && save.in_form);
    let submit = control(&o, "Submit");
    assert!(!submit.enabled, "a disabled control is listed, disabled");
    assert!(
        control(&o, "Upload a writing sample").in_form,
        "in the iframe's form"
    );
    let home = control(&o, "Candidate Home");
    assert!(home.enabled && !home.in_form);
    assert!(!control(&o, "Sign out").in_form);

    // Flags and notices.
    assert!(o.has_password);
    assert!(o.captcha);
    assert!(!o.busy);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert!(
        o.banners
            .iter()
            .any(|x| x.contains("Signed in as juno@marsh.example")),
        "{:?}",
        o.banners
    );
    assert!(
        o.banners
            .iter()
            .any(|x| x == "Your draft is saved for 30 days.")
    );
    assert!(
        o.banners
            .iter()
            .any(|x| x == "R-10422 · Trail Systems Engineer · Submitted"),
        "{:?}",
        o.banners
    );

    // Refs are stable over reads, and the same as the form outline's.
    let again = b.read_step(&tab).await.unwrap();
    assert_eq!(again, o);
    let form = b.read_form(&tab).await.unwrap();
    for f in &form.fields {
        if f.kind != nv_browser::FieldKind::Other {
            assert!(
                o.fields.iter().any(|s| s.field_ref == f.field_ref),
                "{}",
                f.name
            );
        }
    }
    // The outline still leaves out links and disabled controls.
    assert!(
        form.fields
            .iter()
            .all(|f| f.label != "Candidate Home" && f.label != "Submit")
    );

    // Errors after a failed save; busy while a spinner shows.
    b.click_control(&tab, &save.field_ref).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let o = b.read_step(&tab).await.unwrap();
    assert_eq!(o.errors, vec!["Enter a job title for Work Experience 2."]);
    b.eval(&tab, "nvBusy(true)").await.unwrap();
    assert!(b.read_step(&tab).await.unwrap().busy);
    b.eval(&tab, "nvBusy(false)").await.unwrap();
    assert!(!b.read_step(&tab).await.unwrap().busy);
    // `click_control` refuses a field.
    let r = b.click_control(&tab, &field(&o, "title_2").field_ref).await;
    assert!(matches!(r, Err(BrowserError::FormChanged(_))), "{r:?}");
    assert!(server.posts().is_empty());
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn passwords_are_refused_and_enter_is_never_sent() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-pw", &server.form("wizard-sample.html"))
        .await
        .unwrap();
    let o = b.read_step(&tab).await.unwrap();
    let pw = field(&o, "password").field_ref.clone();
    let r = b.set_field(&tab, &pw, "hunter2-fictional").await;
    assert!(
        matches!(&r, Err(BrowserError::PasswordField(x)) if *x == pw),
        "{r:?}"
    );
    // By name too: reported, never set.
    let report = b
        .fill_known(
            &tab,
            nv_core::Portal::Other,
            vec![nv_browser::FillValue {
                name: "password".into(),
                value: "hunter2-fictional".into(),
            }],
        )
        .await
        .unwrap();
    assert!(
        report.set.is_empty() && report.verified.is_empty(),
        "{report:?}"
    );
    let o = b.read_step(&tab).await.unwrap();
    assert_eq!(field(&o, "password").value, "");

    // Every other kind of fill: text, date, select, checkbox, the nested picker (both ways).
    for (name, value) in [
        ("title_2", "Backend Engineer"),
        ("from_2", "2021-07-01"),
        ("start_date", "12/07/2026"),
        ("degree_1", "Bachelor's Degree"),
        ("terms", "yes"),
        ("essay", "Fictional answer."),
    ] {
        b.set_field(&tab, &field(&o, name).field_ref, value)
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let src = field(&o, "source").field_ref.clone();
    b.set_field(&tab, &src, "Company Website").await.unwrap();
    let o = b.read_step(&tab).await.unwrap();
    assert_eq!(field(&o, "source").value, "Company Website");
    assert_eq!(field(&o, "title_2").value, "Backend Engineer");
    assert_eq!(field(&o, "from_2").value, "2021-07-01");
    assert_eq!(field(&o, "terms").value, "true");
    b.set_field(&tab, &src, "Online > Job Board").await.unwrap();
    let o = b.read_step(&tab).await.unwrap();
    assert_eq!(field(&o, "source").value, "Job Board");
    assert!(b.set_field(&tab, &src, "Billboard").await.is_err());
    // Clicks, no keys: not one Enter reached the page.
    let enters = b.eval(&tab, "window.nvEnters").await.unwrap();
    assert_eq!(enters, 0);
    assert!(server.posts().is_empty());
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_step_gate_live() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let url = server.form("wizard-sample.html");
    let tab = b.open("app-gate", &url).await.unwrap();
    let mut rx = b.subscribe();
    let step = "/wd/tallowind/careers/apply/R-10422/step/2";
    let submit = "/wd/tallowind/careers/apply/R-10422/submit";
    let save = r#"{"step":2,"fields":{"title_2":"Backend Engineer"}}"#;

    // No policy, no allowance: a step save is held exactly as before (SubmitBlocked).
    assert_eq!(send(&b, &tab, "PUT", step, save).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    assert!(server.posts().is_empty());

    // A policy without step patterns, still no allowance: held, as a step (StepBlocked).
    let policy = GatePolicy {
        submit: vec!["http://127.0.0.1:*/wd/*/apply/*/submit*".into()],
        step_pass: vec![],
        submit_body: vec![r#""action":"submit""#.into()],
    };
    b.set_gate_policy(&tab, policy.clone()).await.unwrap();
    assert_eq!(send(&b, &tab, "PUT", step, save).await, "failed");
    match gate_event(&mut rx).await {
        Some(BrowserEvent::StepBlocked { url, .. }) => assert!(url.ends_with(step)),
        other => panic!("{other:?}"),
    }
    assert!(server.posts().is_empty());

    // A step allowance of two: two saves pass (reported by method and path shape), the third
    // is held: spent by count.
    b.allow_step(&tab, Duration::from_secs(20), 2)
        .await
        .unwrap();
    for _ in 0..2 {
        assert_eq!(send(&b, &tab, "PUT", step, save).await, "sent 200");
        match gate_event(&mut rx).await {
            Some(BrowserEvent::StepPassed {
                method, path_shape, ..
            }) => {
                assert_eq!(method, "PUT");
                assert_eq!(path_shape, "/wd/tallowind/careers/apply/{id}/step/{id}");
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(send(&b, &tab, "PUT", step, save).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::StepBlocked { .. })
    ));
    assert_eq!(server.wait_posts(2, WAIT).await.len(), 2);

    // Spent by time.
    b.allow_step(&tab, Duration::from_millis(300), 10)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(send(&b, &tab, "PUT", step, save).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::StepBlocked { .. })
    ));

    // Under a live step allowance the final submit is still held, and so is a step URL whose
    // body carries the submit marker; the allowance is not spent on them.
    b.allow_step(&tab, Duration::from_secs(20), 10)
        .await
        .unwrap();
    let final_body = r#"{"action":"submit","req":"R-10422"}"#;
    assert_eq!(send(&b, &tab, "POST", submit, final_body).await, "failed");
    match gate_event(&mut rx).await {
        Some(BrowserEvent::SubmitBlocked { url, .. }) => assert!(url.ends_with(submit)),
        other => panic!("{other:?}"),
    }
    assert_eq!(send(&b, &tab, "PUT", step, final_body).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    // A body too long to read whole may hide the marker: a submit.
    let big = format!(
        r#"{{"pad":"{}"}}"#,
        "x".repeat(nv_browser::gate::BODY_SCAN_MAX)
    );
    assert_eq!(send(&b, &tab, "PUT", step, &big).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    assert_eq!(server.posts().len(), 2);

    // An upload (multipart with a file) passes under the step allowance; one carrying a
    // submit marker in a text part does not.
    let up = b
        .eval(
            &tab,
            "nvUpload('/wd/tallowind/careers/apply/R-10422/resume')",
        )
        .await
        .unwrap();
    assert_eq!(up, "sent 200");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::StepPassed { .. })
    ));
    let posts = server.wait_posts(3, WAIT).await;
    assert!(posts[2].content_type.starts_with("multipart/form-data"));
    assert!(String::from_utf8_lossy(&posts[2].body).contains("juno-marsh-resume.pdf"));
    b.set_gate_policy(
        &tab,
        GatePolicy {
            submit_body: vec!["submit_application=1".into()],
            ..policy.clone()
        },
    )
    .await
    .unwrap();
    let up = b
        .eval(
            &tab,
            "nvUpload('/wd/tallowind/careers/apply/R-10422/resume', ['submit_application', '1'])",
        )
        .await
        .unwrap();
    assert_eq!(up, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    b.set_gate_policy(&tab, policy.clone()).await.unwrap();

    // The one-shot submit allowance passes the submit exactly once.
    b.allow_submit(&tab).await.unwrap();
    assert_eq!(send(&b, &tab, "POST", submit, final_body).await, "sent 200");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::SubmitAllowed { .. })
    ));
    assert_eq!(send(&b, &tab, "POST", submit, final_body).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    let posts = server.wait_posts(4, WAIT).await;
    assert_eq!(posts.len(), 4);
    assert_eq!(posts[3].path, submit);

    // `step_pass` patterns pass without any allowance.
    b.set_gate_policy(
        &tab,
        GatePolicy {
            step_pass: vec!["http://127.0.0.1:*/wd/*/apply/*/step/*".into()],
            ..policy.clone()
        },
    )
    .await
    .unwrap();
    b.allow_step(&tab, Duration::ZERO, 0).await.unwrap();
    assert_eq!(send(&b, &tab, "PUT", step, save).await, "sent 200");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::StepPassed { .. })
    ));
    assert_eq!(server.wait_posts(5, WAIT).await.len(), 5);
    b.set_gate_policy(&tab, policy.clone()).await.unwrap();

    // A step allowance does not follow the tab to another site (`localhost` is another site
    // than `127.0.0.1`), and does not come back with the first one.
    b.allow_step(&tab, Duration::from_secs(20), 10)
        .await
        .unwrap();
    let other = url.replace("127.0.0.1", "localhost");
    b.navigate(&tab, &other).await.unwrap();
    b.navigate(&tab, &url).await.unwrap();
    drain(&mut rx);
    assert_eq!(send(&b, &tab, "PUT", step, save).await, "failed");
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::StepBlocked { .. })
    ));

    // A document form post (a full-page step save) passes under a step allowance.
    b.allow_step(&tab, Duration::from_secs(20), 1)
        .await
        .unwrap();
    b.eval(
        &tab,
        "(() => { const f = document.createElement('form'); f.method = 'post';\
           f.action = '/av/saltmarsh/careers/ApplicationForm?jobId=2210&step=2';\
           const i = document.createElement('input'); i.name = 'edu_school'; i.value = 'Puget Sound Polytechnic';\
           f.appendChild(i); document.body.appendChild(f); f.submit(); return 'ok'; })()",
    )
    .await
    .unwrap();
    assert!(matches!(
        gate_event(&mut rx).await,
        Some(BrowserEvent::StepPassed { .. })
    ));
    let posts = server.wait_posts(6, WAIT).await;
    assert_eq!(posts.len(), 6);
    assert!(String::from_utf8_lossy(&posts[5].body).contains("edu_school="));

    // Nothing else got through.
    tokio::time::sleep(QUIET).await;
    assert_eq!(server.posts().len(), 6);
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn auth_failures_are_reported() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-auth", &server.form("wizard-sample.html"))
        .await
        .unwrap();
    let mut rx = b.subscribe();
    for (path, status) in [("/status/401", 401u16), ("/status/403", 403)] {
        b.eval(&tab, &format!("fetch('{path}').then(r => r.status)"))
            .await
            .unwrap();
        match next_event(&mut rx, WAIT, |e| {
            matches!(e, BrowserEvent::AuthFailed { .. })
        })
        .await
        {
            Some(BrowserEvent::AuthFailed { status: s, .. }) => assert_eq!(s, status),
            other => panic!("{other:?}"),
        }
    }
    // A 200 says nothing.
    b.eval(&tab, "fetch('/status/200').then(r => r.status)")
        .await
        .unwrap();
    assert!(
        next_event(&mut rx, QUIET, |e| matches!(
            e,
            BrowserEvent::AuthFailed { .. }
        ))
        .await
        .is_none()
    );
    finish(b, guard).await;
}
