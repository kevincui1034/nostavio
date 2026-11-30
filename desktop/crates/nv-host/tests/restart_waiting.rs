//! An application waiting on the user when the host stops (an update, a reboot, a crash), and a
//! new host on the same data folder and the same replica site. Headless Chrome on a temp profile
//! (loopback only), the sandbox's replicas and stand-in agent, a temp data folder; everything is
//! fictional and on 127.0.0.1.
//!
//! - Ready to send on a single-page form: at approval the form is filled again EXACTLY as
//!   approved (rule and user answers, the résumé upload, a field the agent placed, an answer
//!   chosen for the user and then changed), with no agent run, and sent once; a form that
//!   changed on the site meanwhile is not sent (not confirmed, the differing field named); a
//!   restart in the middle of that refill sends nothing.
//! - Ready to send on a multi-step site: the approval is not used; the form is walked again,
//!   a fresh approval is asked for with a note, and only that approval sends (once); a restart
//!   in the middle of the walk is safe.
//! - Taken over when the host stopped (a sign-in, a "finish this step"): the takeover ends at
//!   recovery, the need stays, answering it fills the form again; recovery run twice changes
//!   nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod wizard_support;

use std::time::{Duration, Instant};

use nv_core::{AiPosition, AnswerMode, AppStatus, Application, NeedKind, RowSource, TenantTrust};
use nv_host::run::wizard::HOLD_KV;
use nv_host::sandbox::{Family, Replica, WizardPosting};
use nv_host::services::runloop::{FILLED_AGAIN_NOTE, TAKEOVER_ENDED_AT_RESTART};
use nv_proto::*;
use wizard_support::*;

/// One test at a time in this binary: a restart hands the replica site to the next host start
/// through one process-wide slot (`Site::reuse_for_next_start`), which a parallel test's start
/// would take.
static ONE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

const ON_CALL: &str = "Are you open to working on call one week in six?";

/// Clear the test hold in a stopped host's database (so the restarted host does not hold).
fn clear_hold(rig: &Rig) {
    let store = nv_store::Store::open(&rig.dir.join(nv_store::DB_FILE)).unwrap();
    store.kv_set(HOLD_KV, "").unwrap();
}

fn set_answers(rig: &Rig, mode: AnswerMode, unknown_fields: AiPosition) {
    let store = rig.host().ctx.store().unwrap();
    let mut s = store.get_settings().unwrap();
    s.answers = mode;
    s.ai_use.unknown_fields = unknown_fields;
    store.set_settings(&s, nv_core::Timestamp::now()).unwrap();
}

/// Add a single-page replica's demo posting (once the sandbox's sweep lists it).
async fn add_single(rig: &Rig, r: Replica) -> String {
    let key = nv_core::demo::workspace()
        .postings
        .iter()
        .find(|p| p.key.board == r.board())
        .unwrap()
        .key
        .clone();
    let listed = Instant::now();
    loop {
        let roles = rig
            .client
            .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
            .await
            .unwrap();
        if roles.items.iter().any(|x| x.posting.key == key) {
            break;
        }
        assert!(listed.elapsed() < Duration::from_secs(60));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let added = rig
        .client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![key],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    assert!(added.rejected.is_empty(), "{:?}", added.rejected);
    added.added[0].id.clone()
}

async fn ready(rig: &Rig, id: &str) -> Application {
    rig.until(id, "the submit approval", |a| {
        a.status == AppStatus::ReadyToSubmit && need(a, NeedKind::ApproveSubmit).is_some()
    })
    .await
}

/// Submissions the single-page replicas received.
fn single_submits(rig: &Rig) -> usize {
    rig.site.posts().iter().filter(|p| p.submit).count()
}

/// The single-page submissions' bodies, form-decoded enough to search.
fn submitted_body(rig: &Rig) -> String {
    rig.site
        .posts()
        .iter()
        .filter(|p| p.submit)
        .map(|p| {
            String::from_utf8_lossy(&p.body)
                .replace("%5B", "[")
                .replace("%5D", "]")
                .replace("%20", " ")
                .replace('+', " ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Stop the host as a crash would, and start a new one on the same folder and site.
async fn restart(rig: &mut Rig) {
    rig.stop_host().await;
    rig.restart(None).await;
}

fn fill_turns(a: &Application) -> u32 {
    a.usage.by_step.get("fill").map(|u| u.turns).unwrap_or(0)
}

/// After a restart at ready-to-send: no tab, approve, sent exactly once after an exact refill
/// with no agent run.
async fn approve_after_restart(rig: &Rig, id: &str) -> Application {
    let a = rig.app(id);
    assert_eq!(a.status, AppStatus::ReadyToSubmit, "{}", log_of(&a));
    assert!(need(&a, NeedKind::ApproveSubmit).is_some());
    assert!(rig.host().ctx.services.runloop.tab_for(id).is_none());
    let turns = fill_turns(&a);
    let agent_lines = a.log.iter().filter(|l| l.op == "agent").count();
    assert_eq!(single_submits(rig), 0);
    rig.approve_submit(id).await;
    let a = rig
        .until(id, "sent or not confirmed", |a| {
            matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
        })
        .await;
    assert_eq!(a.status, AppStatus::Submitted, "{}", log_of(&a));
    assert!(
        a.log.iter().any(|l| l.summary
            == "Filled the form again after a restart; it reads back exactly as you approved it."),
        "{}",
        log_of(&a)
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(single_submits(rig), 1, "exactly one submit");
    assert_eq!(fill_turns(&a), turns, "no agent run during the refill");
    assert_eq!(
        a.log.iter().filter(|l| l.op == "agent").count(),
        agent_lines,
        "no agent line during the refill: {}",
        log_of(&a)
    );
    a
}

// ---------------------------------------------------------------------------------------------
// Fix 1: single-page forms

/// (a) rule and user answers, and (d) the uploaded résumé, on the Lever and Greenhouse classic
/// replicas.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_page_form_is_filled_again_exactly_and_sent_once() {
    if !chrome_available() {
        return;
    }
    for replica in [Replica::Lever, Replica::GreenhouseClassic] {
        let _slot = ONE.acquire().await.unwrap();
        let mut rig = Rig::start(None).await;
        set_answers(&rig, AnswerMode::SemiManual, AiPosition::Follow);
        let id = add_single(&rig, replica).await;
        let before = ready(&rig, &id).await;
        let resume = before
            .answers
            .iter()
            .find(|a| a.section == nv_core::FillSection::Documents)
            .unwrap_or_else(|| panic!("{replica:?}: no résumé upload: {:#?}", before.answers))
            .clone();
        assert!(resume.answer.ends_with(".pdf"), "{}", resume.answer);
        if replica == Replica::Lever {
            // The user answered the on-call question (Ask me).
            assert!(
                before
                    .answers
                    .iter()
                    .any(|a| a.question == ON_CALL && a.source == RowSource::User),
                "{:#?}",
                before.answers
            );
        }
        restart(&mut rig).await;
        let a = approve_after_restart(&rig, &id).await;
        let body = submitted_body(&rig);
        assert!(
            body.contains(&resume.answer),
            "{replica:?}: the résumé was uploaded again"
        );
        assert_eq!(a.answers.len(), before.answers.len(), "{:#?}", a.answers);
        if replica == Replica::Lever {
            assert!(
                body.contains("[field1]\"\r\n\r\nYes\r\n"),
                "the user's answer"
            );
        }
        rig.finish().await;
    }
}

/// (b) a field only the agent could place (no label): set again by code from the stored answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_field_the_agent_placed_is_set_again_by_code() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let mut rig = Rig::start(None).await;
    set_answers(&rig, AnswerMode::Automatic, AiPosition::Automatic);
    rig.site.set_unlabelled_field(true);
    let id = add_single(&rig, Replica::Lever).await;
    let before = ready(&rig, &id).await;
    assert_eq!(fill_turns(&before), 1, "one agent run: {}", log_of(&before));
    let placed = before
        .answers
        .iter()
        .find(|a| a.question.starts_with("(no label) "))
        .unwrap_or_else(|| panic!("the agent's field: {:#?}", before.answers))
        .clone();
    assert!(placed.field_ref.is_some());
    restart(&mut rig).await;
    approve_after_restart(&rig, &id).await;
    let body = submitted_body(&rig);
    assert!(
        body.contains(&format!("[field2]\"\r\n\r\n{}\r\n", placed.answer)),
        "the agent's value was set again by code"
    );
    rig.finish().await;
}

/// (c) an answer chosen for the user, changed with `apps.edit_answer` before the restart: the
/// correction is set again (overriding the rule, whose answer differs).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_corrected_answer_chosen_for_you_is_set_again_as_corrected() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let mut rig = Rig::start(None).await;
    set_answers(&rig, AnswerMode::Automatic, AiPosition::Follow);
    let id = add_single(&rig, Replica::Lever).await;
    let a = ready(&rig, &id).await;
    let chosen = a.answers.iter().find(|x| x.question == ON_CALL).unwrap();
    assert_eq!(
        (chosen.answer.as_str(), chosen.source),
        ("Yes", RowSource::AnsweredForYou)
    );
    rig.client
        .call::<methods::AppsEditAnswer>(EditAnswerParams {
            application_id: id.clone(),
            question: ON_CALL.into(),
            value: "No".into(),
        })
        .await
        .unwrap();
    rig.stop_host().await;
    // The saved correction is gone from the library, so the rule pass chooses "Yes" again:
    // only the stored, approved answer can put "No" back.
    {
        let store = nv_store::Store::open(&rig.dir.join(nv_store::DB_FILE)).unwrap();
        let norm = nv_core::answers::normalize_question(ON_CALL);
        for x in store.answers_for(&norm).unwrap() {
            store.remove_answer(&x.id).unwrap();
        }
    }
    rig.restart(None).await;
    let a = approve_after_restart(&rig, &id).await;
    let on_call = a.answers.iter().find(|x| x.question == ON_CALL).unwrap();
    assert_eq!(
        (on_call.answer.as_str(), on_call.source),
        ("No", RowSource::User)
    );
    assert!(
        submitted_body(&rig).contains("[field1]\"\r\n\r\nNo\r\n"),
        "the correction was sent, not the rule's answer"
    );
    rig.finish().await;
}

/// (e) the form changed on the site in between (a new required field): nothing is sent, the
/// application is not confirmed, and the log names the field.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_form_that_changed_on_the_site_is_not_sent() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let mut rig = Rig::start(None).await;
    set_answers(&rig, AnswerMode::SemiManual, AiPosition::Follow);
    let id = add_single(&rig, Replica::Lever).await;
    ready(&rig, &id).await;
    rig.stop_host().await;
    rig.site.set_unlabelled_field(true);
    rig.restart(None).await;
    rig.approve_submit(&id).await;
    let a = rig
        .until(&id, "not confirmed", |a| a.status == AppStatus::Uncertain)
        .await;
    let line = a
        .log
        .iter()
        .find(|l| {
            l.summary
                .starts_with("After the restart the form could not be filled again")
        })
        .unwrap_or_else(|| panic!("{}", log_of(&a)));
    assert!(line.summary.contains("(no label) "), "{}", line.summary);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(single_submits(&rig), 0, "nothing was sent");
    assert_eq!(
        rig.rec.snapshot().submit_allows,
        0,
        "nothing was let through"
    );
    rig.finish().await;
}

/// A restart in the middle of the refill (the intent is written): `Uncertain`, nothing sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_during_the_refill_sends_nothing() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let mut rig = Rig::start(None).await;
    set_answers(&rig, AnswerMode::SemiManual, AiPosition::Follow);
    let id = add_single(&rig, Replica::Lever).await;
    ready(&rig, &id).await;
    restart(&mut rig).await;
    rig.set_hold("refill");
    rig.approve_submit(&id).await;
    rig.until(&id, "submitting with the intent written", |a| {
        a.status == AppStatus::Submitting && a.intent_written
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    rig.stop_host().await;
    clear_hold(&rig);
    rig.restart(None).await;
    let a = rig
        .until(&id, "uncertain after the restart", |a| {
            a.status == AppStatus::Uncertain
        })
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(single_submits(&rig), 0, "{}", log_of(&a));
    rig.finish().await;
}

// ---------------------------------------------------------------------------------------------
// Fix 2: multi-step sites

const TRUSTED: TenantTrust = TenantTrust {
    auto_advance: true,
    auto_submit: true,
};

async fn workday_ready(rig: &Rig) -> String {
    let family = Family::Workday;
    rig.qualify(family);
    rig.set_trust(family, TRUSTED).await.unwrap();
    rig.site.sign_in(family, WizardPosting::of(family).tenant);
    let id = rig.add(family).await;
    ready(rig, &id).await;
    assert_eq!(rig.site.counts(family).submits, 0);
    id
}

/// Approve until sent, counting approvals; the site must hold zero submits before the last one.
async fn approve_until_sent(rig: &Rig, id: &str) -> (Application, u32) {
    let family = Family::Workday;
    let mut approvals = 0;
    let mut approved: Vec<String> = Vec::new();
    loop {
        let a = rig
            .until(id, "an approval or the end", |a| {
                matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
                    || (a.status == AppStatus::ReadyToSubmit
                        && need(a, NeedKind::ApproveSubmit)
                            .is_some_and(|n| !approved.contains(&n.id)))
            })
            .await;
        if a.status != AppStatus::ReadyToSubmit {
            return (a, approvals);
        }
        assert_eq!(
            rig.site.counts(family).submits,
            0,
            "a submit before this approval"
        );
        approved.push(need(&a, NeedKind::ApproveSubmit).unwrap().id);
        approvals += 1;
        assert!(approvals < 5, "{}", log_of(&a));
        rig.approve_submit(id).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multi_step_site_is_walked_again_and_approved_again() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let family = Family::Workday;
    let mut rig = Rig::start(None).await;
    let id = workday_ready(&rig).await;
    let first = need(&rig.app(&id), NeedKind::ApproveSubmit).unwrap();
    restart(&mut rig).await;
    assert!(rig.host().ctx.services.runloop.tab_for(&id).is_none());

    // The approval given for the form that is gone is not used: the form is walked again.
    rig.approve_submit(&id).await;
    let a = rig.app(&id);
    assert!(
        matches!(a.status, AppStatus::Working | AppStatus::ReadyToSubmit),
        "{:?}\n{}",
        a.status,
        log_of(&a)
    );
    assert!(a.log.iter().any(|l| l.op == nv_core::flow::OP_REFILL));
    let a = rig
        .until(&id, "the fresh approval", |a| {
            a.status == AppStatus::ReadyToSubmit
                && need(a, NeedKind::ApproveSubmit).is_some_and(|n| n.id != first.id)
                && a.log.iter().any(|l| l.summary == FILLED_AGAIN_NOTE)
        })
        .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        rig.site.counts(family).submits,
        0,
        "nothing sent on the old approval"
    );
    assert_eq!(rig.rec.snapshot().submit_allows, 0);
    assert!(rig.host().ctx.services.runloop.tab_for(&id).is_some());
    assert_eq!(
        a.log
            .iter()
            .filter(|l| l.summary == FILLED_AGAIN_NOTE)
            .count(),
        1,
        "{}",
        log_of(&a)
    );

    // The fresh approval sends it, once.
    rig.approve_submit(&id).await;
    let a = rig
        .until(&id, "submitted", |a| {
            matches!(a.status, AppStatus::Submitted | AppStatus::Uncertain)
        })
        .await;
    assert_eq!(a.status, AppStatus::Submitted, "{}", log_of(&a));
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(rig.site.counts(family).submits, 1, "exactly one submit");
    assert_eq!(rig.rec.snapshot().submit_allows, 1);
    eprintln!("{}", log_of(&a));
    rig.finish().await;
}

/// A restart in the middle of the walk again (at the review, before it is reported ready):
/// the walk resumes, nothing is sent until a fresh approval, exactly once after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_during_the_walk_again_is_safe() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let family = Family::Workday;
    let mut rig = Rig::start(None).await;
    let id = workday_ready(&rig).await;
    restart(&mut rig).await;
    rig.set_hold("review_reached");
    rig.approve_submit(&id).await;
    rig.until(&id, "the review reached again", |a| {
        let refill = a.log.iter().rposition(|l| l.op == nv_core::flow::OP_REFILL);
        let review = a
            .log
            .iter()
            .rposition(|l| l.summary.starts_with("Reached the review step"));
        matches!((refill, review), (Some(r), Some(v)) if v > r)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let a = rig.app(&id);
    assert_eq!(a.status, AppStatus::Working, "{}", log_of(&a));
    assert!(
        need(&a, NeedKind::ApproveSubmit).is_none(),
        "the old approval was withdrawn"
    );
    rig.stop_host().await;
    clear_hold(&rig);
    rig.restart(None).await;
    let (a, approvals) = approve_until_sent(&rig, &id).await;
    assert_eq!(a.status, AppStatus::Submitted, "{}", log_of(&a));
    assert!(approvals >= 1);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(rig.site.counts(family).submits, 1, "exactly one submit");
    rig.finish().await;
}

// ---------------------------------------------------------------------------------------------
// Fix 3: a takeover stored when the host stopped

async fn take_over(rig: &Rig, id: &str) {
    rig.client
        .call::<methods::TabTakeoverStart>(AppIdParams {
            application_id: id.into(),
        })
        .await
        .unwrap();
    rig.until(id, "taken over", |a| a.taken_over).await;
}

/// After the restart: the takeover ended (once, logged), the need and the waiting state stay,
/// and recovery run again (in this host, and in a host after it) changes nothing.
async fn takeover_ended(rig: &mut Rig, id: &str, kind: NeedKind) -> nv_core::Need {
    let a = rig.app(id);
    assert!(!a.taken_over, "{}", log_of(&a));
    assert_eq!(a.status, AppStatus::NeedsYou, "{}", log_of(&a));
    assert!(a.held.is_empty());
    let n = need(&a, kind).unwrap_or_else(|| panic!("{kind:?} kept: {}", log_of(&a)));
    assert_eq!(
        a.log
            .iter()
            .filter(|l| l.summary == TAKEOVER_ENDED_AT_RESTART)
            .count(),
        1,
        "{}",
        log_of(&a)
    );
    // Recovery again in this host: nothing changes.
    let ctx = rig.host().ctx.clone();
    ctx.services.runloop.recover(&ctx).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.app(id), a, "a second recovery changed the application");
    // And in a host after it: the same waiting state, no second line.
    restart(rig).await;
    let b = rig.app(id);
    assert_eq!(
        (b.status, b.stage, b.taken_over, &b.needs, &b.held),
        (a.status, a.stage, a.taken_over, &a.needs, &a.held)
    );
    assert_eq!(
        b.log
            .iter()
            .filter(|l| l.summary == TAKEOVER_ENDED_AT_RESTART)
            .count(),
        1
    );
    n
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_takeover_at_a_sign_in_ends_at_the_restart() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let family = Family::Workday;
    let mut rig = Rig::start(None).await;
    rig.qualify(family);
    rig.set_trust(family, TRUSTED).await.unwrap();
    let id = rig.add(family).await;
    rig.until(&id, "the sign-in need", |a| {
        need(a, NeedKind::SignIn).is_some()
    })
    .await;
    take_over(&rig, &id).await;
    restart(&mut rig).await;
    let sign_in = takeover_ended(&mut rig, &id, NeedKind::SignIn).await;
    // The user signs in and says so: the form is filled again, to the approval.
    rig.site.sign_in(family, WizardPosting::of(family).tenant);
    rig.answer(&id, &sign_in.id, "done").await;
    ready(&rig, &id).await;
    assert!(rig.host().ctx.services.runloop.tab_for(&id).is_some());
    assert_eq!(rig.site.counts(family).submits, 0);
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
async fn a_takeover_at_finish_this_step_ends_at_the_restart() {
    if !chrome_available() {
        return;
    }
    let _slot = ONE.acquire().await.unwrap();
    let family = Family::Workday;
    let mut rig = Rig::start(None).await;
    // Supervised first run (trust off): every step is the user's to press.
    rig.site.sign_in(family, WizardPosting::of(family).tenant);
    let id = rig.add(family).await;
    rig.until(&id, "a step for the user", |a| {
        need(a, NeedKind::StepHelp).is_some()
    })
    .await;
    take_over(&rig, &id).await;
    restart(&mut rig).await;
    let help = takeover_ended(&mut rig, &id, NeedKind::StepHelp).await;
    assert!(rig.host().ctx.services.runloop.tab_for(&id).is_none());
    // `Done`: the form is opened and filled again, and the step handed back to the user.
    rig.answer(&id, &help.id, "done").await;
    let a = rig
        .until(&id, "the step filled again", |a| {
            need(a, NeedKind::StepHelp).is_some_and(|n| n.id != help.id)
        })
        .await;
    assert!(!a.taken_over);
    assert!(rig.host().ctx.services.runloop.tab_for(&id).is_some());
    assert_eq!(rig.site.counts(family).submits, 0);
    rig.finish().await;
}
