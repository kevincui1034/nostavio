//! Submit safety: every event from every status, and random event sequences. All data is
//! fictional; randomness is a fixed-seed generator (no clock, no OS randomness).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::collections::BTreeSet;

use nv_core::*;

fn at(n: i64) -> Timestamp {
    Timestamp::from_unix(1_800_000_000 + n)
}

fn base_app() -> Application {
    Application {
        id: "app-quarry".into(),
        posting: PostingKey::new(Portal::Lever, "quarrylane", "q-77"),
        company: "Quarry Lane".into(),
        role: "Backend Engineer".into(),
        location: "Remote (US)".into(),
        url: "https://jobs.example/quarrylane/q-77".into(),
        ..Application::default()
    }
}

fn need(id: &str, kind: NeedKind) -> Need {
    Need {
        id: id.into(),
        kind,
        prompt: "Fictional prompt".into(),
        field_label: Some("Fictional field".into()),
        options: Vec::new(),
        created: at(0),
        ..Need::default()
    }
}

fn plan(gaps: usize) -> TailorPlan {
    TailorPlan {
        step: if gaps > 0 {
            TailorStep::Assemble
        } else {
            TailorStep::Reuse
        },
        gap_requests: (0..gaps)
            .map(|i| GapRequest {
                keyword: format!("K{i}"),
                note_id: "note-q".into(),
                facts: vec![],
                replaces: None,
            })
            .collect(),
        ..TailorPlan::default()
    }
}

fn rendered(id: &str, is_new: bool) -> AppEvent {
    AppEvent::Rendered {
        version_id: id.into(),
        checks: DraftChecks::default(),
        is_new,
    }
}

fn intent_for(id: &str) -> AppEvent {
    AppEvent::IntentWritten {
        intent: SubmitIntent {
            application_id: id.into(),
            created: at(0),
            fingerprint: "f0".into(),
            grant_id: None,
        },
    }
}

fn proof() -> Proof {
    Proof {
        confirmation_id: None,
        submitted_at: at(0),
        host: "jobs.example".into(),
        resume_file: "sample.pdf".into(),
        answers: vec![],
        fingerprint: "f0".into(),
        headline: "Thanks for applying".into(),
        signal: ConfirmSignal::Page,
    }
}

/// A small budget, so random walks cross it and raise budget needs.
const BUDGET: Option<u64> = Some(1_000);

/// The answer a cooperative user gives to a need of this kind.
fn fitting_value(kind: NeedKind) -> &'static str {
    match kind {
        NeedKind::Budget => BUDGET_CONTINUE,
        NeedKind::Consent => CONSENT_AGREE,
        _ => "Yes",
    }
}

/// Exhaustive by construction: adding an `AppEvent` variant breaks this match.
fn variant(e: &AppEvent) -> usize {
    match e {
        AppEvent::Started => 0,
        AppEvent::PostingRead { .. } => 1,
        AppEvent::ReadFailed { .. } => 2,
        AppEvent::Planned { .. } => 3,
        AppEvent::GapsFilled { .. } => 4,
        AppEvent::Rendered { .. } => 5,
        AppEvent::RenderFailed { .. } => 6,
        AppEvent::VersionApproved { .. } => 7,
        AppEvent::FormFilled { .. } => 8,
        AppEvent::AgentFinished { .. } => 9,
        AppEvent::NeedRaised { .. } => 10,
        AppEvent::NeedAnswered { .. } => 11,
        AppEvent::ReadyToSubmit => 12,
        AppEvent::SubmitApproved { .. } => 13,
        AppEvent::IntentWritten { .. } => 14,
        AppEvent::SubmitConfirmed { .. } => 15,
        AppEvent::SubmitUnconfirmed { .. } => 16,
        AppEvent::Reconciled { .. } => 17,
        AppEvent::UsageReported { .. } => 18,
        AppEvent::Stop { .. } => 19,
        AppEvent::Retry => 20,
        AppEvent::TakeoverStarted => 21,
        AppEvent::TakeoverEnded => 22,
        AppEvent::Recovered { .. } => 23,
        AppEvent::StepFilled { .. } => 24,
        AppEvent::DuplicateFound { .. } => 25,
        AppEvent::UnexpectedSubmit { .. } => 26,
        AppEvent::StepReached { .. } => 27,
        AppEvent::FillAgain => 28,
    }
}
const VARIANTS: usize = 29;

fn step_filled() -> AppEvent {
    AppEvent::StepFilled {
        progress: WizardProgress {
            step: 3,
            of: Some(7),
            label: "My Experience".into(),
            tenant: "tenant.example".into(),
            ..WizardProgress::default()
        },
        answers: vec![],
    }
}

fn step_reached() -> AppEvent {
    AppEvent::StepReached {
        progress: WizardProgress {
            step: 1,
            of: Some(7),
            label: "My Information".into(),
            tenant: "tenant.example".into(),
            press: "Save and Continue".into(),
            ..WizardProgress::default()
        },
    }
}

/// Every event, with the payload variations that matter, for one application.
fn events_for(app: &Application) -> Vec<AppEvent> {
    let mut out = vec![
        AppEvent::Started,
        AppEvent::PostingRead {
            target: Target::default(),
        },
        AppEvent::ReadFailed {
            reason: "closed".into(),
        },
        AppEvent::Planned { plan: plan(0) },
        AppEvent::Planned { plan: plan(1) },
        AppEvent::GapsFilled { plan: plan(0) },
        rendered("v-1", false),
        rendered("v-2", true),
        AppEvent::RenderFailed {
            reason: "overflow".into(),
        },
        AppEvent::VersionApproved {
            version_id: app.version_id.clone().unwrap_or_else(|| "v-2".into()),
        },
        AppEvent::VersionApproved {
            version_id: "v-other".into(),
        },
        AppEvent::FormFilled {
            answers: vec![],
            unknown_fields: vec![],
        },
        AppEvent::FormFilled {
            answers: vec![],
            unknown_fields: vec!["Fictional field".into()],
        },
        AppEvent::AgentFinished { answers: vec![] },
        AppEvent::NeedAnswered {
            need_id: "no-such-need".into(),
            value: "Yes".into(),
            save: true,
        },
        AppEvent::ReadyToSubmit,
        AppEvent::SubmitApproved { grant_id: None },
        AppEvent::SubmitApproved {
            grant_id: Some("grant-q".into()),
        },
        intent_for(&app.id),
        intent_for("app-someone-else"),
        AppEvent::SubmitConfirmed { proof: proof() },
        AppEvent::SubmitUnconfirmed {
            reason: "no signal".into(),
        },
        AppEvent::Reconciled {
            submitted: true,
            proof: Some(proof()),
        },
        AppEvent::Reconciled {
            submitted: false,
            proof: None,
        },
        AppEvent::UsageReported {
            step: "fill".into(),
            usage: StepUsage {
                input: 10,
                ..StepUsage::default()
            },
            cost_usd: None,
        },
        AppEvent::Stop {
            reason: "user".into(),
        },
        AppEvent::Retry,
        AppEvent::TakeoverStarted,
        AppEvent::TakeoverEnded,
        AppEvent::Recovered {
            intent_without_proof: true,
        },
        AppEvent::Recovered {
            intent_without_proof: false,
        },
        step_filled(),
        step_reached(),
        AppEvent::DuplicateFound {
            evidence: "R-1 in the applications list".into(),
        },
        AppEvent::UnexpectedSubmit {
            evidence: "a post to the submit path".into(),
        },
        AppEvent::FillAgain,
    ];
    for kind in [
        NeedKind::Question,
        NeedKind::ApproveVersion,
        NeedKind::ApproveSubmit,
        NeedKind::Captcha,
        NeedKind::SignIn,
        NeedKind::SystemDialog,
        NeedKind::Budget,
        NeedKind::Consent,
        NeedKind::StepHelp,
    ] {
        out.push(AppEvent::NeedRaised {
            need: need(&format!("fresh-{kind:?}"), kind),
        });
    }
    for n in &app.needs {
        for value in ["Yes", fitting_value(n.kind), BUDGET_STOP, CONSENT_SKIP] {
            out.push(AppEvent::NeedAnswered {
                need_id: n.id.clone(),
                value: value.into(),
                save: true,
            });
        }
    }
    out
}

/// Drive a fresh application through `events`; every step must be accepted.
fn drive(events: &[AppEvent]) -> Application {
    let mut a = base_app();
    for (i, e) in events.iter().enumerate() {
        let (next, _) = step(&a, e.clone(), at(i as i64), None);
        assert_ne!(
            next.log.last().map(|l| l.op.as_str()),
            Some("ignored"),
            "fixture step {i} ({e:?}) was ignored: {:?}",
            next.log.last()
        );
        a = next;
    }
    a
}

fn cat(a: &[AppEvent], b: &[AppEvent]) -> Vec<AppEvent> {
    a.iter().chain(b).cloned().collect()
}

/// Named applications in every status and the sub-states that matter.
fn fixtures() -> Vec<(&'static str, Application)> {
    use AppEvent as E;
    let read = vec![E::Started];
    let tailor = cat(
        &read,
        &[E::PostingRead {
            target: Target::default(),
        }],
    );
    let planned = cat(&tailor, &[E::Planned { plan: plan(1) }]);
    let awaiting = cat(&planned, &[rendered("v-2", true)]);
    let needs_approval = cat(
        &awaiting,
        &[E::NeedRaised {
            need: need("n-ver", NeedKind::ApproveVersion),
        }],
    );
    let fill = cat(
        &tailor,
        &[E::Planned { plan: plan(0) }, rendered("v-1", false)],
    );
    let fill_taken = cat(&fill, &[E::TakeoverStarted]);
    let fill_held = cat(
        &fill_taken,
        &[E::FormFilled {
            answers: vec![],
            unknown_fields: vec!["Fictional field".into()],
        }],
    );
    let needs_fill = cat(
        &fill,
        &[E::NeedRaised {
            need: need("n-q", NeedKind::Question),
        }],
    );
    let ready = cat(
        &fill,
        &[E::FormFilled {
            answers: vec![],
            unknown_fields: vec![],
        }],
    );
    let ready_need = cat(
        &ready,
        &[E::NeedRaised {
            need: need("n-sub", NeedKind::ApproveSubmit),
        }],
    );
    let needs_submit = cat(
        &ready_need,
        &[E::NeedRaised {
            need: need("n-cap", NeedKind::Captcha),
        }],
    );
    let ready_taken = cat(&ready_need, &[E::TakeoverStarted]);
    let submitting = cat(&ready_need, &[E::SubmitApproved { grant_id: None }]);
    let submitting_taken = cat(&submitting, &[E::TakeoverStarted]);
    let intent = cat(&submitting, &[intent_for("app-quarry")]);
    let intent_need = cat(
        &intent,
        &[E::NeedRaised {
            need: need("n-cap2", NeedKind::Captcha),
        }],
    );
    let intent_taken = cat(&intent, &[E::TakeoverStarted]);
    let submitted = cat(&intent, &[E::SubmitConfirmed { proof: proof() }]);
    let uncertain = cat(
        &intent,
        &[E::SubmitUnconfirmed {
            reason: "none".into(),
        }],
    );
    let stopped = cat(
        &fill,
        &[E::Stop {
            reason: "user".into(),
        }],
    );
    // Round 3: a wizard mid-run, a step-help need, a sign-in need while reading, a duplicate.
    let wizard = cat(&fill, &[step_filled()]);
    let needs_step_help = cat(
        &wizard,
        &[E::NeedRaised {
            need: need("n-step", NeedKind::StepHelp),
        }],
    );
    let needs_at_read = cat(
        &read,
        &[E::NeedRaised {
            need: need("n-sign", NeedKind::SignIn),
        }],
    );
    let duplicate = cat(
        &fill,
        &[E::DuplicateFound {
            evidence: "R-1 · Submitted".into(),
        }],
    );
    let intent_step_help = cat(
        &intent,
        &[E::NeedRaised {
            need: need("n-step2", NeedKind::StepHelp),
        }],
    );
    vec![
        ("queued", base_app()),
        ("working_read", drive(&read)),
        ("working_tailor", drive(&tailor)),
        ("working_planned", drive(&planned)),
        ("working_awaiting_approval", drive(&awaiting)),
        ("needs_version_approval", drive(&needs_approval)),
        ("working_fill", drive(&fill)),
        ("working_fill_taken", drive(&fill_taken)),
        ("working_fill_held_taken", drive(&fill_held)),
        ("needs_question", drive(&needs_fill)),
        ("ready", drive(&ready)),
        ("ready_with_approval_need", drive(&ready_need)),
        ("needs_at_submit", drive(&needs_submit)),
        ("ready_taken", drive(&ready_taken)),
        ("submitting", drive(&submitting)),
        ("submitting_taken", drive(&submitting_taken)),
        ("submitting_intent", drive(&intent)),
        ("submitting_intent_need", drive(&intent_need)),
        ("submitting_intent_taken", drive(&intent_taken)),
        ("submitted", drive(&submitted)),
        ("uncertain", drive(&uncertain)),
        ("stopped", drive(&stopped)),
        ("working_fill_wizard", drive(&wizard)),
        ("needs_step_help", drive(&needs_step_help)),
        ("needs_at_read", drive(&needs_at_read)),
        ("stopped_duplicate", drive(&duplicate)),
        ("submitting_intent_step_help", drive(&intent_step_help)),
    ]
}

fn is_work(e: &Effect) -> bool {
    matches!(
        e,
        Effect::ReadPosting { .. }
            | Effect::PlanTailor
            | Effect::RequestGapFill { .. }
            | Effect::RenderVersion { .. }
            | Effect::FillForm { .. }
            | Effect::RunFillAgent { .. }
            | Effect::ApproveVersion { .. }
            | Effect::WriteSubmitIntent { .. }
            | Effect::AllowSubmit
            | Effect::PauseAutomation
            | Effect::ResumeAutomation
    )
}

fn drives_browser(e: &Effect) -> bool {
    matches!(
        e,
        Effect::ReadPosting { .. }
            | Effect::FillForm { .. }
            | Effect::RunFillAgent { .. }
            | Effect::AllowSubmit
    )
}

#[test]
fn every_event_from_every_status_is_safe() {
    let fixtures = fixtures();
    let statuses: BTreeSet<String> = fixtures
        .iter()
        .map(|(_, a)| format!("{:?}", a.status))
        .collect();
    assert_eq!(
        statuses.len(),
        AppStatus::ALL.len(),
        "every status is covered"
    );

    let now = at(10_000);
    let mut seen_variants = BTreeSet::new();
    let mut allow_count = 0;
    let mut checked = 0;
    for (name, pre) in &fixtures {
        for event in events_for(pre) {
            seen_variants.insert(variant(&event));
            let (post, fx) = step(pre, event.clone(), now, BUDGET);
            checked += 1;
            let ctx = format!("{name} + {event:?} -> {:?} {fx:?}", post.status);

            assert_eq!(post.updated, now, "{ctx}");
            assert!(post.log.len() > pre.log.len(), "every step logs: {ctx}");
            assert!(post.log.len() <= pre.log.len() + 2, "{ctx}");
            assert!(post.log[pre.log.len()..].iter().all(|l| l.at == now));
            let last = post.log.last().unwrap();
            assert_eq!(last.at, now);
            assert!(!last.summary.is_empty());

            // Ignored: nothing changes but the log line and `updated`, and no effects.
            if last.op == "ignored" {
                assert!(fx.is_empty(), "{ctx}");
                let mut back = post.clone();
                back.log.pop();
                back.updated = pre.updated;
                assert_eq!(&back, pre, "{ctx}");
            }

            // The only path to AllowSubmit.
            let allows = fx.iter().filter(|e| **e == Effect::AllowSubmit).count();
            let expect_allow = *name == "submitting"
                && matches!(&event, AppEvent::IntentWritten { intent } if intent.application_id == pre.id);
            assert_eq!(allows, usize::from(expect_allow), "{ctx}");
            allow_count += allows;

            // The only path to WriteSubmitIntent.
            let writes = fx
                .iter()
                .filter(|e| matches!(e, Effect::WriteSubmitIntent { .. }))
                .count();
            let expect_write = pre.status == AppStatus::ReadyToSubmit
                && *name != "ready_taken"
                && matches!(event, AppEvent::SubmitApproved { .. });
            assert_eq!(writes, usize::from(expect_write), "{ctx}");

            // Uncertain and Submitted never do work again, and are left only as allowed.
            if matches!(pre.status, AppStatus::Uncertain | AppStatus::Submitted) {
                assert!(!fx.iter().any(is_work), "{ctx}");
            }
            if pre.status == AppStatus::Submitted {
                assert_eq!(post.status, AppStatus::Submitted, "{ctx}");
            }
            if pre.status == AppStatus::Uncertain && post.status != AppStatus::Uncertain {
                assert!(matches!(event, AppEvent::Reconciled { .. }), "{ctx}");
            }

            // While taken over, nothing drives the browser until the hand back.
            if name.contains("taken") && !matches!(event, AppEvent::TakeoverEnded) {
                assert!(!fx.iter().any(drives_browser), "{ctx}");
            }

            // Progress only moves forward, except on Retry and on a fill again (back to Fill).
            if !matches!(event, AppEvent::Retry | AppEvent::FillAgain) {
                assert!(post.stage >= pre.stage, "{ctx}");
            }

            // Every cleared need was open.
            for e in &fx {
                if let Effect::ClearNeed { need_id } = e {
                    assert!(pre.needs.iter().any(|n| &n.id == need_id), "{ctx}");
                }
            }

            match &event {
                AppEvent::Recovered {
                    intent_without_proof: true,
                } => {
                    if pre.status == AppStatus::Submitted {
                        assert_eq!(last.op, "ignored", "{ctx}");
                    } else {
                        assert_eq!(post.status, AppStatus::Uncertain, "{ctx}");
                    }
                }
                AppEvent::Stop { .. } => {
                    if !pre.status.is_terminal() {
                        assert!(fx.contains(&Effect::ReleaseTab), "{ctx}");
                    }
                    let expected = match pre.status {
                        AppStatus::Submitting | AppStatus::Uncertain => AppStatus::Uncertain,
                        s if s.is_terminal() => s,
                        _ => AppStatus::Stopped,
                    };
                    assert_eq!(post.status, expected, "{ctx}");
                }
                AppEvent::Retry => {
                    if pre.status == AppStatus::Stopped {
                        assert_eq!(post.status, AppStatus::Queued, "{ctx}");
                        assert_eq!(post.stage, Stage::Read, "{ctx}");
                    } else {
                        assert_eq!(last.op, "ignored", "{ctx}");
                    }
                }
                AppEvent::TakeoverStarted if last.op != "ignored" => {
                    assert_eq!(fx, vec![Effect::PauseAutomation], "{ctx}");
                }
                AppEvent::TakeoverEnded if last.op != "ignored" => {
                    assert_eq!(fx.first(), Some(&Effect::ResumeAutomation), "{ctx}");
                }
                AppEvent::NeedRaised { .. } if last.op != "ignored" => {
                    assert_eq!(post.needs.len(), pre.needs.len() + 1, "{ctx}");
                }
                AppEvent::NeedAnswered { need_id, .. } if last.op != "ignored" => {
                    assert!(!post.needs.iter().any(|n| &n.id == need_id), "{ctx}");
                }
                AppEvent::UsageReported { .. } => {
                    assert_eq!(post.usage.input, pre.usage.input + 10, "{ctx}");
                }
                // Round 3 rows (§4.7).
                AppEvent::StepFilled { progress, .. } => {
                    let applies = pre.status == AppStatus::Working && pre.stage == Stage::Fill;
                    assert_eq!(last.op != "ignored", applies, "{ctx}");
                    if applies {
                        assert!(fx.is_empty(), "a step is durable, not an effect: {ctx}");
                        assert_eq!(post.wizard.as_ref(), Some(progress), "{ctx}");
                        assert_eq!((post.status, post.stage), (pre.status, pre.stage), "{ctx}");
                    }
                }
                // Round 3 correction: where the wizard stands, set on arrival at a step.
                AppEvent::StepReached { progress } => {
                    let applies = pre.status == AppStatus::Working && pre.stage == Stage::Fill;
                    assert_eq!(last.op != "ignored", applies, "{ctx}");
                    if applies {
                        assert_eq!(post.log.len(), pre.log.len() + 1, "one log line: {ctx}");
                        assert!(fx.is_empty(), "no effect: {ctx}");
                        assert_eq!(post.wizard.as_ref(), Some(progress), "{ctx}");
                        assert_eq!((post.status, post.stage), (pre.status, pre.stage), "{ctx}");
                    } else {
                        assert_eq!(post.wizard, pre.wizard, "{ctx}");
                    }
                }
                AppEvent::DuplicateFound { .. } => {
                    let applies = (pre.status == AppStatus::Working
                        && matches!(pre.stage, Stage::Read | Stage::Fill))
                        || pre.status == AppStatus::NeedsYou;
                    assert_eq!(last.op != "ignored", applies, "{ctx}");
                    if applies {
                        assert_eq!(post.status, AppStatus::Stopped, "{ctx}");
                        assert_eq!(post.stop_code, Some(StopCode::AlreadyApplied), "{ctx}");
                        assert!(post.needs.is_empty(), "{ctx}");
                        assert!(fx.contains(&Effect::ReleaseTab), "{ctx}");
                    }
                }
                AppEvent::UnexpectedSubmit { .. } => {
                    let applies = matches!(
                        pre.status,
                        AppStatus::Working | AppStatus::NeedsYou | AppStatus::ReadyToSubmit
                    );
                    assert_eq!(last.op != "ignored", applies, "{ctx}");
                    if applies {
                        assert_eq!(post.status, AppStatus::Uncertain, "{ctx}");
                        assert!(fx.contains(&Effect::ReleaseTab), "{ctx}");
                    }
                }
                // A fill again: only from ReadyToSubmit, not taken over; the approval is
                // withdrawn and the fill runs again; nothing is written or allowed.
                AppEvent::FillAgain => {
                    let applies = pre.status == AppStatus::ReadyToSubmit && !pre.taken_over;
                    assert_eq!(last.op != "ignored", applies, "{ctx}");
                    if applies {
                        assert_eq!(
                            (post.status, post.stage),
                            (AppStatus::Working, Stage::Fill),
                            "{ctx}"
                        );
                        assert!(
                            !post.needs.iter().any(|n| n.kind == NeedKind::ApproveSubmit),
                            "{ctx}"
                        );
                        assert_eq!(
                            fx.iter()
                                .filter(|e| matches!(e, Effect::FillForm { .. }))
                                .count(),
                            1,
                            "{ctx}"
                        );
                        assert!(
                            fx.iter().all(|e| matches!(
                                e,
                                Effect::FillForm { .. }
                                    | Effect::ClearNeed { .. }
                                    | Effect::UploadStatus
                            )),
                            "{ctx}"
                        );
                        assert_eq!(post.intent_written, pre.intent_written, "{ctx}");
                    }
                }
                _ => {}
            }
            // A step-help answer returns to the fill (Working/Fill re-reads the step) or, while
            // submitting, changes nothing but the need.
            if let AppEvent::NeedAnswered { need_id, .. } = &event
                && pre
                    .needs
                    .iter()
                    .any(|n| &n.id == need_id && n.kind == NeedKind::StepHelp)
            {
                assert_ne!(last.op, "ignored", "{ctx}");
                if pre.status == AppStatus::Submitting {
                    assert_eq!(post.status, AppStatus::Submitting, "{ctx}");
                    assert!(!fx.iter().any(is_work), "{ctx}");
                } else if post.needs.iter().all(|n| n.kind == NeedKind::ApproveSubmit)
                    && pre.stage == Stage::Fill
                {
                    assert_eq!(post.status, AppStatus::Working, "{ctx}");
                    assert!(
                        fx.iter().any(|e| matches!(e, Effect::FillForm { .. })),
                        "{ctx}"
                    );
                }
            }

            // Pure: the same inputs give the same outputs.
            assert_eq!(step(pre, event, now, BUDGET), (post, fx), "{name}");
        }
    }
    assert_eq!(
        seen_variants.len(),
        VARIANTS,
        "every event variant is exercised"
    );
    assert_eq!(allow_count, 1);
    assert!(checked > 800, "{checked}");
}

/// A tiny fixed-seed generator (PCG-style LCG). No clock, no OS randomness.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn coin(&mut self) -> bool {
        self.below(2) == 0
    }
}

const KINDS: [NeedKind; 9] = [
    NeedKind::Question,
    NeedKind::ApproveVersion,
    NeedKind::ApproveSubmit,
    NeedKind::Captcha,
    NeedKind::SignIn,
    NeedKind::SystemDialog,
    NeedKind::Budget,
    NeedKind::Consent,
    NeedKind::StepHelp,
];

/// The event a cooperative host would send next.
fn progress_event(rng: &mut Lcg, app: &Application) -> AppEvent {
    use AppStatus as S;
    match (app.status, app.stage) {
        (S::Queued, _) => AppEvent::Started,
        (S::Working, Stage::Read) => AppEvent::PostingRead {
            target: Target::default(),
        },
        (S::Working, Stage::Tailor) => {
            if app.tailor_step.is_none() {
                AppEvent::Planned {
                    plan: plan(rng.below(2) as usize),
                }
            } else if let Some(v) = &app.version_id {
                AppEvent::VersionApproved {
                    version_id: v.clone(),
                }
            } else if rng.coin() {
                AppEvent::GapsFilled { plan: plan(0) }
            } else {
                rendered(if rng.coin() { "v-1" } else { "v-2" }, rng.coin())
            }
        }
        (S::Working, _) => {
            // A wizard: a few steps first (durable per step), then the form is filled.
            if rng.below(3) == 0 {
                step_filled()
            } else if rng.coin() {
                AppEvent::FormFilled {
                    answers: vec![],
                    unknown_fields: if rng.coin() {
                        vec!["Fictional field".into()]
                    } else {
                        vec![]
                    },
                }
            } else {
                AppEvent::AgentFinished { answers: vec![] }
            }
        }
        (S::NeedsYou, _) => match app.needs.first() {
            Some(n) => AppEvent::NeedAnswered {
                need_id: n.id.clone(),
                value: fitting_value(n.kind).into(),
                save: rng.coin(),
            },
            None => AppEvent::TakeoverEnded,
        },
        (S::ReadyToSubmit, _) => {
            if rng.coin() {
                AppEvent::SubmitApproved { grant_id: None }
            } else {
                AppEvent::TakeoverEnded
            }
        }
        (S::Submitting, _) => match rng.below(4) {
            0 | 1 => intent_for(&app.id),
            2 => AppEvent::SubmitConfirmed { proof: proof() },
            _ => AppEvent::SubmitUnconfirmed {
                reason: "none".into(),
            },
        },
        (S::Uncertain, _) => AppEvent::Reconciled {
            submitted: rng.coin(),
            proof: None,
        },
        (S::Stopped, _) | (S::Submitted, _) => AppEvent::Retry,
    }
}

/// Any event at all, with payloads drawn at random.
fn random_event(rng: &mut Lcg, app: &Application, counter: &mut u32) -> AppEvent {
    *counter += 1;
    let open = |rng: &mut Lcg| {
        if app.needs.is_empty() || rng.below(4) == 0 {
            "n-missing".to_string()
        } else {
            app.needs[rng.below(app.needs.len() as u64) as usize]
                .id
                .clone()
        }
    };
    match rng.below(VARIANTS as u64) {
        0 => AppEvent::Started,
        1 => AppEvent::PostingRead {
            target: Target::default(),
        },
        2 => AppEvent::ReadFailed { reason: "x".into() },
        3 => AppEvent::Planned {
            plan: plan(rng.below(3) as usize),
        },
        4 => AppEvent::GapsFilled { plan: plan(0) },
        5 => rendered(if rng.coin() { "v-1" } else { "v-2" }, rng.coin()),
        6 => AppEvent::RenderFailed { reason: "x".into() },
        7 => AppEvent::VersionApproved {
            version_id: if rng.coin() {
                app.version_id.clone().unwrap_or_default()
            } else {
                "v-other".into()
            },
        },
        8 => AppEvent::FormFilled {
            answers: vec![],
            unknown_fields: if rng.coin() {
                vec!["Fictional field".into()]
            } else {
                vec![]
            },
        },
        9 => AppEvent::AgentFinished { answers: vec![] },
        10 => AppEvent::NeedRaised {
            need: need(
                &format!("n{counter}"),
                KINDS[rng.below(KINDS.len() as u64) as usize],
            ),
        },
        11 => AppEvent::NeedAnswered {
            need_id: open(rng),
            value: match rng.below(6) {
                0 => String::new(),
                1 => BUDGET_STOP.into(),
                2 => CONSENT_SKIP.into(),
                3 => BUDGET_CONTINUE.into(),
                4 => CONSENT_AGREE.into(),
                _ => "Yes".into(),
            },
            save: rng.coin(),
        },
        12 => AppEvent::ReadyToSubmit,
        13 => AppEvent::SubmitApproved {
            grant_id: rng.coin().then(|| "grant-q".to_string()),
        },
        14 => intent_for(if rng.below(4) == 0 {
            "app-someone-else"
        } else {
            &app.id
        }),
        15 => AppEvent::SubmitConfirmed { proof: proof() },
        16 => AppEvent::SubmitUnconfirmed { reason: "x".into() },
        17 => AppEvent::Reconciled {
            submitted: rng.coin(),
            proof: rng.coin().then(proof),
        },
        18 => AppEvent::UsageReported {
            step: "fill".into(),
            usage: StepUsage {
                input: rng.below(400),
                ..StepUsage::default()
            },
            cost_usd: None,
        },
        19 => AppEvent::Stop { reason: "x".into() },
        20 => AppEvent::Retry,
        21 => AppEvent::TakeoverStarted,
        22 => AppEvent::TakeoverEnded,
        24 => step_filled(),
        27 => step_reached(),
        25 => AppEvent::DuplicateFound {
            evidence: "x".into(),
        },
        26 => AppEvent::UnexpectedSubmit {
            evidence: "x".into(),
        },
        28 => AppEvent::FillAgain,
        _ => AppEvent::Recovered {
            intent_without_proof: rng.coin(),
        },
    }
}

#[test]
fn random_sequences_keep_the_submit_invariants() {
    let mut rng = Lcg(0x5eed_2026_1120);
    let mut reached = BTreeSet::new();
    let mut total_allows = 0;
    for _ in 0..400 {
        let mut app = base_app();
        let mut counter = 0;
        // A WriteSubmitIntent was emitted and the app is still Submitting.
        let mut armed = false;
        // No AllowSubmit since the last "checked: not submitted" (or ever).
        let mut may_submit = true;
        let mut was_submitted = false;
        for i in 0..250 {
            let event = if rng.below(10) < 6 {
                progress_event(&mut rng, &app)
            } else {
                random_event(&mut rng, &app, &mut counter)
            };
            let now = at(i);
            let (next, fx) = step(&app, event.clone(), now, BUDGET);
            let ctx = format!("{:?} + {event:?} -> {:?} {fx:?}", app.status, next.status);
            assert_eq!(next.updated, now);

            for e in &fx {
                match e {
                    Effect::WriteSubmitIntent { .. } => {
                        assert!(matches!(event, AppEvent::SubmitApproved { .. }), "{ctx}");
                        assert_eq!(app.status, AppStatus::ReadyToSubmit, "{ctx}");
                        assert!(may_submit, "a second submit without reconcile: {ctx}");
                        armed = true;
                    }
                    Effect::AllowSubmit => {
                        assert!(matches!(event, AppEvent::IntentWritten { .. }), "{ctx}");
                        assert_eq!(app.status, AppStatus::Submitting, "{ctx}");
                        assert!(armed, "AllowSubmit without approval: {ctx}");
                        assert!(may_submit, "a second submit: {ctx}");
                        armed = false;
                        may_submit = false;
                        total_allows += 1;
                    }
                    _ => {}
                }
                if was_submitted || app.status == AppStatus::Uncertain {
                    assert!(!is_work(e), "{ctx}");
                }
            }
            if next.status != AppStatus::Submitting {
                armed = false;
            }
            if app.status == AppStatus::Uncertain && next.status == AppStatus::Stopped {
                assert!(matches!(
                    event,
                    AppEvent::Reconciled {
                        submitted: false,
                        ..
                    }
                ));
                may_submit = true;
            }
            if app.status == AppStatus::Uncertain && next.status != AppStatus::Uncertain {
                assert!(matches!(event, AppEvent::Reconciled { .. }), "{ctx}");
            }
            if matches!(
                event,
                AppEvent::Recovered {
                    intent_without_proof: true
                }
            ) && app.status != AppStatus::Submitted
            {
                assert_eq!(next.status, AppStatus::Uncertain, "{ctx}");
            }
            if was_submitted {
                assert_eq!(next.status, AppStatus::Submitted, "{ctx}");
            }
            // Round 3: a duplicate stops before anything is submitted; an unapproved
            // submission while not submitting goes to Uncertain; during an approved submission
            // it changes nothing.
            match &event {
                AppEvent::DuplicateFound { .. } if next.status != app.status => {
                    assert_eq!(next.status, AppStatus::Stopped, "{ctx}");
                    assert_eq!(next.stop_code, Some(StopCode::AlreadyApplied), "{ctx}");
                    assert!(
                        matches!(app.status, AppStatus::Working | AppStatus::NeedsYou),
                        "{ctx}"
                    );
                }
                AppEvent::UnexpectedSubmit { .. } => {
                    if matches!(
                        app.status,
                        AppStatus::Working | AppStatus::NeedsYou | AppStatus::ReadyToSubmit
                    ) {
                        assert_eq!(next.status, AppStatus::Uncertain, "{ctx}");
                    } else {
                        assert_eq!(next.status, app.status, "{ctx}");
                    }
                }
                AppEvent::StepFilled { .. } | AppEvent::StepReached { .. } => {
                    assert_eq!(next.status, app.status, "{ctx}");
                    assert!(fx.is_empty(), "{ctx}");
                }
                _ => {}
            }
            if !matches!(event, AppEvent::Retry | AppEvent::FillAgain) {
                assert!(next.stage >= app.stage, "{ctx}");
            }
            if matches!(event, AppEvent::FillAgain) && next.status != app.status {
                assert_eq!(app.status, AppStatus::ReadyToSubmit, "{ctx}");
                assert_eq!(next.status, AppStatus::Working, "{ctx}");
            }
            was_submitted = next.status == AppStatus::Submitted;
            reached.insert(format!("{:?}", next.status));
            app = next;
        }
    }
    // The walk really went everywhere, including through real submits.
    assert_eq!(reached.len(), AppStatus::ALL.len(), "{reached:?}");
    assert!(total_allows > 20, "{total_allows}");
}
