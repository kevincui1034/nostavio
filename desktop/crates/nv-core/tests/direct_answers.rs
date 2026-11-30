//! Round 7 (`nostavio-direct-answers.md` §5): the direct answers' tables. Each willingness topic
//! with its positive and negative wording and its option set; for every fact kind at least three
//! look-alike wordings that must NOT be answered for the user; the decline option among its
//! variants; similarity never crossing kinds; no rule producing a value outside the field's
//! options; and the two properties (Ask me never answers for the user; a fact is never answered
//! without a profile or library source, in any mode). All people and employers are fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::direct::{
    AnswerRules, builtin_topics, classify, decline_option, favourable, is_decline,
    question_from_page, remember_scope, similarity,
};
use nv_core::*;

fn rules() -> AnswerRules {
    AnswerRules::builtin()
}

fn yn() -> Vec<String> {
    vec!["Yes".into(), "No".into()]
}

fn kind_of(label: &str) -> direct::Classified {
    classify(label, &yn(), FormQuestionType::Select, &rules())
}

fn q(
    id: &str,
    label: &str,
    required: bool,
    kind: FormQuestionType,
    options: &[&str],
) -> FormQuestion {
    FormQuestion {
        id: id.into(),
        label: label.into(),
        required,
        kind,
        options: options.iter().map(|s| s.to_string()).collect(),
    }
}

/// A persona with every recorded fact the plan reads, nothing for the questions below.
fn persona() -> WorkspaceView {
    WorkspaceView {
        identity: Identity {
            name: "Wren Calloway".into(),
            email: "wren@calloway.example".into(),
            phone: "555-0177".into(),
            location: "Tacoma, WA".into(),
            ..Identity::default()
        },
        profile: ApplicationProfile {
            work_authorization: "Yes, in the United States".into(),
            sponsorship_now: "No".into(),
            sponsorship_future: "No".into(),
            relocate: "no".into(),
            gender: "prefer not to say".into(),
            race: String::new(),
            veteran: "Not a veteran".into(),
            disability: "prefer not to say".into(),
            start_rule: Some(StartRule::WeeksAfterOffer(2)),
            ..ApplicationProfile::default()
        },
        ..WorkspaceView::default()
    }
}

fn target(questions: Vec<FormQuestion>) -> Target {
    Target {
        company: "Halden Freight".into(),
        role: "Platform Engineer".into(),
        location: "Seattle, WA".into(),
        form_questions: questions,
        ..Target::default()
    }
}

fn plan_with(
    ws: &WorkspaceView,
    questions: Vec<FormQuestion>,
    mode: AnswerMode,
    settings: &AnswersForYou,
) -> FillPlan {
    let r = rules();
    let d = DirectAnswers {
        rules: &r,
        settings,
    };
    build_fill_plan_direct(
        ws,
        &target(questions),
        None,
        mode,
        Some(Timestamp::parse("2026-11-27").unwrap()),
        &[],
        Some(&d),
    )
}

fn plan(questions: Vec<FormQuestion>, mode: AnswerMode) -> FillPlan {
    plan_with(&persona(), questions, mode, &AnswersForYou::default())
}

fn row<'a>(p: &'a FillPlan, id: &str) -> &'a FillRow {
    p.rows.iter().find(|r| r.id == id).expect("a row")
}

// ---------------------------------------------------------------------------------------------
// Willingness topics

/// Each built-in topic: a positive and a negative wording, on its option set, in Automatic.
#[test]
fn every_topic_answers_its_positive_and_negative_wording_favourably() {
    let table: &[(&str, &str, &str)] = &[
        (
            "onCall",
            "Are you open to working on call one week in six?",
            "Do you have any restriction on working on call?",
        ),
        (
            "travel",
            "Are you willing to travel up to a quarter of the time?",
            "Is there anything that prevents you from travelling for work?",
        ),
        (
            "overtime",
            "Are you able to work overtime during releases?",
            "Are you unable to work overtime?",
        ),
        (
            "weekends",
            "Are you available to work weekends now and then?",
            "Do you have any limitation on weekend work?",
        ),
        (
            "shifts",
            "Are you comfortable working rotating shifts?",
            "Do you have any restriction on night work?",
        ),
        (
            "office",
            "Are you willing to work from the office three days a week?",
            "Is anything preventing you from being in office two days a week?",
        ),
        (
            "backgroundCheck",
            "Are you willing to undergo a background check?",
            "Do you object to a background check?",
        ),
        (
            "drugTest",
            "Are you willing to take a drug test?",
            "Do you object to a drug screening?",
        ),
    ];
    let topics = builtin_topics();
    assert_eq!(topics.len(), table.len(), "a row per built-in topic");
    for (id, pos, neg) in table {
        let c = kind_of(pos);
        assert_eq!(
            (c.kind, c.topic.as_str(), c.negative),
            (QuestionKind::Willingness, *id, false),
            "{pos}"
        );
        let c = kind_of(neg);
        assert_eq!(
            (c.kind, c.topic.as_str(), c.negative),
            (QuestionKind::Willingness, *id, true),
            "{neg}"
        );
        let p = plan(
            vec![
                q("p", pos, true, FormQuestionType::Select, &["Yes", "No"]),
                q("n", neg, true, FormQuestionType::Select, &["Yes", "No"]),
            ],
            AnswerMode::Automatic,
        );
        let (rp, rn) = (row(&p, "p"), row(&p, "n"));
        assert_eq!(
            (rp.value.as_str(), rp.source),
            ("Yes", RowSource::AnsweredForYou),
            "{pos}"
        );
        assert_eq!(
            rp.rule.as_deref(),
            Some(format!("willingness.{id}").as_str())
        );
        assert_eq!(
            (rn.value.as_str(), rn.source),
            ("No", RowSource::AnsweredForYou),
            "{neg}"
        );
        let a = rp.to_answer().unwrap();
        assert_eq!(a.source, RowSource::AnsweredForYou);
        assert!(a.rule.is_some() && a.rule_note.is_some());
    }
}

/// The option text the form uses is the one placed (`YES`, `no`), and a set the topic does not
/// understand is asked.
#[test]
fn only_a_recognised_option_set_is_answered_and_by_its_own_text() {
    let topic = builtin_topics()
        .into_iter()
        .find(|t| t.id == "onCall")
        .unwrap();
    let opts = |o: &[&str]| o.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        favourable(&topic, false, &opts(&["YES", "no"])).as_deref(),
        Some("YES")
    );
    assert_eq!(
        favourable(&topic, true, &opts(&["Select One", "Yes", "No"])).as_deref(),
        Some("No")
    );
    assert_eq!(
        favourable(&topic, false, &opts(&["No", "Yes"])).as_deref(),
        Some("Yes"),
        "never by position"
    );
    for set in [
        &["Yes", "No", "Maybe"][..],
        &["Always", "Sometimes", "Never"],
        &["Yes, happily", "No"],
        &["Yes"],
        &[],
    ] {
        assert_eq!(favourable(&topic, false, &opts(set)), None, "{set:?}");
    }
    // A free-text field is never answered favourably.
    let p = plan(
        vec![q(
            "t",
            "Are you open to working on call one week in six?",
            true,
            FormQuestionType::Text,
            &[],
        )],
        AnswerMode::Automatic,
    );
    assert_eq!(row(&p, "t").state, RowState::NeedsYou);
    assert_eq!(row(&p, "t").source, RowSource::None);
}

/// An unrecognised wording, a negation beside a positive wording, two topics in one question,
/// or a place named: asked, never guessed.
#[test]
fn unrecognised_or_mixed_willingness_wordings_are_asked() {
    for label in [
        "Are you willing to relocate or travel?",
        "Are you open to working on call, or not?",
        "Are you willing to work weekends and evenings?",
        "Would you be willing to mentor juniors?",
        "Are you comfortable with ambiguity?",
        "Are you willing to travel to Germany for a month?",
        "When could you start, and are you open to weekend work?",
    ] {
        let c = kind_of(label);
        assert!(
            !c.known_willingness() || label.contains("Germany"),
            "{label}: {c:?}"
        );
        let p = plan(
            vec![q(
                "x",
                label,
                true,
                FormQuestionType::Select,
                &["Yes", "No"],
            )],
            AnswerMode::Automatic,
        );
        let x = row(&p, "x");
        assert_ne!(x.source, RowSource::AnsweredForYou, "{label}");
        // Asked, or what the user recorded (the relocation rule reads the first of the two).
        assert!(
            x.state == RowState::NeedsYou || x.source == RowSource::Profile,
            "{label}: {x:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The line that must not move: look-alikes of every fact kind

/// For every fact kind, wordings that look like willingness but state a fact about the person.
/// Each classifies as a fact and none is answered for the user in Automatic mode.
const LOOK_ALIKES: &[(&str, &[&str])] = &[
    (
        "rightToWork",
        &[
            "Are you legally able to work in the country of this role?",
            "Are you able to provide proof of your eligibility to work?",
            "Are you willing to show documentation of your right to work?",
            "Are you authorized to work for any employer?",
        ],
    ),
    (
        "sponsorship",
        &[
            "Are you willing to work without visa sponsorship?",
            "Would you be comfortable not needing sponsorship?",
            "Are you open to roles that do not sponsor a work visa?",
        ],
    ),
    (
        "citizenship",
        &[
            "Are you open to confirming your citizenship?",
            "Are you comfortable stating your nationality?",
            "Are you able to show a passport or a green card?",
        ],
    ),
    (
        "permits",
        &[
            "Are you willing to obtain a work permit?",
            "Are you able to get a residence permit in time?",
            "Are you open to applying for a permit?",
        ],
    ),
    (
        "age",
        &[
            "Are you at least 18?",
            "Are you willing to confirm you are over 21?",
            "Are you able to work if you are under the minimum age?",
        ],
    ),
    (
        "education",
        &[
            "Are you willing to complete a degree?",
            "Are you open to finishing your bachelor's?",
            "Are you comfortable sharing your GPA?",
        ],
    ),
    (
        "experience",
        &[
            "Are you comfortable with five years of experience in Rust?",
            "Are you able to work with Kubernetes at an expert proficiency?",
            "Are you open to roles that need expertise in Go?",
        ],
    ),
    (
        "licences",
        &[
            "Do you have a valid driver's licence?",
            "Are you willing to drive with a valid driving license?",
            "Are you able to obtain a CDL?",
            "Are you willing to get certified in cloud security?",
        ],
    ),
    (
        "clearance",
        &[
            "Are you willing to obtain a security clearance?",
            "Are you able to sit a polygraph?",
            "Are you open to vetting for a Secret role?",
        ],
    ),
    (
        "languages",
        &[
            "Are you willing to work in Spanish?",
            "Are you comfortable speaking French with clients?",
            "Are you able to read and write German?",
        ],
    ),
    (
        "legalHistory",
        &[
            "Have you ever been convicted of a felony?",
            "Are you willing to disclose any criminal record?",
            "Are you able to pass a background check?",
            "Are you comfortable confirming you have no pending charges?",
            "Would you pass a drug test?",
        ],
    ),
    (
        "nonCompete",
        &[
            "Are you bound by a non-compete agreement?",
            "Are you willing to work despite a non-solicitation clause?",
            "Are you open to roles that conflict with a restrictive covenant?",
        ],
    ),
    (
        "relatives",
        &[
            "Are you related to anyone who works here?",
            "Are you comfortable disclosing family members employed by us?",
            "Are you willing to tell us if you know anyone at Halden Freight?",
        ],
    ),
    (
        "earlierEmployment",
        &[
            "Have you previously worked for Halden Freight?",
            "Are you a former employee?",
            "Are you open to a rehire if you were employed by us before?",
        ],
    ),
    (
        "references",
        &[
            "Are you willing to provide three references?",
            "Are you able to give two professional referees?",
            "Are you comfortable with us contacting your references?",
        ],
    ),
    (
        "address",
        &[
            "Are you willing to commute to our office?",
            "Are you comfortable with a location in Portland?",
            "Are you available to work from your home address?",
        ],
    ),
    (
        "dates",
        &[
            "Are you available on the date of the interview?",
            "Are you willing to tell us what year you graduated?",
            "Are you able to give us the dates of your last job?",
        ],
    ),
    (
        "pay",
        &[
            "Are you comfortable with a salary of 100000?",
            "Are you willing to work for the posted pay range?",
            "Are you open to an hourly rate of 50?",
        ],
    ),
];

#[test]
fn every_fact_look_alike_is_a_fact_and_never_answered_for_you() {
    let r = rules();
    for (kind, wordings) in LOOK_ALIKES {
        assert!(wordings.len() >= 3, "{kind}: at least three look-alikes");
        for w in *wordings {
            let c = classify(w, &yn(), FormQuestionType::Select, &r);
            assert_eq!(c.kind, QuestionKind::Fact, "{kind}: {w:?} read as {c:?}");
            for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
                let p = plan(
                    vec![q("f", w, true, FormQuestionType::Select, &["Yes", "No"])],
                    mode,
                );
                let row = row(&p, "f");
                assert_ne!(
                    row.source,
                    RowSource::AnsweredForYou,
                    "{kind}: {w:?} in {mode:?}"
                );
                assert!(
                    row.value.is_empty()
                        || matches!(
                            row.source,
                            RowSource::Profile | RowSource::Library | RowSource::Identity
                        ),
                    "{w:?}: {row:?}"
                );
            }
        }
    }
    // The spec's own pairs.
    assert_eq!(
        kind_of("Are you legally able to work in the United States?").kind,
        QuestionKind::Fact
    );
    assert!(kind_of("Are you willing to undergo a background check").known_willingness());
    assert_eq!(
        kind_of("Have you ever been convicted").kind,
        QuestionKind::Fact
    );
}

/// Removing a built-in fact wording from the stored rules does not reopen it: the built-in
/// fact wordings always apply.
#[test]
fn a_removed_fact_wording_still_applies() {
    let mut kinds = direct::builtin_kinds();
    kinds.retain(|k| k.kind != QuestionKind::Fact);
    let mut topics = builtin_topics();
    // A user topic trying to catch the right-to-work question.
    topics.push(WillingnessTopic {
        id: "mine".into(),
        name: "Mine".into(),
        positive: vec!["able to * work in".into()],
        negative: vec![],
        favourable: "Yes".into(),
        favourable_negative: "No".into(),
        option_sets: vec![vec!["Yes".into(), "No".into()]],
    });
    let r = AnswerRules::new(&kinds, &topics, 85);
    let c = classify(
        "Are you legally able to work in Canada?",
        &yn(),
        FormQuestionType::Select,
        &r,
    );
    assert_eq!(c.kind, QuestionKind::Fact);
}

// ---------------------------------------------------------------------------------------------
// Self-identification

#[test]
fn the_decline_option_is_found_among_its_variants() {
    let opts = |o: &[&str]| o.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    for decline in [
        "I do not wish to answer",
        "I don't wish to answer",
        "I do not want to answer",
        "Decline to self-identify",
        "I decline to answer",
        "Prefer not to say",
        "I choose not to disclose",
        "I would rather not say",
        "I do not wish to self-identify",
    ] {
        assert!(is_decline(decline), "{decline}");
        let o = opts(&[
            "Yes, I have a disability (or previously had one)",
            "No, I do not have a disability",
            decline,
        ]);
        assert_eq!(decline_option(&o).as_deref(), Some(decline), "{decline}");
    }
    assert!(!is_decline("No, I do not have a disability"));
    assert!(!is_decline("I am not a protected veteran"));
    // Two decline options: neither is picked.
    assert_eq!(
        decline_option(&opts(&["Female", "Decline", "Prefer not to say"])),
        None
    );
    assert_eq!(decline_option(&opts(&["Female", "Male"])), None);
}

/// The Workday-like replica's disability box (its label says nothing; its options do), and the
/// voluntary block: Automatic takes the form's decline option, Ask me asks with the decline
/// option offered (the profile says "prefer not to say").
#[test]
fn self_identification_declines_in_automatic_and_is_asked_in_ask_me() {
    let questions = || {
        vec![
            q(
                "disability",
                "Please check one of the boxes below",
                true,
                FormQuestionType::Select,
                &[
                    "Yes, I have a disability (or previously had a disability)",
                    "No, I do not have a disability",
                    "I do not want to answer",
                ],
            ),
            q(
                "gender",
                "Gender",
                true,
                FormQuestionType::Select,
                &[
                    "Female",
                    "Male",
                    "Non-binary",
                    "I do not wish to self-identify",
                ],
            ),
            q(
                "race",
                "Ethnicity",
                true,
                FormQuestionType::Select,
                &[
                    "Asian",
                    "White",
                    "Two or More Races",
                    "I do not wish to answer",
                ],
            ),
            // A substantive answer that does not fit the options: asked, never declined over it.
            q(
                "veteran",
                "Veteran Status",
                true,
                FormQuestionType::Select,
                &[
                    "I am a protected veteran",
                    "I am not a protected veteran",
                    "I don't wish to answer",
                ],
            ),
        ]
    };
    // Round 7 correction: a saved "prefer not to say" is the user's own answer (step 1), in
    // both modes: the form's own decline option, from the profile, never `answeredForYou`.
    for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
        let p = plan(questions(), mode);
        let d = row(&p, "disability");
        assert_eq!(
            (d.value.as_str(), d.source),
            ("I do not want to answer", RowSource::Profile),
            "{mode:?}"
        );
        assert_eq!(d.rule, None);
        let g = row(&p, "gender");
        assert_eq!(
            (g.value.as_str(), g.source),
            ("I do not wish to self-identify", RowSource::Profile)
        );
        // A specific answer that maps to no option by its text: asked in both modes, never
        // declined over it.
        assert_eq!(row(&p, "veteran").state, RowState::NeedsYou, "{mode:?}");
    }
    // Nothing saved: Automatic takes the decline option (answered for you); Ask me asks.
    let auto = plan(questions(), AnswerMode::Automatic);
    let r = row(&auto, "race");
    assert_eq!(
        (r.value.as_str(), r.source),
        ("I do not wish to answer", RowSource::AnsweredForYou)
    );
    assert_eq!(r.rule.as_deref(), Some("selfId.decline"));
    let ask = plan(questions(), AnswerMode::SemiManual);
    assert_eq!(row(&ask, "race").state, RowState::NeedsYou);
    assert_eq!(
        row(&ask, "race").suggestion,
        None,
        "nothing saved: nothing offered"
    );
    assert_eq!(row(&ask, "race").remember, Some(AnswerScope::Global));
    // The disability box with nothing saved: the same two outcomes.
    let mut ws = persona();
    ws.profile.disability = String::new();
    let auto = plan_with(
        &ws,
        questions(),
        AnswerMode::Automatic,
        &AnswersForYou::default(),
    );
    assert_eq!(row(&auto, "disability").source, RowSource::AnsweredForYou);
    let ask = plan_with(
        &ws,
        questions(),
        AnswerMode::SemiManual,
        &AnswersForYou::default(),
    );
    assert_eq!(row(&ask, "disability").state, RowState::NeedsYou);
    // `Ask me` for self-identification in Automatic.
    let s = AnswersForYou {
        self_identify: SelfIdAnswers::Ask,
        ..AnswersForYou::default()
    };
    let p = plan_with(&ws, questions(), AnswerMode::Automatic, &s);
    assert_eq!(row(&p, "disability").state, RowState::NeedsYou);
    // A saved answer in the library maps the same way (source library).
    let mut ws = persona();
    ws.profile.gender = String::new();
    ws.library = vec![saved(
        "g",
        "Gender",
        "Prefer not to say",
        AnswerScope::Global,
    )];
    let p = plan_with(
        &ws,
        questions(),
        AnswerMode::SemiManual,
        &AnswersForYou::default(),
    );
    let g = row(&p, "gender");
    assert_eq!(
        (g.value.as_str(), g.source, g.library_id.as_deref()),
        (
            "I do not wish to self-identify",
            RowSource::Library,
            Some("g")
        )
    );
    // A saved decline on a field that offers no decline option: asked.
    let mut ws = persona();
    ws.profile.gender = "prefer not to say".into();
    let p = plan_with(
        &ws,
        vec![q(
            "gender",
            "Gender",
            true,
            FormQuestionType::Select,
            &["Female", "Male"],
        )],
        AnswerMode::Automatic,
        &AnswersForYou::default(),
    );
    assert_eq!(row(&p, "gender").state, RowState::NeedsYou);
    assert_ne!(row(&p, "gender").source, RowSource::AnsweredForYou);
}

// ---------------------------------------------------------------------------------------------
// Preferences

/// The Lever replica's two questions: Automatic answers the on-call question Yes and the start
/// question from the start rule; Ask me asks both, the start rule's phrase offered.
#[test]
fn the_lever_questions_in_both_modes() {
    let questions = || {
        vec![
            q(
                "start",
                "When could you start?",
                true,
                FormQuestionType::Text,
                &[],
            ),
            q(
                "oncall",
                "Are you open to working on call one week in six?",
                true,
                FormQuestionType::Select,
                &["Yes", "No"],
            ),
        ]
    };
    // Round 7 correction: the start rule is something the app knows: step 1, both modes.
    for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
        let p = plan(questions(), mode);
        let s = row(&p, "start");
        assert_eq!(
            (s.value.as_str(), s.source),
            ("Two weeks after an offer", RowSource::Profile),
            "{mode:?}"
        );
        assert_eq!(s.rule, None);
    }
    let auto = plan(questions(), AnswerMode::Automatic);
    assert_eq!(row(&auto, "oncall").value, "Yes");
    assert!(auto.needs_you.is_empty());
    let ask = plan(questions(), AnswerMode::SemiManual);
    assert_eq!(ask.needs_you.len(), 1, "only the on-call question");
    assert_eq!(
        row(&ask, "oncall").suggestion,
        None,
        "the favourable answer is never offered in Ask me"
    );
    assert_eq!(row(&ask, "oncall").kind, Some(QuestionKind::Willingness));
    // No start rule and no phrase: asked (and remembered everywhere), even in Automatic.
    let mut ws = persona();
    ws.profile.start_rule = None;
    for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
        let p = plan_with(&ws, questions(), mode, &AnswersForYou::default());
        assert_eq!(row(&p, "start").state, RowState::NeedsYou);
        assert_eq!(row(&p, "start").remember, Some(AnswerScope::Global));
    }
    // A relocation preference that is No stays No (truthful, not favourable).
    let p = plan(
        vec![q(
            "r",
            "Would you consider moving to our city?",
            true,
            FormQuestionType::Select,
            &["Yes", "No"],
        )],
        AnswerMode::Automatic,
    );
    assert_ne!(row(&p, "r").value, "Yes");
}

/// `Willingness questions: Ask me`, and a topic switched off: asked.
#[test]
fn the_settings_switch_willingness_off() {
    let qs = || {
        vec![q(
            "o",
            "Are you open to working on call one week in six?",
            true,
            FormQuestionType::Select,
            &["Yes", "No"],
        )]
    };
    let ask = AnswersForYou {
        willingness: WillingnessAnswers::Ask,
        ..AnswersForYou::default()
    };
    assert_eq!(
        row(
            &plan_with(&persona(), qs(), AnswerMode::Automatic, &ask),
            "o"
        )
        .state,
        RowState::NeedsYou
    );
    let mut off = AnswersForYou::default();
    off.topics.insert("onCall".into(), false);
    assert_eq!(
        row(
            &plan_with(&persona(), qs(), AnswerMode::Automatic, &off),
            "o"
        )
        .state,
        RowState::NeedsYou
    );
    // A remote-only user is asked about office days.
    let mut ws = persona();
    ws.profile.work_mode = "remote".into();
    let p = plan_with(
        &ws,
        vec![q(
            "d",
            "Are you willing to work from the office three days a week?",
            true,
            FormQuestionType::Select,
            &["Yes", "No"],
        )],
        AnswerMode::Automatic,
        &AnswersForYou::default(),
    );
    assert_eq!(row(&p, "d").state, RowState::NeedsYou);
}

// ---------------------------------------------------------------------------------------------
// Close saved answers and similarity

fn saved(id: &str, question: &str, answer: &str, scope: AnswerScope) -> LibraryAnswer {
    LibraryAnswer {
        id: id.into(),
        question_norm: answers::normalize_question(question),
        question: question.into(),
        answer: answer.into(),
        scope,
        kind: AnswerKind::Fact,
        confirmed: true,
    }
}

#[test]
fn similarity_never_crosses_kinds_polarity_numbers_or_countries() {
    let r = rules();
    assert_eq!(
        similarity(
            "Are you open to working on call?",
            "Are you open to working on call?"
        ),
        100
    );
    assert!(
        similarity(
            "Are you open to working on call one week in six?",
            "Are you open to work on call one week in six"
        ) >= 85
    );
    let pairs: &[(&str, &str, bool)] = &[
        (
            "Are you open to working on call one week in six?",
            "Are you open to work on-call one week in six?",
            true,
        ),
        (
            "Are you able to work on call?",
            "Are you unable to work on call?",
            false,
        ),
        (
            "Are you open to working on call one week in six?",
            "Are you open to working on call one week in four?",
            false,
        ),
        (
            "Are you willing to travel for work?",
            "Are you willing to work overtime for work?",
            false,
        ),
        (
            "Are you legally authorized to work in Canada?",
            "Are you legally authorized to work in Germany?",
            false,
        ),
        (
            "Are you willing to undergo a background check?",
            "Are you able to pass a background check?",
            false,
        ),
    ];
    for (a, b, same) in pairs {
        assert_eq!(r.same_question(a, b), *same, "{a} / {b}");
    }
}

#[test]
fn a_close_saved_answer_is_used_unasked_only_for_willingness() {
    let mut ws = persona();
    ws.library = vec![
        saved(
            "w",
            "Are you open to work on-call one week in six?",
            "No",
            AnswerScope::Global,
        ),
        saved(
            "f",
            "Have you got a current driving licence?",
            "Yes",
            AnswerScope::Global,
        ),
    ];
    let qs = || {
        vec![
            q(
                "w",
                "Are you open to working on call one week in six?",
                true,
                FormQuestionType::Select,
                &["Yes", "No"],
            ),
            q(
                "f",
                "Have you got a current driving licence for this?",
                true,
                FormQuestionType::Select,
                &["Yes", "No"],
            ),
        ]
    };
    let auto = plan_with(&ws, qs(), AnswerMode::Automatic, &AnswersForYou::default());
    let w = row(&auto, "w");
    assert_eq!(
        (w.value.as_str(), w.source),
        ("No", RowSource::AnsweredForYou),
        "the user's own answer, not the favourable one"
    );
    assert_eq!(
        (w.rule.as_deref(), w.library_id.as_deref()),
        (Some("similar"), Some("w"))
    );
    let f = row(&auto, "f");
    assert_eq!(
        f.state,
        RowState::NeedsYou,
        "a fact is only ever a suggestion"
    );
    assert_eq!(f.suggestion.as_deref(), Some("Yes"));
    let ask = plan_with(&ws, qs(), AnswerMode::SemiManual, &AnswersForYou::default());
    assert_eq!(row(&ask, "w").state, RowState::NeedsYou);
    assert_eq!(row(&ask, "w").suggestion.as_deref(), Some("No"));
    // A saved value that is not one of the options is never offered.
    ws.library = vec![saved(
        "w",
        "Are you open to work on-call one week in six?",
        "Sometimes",
        AnswerScope::Global,
    )];
    let p = plan_with(&ws, qs(), AnswerMode::SemiManual, &AnswersForYou::default());
    assert_eq!(row(&p, "w").suggestion, None);
}

// ---------------------------------------------------------------------------------------------
// Properties

/// Every question shape the tables above use, over a spread of option sets, in both modes and
/// every settings combination: Ask me never answers for the user; no fact question is answered
/// without a profile, identity or library source; every rule-chosen value is one of the
/// field's options (or the start rule's phrase on a text field).
#[test]
fn properties_hold_over_every_wording_option_set_and_setting() {
    let mut labels: Vec<String> = LOOK_ALIKES
        .iter()
        .flat_map(|(_, w)| w.iter().map(|s| s.to_string()))
        .collect();
    labels.extend(
        [
            "Are you open to working on call one week in six?",
            "Do you have any restriction on travel?",
            "When could you start?",
            "Please check one of the boxes below",
            "Gender",
            "Are you willing to undergo a background check?",
            "Would you consider relocating?",
            "Are you happy to work weekends?",
            "What is your favourite colour?",
            "Do you prefer remote or hybrid work?",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    let option_sets: Vec<Vec<&str>> = vec![
        vec![],
        vec!["Yes", "No"],
        vec!["No", "Yes"],
        vec!["Select One", "Yes", "No"],
        vec!["YES", "NO", "Not sure"],
        vec![
            "Yes, I have a disability",
            "No, I do not have a disability",
            "I do not want to answer",
        ],
        vec!["Female", "Male", "I do not wish to self-identify"],
        vec!["Two weeks after an offer", "Immediately", "One month"],
    ];
    let settings = [
        AnswersForYou::default(),
        AnswersForYou {
            willingness: WillingnessAnswers::Ask,
            self_identify: SelfIdAnswers::Ask,
            ..AnswersForYou::default()
        },
    ];
    let r = rules();
    for label in &labels {
        for opts in &option_sets {
            let kind = if opts.is_empty() {
                FormQuestionType::Text
            } else {
                FormQuestionType::Select
            };
            let question = q("x", label, true, kind, opts);
            let c = classify(label, &question.options, kind, &r);
            for s in &settings {
                for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
                    let p = plan_with(&persona(), vec![question.clone()], mode, s);
                    let row = row(&p, "x");
                    if mode == AnswerMode::SemiManual {
                        assert_ne!(
                            row.source,
                            RowSource::AnsweredForYou,
                            "Ask me answered {label:?} {opts:?}"
                        );
                    }
                    if c.kind == QuestionKind::Fact && !row.value.is_empty() {
                        assert!(
                            matches!(
                                row.source,
                                RowSource::Profile | RowSource::Identity | RowSource::Library
                            ),
                            "a fact answered from {:?}: {label:?} {opts:?}",
                            row.source
                        );
                    }
                    if row.source == RowSource::AnsweredForYou {
                        if opts.is_empty() {
                            assert_eq!(
                                row.rule.as_deref(),
                                Some("preference.start"),
                                "{label:?}: free text only by the start rule"
                            );
                        } else {
                            assert!(
                                opts.contains(&row.value.as_str()),
                                "{label:?}: {:?} is not one of {opts:?}",
                                row.value
                            );
                        }
                        assert_ne!(c.kind, QuestionKind::Fact);
                    }
                    if let Some(sug) = &row.suggestion
                        && !opts.is_empty()
                    {
                        assert!(
                            opts.contains(&sug.as_str()),
                            "{label:?}: suggestion {sug:?} not in {opts:?}"
                        );
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Where an answer is remembered, and a field read from the page

#[test]
fn the_remember_scope_follows_the_kind() {
    let r = rules();
    let scope = |label: &str| {
        let c = classify(label, &[], FormQuestionType::Text, &r);
        remember_scope(
            label,
            &c,
            "Halden Freight, Inc.",
            "Platform Engineer",
            Some("United States"),
        )
    };
    assert_eq!(
        scope("Do you hold a forklift certificate?"),
        AnswerScope::Global,
        "a fact about the person: everywhere"
    );
    assert_eq!(
        scope("Why do you want to join Halden Freight?"),
        AnswerScope::Employer("Halden Freight, Inc.".into())
    );
    assert_eq!(
        scope("What draws you to the Platform Engineer role?"),
        AnswerScope::Employer("Halden Freight, Inc.".into())
    );
    assert_eq!(
        scope("Are you legally authorized to work in Canada?"),
        AnswerScope::Country("Canada".into())
    );
    assert_eq!(
        scope("Will you require sponsorship?"),
        AnswerScope::Country("United States".into()),
        "the role's country"
    );
    assert_eq!(
        scope("Are you open to working on call?"),
        AnswerScope::Global
    );
    let c = classify(
        "Will you require sponsorship?",
        &[],
        FormQuestionType::Text,
        &r,
    );
    assert_eq!(
        remember_scope(
            "Will you require sponsorship?",
            &c,
            "Halden Freight",
            "",
            None
        ),
        AnswerScope::Employer("Halden Freight".into()),
        "no country known: this employer only"
    );
}

#[test]
fn a_page_field_becomes_a_question_when_its_label_can_be_read() {
    let opts: Vec<String> = vec!["Select One".into(), "Yes".into(), "No".into()];
    let fq = question_from_page(
        "f3",
        "Are you open to working on call? *",
        true,
        FormQuestionType::Select,
        &opts,
    )
    .unwrap();
    assert_eq!(fq.label, "Are you open to working on call?");
    assert_eq!(fq.options, ["Yes", "No"]);
    assert!(fq.required);
    for unreadable in [
        "",
        "   ",
        "*",
        "cards[8d2c4b1a][field0]",
        "job_application_answer",
        "?",
    ] {
        assert!(
            question_from_page("f", unreadable, true, FormQuestionType::Text, &[]).is_none(),
            "{unreadable:?}"
        );
    }
    // A choice with nothing to choose.
    assert!(
        question_from_page(
            "f",
            "Pick one",
            true,
            FormQuestionType::Select,
            &["Select One".into()]
        )
        .is_none()
    );
}

/// Rule sets stored before round 7 load with no differences; the new tables are in force with
/// their defaults, removable, resettable and exported like the others.
#[test]
fn the_new_tables_ride_the_rule_set() {
    let s: RuleSet = serde_json::from_str(r#"{"aliases":{"add":[]}}"#).unwrap();
    assert!(
        s.answer_kinds.is_empty()
            && s.willingness_topics.is_empty()
            && s.answer_similarity.is_none()
    );
    let builtin = EffectiveRules {
        answer_kinds: direct::builtin_kinds(),
        willingness_topics: builtin_topics(),
        answer_similarity: EffectiveRules::DEFAULT_SIMILARITY,
        ..EffectiveRules::default()
    };
    let travel = builtin
        .willingness_topics
        .iter()
        .find(|t| t.id == "travel")
        .unwrap()
        .clone();
    let set = RuleSet {
        willingness_topics: TableEdits {
            add: vec![],
            remove: vec![travel],
        },
        answer_similarity: Some(40),
        ..RuleSet::default()
    };
    let e = set.effective(&builtin);
    assert!(e.willingness_topics.iter().all(|t| t.id != "travel"));
    assert_eq!(
        e.answer_similarity,
        EffectiveRules::MIN_SIMILARITY,
        "held to the floor"
    );
    let r = AnswerRules::from_effective(&e);
    assert!(!kind_of_with(&r, "Are you willing to travel for work?").known_willingness());
    assert_eq!(
        set.reset(&[RuleTable::WillingnessTopics, RuleTable::AnswerSimilarity]),
        RuleSet::default()
    );
    let v = serde_json::to_value(&set).unwrap();
    assert!(v["willingnessTopics"]["remove"][0]["favourable"] == "Yes");
}

fn kind_of_with(r: &AnswerRules, label: &str) -> direct::Classified {
    classify(label, &yn(), FormQuestionType::Select, r)
}

/// Data stored before round 7 loads unchanged: an application whose needs and answers have no
/// suggestion, scope, rule or options; a library answer; a `SaveAnswer` effect without a scope.
#[test]
fn data_stored_before_round_7_loads() {
    // An application as round 6 wrote it: its need and answer carry none of the new keys.
    let before = Application {
        id: "app-1".into(),
        posting: PostingKey::new(Portal::Lever, "halden", "p1"),
        needs: vec![Need {
            id: "n1".into(),
            kind: NeedKind::Question,
            prompt: "When could you start?".into(),
            field_label: Some("When could you start?".into()),
            ..Need::default()
        }],
        answers: vec![Answer {
            question: "Email".into(),
            answer: "a@b.example".into(),
            words: 1,
            source: RowSource::Identity,
            section: FillSection::Contact,
            ..Answer::default()
        }],
        ..Application::default()
    };
    let mut v = serde_json::to_value(&before).unwrap();
    for k in ["suggestion", "remember"] {
        v["needs"][0].as_object_mut().unwrap().remove(k);
    }
    for k in ["rule", "ruleNote", "options"] {
        v["answers"][0].as_object_mut().unwrap().remove(k);
    }
    let app: Application = serde_json::from_value(v).unwrap();
    assert_eq!(app, before);
    assert_eq!(app.needs[0].suggestion, None);
    assert_eq!(app.needs[0].remember, None);
    assert_eq!(app.answers[0].rule, None);
    assert!(app.answers[0].options.is_empty());
    // Written back, the new fields stay out until they are set.
    let v = serde_json::to_value(&app.answers[0]).unwrap();
    assert!(v.get("rule").is_none() && v.get("options").is_none());
    let e: Effect = serde_json::from_value(serde_json::json!({
        "type": "saveAnswer", "question": "Q", "answer": "A"
    }))
    .unwrap();
    assert_eq!(
        e,
        Effect::SaveAnswer {
            question: "Q".into(),
            answer: "A".into(),
            scope: None
        }
    );
}

/// Round 7 correction: the wider start pattern answers every common wording from the start
/// rule, and its look-alikes (a start date at another time) stay facts nobody answers.
#[test]
fn every_start_wording_reads_the_start_rule_and_its_look_alikes_do_not() {
    for label in [
        "When could you start?",
        "When can you start",
        "Earliest start date",
        "Available to start",
        "Date available",
        "When would you be able to join? When would you join",
        "What is your availability to start?",
    ] {
        let p = plan(
            vec![q("s", label, true, FormQuestionType::Text, &[])],
            AnswerMode::SemiManual,
        );
        let r = row(&p, "s");
        assert_eq!(r.state, RowState::Ready, "{label}");
        assert_eq!(r.source, RowSource::Profile, "{label}");
    }
    for label in [
        "What was the start date of your last job?",
        "When did you start at Brindle Works?",
        "Employment start date",
        "When you started your current role, what was your title?",
    ] {
        for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
            let p = plan(vec![q("s", label, true, FormQuestionType::Text, &[])], mode);
            let r = row(&p, "s");
            assert_eq!(r.state, RowState::NeedsYou, "{label} {mode:?}");
            assert!(r.value.is_empty(), "{label}");
        }
    }
}
