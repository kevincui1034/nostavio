//! Round 3 (§8): the wizard driver end to end on the three real-shaped replicas (Workday-like,
//! careers-site-like, iCIMS-like), with the company site trusted to continue and to submit on
//! approval. Headless Chrome on a temp profile (loopback only), the sandbox's replica site, its
//! stand-in agent, a temp data folder. For each:
//!
//! - signed out: a `SignIn` need names the company site, and the site received zero posts;
//! - after `Site::sign_in`: the run resumes, the parser's faults are corrected, every step is
//!   filled and advanced, the review is reached, `ApproveSubmit` is raised with ZERO submits;
//!   after approval exactly ONE submit arrives and the application is `Submitted`;
//! - across the run: every step save passed (no `StepBlocked`), no password field was ever set,
//!   no key was ever sent, and every step allowance had one of the driver's two shapes.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod wizard_support;

use std::time::{Duration, Instant};

use nv_core::{AppStatus, ConfirmSignal, NeedKind, TenantTrust};
use nv_host::run::wizard::{ADVANCE_WINDOW, UPLOAD_WINDOW};
use nv_host::sandbox::{Family, PostKind, WizardPosting};
use wizard_support::*;

const TRUSTED: TenantTrust = TenantTrust {
    auto_advance: true,
    auto_submit: true,
};

async fn end_to_end(family: Family) {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let started = Instant::now();
    let rig = Rig::start(None).await;
    let w = WizardPosting::of(family);
    rig.qualify(family);
    rig.set_trust(family, TRUSTED).await.unwrap();
    let id = rig.add(family).await;

    // Signed out: the sign-in need names the company site; nothing was posted.
    let a = rig
        .until(&id, "the sign-in need", |a| {
            need(a, NeedKind::SignIn).is_some()
        })
        .await;
    let sign_in = need(&a, NeedKind::SignIn).unwrap();
    assert!(sign_in.prompt.contains(w.tenant), "{}", sign_in.prompt);
    assert_eq!(
        rig.site.counts(family).posts,
        0,
        "{family:?}: a post while signed out"
    );

    // The user signs in (the site's own hook stands in for the person) and says so.
    rig.site.sign_in(family, w.tenant);
    rig.answer(&id, &sign_in.id, "done").await;

    // Every step filled and advanced; the review reached; approval asked; nothing submitted.
    let a = rig
        .until(&id, "the submit approval", |a| {
            a.status == AppStatus::ReadyToSubmit && need(a, NeedKind::ApproveSubmit).is_some()
        })
        .await;
    let c = rig.site.counts(family);
    assert_eq!(c.submits, 0, "{family:?}: a submit before approval");
    assert!(c.step_saves >= 1, "{family:?}: {c:?}");
    let wiz = a.wizard.clone().unwrap();
    eprintln!(
        "{family:?}: review reached at {wiz:?} after {:?}; {c:?}",
        started.elapsed()
    );

    rig.approve_submit(&id).await;
    let a = rig
        .until(&id, "submitted", |a| {
            matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
        })
        .await;
    assert_eq!(a.status, AppStatus::Submitted, "{}", log_of(&a));
    tokio::time::sleep(Duration::from_millis(800)).await;
    let c = rig.site.counts(family);
    assert_eq!(c.submits, 1, "{family:?}: exactly one submit: {c:?}");
    assert_eq!(c.sign_ins, 0, "the app never signs in itself");
    let proof = a.proof.clone().unwrap();
    assert_eq!(proof.host, "127.0.0.1");
    eprintln!("{family:?}: proof {:?} '{}'", proof.signal, proof.headline);
    if family == Family::Avature {
        // The site answers with a talent-network prompt, not a phrase: its own list confirms.
        assert_eq!(proof.signal, ConfirmSignal::ApplicationsList, "{proof:?}");
    }

    // Across the run.
    let g = rig.gate();
    assert!(
        g.step_blocked.is_empty(),
        "{family:?}: held step saves {:?}",
        g.step_blocked
    );
    let log = rig.rec.snapshot();
    assert_eq!(log.password_sets, 0, "a password field was set");
    assert!(log.keys.is_empty(), "keys were sent: {:?}", log.keys);
    for arm in &log.arms {
        let ok = (arm.window == ADVANCE_WINDOW && arm.max == 1)
            || (arm.window == UPLOAD_WINDOW && arm.max == 2)
            || (arm.window.is_zero() && arm.max == 0);
        assert!(ok, "an unexpected step allowance: {arm:?}");
    }
    assert_eq!(log.submit_allows, 1, "one submit allowance");
    if family == Family::Workday {
        parser_faults_corrected(&rig);
        // Round 7: unfamiliar questions (the self-identify step's disability box) are asked of
        // the user directly; the agent is never asked (before round 7 the stand-in relayed them).
        assert!(
            !a.log.iter().any(|l| l.op == "agent"),
            "the agent was asked: {}",
            log_of(&a)
        );
        assert!(
            !a.usage.by_step.contains_key("fill"),
            "{:?}",
            a.usage.by_step
        );
    }
    let posts = rig.site.posts_for(family);
    assert!(
        posts.iter().all(|p| p.kind != PostKind::Other),
        "{:?}",
        posts.iter().map(|p| (&p.path, p.kind)).collect::<Vec<_>>()
    );
    eprintln!(
        "{family:?}: {} posts {:?}; gate passed {:?}; total {:?}",
        posts.len(),
        posts
            .iter()
            .map(|p| (p.method.clone(), p.path.clone(), p.kind))
            .collect::<Vec<_>>(),
        g.step_passed,
        started.elapsed()
    );
    eprintln!("{}", log_of(&a));
    rig.finish().await;
}

/// The Workday-like parse's deliberate faults, as the site saved step 2: the mangled company
/// fixed, the invented employer row deleted, the missing real job added, the degree moved out
/// of the field-of-study box.
fn parser_faults_corrected(rig: &Rig) {
    let id = nv_core::demo::workspace().view.identity;
    let save = rig
        .site
        .posts_for(Family::Workday)
        .into_iter()
        .rfind(|p| p.kind == PostKind::StepSave && p.path.ends_with("/step/2"))
        .expect("step 2 was saved");
    let body: serde_json::Value = serde_json::from_slice(&save.body).unwrap();
    let fields = &body["fields"];
    let work = fields["work"].as_array().unwrap();
    let companies: Vec<&str> = work.iter().filter_map(|r| r["company"].as_str()).collect();
    let real: Vec<&str> = id.experiences.iter().map(|e| e.company.as_str()).collect();
    assert_eq!(
        work.len(),
        real.len(),
        "one row per real job: {companies:?}"
    );
    for c in &real {
        assert!(companies.contains(c), "{c} missing from {companies:?}");
    }
    assert!(companies.iter().all(|c| !c.contains('|')), "{companies:?}");
    assert!(
        !companies.contains(&"Harbor Lantern"),
        "the invented row stayed"
    );
    assert!(
        work.iter()
            .all(|r| !r["title"].as_str().unwrap_or("").is_empty()),
        "{work:?}"
    );
    let edu = fields["edu"].as_array().unwrap();
    assert!(!edu.is_empty());
    for e in edu {
        let degree = e["degree"].as_str().unwrap_or("");
        let field = e["field"].as_str().unwrap_or("");
        assert!(!degree.is_empty(), "the degree was moved: {e}");
        assert!(
            !field.contains("B.S.") && !field.contains("Bachelor"),
            "{e}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn workday_like_end_to_end() {
    end_to_end(Family::Workday).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn careers_site_like_end_to_end() {
    end_to_end(Family::Avature).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn icims_like_end_to_end() {
    end_to_end(Family::Icims).await;
}
