//! Round 3 (§5.3, §5.5): the wizard driver's discipline on a scripted fake browser (no Chrome):
//!
//! - the agent, through the real MCP server: a click on a Continue or Submit control is refused,
//!   a click on a repeater's add-row control goes through; its proposed notes are stored
//!   `Proposed` and are not replayed until the user accepts one;
//! - pacing: two applications on one company site never run together, the per-site daily cap
//!   holds, and a CAPTCHA backs the company site off for the day.
//!
//! Everything is fictional; the replica-shaped URLs are loopback ones and nothing is opened.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use core_support::*;
use futures::FutureExt;
use nv_agent::McpServer;
use nv_browser::{FakeBrowser, FormOutline};
use nv_core::wizard::{
    Repeater, RepeaterKind, StepControl, StepField, StepFieldKind, StepKind, StepOutline,
};
use nv_core::{AppStatus, Application, NeedKind, PortalNoteKind, PortalNoteState, Posting};
use nv_host::BrowserChoice;
use nv_host::run::pacing::{BackoffMap, TENANT_BACKOFF_KEY, TENANT_STARTS_KEY, TenantStart};
use nv_proto::*;
use serde_json::json;

fn url_for(tenant: &str, req: &str) -> String {
    format!("http://127.0.0.1:9/wd/{tenant}/careers/job/Remote/Platform-Engineer_{req}")
}

/// A demo posting re-keyed as a Workday-like replica posting on `tenant`.
fn wd_posting(tenant: &str, req: &str) -> Posting {
    let ws = nv_core::demo::workspace();
    let mut p = ws
        .postings
        .into_iter()
        .find(|p| p.key.board == "pinecrest")
        .unwrap();
    p.url = url_for(tenant, req);
    p.key = nv_core::posting_key(&p.url).unwrap();
    p.apply_url =
        format!("http://127.0.0.1:9/wd/{tenant}/careers/job/Platform-Engineer_{req}/apply");
    p.requisition_id = req.into();
    p.questions = Vec::new();
    p.questions_known = false;
    p
}

fn control(r: &str, label: &str) -> StepControl {
    StepControl {
        field_ref: r.into(),
        label: label.into(),
        enabled: true,
        in_form: true,
    }
}

/// Step 2 of a Workday-like wizard: a work-history repeater with its add control, Continue and
/// a stray Submit-looking button.
fn experience_step() -> StepOutline {
    StepOutline {
        url: "http://127.0.0.1:9/wd/acme/careers/apply/R-1/step/2".into(),
        title: "Apply".into(),
        headings: vec!["My Experience".into()],
        progress: Some((2, 7)),
        fields: vec![StepField {
            field_ref: "f-degree".into(),
            label: "Degree".into(),
            kind: StepFieldKind::Combobox,
            required: true,
            ..StepField::default()
        }],
        controls: vec![
            control("c-next", "Save and Continue"),
            control("c-submit", "Submit"),
            control("c-back", "Back"),
            control("r-add", "Add Another"),
        ],
        repeaters: vec![Repeater {
            id: "rep-exp".into(),
            heading: "Work Experience".into(),
            kind: RepeaterKind::Experience,
            rows: 0,
            add_ref: Some("r-add".into()),
            delete_refs: Vec::new(),
        }],
        ..StepOutline::default()
    }
}

fn gate_step() -> StepOutline {
    StepOutline {
        url: "http://127.0.0.1:9/wd/acme/careers/job/Platform-Engineer_R-1/apply".into(),
        title: "Sign In".into(),
        headings: vec!["Sign In".into()],
        fields: vec![
            StepField {
                field_ref: "f-email".into(),
                label: "Email Address".into(),
                kind: StepFieldKind::Text,
                required: true,
                ..StepField::default()
            },
            StepField {
                field_ref: "f-pw".into(),
                label: "Password".into(),
                kind: StepFieldKind::Password,
                required: true,
                ..StepField::default()
            },
        ],
        controls: vec![control("c-signin", "Sign In")],
        has_password: true,
        ..StepOutline::default()
    }
}

fn captcha_step() -> StepOutline {
    StepOutline {
        captcha: true,
        ..experience_step()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agent_presses_only_row_and_toggle_controls_and_its_notes_wait() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let b = Arc::new(FakeBrowser::new(FormOutline::default()));
    b.script_steps(vec![experience_step()]);
    let agent = ScriptedAgent::new(|_spec| {
        async move {
            result(
                Some(json!({
                    "filled": [],
                    "asked": [],
                    "notes": [
                        { "kind": "widget", "field": "Degree", "text": "The degree list opens on a click; see https://help.example/degree for more." }
                    ]
                })),
                tokens(10),
            )
        }
        .boxed()
    });
    let th = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(b.clone()),
            Arc::new(nv_feed::FakeFeed::default()),
            agent.clone(),
        ),
    )
    .await;
    let ctx = th.host.ctx.clone();
    let p = wd_posting("acme", "R-1");
    ctx.store().unwrap().upsert_posting(&p).unwrap();
    let app = Application {
        id: "app-acme".into(),
        posting: p.key.clone(),
        company: p.company.clone(),
        role: p.role.clone(),
        url: p.url.clone(),
        status: AppStatus::Working,
        stage: nv_core::Stage::Fill,
        ..Application::default()
    };
    ctx.store().unwrap().upsert_application(&app).unwrap();
    assert!(nv_host::run::wizard::is_wizard(&app));
    ctx.services
        .runloop
        .ensure_tab(&ctx, &app, &p.apply_url)
        .await
        .unwrap();

    // The real MCP server over the host's real tools.
    let tools = Arc::new(nv_host::run::agent::Tools {
        ctx: ctx.clone(),
        application_id: app.id.clone(),
        cancel: ctx.services.runloop.cancel_token(&app.id),
        targets: vec!["Degree".into()],
    });
    let server = McpServer::start(tools, app.id.clone()).await.unwrap();
    let mut c = McpClient::connect(&server.endpoint).await;
    for (r, role) in [
        ("c-next", "toggle"),
        ("c-next", "addRow"),
        ("c-next", "deleteRow"),
        ("c-submit", "toggle"),
        ("c-submit", "addRow"),
        ("c-back", "toggle"),
        ("r-add", "deleteRow"), // the role must be the page's
        ("nope", "toggle"),
        ("c-next", "advance"),
    ] {
        let (err, text) = c.call("click", json!({ "ref": r, "role": role })).await;
        assert!(err, "{r} as {role} must be refused: {text}");
        assert!(text.starts_with("refused"), "{text}");
    }
    assert!(
        b.clicks().is_empty(),
        "nothing was pressed: {:?}",
        b.clicks()
    );
    let (err, text) = c
        .call("click", json!({ "ref": "r-add", "role": "addRow" }))
        .await;
    assert!(!err, "{text}");
    // A custom dropdown opens on a click (a toggle).
    let (err, text) = c
        .call("click", json!({ "ref": "f-degree", "role": "toggle" }))
        .await;
    assert!(!err, "{text}");
    assert_eq!(b.clicks(), vec!["r-add", "f-degree"]);
    // No step allowance was ever armed for the agent.
    assert!(b.step_allowances().is_empty(), "{:?}", b.step_allowances());
    drop(c);
    server.stop();

    // The agent for one step: its notes are stored Proposed (the address stripped) and not replayed until accepted.
    let r = nv_host::run::agent::wizard_fill_agent(
        &ctx,
        &app,
        vec!["Degree".into()],
        StepKind::Experience,
        "acme",
    )
    .await;
    assert_eq!(
        r.left,
        vec!["Degree"],
        "nothing was placed: the user is asked"
    );
    let notes = ctx.store().unwrap().portal_notes().unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    let n = &notes[0];
    assert_eq!(n.kind, PortalNoteKind::Widget);
    assert_eq!(n.state, PortalNoteState::Proposed);
    assert_eq!(n.tenant, "acme");
    assert!(
        !n.text.contains("help.example") && !n.text.contains("https"),
        "{}",
        n.text
    );
    assert!(
        nv_host::services::portal_notes::replay(&ctx, app.posting.portal, "acme").is_empty(),
        "a proposed note is never replayed"
    );
    let first = agent.runs.lock().unwrap()[0].prompt.clone();
    assert!(
        !first.contains("degree list opens"),
        "not replayed before it is accepted"
    );
    assert!(
        first.contains("\"step\":\"experience\""),
        "the step kind is in the input"
    );

    // Accepted on the host PC: replayed on the next run, inside the data fence.
    th.client
        .call::<methods::PortalNotesDecide>(NoteDecideParams {
            id: n.id.clone(),
            accept: true,
        })
        .await
        .unwrap();
    let replayed = nv_host::services::portal_notes::replay(&ctx, app.posting.portal, "acme");
    assert_eq!(replayed.len(), 1);
    // Not for another company site.
    assert!(nv_host::services::portal_notes::replay(&ctx, app.posting.portal, "birch").is_empty());
    let _ = nv_host::run::agent::wizard_fill_agent(
        &ctx,
        &app,
        vec!["Degree".into()],
        StepKind::Experience,
        "acme",
    )
    .await;
    let second = agent.runs.lock().unwrap()[1].prompt.clone();
    let fenced = second
        .split(nv_agent::DATA_OPEN)
        .nth(1)
        .and_then(|s| s.split(nv_agent::DATA_CLOSE).next())
        .unwrap()
        .to_string();
    assert!(fenced.contains("degree list opens"), "{fenced}");
    // A user's own note is accepted at once (its address stripped); the host-only kind is
    // refused; a note can be removed.
    let mine = th
        .client
        .call::<methods::PortalNotesAdd>(NoteAddParams {
            portal: app.posting.portal,
            tenant: "Acme".into(),
            kind: PortalNoteKind::Session,
            field: String::new(),
            text: "Sign-in lasts about an hour; see www.acme.example/help".into(),
        })
        .await
        .unwrap();
    assert_eq!(mine.state, PortalNoteState::Accepted);
    assert_eq!(mine.tenant, "acme");
    assert!(!mine.text.contains("acme.example"), "{}", mine.text);
    assert!(
        th.client
            .call::<methods::PortalNotesAdd>(NoteAddParams {
                portal: app.posting.portal,
                tenant: "acme".into(),
                kind: PortalNoteKind::Endpoint,
                field: "PUT".into(),
                text: "Step saves go to PUT /x".into(),
            })
            .await
            .is_err()
    );
    assert_eq!(
        nv_host::services::portal_notes::replay(&ctx, app.posting.portal, "acme").len(),
        2
    );
    th.client
        .call::<methods::PortalNotesRemove>(NoteIdParams {
            id: mine.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        nv_host::services::portal_notes::replay(&ctx, app.posting.portal, "acme").len(),
        1
    );
    // Accepting a note never changes the gate: the tab's policy is the profile's.
    let policy = b.gate_policy();
    assert!(
        policy == nv_browser::GatePolicy::default()
            || policy
                == nv_browser::GatePolicy::from_profile(nv_core::portal::profile(
                    app.posting.portal
                ))
    );
    th.shutdown().await;
}

/// The step plan's option names (§5.5): only this company site's accepted `OptionName` notes,
/// read through the host's notes service, become synonyms; another site's, a proposed one and
/// a portal-wide one never do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accepted_option_notes_feed_only_their_own_sites_plan() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let b = Arc::new(FakeBrowser::new(FormOutline::default()));
    let agent = ScriptedAgent::new(|_| async { result(None, tokens(0)) }.boxed());
    let th = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(b),
            Arc::new(nv_feed::FakeFeed::default()),
            agent,
        ),
    )
    .await;
    let ctx = th.host.ctx.clone();
    let portal = nv_core::Portal::Workday;
    let heard = "How Did You Hear About Us?";
    for (tenant, text) in [
        (
            "acme.wd5",
            "Company website sits under Online; open Online first.",
        ),
        ("birch.wd1", "Job board is called Career fair."),
        ("", "Referral is called Career fair."),
    ] {
        th.client
            .call::<methods::PortalNotesAdd>(NoteAddParams {
                portal,
                tenant: tenant.into(),
                kind: PortalNoteKind::OptionName,
                field: heard.into(),
                text: text.into(),
            })
            .await
            .unwrap();
    }
    // An agent's proposal is not accepted yet.
    nv_host::services::portal_notes::propose(
        &ctx,
        portal,
        "acme.wd5",
        "app-acme",
        &[nv_agent::ProposedNote {
            kind: PortalNoteKind::OptionName,
            field: heard.into(),
            text: "Referral sits under Online.".into(),
        }],
    );
    let syn = |tenant: &str| {
        nv_host::services::portal_notes::option_synonyms(&ctx, portal, tenant)
            .into_iter()
            .map(|s| (s.field, s.from, s.to))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        syn("acme.wd5"),
        vec![(heard.into(), "Company website".into(), "Online".into())]
    );
    assert_eq!(
        syn("birch.wd1"),
        vec![(heard.into(), "Job board".into(), "Career fair".into())]
    );
    assert!(syn("cedar.wd3").is_empty(), "no site of its own: nothing");
    assert!(syn("").is_empty());
    th.shutdown().await;
}

/// Approve résumé versions as they come (the user's part), until `pred`.
async fn until(
    th: &TestHost,
    id: &str,
    what: &str,
    pred: impl Fn(&Application) -> bool,
) -> Application {
    let start = Instant::now();
    loop {
        let a = th.app(id);
        if pred(&a) {
            return a;
        }
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "timed out waiting for {what}: {:?}/{:?} {:?}\n{}",
            a.status,
            a.stage,
            a.needs.iter().map(|n| n.kind).collect::<Vec<_>>(),
            log_lines(&a).join("\n")
        );
        for n in &a.needs {
            if n.kind == NeedKind::ApproveVersion {
                let _ = th
                    .client
                    .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                        application_id: a.id.clone(),
                        version_id: n.version_id.clone().or(a.version_id.clone()).unwrap(),
                    })
                    .await;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn add(th: &TestHost, keys: Vec<nv_core::PostingKey>) -> Vec<String> {
    let added = th
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: keys.clone(),
            source: nv_core::AppSource::Jobs,
        })
        .await
        .unwrap();
    assert!(added.rejected.is_empty(), "{:?}", added.rejected);
    keys.iter()
        .map(|k| {
            added
                .added
                .iter()
                .find(|a| &a.posting == k)
                .unwrap()
                .id
                .clone()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_application_per_company_site_and_the_daily_cap() {
    let dir = temp();
    let mut settings = test_settings();
    settings.pacing.per_tenant_per_day = 1;
    seed(dir.path(), &settings);
    let postings = vec![
        wd_posting("acme", "R-1"),
        wd_posting("acme", "R-2"),
        wd_posting("birch", "R-3"),
    ];
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        for p in &postings {
            store.upsert_posting(p).unwrap();
        }
    }
    let b = Arc::new(FakeBrowser::new(FormOutline::default()));
    // Every company site shows its sign-in page: each started application parks on SignIn.
    b.script_steps(vec![gate_step()]);
    let agent = ScriptedAgent::new(|_spec| async move { result(None, tokens(1)) }.boxed());
    let th = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(b.clone()),
            Arc::new(nv_feed::FakeFeed::new(postings.clone())),
            agent,
        ),
    )
    .await;
    let ids = add(&th, postings.iter().map(|p| p.key.clone()).collect()).await;
    let (a1, a2, b1) = (&ids[0], &ids[1], &ids[2]);
    let first = until(&th, a1, "the first one at the sign-in", |a| {
        a.needs.iter().any(|n| n.kind == NeedKind::SignIn)
    })
    .await;
    assert!(first.needs.iter().any(|n| n.prompt.contains("acme")));
    // The other company site is not held back.
    until(&th, b1, "the other site at the sign-in", |a| {
        a.needs.iter().any(|n| n.kind == NeedKind::SignIn)
    })
    .await;
    // The second application on the same company site waits while the first is started.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        th.app(a2).status,
        AppStatus::Queued,
        "two on one company site at once"
    );
    // The first stops: the per-site cap (1 a day) still holds the second.
    th.client
        .call::<methods::AppsStop>(StopParams {
            application_id: a1.clone(),
            reason: None,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(th.app(a2).status, AppStatus::Queued, "the daily cap");
    let starts: Vec<TenantStart> = {
        let store = th.host.ctx.store().unwrap();
        serde_json::from_str(&store.kv_get(TENANT_STARTS_KEY).unwrap().unwrap()).unwrap()
    };
    assert_eq!(
        starts.iter().filter(|s| s.tenant == "workday:acme").count(),
        1,
        "{starts:?}"
    );
    th.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_captcha_backs_the_company_site_off_for_the_day() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let postings = vec![wd_posting("cedar", "R-7"), wd_posting("cedar", "R-8")];
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        for p in &postings {
            store.upsert_posting(p).unwrap();
        }
    }
    let b = Arc::new(FakeBrowser::new(FormOutline::default()));
    b.script_steps(vec![captcha_step()]);
    let agent = ScriptedAgent::new(|_spec| async move { result(None, tokens(1)) }.boxed());
    let th = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(b.clone()),
            Arc::new(nv_feed::FakeFeed::new(postings.clone())),
            agent,
        ),
    )
    .await;
    let ids = add(&th, vec![postings[0].key.clone()]).await;
    let a = until(&th, &ids[0], "the CAPTCHA need", |a| {
        a.needs.iter().any(|n| n.kind == NeedKind::Captcha)
    })
    .await;
    assert!(a.needs.iter().any(|n| n.prompt.contains("cedar")));
    let map: BackoffMap = {
        let store = th.host.ctx.store().unwrap();
        serde_json::from_str(&store.kv_get(TENANT_BACKOFF_KEY).unwrap().unwrap()).unwrap()
    };
    let until_ts = map.get("workday:cedar").unwrap().until;
    assert!(until_ts.secs_since(nv_core::Timestamp::now()) > 23 * 3600);
    // Nothing was typed or pressed on the CAPTCHA step.
    assert!(b.clicks().is_empty());
    // Stopped: another application on the same company site still waits for the day.
    th.client
        .call::<methods::AppsStop>(StopParams {
            application_id: ids[0].clone(),
            reason: None,
        })
        .await
        .unwrap();
    let more = add(&th, vec![postings[1].key.clone()]).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        th.app(&more[0]).status,
        AppStatus::Queued,
        "the site backs off"
    );
    th.shutdown().await;
}
