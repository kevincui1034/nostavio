//! The application state machine, scenario by scenario. All data is fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::*;

fn at(n: i64) -> Timestamp {
    Timestamp::from_unix(1_800_000_000 + n)
}

fn base_app() -> Application {
    Application {
        id: "app-fernhill".into(),
        posting: PostingKey::new(Portal::Greenhouse, "fernhill", "4410"),
        company: "Fernhill Labs".into(),
        role: "Platform Engineer".into(),
        location: "Remote (US)".into(),
        url: "https://boards.example/fernhill/jobs/4410".into(),
        created: at(0),
        updated: at(0),
        ..Application::default()
    }
}

struct Run {
    app: Application,
    clock: i64,
    budget: Option<u64>,
}

impl Run {
    fn new() -> Run {
        Run {
            app: base_app(),
            clock: 0,
            budget: None,
        }
    }

    fn send(&mut self, e: AppEvent) -> Vec<Effect> {
        self.clock += 10;
        let (app, effects) = step(&self.app, e, at(self.clock), self.budget);
        assert_eq!(app.updated, at(self.clock), "updated is always now");
        self.app = app;
        effects
    }

    fn last_op(&self) -> &str {
        self.app.log.last().map_or("", |e| e.op.as_str())
    }
}

fn need(id: &str, kind: NeedKind, label: Option<&str>) -> Need {
    Need {
        id: id.into(),
        kind,
        prompt: label.unwrap_or("Approve?").into(),
        field_label: label.map(String::from),
        options: Vec::new(),
        created: at(1),
        ..Need::default()
    }
}

fn plan(step: TailorStep, gaps: usize) -> TailorPlan {
    TailorPlan {
        step,
        version_id: None,
        doc: ResumeDoc::default(),
        coverage: Coverage {
            pct: 80,
            covered: vec![
                "Rust".into(),
                "Kafka".into(),
                "Terraform".into(),
                "Go".into(),
            ],
            missing: vec!["Pulumi".into()],
        },
        gaps: vec!["Pulumi".into()],
        gap_requests: (0..gaps)
            .map(|i| GapRequest {
                keyword: format!("Keyword{i}"),
                note_id: "note-a".into(),
                facts: vec!["Built a fictional queue.".into()],
                replaces: None,
            })
            .collect(),
        overlay: KeywordOverlay::default(),
        left_off: Vec::new(),
        fill: FillReport::default(),
        gap_note: None,
    }
}

fn answer(q: &str, a: &str) -> Answer {
    Answer {
        question: q.into(),
        answer: a.into(),
        words: 1,
        confidence: Confidence::Ok,
        submitted: false,
        field_ref: None,
        library_id: None,
        ..Answer::default()
    }
}

fn intent(app: &Application) -> SubmitIntent {
    SubmitIntent {
        application_id: app.id.clone(),
        created: at(5),
        fingerprint: "ab12".into(),
        grant_id: None,
    }
}

fn proof() -> Proof {
    Proof {
        confirmation_id: Some("FH-0001".into()),
        submitted_at: at(9),
        host: "boards.example".into(),
        resume_file: "sample_platform.pdf".into(),
        answers: Vec::new(),
        fingerprint: "ab12".into(),
        headline: "Application received".into(),
        signal: ConfirmSignal::Page,
    }
}

fn rendered(id: &str, is_new: bool) -> AppEvent {
    AppEvent::Rendered {
        version_id: id.into(),
        checks: DraftChecks {
            ats_clean: true,
            pages: Some(1),
            fits_one_page: Some(true),
            ..DraftChecks::default()
        },
        is_new,
    }
}

fn has(effects: &[Effect], pred: impl Fn(&Effect) -> bool) -> bool {
    effects.iter().any(pred)
}

/// Drive a run up to `ReadyToSubmit` on a reused version.
fn to_ready(r: &mut Run) {
    r.send(AppEvent::Started);
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    r.send(AppEvent::Planned {
        plan: plan(TailorStep::Reuse, 0),
    });
    r.send(rendered("v-1", false));
    r.send(AppEvent::FormFilled {
        answers: vec![answer("Email", "sample@mail.example")],
        unknown_fields: vec![],
    });
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
}

#[test]
fn happy_path_with_a_reused_version() {
    let mut r = Run::new();
    let fx = r.send(AppEvent::Started);
    assert_eq!(r.app.status, AppStatus::Working);
    assert_eq!(r.app.stage, Stage::Read);
    assert_eq!(
        fx,
        vec![
            Effect::ReadPosting {
                key: base_app().posting,
                url: base_app().url
            },
            Effect::UploadStatus
        ]
    );

    let fx = r.send(AppEvent::PostingRead {
        target: Target {
            company: "Fernhill Labs".into(),
            role: "Senior Platform Engineer".into(),
            ..Target::default()
        },
    });
    assert_eq!(fx, vec![Effect::PlanTailor, Effect::UploadStatus]);
    assert_eq!(r.app.stage, Stage::Tailor);
    assert_eq!(r.app.role, "Senior Platform Engineer");

    let fx = r.send(AppEvent::Planned {
        plan: plan(TailorStep::Reuse, 0),
    });
    assert!(matches!(fx.as_slice(), [Effect::RenderVersion { .. }]));
    assert_eq!(r.app.tailor_step, Some(TailorStep::Reuse));

    // A reused, approved version goes straight to the form.
    let fx = r.send(rendered("v-1", false));
    assert_eq!(
        fx,
        vec![
            Effect::FillForm {
                version_id: "v-1".into()
            },
            Effect::UploadStatus
        ]
    );
    assert!(
        !r.app
            .needs
            .iter()
            .any(|n| n.kind == NeedKind::ApproveVersion)
    );
    assert_eq!(r.app.stage, Stage::Fill);

    let fx = r.send(AppEvent::FormFilled {
        answers: vec![answer("Email", "sample@mail.example")],
        unknown_fields: vec![],
    });
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
    assert_eq!(r.app.stage, Stage::Submit);
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::RaiseNeed {
                kind: NeedKind::ApproveSubmit,
                ..
            },
            Effect::UploadStatus
        ]
    ));

    let fx = r.send(AppEvent::NeedRaised {
        need: need("n-submit", NeedKind::ApproveSubmit, None),
    });
    assert!(fx.is_empty());
    assert_eq!(
        r.app.status,
        AppStatus::ReadyToSubmit,
        "approval keeps the status"
    );

    let fx = r.send(AppEvent::SubmitApproved { grant_id: None });
    assert_eq!(
        fx,
        vec![
            Effect::ClearNeed {
                need_id: "n-submit".into()
            },
            Effect::WriteSubmitIntent { grant_id: None }
        ]
    );
    assert_eq!(r.app.status, AppStatus::Submitting);
    assert!(r.app.needs.is_empty());

    let i = intent(&r.app);
    let fx = r.send(AppEvent::IntentWritten { intent: i.clone() });
    assert_eq!(fx, vec![Effect::AllowSubmit]);

    // A second intent for the same approval never allows a second submit.
    let fx = r.send(AppEvent::IntentWritten { intent: i });
    assert!(fx.is_empty());
    assert_eq!(r.last_op(), "ignored");

    let fx = r.send(AppEvent::SubmitConfirmed { proof: proof() });
    assert_eq!(
        fx,
        vec![
            Effect::RecordProof { proof: proof() },
            Effect::ReleaseTab,
            Effect::StartNext,
            Effect::UploadStatus
        ]
    );
    assert_eq!(r.app.status, AppStatus::Submitted);
    assert_eq!(r.app.proof, Some(proof()));
    assert!(r.app.answers.iter().all(|a| a.submitted));
    // Log lines are short and start with a verb.
    for e in &r.app.log {
        assert!(e.summary.len() < 90, "{}", e.summary);
        assert!(
            e.summary.chars().next().unwrap().is_uppercase(),
            "{}",
            e.summary
        );
    }
}

/// Round 5 correction: the plan's log line says why gap bullets were or were not asked for.
#[test]
fn the_plan_log_says_why_gap_bullets_were_or_were_not_asked_for() {
    for (gaps, why) in [
        (
            0usize,
            "No gap bullet asked for (Kafka): required and uncovered, but the page is full and every bullet on it names a posting keyword.",
        ),
        (
            1,
            "Gap bullets asked for (Keyword0): required, no bullet says them, and the page has room.",
        ),
    ] {
        let mut r = Run::new();
        r.send(AppEvent::Started);
        r.send(AppEvent::PostingRead {
            target: Target::default(),
        });
        let mut p = plan(TailorStep::Assemble, gaps);
        p.gap_note = Some(Box::new(why.into()));
        r.send(AppEvent::Planned { plan: p });
        let line = r.app.log.last().unwrap();
        assert!(
            line.summary.starts_with("Planned: assembled"),
            "{}",
            line.summary
        );
        assert!(line.summary.ends_with(why), "{}", line.summary);
    }
    // A plan without a note (a reused version) logs as before.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    r.send(AppEvent::Planned {
        plan: plan(TailorStep::Reuse, 0),
    });
    assert!(r.app.log.last().unwrap().summary.ends_with("KEYWORDS."));
}

#[test]
fn happy_path_with_a_new_version_and_a_question() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    let fx = r.send(AppEvent::Planned {
        plan: plan(TailorStep::Assemble, 1),
    });
    assert!(matches!(fx.as_slice(), [Effect::RequestGapFill { requests }] if requests.len() == 1));
    let fx = r.send(AppEvent::GapsFilled {
        plan: plan(TailorStep::GapFill, 0),
    });
    assert!(matches!(fx.as_slice(), [Effect::RenderVersion { .. }]));
    assert_eq!(r.app.tailor_step, Some(TailorStep::GapFill));

    // A new version raises one approval.
    let fx = r.send(rendered("v-2", true));
    assert!(matches!(
        fx.as_slice(),
        [Effect::RaiseNeed {
            kind: NeedKind::ApproveVersion,
            ..
        }]
    ));
    assert_eq!(r.app.version_id.as_deref(), Some("v-2"));
    r.send(AppEvent::NeedRaised {
        need: need("n-ver", NeedKind::ApproveVersion, None),
    });
    assert_eq!(r.app.status, AppStatus::NeedsYou);

    // Approving the wrong version does nothing.
    let fx = r.send(AppEvent::VersionApproved {
        version_id: "v-9".into(),
    });
    assert!(fx.is_empty());
    assert_eq!(r.app.status, AppStatus::NeedsYou);

    let fx = r.send(AppEvent::VersionApproved {
        version_id: "v-2".into(),
    });
    assert_eq!(
        fx,
        vec![
            Effect::ClearNeed {
                need_id: "n-ver".into()
            },
            Effect::ApproveVersion {
                version_id: "v-2".into()
            },
            Effect::FillForm {
                version_id: "v-2".into()
            },
            Effect::UploadStatus
        ]
    );
    assert_eq!(r.app.status, AppStatus::Working);
    assert_eq!(r.app.stage, Stage::Fill);

    let fx = r.send(AppEvent::FormFilled {
        answers: vec![answer("Email", "sample@mail.example")],
        unknown_fields: vec!["Earliest start date?".into(), " ".into()],
    });
    assert_eq!(
        fx,
        vec![Effect::RunFillAgent {
            fields: vec!["Earliest start date?".into()]
        }]
    );

    // The agent asks; the user answers; the answer is saved and the form is filled again.
    r.send(AppEvent::NeedRaised {
        need: need("n-q", NeedKind::Question, Some("Earliest start date?")),
    });
    assert_eq!(r.app.status, AppStatus::NeedsYou);
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-q".into(),
        value: "  ".into(),
        save: true,
    });
    assert!(fx.is_empty(), "an empty answer is not an answer");
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-q".into(),
        value: "Two weeks after an offer".into(),
        save: true,
    });
    assert_eq!(
        fx,
        vec![
            Effect::ClearNeed {
                need_id: "n-q".into()
            },
            Effect::SaveAnswer {
                question: "Earliest start date?".into(),
                answer: "Two weeks after an offer".into(),
                scope: None
            },
            Effect::FillForm {
                version_id: "v-2".into()
            }
        ]
    );
    assert_eq!(r.app.status, AppStatus::Working);
    assert!(r.app.needs.is_empty());
    assert!(r
        .app
        .answers
        .iter()
        .any(|a| a.question == "Earliest start date?" && a.answer == "Two weeks after an offer"));

    r.send(AppEvent::FormFilled {
        answers: vec![],
        unknown_fields: vec!["Earliest start date?".into()],
    });
    let fx = r.send(AppEvent::AgentFinished {
        answers: vec![answer("Earliest start date?", "Two weeks after an offer")],
    });
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::RaiseNeed {
                kind: NeedKind::ApproveSubmit,
                ..
            },
            Effect::UploadStatus
        ]
    ));
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);

    // Batch grant approval.
    let fx = r.send(AppEvent::SubmitApproved {
        grant_id: Some("grant-1".into()),
    });
    assert_eq!(
        fx,
        vec![Effect::WriteSubmitIntent {
            grant_id: Some("grant-1".into())
        }]
    );
    assert_eq!(r.app.grant_id.as_deref(), Some("grant-1"));
    let i = intent(&r.app);
    assert_eq!(
        r.send(AppEvent::IntentWritten { intent: i }),
        vec![Effect::AllowSubmit]
    );
}

#[test]
fn submit_yourself_is_cleared_by_any_answer_and_never_allows_a_second_submit() {
    // An unknown portal: after the one AllowSubmit the host asks the user to submit.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let i = intent(&r.app);
    let fx = r.send(AppEvent::IntentWritten { intent: i });
    assert_eq!(fx, vec![Effect::AllowSubmit]);
    r.send(AppEvent::NeedRaised {
        need: need(
            "n-self",
            NeedKind::SubmitYourself,
            Some("Submit it yourself"),
        ),
    });
    assert_eq!(
        r.app.status,
        AppStatus::Submitting,
        "still waiting for the site"
    );
    assert!(
        r.app
            .log
            .last()
            .unwrap()
            .summary
            .contains("submit it yourself")
    );
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-self".into(),
        value: "done".into(),
        save: true,
    });
    assert_eq!(
        fx,
        vec![Effect::ClearNeed {
            need_id: "n-self".into()
        }]
    );
    assert!(r.app.needs.is_empty());
    assert_eq!(r.app.status, AppStatus::Submitting);
    assert!(
        r.app
            .answers
            .iter()
            .all(|a| a.question != "Submit it yourself")
    );

    // The same kind while working (before any approval) is a plain needs-you.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::NeedRaised {
        need: need("n-self", NeedKind::SubmitYourself, None),
    });
    assert_eq!(r.app.status, AppStatus::NeedsYou);
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-self".into(),
        value: String::new(),
        save: false,
    });
    assert!(!has(&fx, |e| *e == Effect::AllowSubmit));
    assert_eq!(r.app.status, AppStatus::Working);
}

#[test]
fn waiting_for_the_users_own_submit_is_shown_as_needs_you_while_status_stays_submitting() {
    let mut r = Run::new();
    to_ready(&mut r);
    assert!(r.app.needs_you(), "ready to submit needs the user");
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });
    // In flight on a form the host clicks: shown as sent.
    assert_eq!(r.app.shown_status(), AppStatus::Submitting);
    assert!(r.app.is_sent() && !r.app.needs_you() && !r.app.awaits_user_submit());
    r.send(AppEvent::NeedRaised {
        need: need("n-self", NeedKind::SubmitYourself, None),
    });
    // The machine keeps Submitting (a stop or a restart must end in Uncertain); every display
    // reads the shown status.
    assert_eq!(r.app.status, AppStatus::Submitting);
    assert!(r.app.awaits_user_submit());
    assert_eq!(r.app.shown_status(), AppStatus::NeedsYou);
    assert!(r.app.needs_you() && !r.app.is_sent());
    // A stop still settles it as Uncertain, not Stopped.
    r.send(AppEvent::Stop { reason: "x".into() });
    assert_eq!(r.app.status, AppStatus::Uncertain);
    assert_eq!(r.app.shown_status(), AppStatus::Uncertain);
}

#[test]
fn a_need_in_ready_to_submit_blocks_approval_until_answered() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::NeedRaised {
        need: need("n-submit", NeedKind::ApproveSubmit, None),
    });
    r.send(AppEvent::NeedRaised {
        need: need("n-cap", NeedKind::Captcha, Some("CAPTCHA on the page")),
    });
    assert_eq!(r.app.status, AppStatus::NeedsYou);
    let fx = r.send(AppEvent::SubmitApproved { grant_id: None });
    assert!(fx.is_empty());
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-cap".into(),
        value: "done".into(),
        save: true,
    });
    assert_eq!(
        fx,
        vec![Effect::ClearNeed {
            need_id: "n-cap".into()
        }]
    );
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
    // Answering the submit approval as a need is not an approval.
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-submit".into(),
        value: "yes".into(),
        save: true,
    });
    assert!(fx.is_empty());
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
}

#[test]
fn crash_recovery_lands_in_uncertain_and_waits_for_reconcile() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });

    let fx = r.send(AppEvent::Recovered {
        intent_without_proof: true,
    });
    assert_eq!(r.app.status, AppStatus::Uncertain);
    assert_eq!(
        fx,
        vec![Effect::ReleaseTab, Effect::StartNext, Effect::UploadStatus]
    );

    // Nothing moves it except Reconciled.
    for e in [
        AppEvent::Retry,
        AppEvent::Started,
        AppEvent::SubmitApproved { grant_id: None },
        AppEvent::SubmitConfirmed { proof: proof() },
        AppEvent::TakeoverStarted,
        AppEvent::Recovered {
            intent_without_proof: false,
        },
    ] {
        let fx = r.send(e);
        assert!(fx.is_empty());
        assert_eq!(r.app.status, AppStatus::Uncertain);
    }
    let fx = r.send(AppEvent::Stop {
        reason: "user".into(),
    });
    assert_eq!(fx, vec![Effect::ReleaseTab]);
    assert_eq!(r.app.status, AppStatus::Uncertain);

    let fx = r.send(AppEvent::Reconciled {
        submitted: true,
        proof: Some(proof()),
    });
    assert_eq!(r.app.status, AppStatus::Submitted);
    assert_eq!(
        fx,
        vec![Effect::RecordProof { proof: proof() }, Effect::UploadStatus]
    );
}

#[test]
fn reconciled_not_submitted_stops_and_can_be_retried() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });
    r.send(AppEvent::SubmitUnconfirmed {
        reason: "no confirmation page".into(),
    });
    assert_eq!(r.app.status, AppStatus::Uncertain);
    r.send(AppEvent::Reconciled {
        submitted: false,
        proof: None,
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert!(r.app.stop_reason.is_some());
    let fx = r.send(AppEvent::Retry);
    assert_eq!(fx, vec![Effect::StartNext, Effect::UploadStatus]);
    assert_eq!(r.app.status, AppStatus::Queued);
    assert_eq!(r.app.stage, Stage::Read);
}

#[test]
fn restart_without_an_intent() {
    // Submitting, but the journal and the log show no intent: approve again.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let fx = r.send(AppEvent::Recovered {
        intent_without_proof: false,
    });
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
    assert!(matches!(
        fx.as_slice(),
        [Effect::RaiseNeed {
            kind: NeedKind::ApproveSubmit,
            ..
        }]
    ));
    // An intent arriving now (late) is ignored: it belongs to the old approval.
    let i = intent(&r.app);
    assert!(r.send(AppEvent::IntentWritten { intent: i }).is_empty());

    // Submitting with the intent written: our own log says so, so Uncertain.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });
    r.send(AppEvent::Recovered {
        intent_without_proof: false,
    });
    assert_eq!(r.app.status, AppStatus::Uncertain);

    // Working: the stage's effect runs again.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    r.send(AppEvent::Planned {
        plan: plan(TailorStep::Reuse, 0),
    });
    r.send(rendered("v-1", false));
    let fx = r.send(AppEvent::Recovered {
        intent_without_proof: false,
    });
    assert_eq!(
        fx,
        vec![Effect::FillForm {
            version_id: "v-1".into()
        }]
    );
}

#[test]
fn stop_from_every_live_status_releases_the_tab() {
    // Queued
    let mut r = Run::new();
    let fx = r.send(AppEvent::Stop {
        reason: "Not interested".into(),
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert_eq!(r.app.stop_reason.as_deref(), Some("Not interested"));
    assert_eq!(fx, vec![Effect::ReleaseTab, Effect::UploadStatus]);

    // NeedsYou with two open needs: both are cleared.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::NeedRaised {
        need: need("n-1", NeedKind::SignIn, Some("Sign in")),
    });
    r.send(AppEvent::NeedRaised {
        need: need("n-2", NeedKind::Question, Some("Notice period?")),
    });
    let fx = r.send(AppEvent::Stop {
        reason: String::new(),
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert_eq!(r.app.stop_reason.as_deref(), Some("Stopped."));
    assert!(r.app.needs.is_empty());
    assert_eq!(
        fx,
        vec![
            Effect::ClearNeed {
                need_id: "n-1".into()
            },
            Effect::ClearNeed {
                need_id: "n-2".into()
            },
            Effect::ReleaseTab,
            Effect::StartNext,
            Effect::UploadStatus
        ]
    );

    // ReadyToSubmit
    let mut r = Run::new();
    to_ready(&mut r);
    let fx = r.send(AppEvent::Stop { reason: "x".into() });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert!(has(&fx, |e| *e == Effect::ReleaseTab));

    // Submitting: the intent may exist, so it is uncertain, not stopped.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let fx = r.send(AppEvent::Stop { reason: "x".into() });
    assert_eq!(r.app.status, AppStatus::Uncertain);
    assert!(has(&fx, |e| *e == Effect::ReleaseTab));
    let i = intent(&r.app);
    assert!(r.send(AppEvent::IntentWritten { intent: i }).is_empty());

    // Terminal: ignored.
    let fx = r.send(AppEvent::Reconciled {
        submitted: false,
        proof: None,
    });
    assert!(!fx.is_empty());
    let before = r.app.clone();
    let fx = r.send(AppEvent::Stop {
        reason: "again".into(),
    });
    assert!(fx.is_empty());
    assert_eq!(r.app.status, before.status);
    assert_eq!(r.app.log.len(), before.log.len() + 1);
}

#[test]
fn retry_only_from_stopped() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    assert!(r.send(AppEvent::Retry).is_empty());
    assert_eq!(r.app.status, AppStatus::Working);
    r.send(AppEvent::ReadFailed {
        reason: "Posting closed".into(),
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert_eq!(r.app.stop_reason.as_deref(), Some("Posting closed"));
    let fx = r.send(AppEvent::Retry);
    assert_eq!(r.app.status, AppStatus::Queued);
    assert_eq!(r.app.stop_reason, None);
    // The stage was already Read: no UploadStatus for an unchanged stage.
    assert_eq!(fx, vec![Effect::StartNext]);
    let fx = r.send(AppEvent::Started);
    assert!(matches!(
        fx.as_slice(),
        [Effect::ReadPosting { .. }, Effect::UploadStatus]
    ));
}

#[test]
fn retry_clears_the_previous_run() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::Stop { reason: "x".into() });
    r.send(AppEvent::Retry);
    assert_eq!(r.app.stage, Stage::Read);
    assert_eq!(r.app.version_id, None);
    assert_eq!(r.app.tailor_step, None);
    assert!(r.app.answers.is_empty());
    assert!(r.app.needs.is_empty());
    assert!(!r.app.intent_written);
}

#[test]
fn retry_after_a_settled_uncertain_submits_once_more() {
    // Run 1 wrote an intent, went uncertain, and the user settled it as not submitted.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });
    assert!(r.app.intent_written);
    r.send(AppEvent::SubmitUnconfirmed {
        reason: "no confirmation page".into(),
    });
    r.send(AppEvent::Reconciled {
        submitted: false,
        proof: None,
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    r.send(AppEvent::Retry);
    assert_eq!(r.app.status, AppStatus::Queued);
    assert!(!r.app.intent_written, "a new run starts with no intent");

    // A restart before the new run reaches Submitting resumes, it is not uncertain.
    to_ready(&mut r);
    let fx = r.send(AppEvent::Recovered {
        intent_without_proof: false,
    });
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
    assert!(!has(&fx, |e| *e == Effect::AllowSubmit));

    // Run 2 goes through the one path: approval, intent, then exactly one AllowSubmit.
    r.send(AppEvent::SubmitApproved { grant_id: None });
    assert!(!has(&r.send(AppEvent::Started), |e| *e == Effect::AllowSubmit));
    let i = intent(&r.app);
    let fx = r.send(AppEvent::IntentWritten { intent: i.clone() });
    assert_eq!(
        fx.iter().filter(|e| **e == Effect::AllowSubmit).count(),
        1,
        "{fx:?}"
    );
    assert!(r.send(AppEvent::IntentWritten { intent: i }).is_empty());
    r.send(AppEvent::SubmitConfirmed { proof: proof() });
    assert_eq!(r.app.status, AppStatus::Submitted);
}

#[test]
fn takeover_pauses_and_withholds_browser_effects() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    r.send(AppEvent::Planned {
        plan: plan(TailorStep::Reuse, 0),
    });
    assert_eq!(
        r.send(AppEvent::TakeoverStarted),
        vec![Effect::PauseAutomation]
    );
    assert!(
        r.send(AppEvent::TakeoverStarted).is_empty(),
        "one controller"
    );

    // The render still lands, but the fill is held.
    let fx = r.send(rendered("v-1", false));
    assert_eq!(fx, vec![Effect::UploadStatus]);
    assert_eq!(r.app.stage, Stage::Fill);
    assert_eq!(r.last_op(), "held");

    let fx = r.send(AppEvent::TakeoverEnded);
    assert_eq!(
        fx,
        vec![
            Effect::ResumeAutomation,
            Effect::FillForm {
                version_id: "v-1".into()
            }
        ]
    );
    assert!(r.send(AppEvent::TakeoverEnded).is_empty());

    // The filler reports during a takeover: answers recorded, agent held.
    r.send(AppEvent::TakeoverStarted);
    let fx = r.send(AppEvent::FormFilled {
        answers: vec![answer("Email", "sample@mail.example")],
        unknown_fields: vec!["Team size preference".into()],
    });
    assert!(fx.is_empty());
    assert_eq!(r.app.answers.len(), 1);
    let fx = r.send(AppEvent::TakeoverEnded);
    assert_eq!(
        fx,
        vec![
            Effect::ResumeAutomation,
            Effect::RunFillAgent {
                fields: vec!["Team size preference".into()]
            }
        ]
    );

    // A takeover with nothing held re-emits nothing.
    r.send(AppEvent::TakeoverStarted);
    assert_eq!(
        r.send(AppEvent::TakeoverEnded),
        vec![Effect::ResumeAutomation]
    );
}

#[test]
fn takeover_blocks_the_submit_path() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::TakeoverStarted);
    assert!(
        r.send(AppEvent::SubmitApproved { grant_id: None })
            .is_empty()
    );
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
    r.send(AppEvent::TakeoverEnded);
    assert_eq!(
        r.send(AppEvent::SubmitApproved { grant_id: None }),
        vec![Effect::WriteSubmitIntent { grant_id: None }]
    );
    // Taken over between approval and intent: no AllowSubmit, and the result is uncertain.
    r.send(AppEvent::TakeoverStarted);
    let i = intent(&r.app);
    let fx = r.send(AppEvent::IntentWritten { intent: i });
    assert!(!has(&fx, |e| *e == Effect::AllowSubmit));
    assert_eq!(r.app.status, AppStatus::Uncertain);
}

#[test]
fn takeover_needs_a_tab() {
    let mut r = Run::new();
    assert!(r.send(AppEvent::TakeoverStarted).is_empty());
    assert_eq!(r.last_op(), "ignored");
}

#[test]
fn a_need_answered_returns_to_the_stage_it_interrupted() {
    // Read stage: a sign-in during the browser read.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::NeedRaised {
        need: need("n-s", NeedKind::SignIn, Some("Sign in")),
    });
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-s".into(),
        value: "done".into(),
        save: true,
    });
    assert!(matches!(
        fx.as_slice(),
        [Effect::ClearNeed { .. }, Effect::ReadPosting { .. }]
    ));
    assert_eq!(r.app.status, AppStatus::Working);

    // Tailor stage: a budget stop mid gap fill re-plans (deterministic, no AI).
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    r.send(AppEvent::Planned {
        plan: plan(TailorStep::Assemble, 2),
    });
    r.send(AppEvent::NeedRaised {
        need: need("n-b", NeedKind::Budget, Some("Over budget")),
    });
    assert!(
        r.send(AppEvent::GapsFilled {
            plan: plan(TailorStep::GapFill, 0)
        })
        .is_empty()
    );
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-b".into(),
        value: "continue".into(),
        save: true,
    });
    assert_eq!(
        fx,
        vec![
            Effect::ClearNeed {
                need_id: "n-b".into()
            },
            Effect::PlanTailor
        ]
    );
    assert_eq!(r.app.tailor_step, None);
    assert!(matches!(
        r.send(AppEvent::Planned {
            plan: plan(TailorStep::Reuse, 0)
        })
        .as_slice(),
        [Effect::RenderVersion { .. }]
    ));
}

#[test]
fn question_options_and_consents() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    let mut q = need("n-q", NeedKind::Question, Some("Willing to relocate?"));
    q.options = vec!["Yes".into(), "No".into()];
    r.send(AppEvent::NeedRaised { need: q });
    assert!(
        r.send(AppEvent::NeedAnswered {
            need_id: "n-q".into(),
            value: "Maybe".into(),
            save: true,
        })
        .is_empty()
    );
    assert_eq!(r.app.status, AppStatus::NeedsYou);
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-q".into(),
        value: "no".into(),
        save: true,
    });
    assert!(has(&fx, |e| matches!(e, Effect::SaveAnswer { .. })));

    // A consent is recorded but never saved to the library.
    r.send(AppEvent::NeedRaised {
        need: need(
            "n-c",
            NeedKind::Consent,
            Some("I agree to the privacy notice"),
        ),
    });
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-c".into(),
        value: CONSENT_AGREE.into(),
        save: true,
    });
    assert!(!has(&fx, |e| matches!(e, Effect::SaveAnswer { .. })));
    assert!(
        r.app
            .answers
            .iter()
            .any(|a| a.question == "I agree to the privacy notice")
    );
}

#[test]
fn duplicate_needs_are_ignored() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::NeedRaised {
        need: need("n-1", NeedKind::Captcha, None),
    });
    assert!(
        r.send(AppEvent::NeedRaised {
            need: need("n-1", NeedKind::Captcha, None)
        })
        .is_empty()
    );
    assert_eq!(r.app.needs.len(), 1);
}

#[test]
fn usage_is_added_in_every_status() {
    let mut r = Run::new();
    let u = StepUsage {
        input: 12_000,
        output: 900,
        cache_read: 20_000,
        cache_write: 0,
        turns: 4,
    };
    let fx = r.send(AppEvent::UsageReported {
        step: "fill".into(),
        usage: u,
        cost_usd: Some(0.12),
    });
    assert!(fx.is_empty());
    assert_eq!(r.app.usage.total_tokens(), u.total_tokens());
    assert_eq!(r.app.usage.by_step["fill"].turns, 4);
    assert_eq!(r.last_op(), "usage");
}

#[test]
fn the_same_input_gives_the_same_result() {
    let events = vec![
        AppEvent::Started,
        AppEvent::PostingRead {
            target: Target::default(),
        },
        AppEvent::Planned {
            plan: plan(TailorStep::Assemble, 1),
        },
        AppEvent::TakeoverStarted,
        AppEvent::GapsFilled {
            plan: plan(TailorStep::GapFill, 0),
        },
        rendered("v-3", true),
        AppEvent::TakeoverEnded,
        AppEvent::Stop { reason: "x".into() },
    ];
    let mut a = base_app();
    for (i, e) in events.into_iter().enumerate() {
        let now = at(i as i64 * 7);
        let one = step(&a, e.clone(), now, None);
        let two = step(&a, e, now, None);
        assert_eq!(one, two);
        a = one.0;
    }
}

// ---------------------------------------------------------------------------------------------
// Run state, budget, well-known answers, version ids.

#[test]
fn a_question_is_saved_only_when_asked() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::NeedRaised {
        need: need("n-q", NeedKind::Question, Some("Notice period?")),
    });
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-q".into(),
        value: "Four weeks".into(),
        save: false,
    });
    assert!(!has(&fx, |e| matches!(e, Effect::SaveAnswer { .. })));
    let a = r
        .app
        .answers
        .iter()
        .find(|a| a.question == "Notice period?")
        .unwrap();
    assert_eq!(a.answer, "Four weeks");
    assert_eq!(a.source, RowSource::User);
    assert_eq!(a.section, FillSection::Questions);
}

fn usage(tokens: u64) -> AppEvent {
    AppEvent::UsageReported {
        step: "fill".into(),
        usage: StepUsage {
            input: tokens,
            ..StepUsage::default()
        },
        cost_usd: None,
    }
}

fn budget_raises(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| {
            matches!(
                e,
                Effect::RaiseNeed {
                    kind: NeedKind::Budget,
                    ..
                }
            )
        })
        .count()
}

#[test]
fn the_budget_is_asked_once_and_continue_is_remembered() {
    let mut r = Run::new();
    r.budget = Some(10_000);
    r.send(AppEvent::Started);
    assert_eq!(budget_raises(&r.send(usage(9_000))), 0, "under the budget");
    let fx = r.send(usage(2_000));
    assert_eq!(budget_raises(&fx), 1, "passed the budget: {fx:?}");
    assert!(matches!(
        fx.as_slice(),
        [Effect::RaiseNeed { options, .. }]
            if options == &[BUDGET_CONTINUE.to_string(), BUDGET_STOP.to_string()]
    ));
    r.send(AppEvent::NeedRaised {
        need: need("n-b", NeedKind::Budget, None),
    });
    assert_eq!(r.app.status, AppStatus::NeedsYou);
    // Open: not asked again.
    assert_eq!(budget_raises(&r.send(usage(500))), 0);
    // Any other value is not an answer.
    assert!(
        r.send(AppEvent::NeedAnswered {
            need_id: "n-b".into(),
            value: "Yes".into(),
            save: false,
        })
        .is_empty()
    );
    assert_eq!(r.last_op(), "ignored");
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-b".into(),
        value: "Continue".into(),
        save: false,
    });
    assert!(has(&fx, |e| matches!(e, Effect::ClearNeed { .. })));
    assert!(r.app.budget_ack);
    assert_eq!(r.app.status, AppStatus::Working);
    // Continued: never asked again for this application, even after a retry.
    assert_eq!(budget_raises(&r.send(usage(50_000))), 0);
    r.send(AppEvent::Stop { reason: "x".into() });
    r.send(AppEvent::Retry);
    r.send(AppEvent::Started);
    assert_eq!(budget_raises(&r.send(usage(1))), 0);
}

#[test]
fn budget_stop_stops_the_application() {
    let mut r = Run::new();
    r.budget = Some(100);
    r.send(AppEvent::Started);
    assert_eq!(budget_raises(&r.send(usage(500))), 1);
    r.send(AppEvent::NeedRaised {
        need: need("n-b", NeedKind::Budget, None),
    });
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-b".into(),
        value: BUDGET_STOP.into(),
        save: false,
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert_eq!(
        r.app.stop_reason.as_deref(),
        Some("Stopped at the usage budget.")
    );
    assert!(r.app.needs.is_empty());
    assert!(has(&fx, |e| *e == Effect::ReleaseTab));
    // Stopped, then retried: the next report over the budget asks again.
    r.send(AppEvent::Retry);
    r.send(AppEvent::Started);
    assert_eq!(budget_raises(&r.send(usage(1))), 1);
    // No budget, no need.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    assert_eq!(budget_raises(&r.send(usage(10_000_000))), 0);
    // Not running: no need (Queued holds no tab).
    let mut r = Run::new();
    r.budget = Some(1);
    assert_eq!(budget_raises(&r.send(usage(5))), 0);
}

fn consent(id: &str, required: bool) -> Need {
    Need {
        required,
        ..need(id, NeedKind::Consent, Some("I agree to the privacy notice"))
    }
}

#[test]
fn consents_take_agree_or_skip() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::NeedRaised {
        need: consent("n-c", true),
    });
    // Not a well-known value.
    assert!(
        r.send(AppEvent::NeedAnswered {
            need_id: "n-c".into(),
            value: "yes".into(),
            save: true,
        })
        .is_empty()
    );
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-c".into(),
        value: CONSENT_AGREE.into(),
        save: true,
    });
    assert!(!has(&fx, |e| matches!(e, Effect::SaveAnswer { .. })));
    let a = r.app.answers.last().unwrap();
    assert_eq!(a.answer, CONSENT_AGREE);
    assert_eq!(a.section, FillSection::Consents);
    assert_eq!(a.source, RowSource::User);
    assert_eq!(r.app.status, AppStatus::Working);

    // An optional consent skipped: cleared, nothing recorded, the run goes on.
    r.send(AppEvent::NeedRaised {
        need: consent("n-o", false),
    });
    let before = r.app.answers.len();
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-o".into(),
        value: CONSENT_SKIP.into(),
        save: false,
    });
    assert!(matches!(
        fx.as_slice(),
        [Effect::ClearNeed { .. }, Effect::ReadPosting { .. }]
    ));
    assert_eq!(r.app.answers.len(), before);
    assert_eq!(r.app.status, AppStatus::Working);

    // A required consent skipped: the application stops, with a reason that says why.
    r.send(AppEvent::NeedRaised {
        need: consent("n-r", true),
    });
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-r".into(),
        value: CONSENT_SKIP.into(),
        save: false,
    });
    assert_eq!(r.app.status, AppStatus::Stopped);
    assert!(
        r.app
            .stop_reason
            .as_deref()
            .unwrap()
            .contains("required consent")
    );
    assert!(has(&fx, |e| *e == Effect::ReleaseTab));

    // A consent shown as a select: the option counts as agreeing.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    let mut c = consent("n-s", true);
    c.options = vec!["I acknowledge".into()];
    r.send(AppEvent::NeedRaised { need: c });
    r.send(AppEvent::NeedAnswered {
        need_id: "n-s".into(),
        value: "i acknowledge".into(),
        save: false,
    });
    assert!(r.app.needs.is_empty());
    assert_eq!(r.app.answers.last().unwrap().answer, "i acknowledge");
}

#[test]
fn version_approvals_carry_the_version_id() {
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::PostingRead {
        target: Target::default(),
    });
    r.send(AppEvent::Planned {
        plan: plan(TailorStep::Assemble, 0),
    });
    let fx = r.send(rendered("v-5", true));
    assert!(matches!(
        fx.as_slice(),
        [Effect::RaiseNeed {
            kind: NeedKind::ApproveVersion,
            version_id: Some(v),
            ..
        }] if v == "v-5"
    ));
    // A need for another version is not this approval.
    let mut wrong = need("n-x", NeedKind::ApproveVersion, None);
    wrong.version_id = Some("v-4".into());
    assert!(r.send(AppEvent::NeedRaised { need: wrong }).is_empty());
    assert_eq!(r.last_op(), "ignored");
    // A need without one gets the awaiting version's.
    r.send(AppEvent::NeedRaised {
        need: need("n-v", NeedKind::ApproveVersion, None),
    });
    assert_eq!(r.app.needs[0].version_id.as_deref(), Some("v-5"));
    let fx = r.send(AppEvent::NeedAnswered {
        need_id: "n-v".into(),
        value: String::new(),
        save: false,
    });
    assert!(has(&fx, |e| *e
        == Effect::ApproveVersion {
            version_id: "v-5".into()
        }));
    assert_eq!(r.app.stage, Stage::Fill);
}

/// One long run with takeovers, held effects, approvals, a budget, an intent, restarts and a
/// reconcile.
fn long_run() -> Vec<AppEvent> {
    vec![
        AppEvent::Started,
        AppEvent::TakeoverStarted,
        AppEvent::Recovered {
            intent_without_proof: false,
        },
        AppEvent::TakeoverEnded,
        AppEvent::PostingRead {
            target: Target::default(),
        },
        AppEvent::Planned {
            plan: plan(TailorStep::Assemble, 1),
        },
        AppEvent::GapsFilled {
            plan: plan(TailorStep::GapFill, 0),
        },
        rendered("v-2", true),
        AppEvent::NeedRaised {
            need: need("n-ver", NeedKind::ApproveVersion, None),
        },
        AppEvent::TakeoverStarted,
        AppEvent::VersionApproved {
            version_id: "v-2".into(),
        },
        AppEvent::FormFilled {
            answers: vec![answer("Email", "sample@mail.example")],
            unknown_fields: vec!["Team size preference".into()],
        },
        AppEvent::TakeoverEnded,
        usage(40_000),
        AppEvent::NeedRaised {
            need: need("n-b", NeedKind::Budget, None),
        },
        AppEvent::NeedAnswered {
            need_id: "n-b".into(),
            value: BUDGET_CONTINUE.into(),
            save: false,
        },
        AppEvent::FormFilled {
            answers: vec![],
            unknown_fields: vec!["Team size preference".into()],
        },
        AppEvent::AgentFinished { answers: vec![] },
        AppEvent::NeedRaised {
            need: need("n-sub", NeedKind::ApproveSubmit, None),
        },
        AppEvent::SubmitApproved { grant_id: None },
        AppEvent::Recovered {
            intent_without_proof: false,
        },
        AppEvent::NeedRaised {
            need: need("n-sub2", NeedKind::ApproveSubmit, None),
        },
        AppEvent::SubmitApproved { grant_id: None },
        AppEvent::IntentWritten {
            intent: intent(&base_app()),
        },
        AppEvent::IntentWritten {
            intent: intent(&base_app()),
        },
        AppEvent::Recovered {
            intent_without_proof: false,
        },
        AppEvent::Reconciled {
            submitted: true,
            proof: Some(proof()),
        },
    ]
}

/// Everything but the log.
fn without_log(a: &Application) -> Application {
    Application {
        log: Vec::new(),
        ..a.clone()
    }
}

#[test]
fn the_log_can_be_truncated_without_changing_behaviour() {
    let budget = Some(30_000);
    for keep in [0usize, 1, 3] {
        let mut full = base_app();
        let mut trimmed = base_app();
        let mut ignored = 0;
        for (i, e) in long_run().into_iter().enumerate() {
            let now = at(i as i64 * 10);
            let (a, fx_a) = step(&full, e.clone(), now, budget);
            let (b, fx_b) = step(&trimmed, e.clone(), now, budget);
            assert_eq!(fx_a, fx_b, "step {i} ({e:?}), keeping {keep} log lines");
            assert_eq!(without_log(&a), without_log(&b), "step {i} ({e:?})");
            if a.log.last().is_some_and(|l| l.op == "ignored") {
                ignored += 1;
            }
            full = a;
            trimmed = b;
            // The host trims the log as it likes: keep only the last `keep` lines.
            let n = trimmed.log.len();
            trimmed.log.drain(..n.saturating_sub(keep));
        }
        assert_eq!(full.status, AppStatus::Submitted);
        assert_eq!(trimmed.status, AppStatus::Submitted);
        // Only the second intent (the same approval) is ignored: the run really went through.
        assert_eq!(ignored, 1, "keeping {keep}");
    }
}

#[test]
fn run_state_is_explicit() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::TakeoverStarted);
    assert!(r.app.taken_over);
    r.send(AppEvent::TakeoverEnded);
    assert!(!r.app.taken_over);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    assert!(!r.app.intent_written);
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });
    assert!(r.app.intent_written);

    // Held effects live on the application, and a hand back with an empty log still replays.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::TakeoverStarted);
    r.send(AppEvent::Recovered {
        intent_without_proof: false,
    });
    assert!(matches!(
        r.app.held.as_slice(),
        [Effect::ReadPosting { .. }]
    ));
    r.app.log.clear();
    let fx = r.send(AppEvent::TakeoverEnded);
    assert!(matches!(
        fx.as_slice(),
        [Effect::ResumeAutomation, Effect::ReadPosting { .. }]
    ));
    assert!(r.app.held.is_empty());

    // Stopping while taken over releases the tab: no takeover remains.
    let mut r = Run::new();
    r.send(AppEvent::Started);
    r.send(AppEvent::TakeoverStarted);
    r.send(AppEvent::Stop { reason: "x".into() });
    assert!(!r.app.taken_over);
}

/// `FillAgain` (a multi-step site's tab gone after a restart): the open approval is withdrawn,
/// the fill runs again from the start with the answers kept, and only a fresh approval after the
/// new fill writes an intent.
#[test]
fn fill_again_withdraws_the_approval_and_asks_for_a_fresh_one() {
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::NeedRaised {
        need: need("n-sub", NeedKind::ApproveSubmit, None),
    });
    let answers = r.app.answers.clone();
    let fx = r.send(AppEvent::FillAgain);
    assert_eq!(
        (r.app.status, r.app.stage),
        (AppStatus::Working, Stage::Fill)
    );
    assert_eq!(r.last_op(), nv_core::flow::OP_REFILL);
    assert!(r.app.needs.is_empty(), "the approval is withdrawn");
    assert_eq!(
        fx,
        vec![
            Effect::ClearNeed {
                need_id: "n-sub".into()
            },
            Effect::FillForm {
                version_id: "v-1".into()
            },
            Effect::UploadStatus,
        ]
    );
    assert_eq!(r.app.answers, answers, "the stored answers are kept");
    // The earlier approval is not carried across: approving now is ignored.
    assert!(
        r.send(AppEvent::SubmitApproved { grant_id: None })
            .is_empty()
    );
    assert_eq!(r.last_op(), "ignored");
    assert_eq!(r.app.status, AppStatus::Working);
    // A restart during the new fill resumes it (nothing is lost, nothing is written).
    let fx = r.send(AppEvent::Recovered {
        intent_without_proof: false,
    });
    assert_eq!(
        fx,
        vec![Effect::FillForm {
            version_id: "v-1".into()
        }]
    );
    // The form is ready again: a fresh approval is asked for, and only it writes an intent.
    let fx = r.send(AppEvent::FormFilled {
        answers: vec![],
        unknown_fields: vec![],
    });
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);
    assert!(has(&fx, |e| matches!(
        e,
        Effect::RaiseNeed {
            kind: NeedKind::ApproveSubmit,
            ..
        }
    )));
    assert!(!has(&fx, |e| matches!(
        e,
        Effect::WriteSubmitIntent { .. } | Effect::AllowSubmit
    )));
    r.send(AppEvent::NeedRaised {
        need: need("n-sub2", NeedKind::ApproveSubmit, None),
    });
    let fx = r.send(AppEvent::SubmitApproved { grant_id: None });
    assert_eq!(
        fx.iter()
            .filter(|e| matches!(e, Effect::WriteSubmitIntent { .. }))
            .count(),
        1
    );
}

#[test]
fn fill_again_applies_only_to_an_untaken_ready_application() {
    // Taken over: refused until the hand back.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::TakeoverStarted);
    assert!(r.send(AppEvent::FillAgain).is_empty());
    assert_eq!(r.last_op(), "ignored");
    assert_eq!(r.app.status, AppStatus::ReadyToSubmit);

    // Another need open at the submit stage (NeedsYou): refused.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::NeedRaised {
        need: need("n-cap", NeedKind::Captcha, None),
    });
    assert_eq!(r.app.status, AppStatus::NeedsYou);
    assert!(r.send(AppEvent::FillAgain).is_empty());
    assert_eq!(r.last_op(), "ignored");

    // Submitting (an intent may exist): never.
    let mut r = Run::new();
    to_ready(&mut r);
    r.send(AppEvent::SubmitApproved { grant_id: None });
    assert!(r.send(AppEvent::FillAgain).is_empty());
    assert_eq!(r.app.status, AppStatus::Submitting);
    let i = intent(&r.app);
    r.send(AppEvent::IntentWritten { intent: i });
    assert!(r.send(AppEvent::FillAgain).is_empty());
    assert_eq!(r.app.status, AppStatus::Submitting);

    // Working, queued, finished: ignored.
    let mut r = Run::new();
    assert!(r.send(AppEvent::FillAgain).is_empty());
    r.send(AppEvent::Started);
    assert!(r.send(AppEvent::FillAgain).is_empty());
    assert_eq!(r.app.stage, Stage::Read);
}
