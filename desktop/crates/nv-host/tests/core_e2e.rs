//! One application end to end on the fictional Greenhouse replica: real headless Chrome on a
//! temp profile, the real Typst renderer, a fake feed whose posting points at the local form,
//! and a fake agent. Then a second posting with the same keywords reuses the approved version
//! with no agent call. Skips when Chrome is not installed.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use core_support::*;
use futures::StreamExt;
use nv_core::{
    AnswerKind, AnswerScope, AppStatus, FormQuestionType as T, LibraryAnswer, NeedKind, TailorStep,
};
use nv_host::BrowserChoice;
use nv_proto::*;

fn classic_questions() -> Vec<nv_core::FormQuestion> {
    vec![
        q("first_name", "First Name", true, T::Text, &[]),
        q("last_name", "Last Name", true, T::Text, &[]),
        q("email", "Email", true, T::Text, &[]),
        q("phone", "Phone", false, T::Text, &[]),
        q("resume", "Resume/CV", true, T::File, &[]),
        q("cover_letter", "Cover Letter", false, T::File, &[]),
        q("question_4001", "LinkedIn Profile", false, T::Text, &[]),
        q(
            "question_4002",
            "Are you legally authorized to work in the country where this role is based?",
            true,
            T::Select,
            &["Yes", "No"],
        ),
        q(
            "question_4003",
            "Why are you interested in Fernway Labs?",
            false,
            T::Longtext,
            &[],
        ),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn greenhouse_replica_end_to_end_then_reuse() {
    if !chrome_available() {
        return;
    }
    let _slot = CHROME_SLOTS.acquire().await.unwrap();
    let server = FormServer::start().await;
    let profile = ProfileGuard::new();
    let dir = temp();
    seed(dir.path(), &test_settings());

    let form = server.form("greenhouse-classic.html");
    let first = demo_posting("fernway", &form, classic_questions());
    let mut second = first.clone();
    second.key.id = "4012399".into();
    second.url = "https://boards.greenhouse.io/fernway/jobs/4012399".into();
    let feed = Arc::new(nv_feed::FakeFeed::new(vec![first.clone(), second.clone()]));
    let agent = ScriptedAgent::new(|_| Box::pin(async { Vec::new() }));

    let cold = Instant::now();
    let mut t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Chrome {
                headless: true,
                profile_dir: Some(profile.path()),
            },
            feed,
            agent.clone(),
        ),
    )
    .await;
    let cold_ms = cold.elapsed().as_millis();

    // The user's saved answer for this form's wording of the work-authorization question.
    t.client
        .call::<methods::AnswersSet>(AnswersSetParams {
            answer: LibraryAnswer {
                id: String::new(),
                question_norm: String::new(),
                question:
                    "Are you legally authorized to work in the country where this role is based?"
                        .into(),
                answer: "Yes".into(),
                scope: AnswerScope::Country("United States".into()),
                kind: AnswerKind::Fact,
                confirmed: true,
            },
            remove: false,
        })
        .await
        .unwrap();

    let t0 = Instant::now();
    let added = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![first.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap();
    let id = added.added[0].id.clone();

    // Read, tailor: a NEW version waits for approval.
    let a = t
        .wait_app(&id, "version approval", |a| {
            a.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    let t_version = t0.elapsed();
    assert_eq!(a.status, AppStatus::NeedsYou);
    assert_eq!(a.tailor_step, Some(TailorStep::Assemble));
    let version_id = a.version_id.clone().unwrap();
    let version = t
        .host
        .ctx
        .store()
        .unwrap()
        .version(&version_id)
        .unwrap()
        .unwrap();
    assert_eq!(version.checks.pages, Some(1));
    assert!(version.checks.ats_clean);
    // Round 4 correction: the version says how the page filled, measured by the renderer.
    let fill = version.checks.fill.as_ref().expect("the fill report");
    assert!(fill.bottom_pct.is_some_and(|b| b > 50), "{fill:?}");
    assert!(version.approved_at.is_none());
    let pdf = dir.path().join(version.pdf_path.as_deref().unwrap());
    assert!(pdf.is_file());
    assert!(server.posts().is_empty());

    t.client
        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
            application_id: id.clone(),
            version_id: version_id.clone(),
        })
        .await
        .unwrap();

    // Filled by code, then the submit approval.
    let a = t
        .wait_app(&id, "ready to submit", |a| {
            a.status == AppStatus::ReadyToSubmit
                && a.needs.iter().any(|n| n.kind == NeedKind::ApproveSubmit)
        })
        .await;
    let t_ready = t0.elapsed();
    let answer = |q: &str| {
        a.answers
            .iter()
            .find(|x| x.question == q)
            .map(|x| x.answer.clone())
            .unwrap_or_default()
    };
    assert_eq!(answer("First Name"), "Juno");
    assert_eq!(answer("Last Name"), "Marsh");
    assert_eq!(answer("Email"), "juno@marsh.example");
    assert_eq!(answer("Resume/CV"), "Juno_Marsh_Resume.pdf");
    assert_eq!(
        answer("Are you legally authorized to work in the country where this role is based?"),
        "Yes"
    );
    assert!(a.cover_letter.is_some(), "the form has a cover-letter slot");
    assert_eq!(
        server.posts().len(),
        0,
        "ZERO posts before the submit approval"
    );
    assert_eq!(agent.run_count(), 0);

    t.client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    let a = t
        .wait_app(&id, "submitted", |a| a.status == AppStatus::Submitted)
        .await;
    let t_submitted = t0.elapsed();
    let posts = server.wait_posts(1, Duration::from_secs(2)).await;
    assert_eq!(posts.len(), 1, "exactly ONE post");
    assert_eq!(posts[0].path, "/gh-classic/fernway/jobs/4012345");
    assert!(posts[0].content_type.starts_with("multipart/form-data"));
    let body = String::from_utf8_lossy(&posts[0].body);
    assert!(body.contains("Juno_Marsh_Resume.pdf"));
    assert!(body.contains("Juno_Marsh_Cover_Letter.pdf"));
    let proof = a.proof.clone().unwrap();
    assert_eq!(proof.headline, "Application received");
    assert_eq!(proof.confirmation_id.as_deref(), Some("NV-10042"));
    assert_eq!(proof.host, "127.0.0.1");
    assert_eq!(proof.resume_file, "Juno_Marsh_Resume.pdf");
    assert_eq!(proof.fingerprint.len(), 64);
    assert!(!proof.answers.is_empty());
    let rec = t.host.ctx.store().unwrap().intent(&id).unwrap().unwrap();
    assert!(matches!(rec.state, nv_store::IntentState::Submitted(_)));
    assert!(
        t.host.ctx.services.runloop.tab_for(&id).is_none(),
        "the tab is released"
    );
    let approved = t
        .host
        .ctx
        .store()
        .unwrap()
        .version(&version_id)
        .unwrap()
        .unwrap();
    assert!(approved.approved_at.is_some());

    eprintln!("--- application log");
    for l in log_lines(&a) {
        eprintln!("  {l}");
    }
    let mut seen = Vec::new();
    while let Ok(Some(item)) =
        tokio::time::timeout(Duration::from_millis(50), t.events.next()).await
    {
        if let StreamItem::Event(e) = item {
            match &e.event {
                Event::AppUpdated(x) if x.id == id => seen.push(format!(
                    "app.updated {:?}/{:?} needs={:?}",
                    x.status,
                    x.stage,
                    x.needs.iter().map(|n| n.kind).collect::<Vec<_>>()
                )),
                Event::NeedRaised { need, .. } => seen.push(format!("need.raised {:?}", need.kind)),
                Event::NeedCleared { .. } => seen.push("need.cleared".into()),
                other => seen.push(other.name().to_string()),
            }
        }
    }
    eprintln!("--- events");
    for s in &seen {
        eprintln!("  {s}");
    }
    eprintln!(
        "--- timings: cold start {cold_ms} ms; link to version {} ms; to ready {} ms; to submitted {} ms",
        t_version.as_millis(),
        t_ready.as_millis(),
        t_submitted.as_millis()
    );

    // A second posting with the same keywords: Reuse, no agent call, no new version.
    let versions_before = t.host.ctx.store().unwrap().versions().unwrap().len();
    let added = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![second.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap();
    let id2 = added.added[0].id.clone();
    let b = t
        .wait_app(&id2, "ready to submit (reused)", |b| {
            b.status == AppStatus::ReadyToSubmit
        })
        .await;
    assert_eq!(b.tailor_step, Some(TailorStep::Reuse));
    assert_eq!(b.version_id.as_deref(), Some(version_id.as_str()));
    assert_eq!(
        t.host.ctx.store().unwrap().versions().unwrap().len(),
        versions_before
    );
    assert_eq!(agent.run_count(), 0, "no agent call");
    assert_eq!(server.posts().len(), 1);
    t.client
        .call::<methods::AppsStop>(StopParams {
            application_id: id2.clone(),
            reason: None,
        })
        .await
        .unwrap();

    t.shutdown().await;
    assert!(
        profile.processes().is_empty(),
        "Chrome left running on the profile"
    );
    let runs = std::fs::read_dir(dir.path().join("runs")).unwrap().count();
    assert_eq!(runs, 0, "no run folder is left");
}
