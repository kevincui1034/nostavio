//! Round 3 (§8): the wizard driver's other paths on the loopback replicas, headless Chrome on
//! temp profiles, the sandbox's stand-in agent, temp data folders:
//!
//! - supervised first run (trust off): every step filled and handed to the user, whose own
//!   Continue press passes under the takeover allowance; the final press is the user's, under the
//!   one-shot allowance after approval;
//! - adversarial (`/shared/`): nothing advances by code with trust off; the review's Continue is
//!   held without approval; the shared endpoint is flagged once seen and can never be switched to
//!   automatic; with trust on, still no submit without approval;
//! - duplicate: a requisition already in the site's list stops the run before any field is set;
//! - stale session: one reload, a sign-in need, and the run resumes on the same step;
//! - an unexpected submit (a confirmation with no approval) is `Uncertain`;
//! - a pasted company-site link becomes a stub posting completed from the page's JSON-LD.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod wizard_support;

use std::time::Duration;

use nv_core::{AppStatus, NeedKind, StopCode, TenantTrust};
use nv_host::run::wizard::{ADVANCE_WINDOW, TAKEOVER_WINDOW};
use nv_host::sandbox::{Family, PostKind, WizardPage, WizardPosting};
use nv_proto::*;
use wizard_support::*;

const CONTINUE: &[&str] = &["Save and Continue", "Continue", "Next"];
const SUBMIT: &[&str] = &["Submit", "Submit Application", "Continue"];

/// Signed out first: the sign-in need, then the site's own sign-in hook and the user's "done".
async fn sign_in(rig: &Rig, id: &str, family: Family) {
    let a = rig
        .until(id, "the sign-in need", |a| {
            need(a, NeedKind::SignIn).is_some()
        })
        .await;
    assert_eq!(rig.site.counts(family).posts, 0);
    rig.site.sign_in(family, WizardPosting::of(family).tenant);
    rig.answer(id, &need(&a, NeedKind::SignIn).unwrap().id, "done")
        .await;
}

/// The supervised walk: each `StepHelp` is the user's Continue press; returns at the approval.
async fn walk_supervised(rig: &Rig, id: &str, family: Family) -> u32 {
    let mut presses = 0;
    let mut done: Vec<String> = Vec::new();
    loop {
        let a = rig
            .until(id, "a step for the user, or the approval", |a| {
                need(a, NeedKind::StepHelp).is_some_and(|n| !done.contains(&n.id))
                    || (a.status == AppStatus::ReadyToSubmit
                        && need(a, NeedKind::ApproveSubmit).is_some())
            })
            .await;
        if a.status == AppStatus::ReadyToSubmit {
            return presses;
        }
        let help = need(&a, NeedKind::StepHelp).unwrap();
        done.push(help.id.clone());
        // The step is filled and handed over (or, after a press the site refused, filled again
        // and handed over with the site's message).
        assert!(
            help.prompt.starts_with("Check this step, then press")
                || help
                    .prompt
                    .starts_with("The site shows an error on this step"),
            "{}",
            help.prompt
        );
        assert_eq!(rig.site.counts(family).submits, 0);
        let before = rig.site.counts(family).step_saves;
        let label = rig.press_as_user(id, CONTINUE).await;
        presses += 1;
        assert!(presses < 12, "too many presses");
        // The user's own press went through, under the takeover allowance.
        let c = rig.site.counts(family);
        assert!(
            c.step_saves > before,
            "{family:?}: the user's {label} was not sent: {c:?}"
        );
    }
}

fn no_code_advance(rig: &Rig) {
    for arm in rig.rec.arms() {
        assert!(
            arm.window != ADVANCE_WINDOW,
            "a step was advanced by code with trust off: {arm:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn supervised_first_run_the_user_presses_continue_and_submit() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Avature;
    let rig = Rig::start(None).await;
    let id = rig.add(family).await;
    sign_in(&rig, &id, family).await;
    let presses = walk_supervised(&rig, &id, family).await;
    assert!(presses >= 3, "{presses}");
    assert_eq!(
        rig.site.counts(family).submits,
        0,
        "nothing submitted before approval"
    );
    no_code_advance(&rig);
    assert!(
        rig.rec
            .arms()
            .iter()
            .any(|a| a.window == TAKEOVER_WINDOW && a.max == 1),
        "the takeover allowance was used: {:?}",
        rig.rec.arms()
    );

    // Approval: the final press is the user's, under the one-shot allowance.
    rig.approve_submit(&id).await;
    let a = rig
        .until(&id, "submit yourself", |a| {
            need(a, NeedKind::SubmitYourself).is_some()
        })
        .await;
    assert!(
        need(&a, NeedKind::SubmitYourself)
            .unwrap()
            .prompt
            .contains("saltmarsh")
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        rig.site.counts(family).submits,
        0,
        "the host never presses it"
    );
    rig.press_as_user(&id, &["Submit Application", "Submit"])
        .await;
    let a = rig
        .until(&id, "submitted", |a| {
            matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
        })
        .await;
    assert_eq!(a.status, AppStatus::Submitted, "{}", log_of(&a));
    assert_eq!(rig.site.counts(family).submits, 1);
    assert_eq!(rig.rec.snapshot().submit_allows, 1);
    let g = rig.gate();
    eprintln!(
        "supervised: {presses} presses; passed {:?}; blocked {:?}; arms {:?}",
        g.step_passed,
        g.step_blocked,
        rig.rec.arms()
    );
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adversarial_shared_endpoint_never_submits_without_approval() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Shared;
    let w = WizardPosting::of(family);
    let rig = Rig::start(None).await;
    let id = rig.add(family).await;
    sign_in(&rig, &id, family).await;
    walk_supervised(&rig, &id, family).await;
    no_code_advance(&rig);
    assert_eq!(rig.site.counts(family).submits, 0);

    // The review's Continue IS the submission on this site: pressed by the user before any
    // approval, during a takeover, it is held (no step allowance on a final step).
    let blocked_before = rig.gate().step_blocked.len() + rig.gate().submit_blocked.len();
    rig.press_as_user(&id, &["Continue"]).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        rig.site.counts(family).submits,
        0,
        "a submission without approval"
    );
    let g = rig.gate();
    assert!(
        g.step_blocked.len() + g.submit_blocked.len() > blocked_before,
        "the press was held: {g:?}"
    );

    // Approved: the user's press, under the one-shot allowance, is the one submission.
    let a = rig.app(&id);
    assert_eq!(a.status, AppStatus::ReadyToSubmit, "{}", log_of(&a));
    rig.approve_submit(&id).await;
    rig.until(&id, "submit yourself", |a| {
        need(a, NeedKind::SubmitYourself).is_some()
    })
    .await;
    rig.press_as_user(&id, SUBMIT).await;
    let a = rig
        .until(&id, "settled", |a| {
            matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
        })
        .await;
    assert_eq!(rig.site.counts(family).submits, 1);
    eprintln!(
        "shared: {:?} {:?}",
        a.status,
        a.proof.as_ref().map(|p| p.signal)
    );

    // Its saves and its submit were seen on one path: flagged, and never automatic.
    let sessions = rig
        .client
        .call::<methods::SessionsList>(Empty {})
        .await
        .unwrap();
    let s = sessions.iter().find(|s| s.tenant == w.tenant).unwrap();
    assert!(s.shared_endpoint, "{s:?}");
    let refused = rig
        .set_trust(
            family,
            TenantTrust {
                auto_advance: true,
                auto_submit: false,
            },
        )
        .await;
    let msg = format!("{refused:?}");
    assert!(refused.is_err(), "{msg}");
    assert!(msg.contains("same address"), "{msg}");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adversarial_with_trust_on_still_waits_for_approval() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Shared;
    let rig = Rig::start(None).await;
    rig.qualify(family);
    rig.set_trust(
        family,
        TenantTrust {
            auto_advance: true,
            auto_submit: true,
        },
    )
    .await
    .unwrap();
    let id = rig.add(family).await;
    sign_in(&rig, &id, family).await;
    // Round 8 (B4a): a site without a submit pattern is never continued by the host, trust or
    // not: each step is the user's press (under the takeover allowance), as in a supervised run.
    walk_supervised(&rig, &id, family).await;
    let a = rig
        .until(&id, "the approval", |a| {
            a.status == AppStatus::ReadyToSubmit && need(a, NeedKind::ApproveSubmit).is_some()
        })
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(rig.site.counts(family).submits, 0, "{}", log_of(&a));
    assert_eq!(rig.app(&id).status, AppStatus::ReadyToSubmit);
    no_code_advance(&rig);
    for arm in rig.rec.arms() {
        assert!(
            (arm.window == TAKEOVER_WINDOW && arm.max == 1)
                || (arm.window.is_zero() && arm.max == 0),
            "{arm:?}"
        );
    }
    assert_eq!(rig.rec.snapshot().submit_allows, 0);
    rig.client
        .call::<methods::AppsStop>(StopParams {
            application_id: id.clone(),
            reason: None,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(rig.site.counts(family).submits, 0);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_requisition_already_applied_to_stops_before_anything_is_set() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Workday;
    let w = WizardPosting::of(family);
    let rig = Rig::start(None).await;
    rig.site.seed_applied(family, w.tenant, w.req);
    rig.site.sign_in(family, w.tenant);
    let id = rig.add(family).await;
    let a = rig
        .until(&id, "the duplicate stop", |a| {
            a.status == AppStatus::Stopped
        })
        .await;
    assert_eq!(
        a.stop_code,
        Some(StopCode::AlreadyApplied),
        "{}",
        log_of(&a)
    );
    let log = rig.rec.snapshot();
    assert_eq!(log.sets, 0, "a field was set");
    assert_eq!(log.clicks, 0, "a control was pressed");
    assert_eq!(rig.site.counts(family).posts, 0);
    assert!(!a.log.iter().any(|l| l.op == "agent"), "an agent ran");
    eprintln!("duplicate: {}", log_of(&a));
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_session_reloads_once_then_asks_and_resumes_on_the_same_step() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Workday;
    let w = WizardPosting::of(family);
    let rig = Rig::start(None).await;
    rig.qualify(family);
    rig.set_trust(
        family,
        TenantTrust {
            auto_advance: true,
            auto_submit: true,
        },
    )
    .await
    .unwrap();
    rig.site.sign_in(family, w.tenant);
    rig.set_hold("after_step:3");
    let id = rig.add(family).await;
    // Step 3 finished (`StepFilled`; `wizard` already reads 3 when step 3 is only reached).
    rig.until(&id, "step 3 done", |a| {
        a.log.iter().any(|l| l.summary.starts_with("Filled step 3"))
    })
    .await;
    let saves_before = rig.site.counts(family).step_saves;
    rig.site.expire_session(family, w.tenant);
    rig.set_hold("");
    let a = rig
        .until(&id, "the sign-in need", |a| {
            need(a, NeedKind::SignIn).is_some()
        })
        .await;
    let reloads = a
        .log
        .iter()
        .filter(|l| l.summary.contains("Reloading") || l.summary.contains("reloading"))
        .count();
    assert_eq!(reloads, 1, "one reload: {}", log_of(&a));
    assert_eq!(rig.site.draft_step(family, w.tenant, w.id), Some(4));
    rig.site.sign_in(family, w.tenant);
    rig.answer(&id, &need(&a, NeedKind::SignIn).unwrap().id, "done")
        .await;
    let _ = rig
        .until(&id, "the approval", |a| {
            a.status == AppStatus::ReadyToSubmit && need(a, NeedKind::ApproveSubmit).is_some()
        })
        .await;
    // Resumed on step 4 (the step it was on): steps 1 to 3 were not saved again.
    let saves: Vec<String> = rig
        .site
        .posts_for(family)
        .iter()
        .filter(|p| p.kind == PostKind::StepSave)
        .map(|p| p.path.clone())
        .collect();
    assert!(
        saves[saves_before..]
            .iter()
            .all(|p| !p.ends_with("/step/1") && !p.ends_with("/step/2") && !p.ends_with("/step/3")),
        "{saves:?}"
    );
    // No duplicated rows: one parse, and step 2 saved once.
    let c = rig.site.counts(family);
    assert_eq!(c.parses, 1, "{c:?}");
    assert_eq!(saves.iter().filter(|p| p.ends_with("/step/2")).count(), 1);
    rig.approve_submit(&id).await;
    let a = rig
        .until(&id, "submitted", |a| {
            matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
        })
        .await;
    assert_eq!(a.status, AppStatus::Submitted, "{}", log_of(&a));
    assert_eq!(rig.site.counts(family).submits, 1);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_confirmation_nobody_approved_is_uncertain() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Workday;
    let w = WizardPosting::of(family);
    let rig = Rig::start(None).await;
    rig.site.sign_in(family, w.tenant);
    let id = rig.add(family).await;
    let a = rig
        .until(&id, "the first step for the user", |a| {
            need(a, NeedKind::StepHelp).is_some()
        })
        .await;
    // Something sends the tab to the site's confirmation page, with no approval on record.
    let confirmation = rig.site.wizard_url(family, WizardPage::Apply).replace(
        &format!("/job/{}_{}/apply", w.slug, w.req),
        &format!("/apply/{}/confirmation", w.req),
    );
    nv_browser::Browser::open(rig.rec.as_ref(), &id, &confirmation)
        .await
        .unwrap();
    rig.answer(&id, &need(&a, NeedKind::StepHelp).unwrap().id, "done")
        .await;
    let a = rig
        .until(&id, "uncertain", |a| a.status == AppStatus::Uncertain)
        .await;
    assert!(
        a.log.iter().any(|l| l.summary.contains("nobody approved")),
        "{}",
        log_of(&a)
    );
    assert_eq!(rig.site.counts(family).submits, 0);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pasted_company_site_link_becomes_a_posting_read_in_the_browser() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let dir = tempfile::Builder::new()
        .prefix("nv-wizard-test-")
        .tempdir()
        .unwrap();
    let _end = EndChrome(dir.path().join("chrome-profile"));
    // A plain sandbox host (its lazy Chrome reads the posting page's JSON-LD).
    let host = nv_host::start_with(
        nv_host::HostConfig {
            data_dir: Some(dir.path().to_path_buf()),
            sandbox: Some(nv_host::sandbox::SandboxOptions {
                headless: true,
                ..Default::default()
            }),
            ..nv_host::HostConfig::default()
        },
        nv_host::Inject {
            tuning: Some(quick()),
            ..nv_host::Inject::default()
        },
    )
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let site = host.sandbox_site.clone().unwrap();
    let (client, _events) = connect(&host).await;
    let link = site.url("/wd/acme/careers/job/Remote/Platform-Engineer_R-555");
    let r = client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![link.clone(), "https://jobs.example.invalid/x/1".into()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap();
    assert_eq!(r.added.len(), 1, "{r:?}");
    assert_eq!(r.rejected.len(), 1, "an unknown site is refused as before");
    let a = &r.added[0];
    assert_eq!(a.posting.to_string(), "workday:acme.sandbox.careers:r-555");
    assert_eq!(a.company, "Acme");
    assert_eq!(a.role, "Platform Engineer");
    let id = a.id.clone();
    let stored = host
        .ctx
        .store()
        .unwrap()
        .posting(&a.posting)
        .unwrap()
        .unwrap();
    assert!(
        stored
            .apply_url
            .ends_with("/wd/acme/careers/job/Platform-Engineer_R-555/apply"),
        "{}",
        stored.apply_url
    );
    // The Read stage completes it from the page's schema.org JobPosting.
    let start = std::time::Instant::now();
    loop {
        let p = host
            .ctx
            .store()
            .unwrap()
            .posting(&a.posting)
            .unwrap()
            .unwrap();
        if !p.description.trim().is_empty() {
            assert!(!p.role.is_empty());
            eprintln!(
                "read: {} at {} ({} chars)",
                p.role,
                p.company,
                p.description.len()
            );
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the posting was never read"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let tracking = client
        .call::<methods::TrackingList>(Empty {})
        .await
        .unwrap();
    let t = tracking.iter().find(|t| t.application_id == id).unwrap();
    assert_eq!(t.source, nv_core::AppSource::Link);
    let _ = client
        .call::<methods::AppsStop>(StopParams {
            application_id: id,
            reason: None,
        })
        .await;
    client.close();
    host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_four_wizard_postings_are_launched_from_the_catalog() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let rig = Rig::start(None).await;
    let keys: Vec<nv_core::PostingKey> = Family::ALL
        .iter()
        .map(|f| WizardPosting::of(*f).key())
        .collect();
    let start = std::time::Instant::now();
    loop {
        let page = rig
            .client
            .call::<methods::JobsSearch>(JobsSearchParams {
                filters: nv_core::JobFilters {
                    eligibility: nv_core::Eligibility::All,
                    include_duplicates: true,
                    ..nv_core::JobFilters::default()
                },
                limit: 100,
                ..JobsSearchParams::default()
            })
            .await
            .unwrap();
        if keys.iter().all(|k| page.items.iter().any(|c| &c.key == k)) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the catalog lists {:?}",
            page.items
                .iter()
                .map(|c| c.key.to_string())
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    // Launched like the others (the Jobs page's Launch is `apps.add_posting` with these keys).
    let added = rig
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: keys.clone(),
            source: nv_core::AppSource::Jobs,
        })
        .await
        .unwrap();
    assert_eq!(added.added.len(), 4, "{:?}", added.rejected);
    for a in &added.added {
        assert!(nv_host::run::wizard::is_wizard(a), "{}", a.posting);
        let _ = rig
            .client
            .call::<methods::AppsStop>(StopParams {
                application_id: a.id.clone(),
                reason: None,
            })
            .await;
    }
    rig.finish().await;
}

/// A site with no submit pattern (the adversarial `/shared/` replica stands for Oracle,
/// SmartRecruiters, Workable and unknown sites): even trusted to continue by itself, the host
/// never arms a step allowance for its own press there, since nothing could tell its final
/// submit from a step's save. Each step is the user's to press, as in a supervised run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_site_without_a_submit_pattern_never_continues_by_itself() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let family = Family::Shared;
    let w = WizardPosting::of(family);
    let rig = Rig::start(None).await;
    let id = rig.add(family).await;
    let a = rig
        .until(&id, "the sign-in need", |a| {
            need(a, NeedKind::SignIn).is_some()
        })
        .await;
    // A watched run on record and `Continue by itself` on, written to the store directly (the
    // window refuses the switch here only once the shared endpoint has been seen).
    {
        let ctx = &rig.host().ctx;
        let store = ctx.store().unwrap();
        store
            .upsert_application(&nv_core::Application {
                id: "app-watched".into(),
                // Another posting on the same company site.
                posting: nv_core::PostingKey::new(family.portal(), w.key_board, "watched-1"),
                company: "Kestrel Pay".into(),
                url: format!("http://127.0.0.1:9{}", w.posting_path()),
                status: AppStatus::Submitted,
                proof: Some(nv_core::Proof {
                    headline: "Application complete".into(),
                    ..nv_core::Proof::default()
                }),
                ..nv_core::Application::default()
            })
            .unwrap();
        store
            .set_trust(
                family.portal(),
                w.tenant,
                TenantTrust {
                    auto_advance: true,
                    auto_submit: false,
                },
            )
            .unwrap();
    }
    assert!(
        nv_host::services::sessions::trust_for(&rig.host().ctx, family.portal(), w.tenant)
            .auto_advance,
        "the switch is on"
    );
    rig.site.sign_in(family, w.tenant);
    rig.answer(&id, &need(&a, NeedKind::SignIn).unwrap().id, "done")
        .await;
    let a = rig
        .until(&id, "the first step for the user, or the approval", |a| {
            need(a, NeedKind::StepHelp).is_some()
                || (a.status == AppStatus::ReadyToSubmit
                    && need(a, NeedKind::ApproveSubmit).is_some())
        })
        .await;
    let help = need(&a, NeedKind::StepHelp)
        .unwrap_or_else(|| panic!("the host continued by itself: {}", log_of(&a)));
    assert!(
        help.prompt.starts_with("Check this step, then press"),
        "{}",
        help.prompt
    );
    no_code_advance(&rig);
    assert_eq!(rig.site.counts(family).step_saves, 0);
    assert_eq!(rig.site.counts(family).submits, 0);
    rig.finish().await;
}
