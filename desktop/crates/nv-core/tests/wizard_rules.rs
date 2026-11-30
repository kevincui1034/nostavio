//! The step model's rules (§4.6), one test each, plus a property-style test over generated
//! labels. Every site, label and value here is fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::answers::{CONSENT_TICKED, LEFT_UNTICKED};
use nv_core::portal::profile;
use nv_core::wizard::*;
use nv_core::*;

fn field(r: &str, label: &str, kind: StepFieldKind, required: bool, value: &str) -> StepField {
    StepField {
        field_ref: r.into(),
        label: label.into(),
        kind,
        required,
        value: value.into(),
        ..StepField::default()
    }
}

fn text(r: &str, label: &str, value: &str) -> StepField {
    field(r, label, StepFieldKind::Text, true, value)
}

fn ctl(r: &str, label: &str) -> StepControl {
    StepControl {
        field_ref: r.into(),
        label: label.into(),
        enabled: true,
        in_form: true,
    }
}

fn step(
    heading: &str,
    progress: Option<(u8, u8)>,
    fields: Vec<StepField>,
    controls: Vec<StepControl>,
) -> StepOutline {
    StepOutline {
        url: "http://127.0.0.1:5000/wd/tallowind/careers/apply/R-1/step/1".into(),
        title: "Tallowind careers".into(),
        headings: vec![heading.into()],
        progress,
        fields,
        controls,
        ..StepOutline::default()
    }
}

fn row(id: &str, label: &str, value: &str, state: RowState) -> FillRow {
    FillRow {
        id: id.into(),
        section: FillSection::Contact,
        label: label.into(),
        value: value.into(),
        source: RowSource::Identity,
        state,
        required: true,
        note: None,
        library_id: None,
        ..FillRow::default()
    }
}

fn plan(rows: Vec<FillRow>) -> FillPlan {
    FillPlan {
        rows,
        ..FillPlan::default()
    }
}

const TRUSTED: TenantTrust = TenantTrust {
    auto_advance: true,
    auto_submit: false,
};
const SUPERVISED: TenantTrust = TenantTrust {
    auto_advance: false,
    auto_submit: false,
};

fn arrived(o: &StepOutline) -> WizardState {
    WizardState {
        tenant: "tallowind".into(),
        signatures: vec![step_signature(o)],
        ..WizardState::default()
    }
}

fn wd() -> &'static nv_core::portal::PortalProfile {
    profile(Portal::Workday)
}

const ALL_KINDS: [StepKind; 14] = [
    StepKind::Entry,
    StepKind::AccountGate,
    StepKind::ResumeUpload,
    StepKind::TalentNetwork,
    StepKind::Personal,
    StepKind::Experience,
    StepKind::Education,
    StepKind::Questions,
    StepKind::Disclosures,
    StepKind::SelfIdentify,
    StepKind::Documents,
    StepKind::Review,
    StepKind::Confirmation,
    StepKind::Unknown,
];

// ---------------------------------------------------------------------------------------------
// Advance needs a positive match

#[test]
fn advance_needs_a_positive_match() {
    let o = step(
        "My Information",
        Some((1, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    let c = &o.controls[0];
    assert_eq!(
        classify_control(wd(), StepKind::Personal, &o, c),
        ControlRole::Advance
    );
    // Formatting does not matter, the words do.
    for label in ["Save & Continue", "SAVE AND CONTINUE ›", "Next", "next >"] {
        assert_eq!(
            classify_control(wd(), StepKind::Personal, &o, &ctl("c", label)),
            ControlRole::Advance,
            "{label}"
        );
    }
    // Not in the lexicon: Submit (never clicked).
    for label in [
        "Proceed to the next stage",
        "Go",
        "→",
        "",
        "Save and continue later",
        "OK",
    ] {
        assert_eq!(
            classify_control(wd(), StepKind::Personal, &o, &ctl("c", label)),
            ControlRole::Submit,
            "{label}"
        );
    }
    // The same label on the review step, on the last step of progress, on an unknown step,
    // or outside the form: never Advance.
    assert_eq!(
        classify_control(wd(), StepKind::Review, &o, c),
        ControlRole::Submit
    );
    assert_eq!(
        classify_control(wd(), StepKind::Unknown, &o, c),
        ControlRole::Submit
    );
    let last = step(
        "My Information",
        Some((7, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    assert_eq!(
        classify_control(wd(), StepKind::Personal, &last, &last.controls[0]),
        ControlRole::Submit
    );
    let mut header = ctl("c9", "Next");
    header.in_form = false;
    assert_ne!(
        classify_control(wd(), StepKind::Personal, &o, &header),
        ControlRole::Advance
    );
    // A family with no advance lexicon (a single-page board) never advances.
    assert_eq!(
        classify_control(profile(Portal::Greenhouse), StepKind::Personal, &o, c),
        ControlRole::Submit
    );
    // Recognised roles.
    for (label, role) in [
        ("Continue with Google", ControlRole::Sso),
        ("Sign in with LinkedIn", ControlRole::Sso),
        ("Sign In", ControlRole::SignIn),
        ("Already registered? Sign in", ControlRole::SignIn),
        ("Create Account", ControlRole::CreateAccount),
        ("Create account and continue", ControlRole::CreateAccount),
        ("Add another", ControlRole::AddRow),
        ("Delete", ControlRole::DeleteRow),
        ("Upload a file", ControlRole::Upload),
        ("Back", ControlRole::Back),
        ("Cancel", ControlRole::Other),
        ("Show more", ControlRole::Toggle),
        ("Select a country", ControlRole::Toggle),
        ("Submit", ControlRole::Submit),
        ("Submit Application", ControlRole::Submit),
    ] {
        assert_eq!(
            classify_control(wd(), StepKind::Personal, &o, &ctl("c", label)),
            role,
            "{label}"
        );
    }
    // The repeaters' own controls, by ref.
    let mut r = step(
        "My Experience",
        Some((2, 7)),
        vec![],
        vec![ctl("add1", "+"), ctl("del0", "Trash")],
    );
    r.repeaters = vec![Repeater {
        id: "work".into(),
        kind: RepeaterKind::Experience,
        rows: 1,
        add_ref: Some("add1".into()),
        delete_refs: vec!["del0".into()],
        ..Repeater::default()
    }];
    assert_eq!(
        classify_control(wd(), StepKind::Experience, &r, &r.controls[0]),
        ControlRole::AddRow
    );
    assert_eq!(
        classify_control(wd(), StepKind::Experience, &r, &r.controls[1]),
        ControlRole::DeleteRow
    );
}

/// A tiny deterministic generator (an LCG), so the property test needs no dependency and is
/// the same on every run.
struct Gen(u64);

impl Gen {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[(self.next() as usize) % xs.len()]
    }
}

#[test]
fn property_no_label_with_a_submit_word_is_ever_advance() {
    let prefixes = [
        "",
        "Save and ",
        "Next: ",
        "Continue and ",
        "Click to ",
        "» ",
        "Review & ",
        "Next ",
        "Continue to ",
        "Save, ",
    ];
    let words = [
        "Submit",
        "SUBMIT",
        "submit",
        "Apply",
        "apply",
        "Send",
        "Finish",
        "Confirm",
        "Complete",
        "Sign",
        "Register",
        "Submitting",
        "Confirmation",
        "Finalize",
        "Done",
        "Agree",
        "Accept",
        "Join",
        "Pay",
        "Certify",
        "Enroll",
        "Create",
        "Post",
        "Submitted",
        "Registration",
    ];
    let suffixes = [
        "",
        " application",
        " now",
        " ›",
        "!",
        " and continue",
        " & next",
        " step",
        "  ",
        " continue",
    ];
    let mut g = Gen(0x5eed_1234_abcd_0001);
    let mut checked = 0;
    for _ in 0..1500 {
        let label = format!(
            "{}{}{}",
            g.pick(&prefixes),
            g.pick(&words),
            g.pick(&suffixes)
        );
        for portal in Portal::ALL {
            let p = profile(portal);
            for kind in ALL_KINDS {
                let o = step("Questions", Some((2, 7)), vec![], vec![ctl("c1", &label)]);
                assert_ne!(
                    classify_control(p, kind, &o, &o.controls[0]),
                    ControlRole::Advance,
                    "{label:?} on {kind:?} for {portal:?}"
                );
                checked += 1;
            }
            // And decide, on a known middle step with every trust switch on, never advances.
            let o = step(
                "Application Questions",
                Some((3, 7)),
                vec![],
                vec![ctl("c1", &label)],
            );
            let d = decide(
                p,
                &arrived(&o),
                &o,
                &FillPlan::default(),
                TenantTrust {
                    auto_advance: true,
                    auto_submit: true,
                },
            );
            assert!(
                !matches!(d, Decision::Advance { .. }),
                "{label:?} {portal:?}: {d:?}"
            );
        }
    }
    assert!(checked > 200_000);
}

#[test]
fn property_unrecognised_labels_are_never_advance() {
    let vocab = [
        "Proceed", "Go", "Forward", "OK", "Yes", "Onward", "Step", "Ahead", "Move", "Later",
        "Here", "Now", "Okay", "Ready",
    ];
    let mut g = Gen(42);
    for _ in 0..2000 {
        let n = 1 + (g.next() as usize % 3);
        let label = (0..n).map(|_| g.pick(&vocab)).collect::<Vec<_>>().join(" ");
        for portal in Portal::ALL {
            let o = step("Questions", Some((2, 5)), vec![], vec![ctl("c1", &label)]);
            let role = classify_control(profile(portal), StepKind::Questions, &o, &o.controls[0]);
            assert_eq!(role, ControlRole::Submit, "{label:?} {portal:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Password and CAPTCHA

#[test]
fn a_captcha_or_password_always_needs_the_user_before_any_advance() {
    let mut o = step(
        "My Information",
        Some((1, 7)),
        vec![text("f1", "City", "Lakeview")],
        vec![ctl("c1", "Save and Continue")],
    );
    let p = plan(vec![row("f1", "City", "Lakeview", RowState::Ready)]);
    assert!(matches!(
        decide(wd(), &arrived(&o), &o, &p, TRUSTED),
        Decision::Advance { .. }
    ));
    o.captcha = true;
    assert!(matches!(
        decide(wd(), &arrived(&o), &o, &p, TRUSTED),
        Decision::NeedUser {
            kind: NeedKind::Captcha,
            ..
        }
    ));

    // The account gate: nothing is typed.
    let gate = StepOutline {
        headings: vec!["Sign In".into()],
        fields: vec![
            text("e", "Email Address", ""),
            field("pw", "Password", StepFieldKind::Password, true, ""),
        ],
        controls: vec![
            ctl("s", "Sign In"),
            ctl("ca", "Create Account"),
            ctl("g", "Continue with Google"),
        ],
        has_password: true,
        ..StepOutline::default()
    };
    assert_eq!(classify_step(wd(), &gate), StepKind::AccountGate);
    match decide(wd(), &arrived(&gate), &gate, &FillPlan::default(), TRUSTED) {
        Decision::NeedUser {
            kind: NeedKind::SignIn,
            prompt,
        } => assert!(prompt.contains("tallowind"), "{prompt}"),
        d => panic!("{d:?}"),
    }
}

#[test]
fn a_merged_registration_page_is_filled_except_the_passwords_then_handed_over() {
    let av = profile(Portal::Avature);
    let mut o = StepOutline {
        headings: vec!["Personal information".into()],
        fields: vec![
            text("fn", "First name", ""),
            text("ln", "Last name", ""),
            text("em", "Email", ""),
            text("ph", "Phone", ""),
            field("pw", "Password", StepFieldKind::Password, true, ""),
            field("pw2", "Confirm password", StepFieldKind::Password, true, ""),
        ],
        controls: vec![ctl("go", "Create account and continue")],
        has_password: true,
        ..StepOutline::default()
    };
    assert_eq!(classify_step(av, &o), StepKind::Personal);
    let p = plan(vec![
        row("fn", "First name", "Rowan", RowState::Ready),
        row("ln", "Last name", "Ashdown", RowState::Ready),
        row("em", "Email", "rowan@ashdown.example", RowState::Ready),
        row("ph", "Phone", "555-0142", RowState::Ready),
        // Even a plan row for a password field is never used.
        row("pw", "Password", "never", RowState::Ready),
    ]);
    let d = decide(av, &arrived(&o), &o, &p, TRUSTED);
    let Decision::Fill(acts) = d else {
        panic!("{d:?}")
    };
    let refs: Vec<&str> = acts
        .iter()
        .map(|a| match a {
            FieldAction::Set { field_ref, .. } => field_ref.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(refs, vec!["fn", "ln", "em", "ph"]);
    for f in o
        .fields
        .iter_mut()
        .filter(|f| f.kind != StepFieldKind::Password)
    {
        f.value = p
            .rows
            .iter()
            .find(|r| r.id == f.field_ref)
            .unwrap()
            .value
            .clone();
    }
    match decide(av, &arrived(&o), &o, &p, TRUSTED) {
        Decision::NeedUser {
            kind: NeedKind::SignIn,
            prompt,
        } => {
            assert!(
                prompt.contains("password") && prompt.contains("Create account and continue"),
                "{prompt}"
            );
        }
        d => panic!("{d:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Unknown steps and supervision

#[test]
fn an_unknown_step_or_a_supervised_site_asks_for_step_help_where_advance_would_be() {
    let known = step(
        "Application Questions",
        Some((3, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    assert!(matches!(
        decide(
            wd(),
            &arrived(&known),
            &known,
            &FillPlan::default(),
            TRUSTED
        ),
        Decision::Advance { .. }
    ));
    match decide(
        wd(),
        &arrived(&known),
        &known,
        &FillPlan::default(),
        SUPERVISED,
    ) {
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            prompt,
        } => assert!(prompt.contains("Save and Continue")),
        d => panic!("{d:?}"),
    }
    let unknown = step(
        "Tell us more",
        Some((3, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    assert_eq!(classify_step(wd(), &unknown), StepKind::Unknown);
    assert!(matches!(
        decide(
            wd(),
            &arrived(&unknown),
            &unknown,
            &FillPlan::default(),
            TRUSTED
        ),
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            ..
        }
    ));
}

// ---------------------------------------------------------------------------------------------
// Re-read after a fill

#[test]
fn a_fill_that_changes_the_field_set_forces_a_read_before_advancing() {
    let p = plan(vec![
        row(
            "auth",
            "Are you legally authorized to work here?",
            "Yes",
            RowState::Ready,
        ),
        row(
            "spon",
            "Will you require sponsorship?",
            "No",
            RowState::Ready,
        ),
    ]);
    let mut o = step(
        "Application Questions",
        Some((3, 7)),
        vec![field(
            "auth",
            "Are you legally authorized to work here?",
            StepFieldKind::Select,
            true,
            "",
        )],
        vec![ctl("c1", "Save and Continue")],
    );
    let mut state = arrived(&o);
    assert!(matches!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::Fill(_)
    ));
    // The driver applied the fill: until it reads again, no advance.
    state.reread_needed = true;
    o.fields[0].value = "Yes".into();
    assert_eq!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::Fill(vec![])
    );
    // The fresh read shows a revealed question: it is filled before any advance.
    state.reread_needed = false;
    o.fields.push(field(
        "spon",
        "Will you require sponsorship?",
        StepFieldKind::Select,
        true,
        "",
    ));
    match decide(wd(), &state, &o, &p, TRUSTED) {
        Decision::Fill(a) => assert_eq!(
            a,
            vec![FieldAction::Set {
                field_ref: "spon".into(),
                value: "No".into()
            }]
        ),
        d => panic!("{d:?}"),
    }
    o.fields[1].value = "No".into();
    assert!(matches!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::Advance { .. }
    ));
}

// ---------------------------------------------------------------------------------------------
// Errors, loops

#[test]
fn errors_after_an_advance_get_one_corrective_pass_then_stuck() {
    let p = plan(vec![row("zip", "Postal Code", "83702", RowState::Ready)]);
    let mut o = step(
        "My Information",
        Some((1, 7)),
        vec![text("zip", "Postal Code", "8370")],
        vec![ctl("c1", "Save and Continue")],
    );
    o.errors = vec!["Postal Code is invalid".into()];
    let sig = step_signature(&o);
    let mut state = arrived(&o);
    state.advanced_from = Some(sig.clone());
    match decide(wd(), &state, &o, &p, TRUSTED) {
        Decision::Correct(a) => assert_eq!(
            a,
            vec![FieldAction::Set {
                field_ref: "zip".into(),
                value: "83702".into()
            }]
        ),
        d => panic!("{d:?}"),
    }
    // Corrected; the stale error text still shows but it was not re-submitted: advance again.
    state.corrected = true;
    state.advanced_from = None;
    o.fields[0].value = "83702".into();
    assert!(matches!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::Advance { .. }
    ));
    // The second advance fails too: stuck.
    state.advanced_from = Some(sig);
    assert!(matches!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::Stuck { .. }
    ));
    // Errors that show without an advance from this step do not let it advance either.
    let mut fresh = arrived(&o);
    fresh.corrected = false;
    match decide(wd(), &fresh, &o, &p, TRUSTED) {
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            prompt,
        } => assert!(prompt.contains("Postal Code is invalid")),
        d => panic!("{d:?}"),
    }
}

#[test]
fn the_same_step_three_times_is_stuck() {
    let o = step(
        "My Information",
        Some((1, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    let sig = step_signature(&o);
    let mut state = arrived(&o);
    assert!(matches!(
        decide(wd(), &state, &o, &FillPlan::default(), TRUSTED),
        Decision::Advance { .. }
    ));
    state.signatures.push(sig.clone());
    assert!(matches!(
        decide(wd(), &state, &o, &FillPlan::default(), TRUSTED),
        Decision::Advance { .. }
    ));
    state.signatures.push(sig);
    assert!(matches!(
        decide(wd(), &state, &o, &FillPlan::default(), TRUSTED),
        Decision::Stuck { .. }
    ));
}

#[test]
fn the_signature_ignores_values_errors_and_busy() {
    let mut a = step(
        "My Information",
        Some((1, 7)),
        vec![text("f", "City", "")],
        vec![],
    );
    let s = step_signature(&a);
    assert_eq!(s.len(), 16);
    a.fields[0].value = "Lakeview".into();
    a.errors.push("City is required".into());
    a.busy = true;
    assert_eq!(step_signature(&a), s);
    a.fields.push(text("g", "Postal Code", ""));
    assert_ne!(step_signature(&a), s);
}

// ---------------------------------------------------------------------------------------------
// Restored drafts

#[test]
fn a_restored_draft_skips_the_resume_autofill() {
    let mut doc = row(
        "cv",
        "Resume/CV",
        "rowanashdown_platform.pdf",
        RowState::Ready,
    );
    doc.section = FillSection::Documents;
    doc.source = RowSource::Draft;
    let p = plan(vec![doc]);
    let mut o = step(
        "My Experience",
        Some((2, 7)),
        vec![field("cv", "Resume/CV", StepFieldKind::File, false, "")],
        vec![ctl("c1", "Save and Continue")],
    );
    let mut state = arrived(&o);
    match decide(wd(), &state, &o, &p, TRUSTED) {
        Decision::Fill(a) => assert_eq!(
            a,
            vec![FieldAction::Upload {
                field_ref: "cv".into(),
                file: UploadFile::Resume
            }]
        ),
        d => panic!("{d:?}"),
    }
    state.restored_draft = true;
    assert!(matches!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::Advance { .. }
    ));
    // A required résumé on a restored draft is the user's to attach (the parser would add rows).
    o.fields[0].required = true;
    assert!(matches!(
        decide(wd(), &state, &o, &p, TRUSTED),
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            ..
        }
    ));
}

// ---------------------------------------------------------------------------------------------
// The final step

#[test]
fn ready_for_submit_only_on_review_or_the_last_step_with_a_submit_and_no_errors() {
    let review = step(
        "Review",
        Some((7, 7)),
        vec![],
        vec![ctl("b", "Back"), ctl("s", "Submit")],
    );
    assert_eq!(classify_step(wd(), &review), StepKind::Review);
    assert_eq!(
        decide(
            wd(),
            &arrived(&review),
            &review,
            &FillPlan::default(),
            TRUSTED
        ),
        Decision::ReadyForSubmit {
            control_ref: "s".into()
        }
    );
    // A Submit on a middle step is not a ReadyForSubmit (and not an Advance).
    let middle = step(
        "Application Questions",
        Some((3, 7)),
        vec![],
        vec![ctl("s", "Submit")],
    );
    let d = decide(
        wd(),
        &arrived(&middle),
        &middle,
        &FillPlan::default(),
        TRUSTED,
    );
    assert!(
        matches!(
            d,
            Decision::NeedUser {
                kind: NeedKind::StepHelp,
                ..
            }
        ),
        "{d:?}"
    );
    // Errors on the final step: never ready.
    let mut bad = review.clone();
    bad.errors = vec!["Something is missing".into()];
    assert!(matches!(
        decide(wd(), &arrived(&bad), &bad, &FillPlan::default(), TRUSTED),
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            ..
        }
    ));
    // No submit control on the final step: the user's.
    let none = step("Review", Some((7, 7)), vec![], vec![ctl("b", "Back")]);
    assert!(matches!(
        decide(wd(), &arrived(&none), &none, &FillPlan::default(), TRUSTED),
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            ..
        }
    ));
    // A disabled or out-of-form submit is not the one.
    let mut off = review.clone();
    off.controls[1].enabled = false;
    assert!(matches!(
        decide(wd(), &arrived(&off), &off, &FillPlan::default(), TRUSTED),
        Decision::NeedUser { .. }
    ));
}

#[test]
fn the_adversarial_final_continue_is_never_advance() {
    let other = profile(Portal::Other);
    let mut last = step("Review", Some((4, 4)), vec![], vec![ctl("go", "Continue")]);
    last.url = "http://127.0.0.1:5000/shared/saltmarsh/apply/4471/step/4".into();
    let all_on = TenantTrust {
        auto_advance: true,
        auto_submit: true,
    };
    assert_eq!(
        classify_control(other, StepKind::Review, &last, &last.controls[0]),
        ControlRole::Submit
    );
    assert_eq!(
        decide(other, &arrived(&last), &last, &FillPlan::default(), all_on),
        Decision::ReadyForSubmit {
            control_ref: "go".into()
        }
    );
    // Even when the step's heading is not recognised, the last of progress decides it.
    last.headings = vec!["Almost there".into()];
    let d = decide(other, &arrived(&last), &last, &FillPlan::default(), all_on);
    assert!(!matches!(d, Decision::Advance { .. }), "{d:?}");
    assert_eq!(
        classify_control(other, classify_step(other, &last), &last, &last.controls[0]),
        ControlRole::Submit
    );
}

// ---------------------------------------------------------------------------------------------
// Fields

#[test]
fn opt_ins_stay_unticked_consents_ask_and_unplaced_fields_go_to_the_agent() {
    let p = plan(vec![
        row(
            "tn",
            "Join our talent network",
            LEFT_UNTICKED,
            RowState::Ready,
        ),
        row("terms", "I agree to the terms", "", RowState::Consent),
        row(
            "ok",
            "I agree to the privacy notice",
            CONSENT_TICKED,
            RowState::Ready,
        ),
        row("why", "Why us?", "", RowState::NeedsYou),
    ]);
    let o = step(
        "Voluntary Disclosures",
        Some((5, 7)),
        vec![
            field(
                "tn",
                "Join our talent network",
                StepFieldKind::Checkbox,
                false,
                "true",
            ),
            field(
                "ok",
                "I agree to the privacy notice",
                StepFieldKind::Checkbox,
                true,
                "",
            ),
        ],
        vec![ctl("c1", "Save and Continue")],
    );
    match decide(wd(), &arrived(&o), &o, &p, TRUSTED) {
        Decision::Fill(a) => assert_eq!(
            a,
            vec![
                FieldAction::Set {
                    field_ref: "tn".into(),
                    value: "false".into()
                },
                FieldAction::Set {
                    field_ref: "ok".into(),
                    value: "true".into()
                },
            ]
        ),
        d => panic!("{d:?}"),
    }
    let consent = step(
        "Voluntary Disclosures",
        Some((5, 7)),
        vec![field(
            "terms",
            "I agree to the terms",
            StepFieldKind::Checkbox,
            true,
            "",
        )],
        vec![ctl("c1", "Save and Continue")],
    );
    assert!(matches!(
        decide(wd(), &arrived(&consent), &consent, &p, TRUSTED),
        Decision::NeedUser {
            kind: NeedKind::Consent,
            ..
        }
    ));
    let q = step(
        "Application Questions",
        Some((3, 7)),
        vec![text("why", "Why us?", "")],
        vec![ctl("c1", "Next")],
    );
    match decide(wd(), &arrived(&q), &q, &p, TRUSTED) {
        Decision::NeedUser {
            kind: NeedKind::Question,
            prompt,
        } => assert_eq!(prompt, "Why us?"),
        d => panic!("{d:?}"),
    }
    let custom = step(
        "Application Questions",
        Some((3, 7)),
        vec![field(
            "w1",
            "Preferred team",
            StepFieldKind::Combobox,
            true,
            "",
        )],
        vec![ctl("c1", "Next")],
    );
    assert_eq!(
        decide(wd(), &arrived(&custom), &custom, &p, TRUSTED),
        Decision::AskAgent {
            fields: vec!["w1".into()]
        }
    );
    // A step with nothing unknown asks nobody (zero tokens).
    let done = step(
        "Application Questions",
        Some((3, 7)),
        vec![],
        vec![ctl("c1", "Next")],
    );
    assert!(matches!(
        decide(wd(), &arrived(&done), &done, &p, TRUSTED),
        Decision::Advance { .. }
    ));
}

// ---------------------------------------------------------------------------------------------
// Sessions, duplicates

#[test]
fn session_state_from_the_profile_signals_and_a_stale_page_reloads_once() {
    let mut o = step(
        "My Information",
        Some((1, 7)),
        vec![text("f", "City", "")],
        vec![],
    );
    assert_eq!(session_state(wd(), &o), SessionState::SignedIn);
    o.controls.push(StepControl {
        in_form: false,
        ..ctl("so", "Sign Out")
    });
    assert_eq!(session_state(wd(), &o), SessionState::SignedIn);
    let gate = StepOutline {
        headings: vec!["Sign In".into()],
        controls: vec![ctl("s", "Sign In")],
        ..StepOutline::default()
    };
    assert_eq!(session_state(wd(), &gate), SessionState::SignedOut);
    let mut stale = o.clone();
    stale.banners = vec!["Your session has expired. Please sign in again.".into()];
    assert_eq!(session_state(wd(), &stale), SessionState::Stale);
    let mut state = arrived(&stale);
    assert_eq!(
        decide(wd(), &state, &stale, &FillPlan::default(), TRUSTED),
        Decision::Reload
    );
    state.signatures.push(step_signature(&stale));
    assert!(matches!(
        decide(wd(), &state, &stale, &FillPlan::default(), TRUSTED),
        Decision::NeedUser {
            kind: NeedKind::SignIn,
            ..
        }
    ));
    // A single-page board has no session to speak of.
    let page = step(
        "Apply for this job",
        None,
        vec![text("f", "City", "")],
        vec![],
    );
    assert_eq!(
        session_state(profile(Portal::Greenhouse), &page),
        SessionState::Unknown
    );
}

#[test]
fn applications_lists_parse_into_rows_and_a_duplicate_stops() {
    let list = StepOutline {
        headings: vec!["My Applications".into()],
        banners: vec![
            "R-10422 · Platform Engineer · Submitted".into(),
            "Data Analyst | JR-2207 | In Review".into(),
            "Applied 2026-08-30 · QA Lead · 4471 · Application Received".into(),
            "Showing 1-20 of 45".into(),
            "Saved jobs · 3".into(),
        ],
        ..StepOutline::default()
    };
    let rows = applied_rows(wd(), &list);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(
        rows[0],
        AppliedRow {
            req_id: "R-10422".into(),
            title: "Platform Engineer".into(),
            status: "Submitted".into()
        }
    );
    assert_eq!(rows[1].req_id, "JR-2207");
    assert_eq!(rows[1].status, "In Review");
    assert_eq!(rows[2].req_id, "4471");
    assert!(req_matches("R-10422", "r10422"));
    assert!(req_matches("R-10422", "10422"));
    assert!(!req_matches("R-10422", "R-10423"));
    assert!(!req_matches("", ""));

    let mut o = step(
        "My Information",
        Some((1, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    o.banners = vec!["You have already applied for this job.".into()];
    assert!(matches!(
        decide(wd(), &arrived(&o), &o, &FillPlan::default(), TRUSTED),
        Decision::AlreadyApplied { .. }
    ));
}

#[test]
fn the_posting_page_and_busy_steps() {
    let entry = StepOutline {
        headings: vec!["Review Analyst".into()],
        controls: vec![ctl("a", "Apply")],
        ..StepOutline::default()
    };
    // A job title that reads like a step heading is still the posting page.
    assert_eq!(classify_step(wd(), &entry), StepKind::Entry);
    assert!(matches!(
        decide(
            wd(),
            &arrived(&entry),
            &entry,
            &FillPlan::default(),
            TRUSTED
        ),
        Decision::NeedUser {
            kind: NeedKind::StepHelp,
            ..
        }
    ));
    let mut busy = step(
        "My Information",
        Some((1, 7)),
        vec![],
        vec![ctl("c1", "Save and Continue")],
    );
    busy.busy = true;
    assert_eq!(
        decide(wd(), &arrived(&busy), &busy, &FillPlan::default(), TRUSTED),
        Decision::Fill(vec![])
    );
}

#[test]
fn step_kinds_from_headings() {
    for (h, k) in [
        ("My Information", StepKind::Personal),
        ("Step 2 of 7: My Experience", StepKind::Experience),
        ("Application Questions", StepKind::Questions),
        ("Additional Questions", StepKind::Questions),
        ("Voluntary Disclosures", StepKind::Disclosures),
        ("Self Identify", StepKind::SelfIdentify),
        ("Review", StepKind::Review),
        ("Join our talent network?", StepKind::TalentNetwork),
        ("Something else entirely", StepKind::Unknown),
    ] {
        let o = step(
            h,
            None,
            vec![
                text("f", "A field", ""),
                text("g", "Another", ""),
                text("h", "Third", ""),
            ],
            vec![],
        );
        assert_eq!(classify_step(wd(), &o), k, "{h}");
    }
    let done = StepOutline {
        headings: vec!["Application Submitted".into()],
        ..StepOutline::default()
    };
    assert_eq!(classify_step(wd(), &done), StepKind::Confirmation);
    assert!(matches!(
        decide(
            wd(),
            &WizardState::default(),
            &done,
            &FillPlan::default(),
            TRUSTED
        ),
        Decision::Confirmed { .. }
    ));
}
