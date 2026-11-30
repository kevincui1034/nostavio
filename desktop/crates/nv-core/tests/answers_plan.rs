//! The fill planner and the answer library. All people, employers and answers are fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::answers::normalize_question;
use nv_core::*;

fn lib(id: &str, q: &str, a: &str, scope: AnswerScope, confirmed: bool) -> LibraryAnswer {
    LibraryAnswer {
        id: id.into(),
        question_norm: normalize_question(q),
        question: q.into(),
        answer: a.into(),
        scope,
        kind: AnswerKind::Fact,
        confirmed,
    }
}

fn workspace() -> WorkspaceView {
    WorkspaceView {
        identity: Identity {
            name: "Rowan Vale Ashdown".into(),
            prefix: "rowanashdown".into(),
            phone: "555-0142".into(),
            email: "rowan@ashdown.example".into(),
            website: "ashdown.example".into(),
            linkedin: "linkedin.example/in/rowan-ashdown".into(),
            github: "https://code.example/rashdown".into(),
            location: "Boise, ID".into(),
            education: vec![Education {
                field_of_study: vec![],
                country: String::new(),
                school: "Lakeshore Institute".into(),
                degree: "B.S. Computer Science".into(),
                dates: "2016 – 2020".into(),
                location: "Boise, ID".into(),
            }],
            experiences: vec![ExperienceEntry {
                id: "tallow".into(),
                company: "Tallow Systems".into(),
                title: "Software Engineer".into(),
                dates: "2020 – Present".into(),
                location: "Boise, ID".into(),
                link: String::new(),
            }],
            ..Identity::default()
        },
        profile: ApplicationProfile {
            work_authorization: "Yes".into(),
            sponsorship_now: "No".into(),
            sponsorship_future: "No".into(),
            over18: "Yes".into(),
            date_of_birth: "1990-01-01".into(),
            gender: "Decline to self-identify".into(),
            hear_about: "Company website".into(),
            ..ApplicationProfile::default()
        },
        library: vec![
            lib(
                "a-notice-global",
                "What is your notice period?",
                "Three weeks",
                AnswerScope::Global,
                true,
            ),
            lib(
                "a-notice-country",
                "What's your notice period?",
                "One month",
                AnswerScope::Country("Germany".into()),
                true,
            ),
            lib(
                "a-notice-employer",
                "Notice period?",
                "Two weeks",
                AnswerScope::Employer("Brindle Works".into()),
                true,
            ),
            lib(
                "a-why",
                "Why do you want to work at Brindle Works?",
                "A fictional reason.",
                AnswerScope::Employer("Brindle Works Inc.".into()),
                true,
            ),
            lib(
                "a-auth-ca",
                "Are you legally authorized to work in Canada?",
                "No",
                AnswerScope::Country("CA".into()),
                true,
            ),
            lib(
                "a-unconfirmed",
                "Do you have a driver's license?",
                "Yes",
                AnswerScope::Global,
                false,
            ),
        ],
        ..WorkspaceView::default()
    }
}

fn q(id: &str, label: &str, required: bool, kind: FormQuestionType) -> FormQuestion {
    FormQuestion {
        id: id.into(),
        label: label.into(),
        required,
        kind,
        options: Vec::new(),
    }
}

fn text(id: &str, label: &str, required: bool) -> FormQuestion {
    q(id, label, required, FormQuestionType::Text)
}

fn target(company: &str, location: &str, form: Vec<FormQuestion>) -> Target {
    Target {
        id: "t".into(),
        company: company.into(),
        role: "Engineer".into(),
        location: location.into(),
        form_questions: form,
        ..Target::default()
    }
}

fn version() -> ResumeVersion {
    ResumeVersion {
        id: "v-7".into(),
        template: "jake".into(),
        pdf_path: Some("C:\\data\\versions\\rowanashdown_platform.pdf".into()),
        approved_at: Some(Timestamp::from_unix(1_800_000_000)),
        ..ResumeVersion::default()
    }
}

fn row<'a>(p: &'a FillPlan, id: &str) -> &'a FillRow {
    p.rows
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

#[test]
fn normalization_ignores_case_punctuation_and_filler() {
    let k = normalize_question("What is your notice period?");
    assert_eq!(k, "what is your notice period");
    assert_eq!(normalize_question("WHAT'S your notice period *"), k);
    assert_eq!(
        normalize_question("  Please,   what is   your notice period (optional)"),
        k
    );
    assert_eq!(
        normalize_question("What is the notice period?"),
        "what is notice period"
    );
    assert_eq!(normalize_question(""), "");
    assert_eq!(normalize_question("?*()"), "");
    // Idempotent.
    for s in [
        "Will you now, or in the future, require sponsorship?*",
        "Résumé / CV",
        "É'é",
    ] {
        let once = normalize_question(s);
        assert_eq!(normalize_question(&once), once, "{s}");
    }
}

#[test]
fn match_answer_prefers_the_narrowest_scope() {
    let ws = workspace();
    let l = &ws.library;
    let employer = AnswerScope::Employer("brindle works".into());
    let other_employer = AnswerScope::Employer("Copperline".into());
    let germany = AnswerScope::Country("DE".into());
    // Same question wording, three scopes.
    let ask = "What is your notice period? *";
    assert_eq!(
        match_answer(l, "Notice period", &employer).map(|a| a.id.as_str()),
        Some("a-notice-employer")
    );
    assert_eq!(
        match_answer(l, ask, &germany).map(|a| a.id.as_str()),
        Some("a-notice-country")
    );
    assert_eq!(
        match_answer(l, ask, &other_employer).map(|a| a.id.as_str()),
        Some("a-notice-global")
    );
    assert_eq!(
        match_answer(l, ask, &AnswerScope::Global).map(|a| a.id.as_str()),
        Some("a-notice-global")
    );
    // Employer names compare without case or a trailing "Inc.".
    assert_eq!(
        match_answer(l, "why do you want to work at brindle works", &employer)
            .map(|a| a.id.as_str()),
        Some("a-why")
    );
    assert!(
        match_answer(
            l,
            "Why do you want to work at Brindle Works?",
            &other_employer
        )
        .is_none()
    );
    // Only confirmed answers match.
    assert!(match_answer(l, "Do you have a driver's license?", &AnswerScope::Global).is_none());
    // Nothing matches an empty question.
    assert!(match_answer(l, " ? ", &AnswerScope::Global).is_none());
}

#[test]
fn the_plan_uses_the_narrowest_scope_too() {
    let ws = workspace();
    let notice = text("notice", "Notice period", true);
    let p = build_fill_plan(
        &ws,
        &target("Brindle Works", "Berlin, Germany", vec![notice.clone()]),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "notice").value, "Two weeks");
    assert_eq!(row(&p, "notice").source, RowSource::Library);
    let p = build_fill_plan(
        &ws,
        &target(
            "Copperline",
            "Berlin, Germany",
            vec![text("n", "What is your notice period?", true)],
        ),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "n").value, "One month");
    let p = build_fill_plan(
        &ws,
        &target(
            "Copperline",
            "Boise, ID",
            vec![text("n", "What is your notice period?", true)],
        ),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "n").value, "Three weeks");
}

#[test]
fn work_authorization_applies_only_to_its_country() {
    let ws = workspace();
    let form = vec![
        text(
            "auth",
            "Are you legally authorized to work in the country of this role?",
            true,
        ),
        text(
            "sponsor",
            "Will you now or in the future require visa sponsorship?",
            true,
        ),
    ];
    // Home country (profile location is in the US): the profile answers.
    let home = build_fill_plan(
        &ws,
        &target("Copperline", "Portland, OR", form.clone()),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&home, "auth").value, "Yes");
    assert_eq!(row(&home, "auth").source, RowSource::Profile);
    assert_eq!(row(&home, "sponsor").value, "No");
    assert!(home.can_proceed);

    // Another country: the home answer does not carry over.
    let abroad = build_fill_plan(
        &ws,
        &target("Copperline", "Amsterdam, Netherlands", form.clone()),
        None,
        AnswerMode::SemiManual,
    );
    for id in ["auth", "sponsor"] {
        let r = row(&abroad, id);
        assert_eq!(r.state, RowState::NeedsYou, "{id}");
        assert_eq!(r.value, "");
        assert!(r.note.as_deref().unwrap().contains("Netherlands"));
    }
    assert!(!abroad.can_proceed);

    // A role whose country is unknown is not assumed to be home.
    let unknown = build_fill_plan(
        &ws,
        &target("Copperline", "Remote", form),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&unknown, "auth").state, RowState::NeedsYou);

    // The question names the country; a saved answer scoped to it applies.
    let canada = build_fill_plan(
        &ws,
        &target(
            "Copperline",
            "Remote",
            vec![text(
                "auth",
                "Are you legally authorized to work in Canada?",
                true,
            )],
        ),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&canada, "auth").value, "No");
    assert_eq!(row(&canada, "auth").source, RowSource::Library);

    // A global saved answer to a work-authorization question is not used for another country.
    let mut ws2 = ws.clone();
    ws2.library.push(lib(
        "a-auth-global",
        "Are you legally authorized to work in the country of this role?",
        "Yes",
        AnswerScope::Global,
        true,
    ));
    let p = build_fill_plan(
        &ws2,
        &target(
            "Copperline",
            "Lisbon, Portugal",
            vec![text(
                "auth",
                "Are you legally authorized to work in the country of this role?",
                true,
            )],
        ),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "auth").state, RowState::NeedsYou);
}

#[test]
fn opt_ins_stay_unticked_and_consents_are_the_users() {
    let ws = workspace();
    let form = form_for_modes();
    let p = build_fill_plan(
        &ws,
        &target("Copperline", "Boise, ID", form),
        Some(&version()),
        AnswerMode::SemiManual,
    );
    for id in ["talent", "mkt", "keep"] {
        let r = row(&p, id);
        assert_eq!(r.value, "left unticked", "{id}");
        assert_eq!(r.state, RowState::Ready, "{id}");
        assert_eq!(r.section, FillSection::Consents);
    }
    let r = row(&p, "privacy");
    assert_eq!(r.state, RowState::Consent);
    assert_eq!(r.value, "");
    assert!(r.required);
    assert_eq!(
        r.to_answer(),
        None,
        "a consent still the user's is not placed"
    );

    // Automatic: the required consent is ticked and reported; opt-ins stay unticked.
    let auto = build_fill_plan(
        &ws,
        &target("Copperline", "Boise, ID", form_for_modes()),
        Some(&version()),
        AnswerMode::Automatic,
    );
    let r = row(&auto, "privacy");
    assert_eq!(r.state, RowState::Ready);
    assert_eq!(r.value, nv_core::answers::CONSENT_TICKED);
    assert!(r.note.as_deref().is_some_and(|n| n.contains("report")));
    for id in ["talent", "mkt", "keep"] {
        let r = row(&auto, id);
        assert_eq!(r.value, "left unticked", "{id}");
        assert_eq!(r.to_answer(), None, "{id}: an opt-in is never placed");
    }
}

/// Two opt-ins, one optional consent and one required consent.
fn form_for_modes() -> Vec<FormQuestion> {
    vec![
        q(
            "talent",
            "Join our talent network for future opportunities",
            false,
            FormQuestionType::Boolean,
        ),
        q(
            "mkt",
            "Send me marketing emails",
            false,
            FormQuestionType::Boolean,
        ),
        q(
            "privacy",
            "I agree to the privacy policy",
            true,
            FormQuestionType::Boolean,
        ),
        q(
            "keep",
            "I consent to my data being kept for 2 years",
            false,
            FormQuestionType::Boolean,
        ),
    ]
}

#[test]
fn rows_become_answers_with_their_source_and_section() {
    let ws = workspace();
    let form = vec![
        q("resume", "Resume/CV", true, FormQuestionType::File),
        text("email", "Email", true),
        text("why", "Why do you want to work at Brindle Works?", true),
    ];
    let p = build_fill_plan(
        &ws,
        &target("Brindle Works", "Boise, ID", form),
        Some(&version()),
        AnswerMode::SemiManual,
    );
    let resume = row(&p, "resume").to_answer().unwrap();
    assert_eq!(resume.source, RowSource::Draft);
    assert_eq!(resume.section, FillSection::Documents);
    assert_eq!(resume.field_ref.as_deref(), Some("resume"));
    let email = row(&p, "email").to_answer().unwrap();
    assert_eq!(email.source, RowSource::Identity);
    assert_eq!(email.section, FillSection::Contact);
    assert_eq!(email.answer, ws.identity.email);
    let why = row(&p, "why");
    if why.source == RowSource::Library {
        let a = why.to_answer().unwrap();
        assert_eq!(a.source, RowSource::Library);
        assert!(a.library_id.is_some());
    } else {
        assert_eq!(why.to_answer(), None, "a needs-you row is not placed");
    }
}

#[test]
fn real_form_rows_map_to_identity_profile_version_and_library() {
    let ws = workspace();
    let mut gender = q("gender", "Gender", false, FormQuestionType::Select);
    gender.options = vec![
        "Male".into(),
        "Female".into(),
        "Decline to self-identify".into(),
    ];
    let mut over18 = q(
        "adult",
        "Are you at least 18 years of age?",
        true,
        FormQuestionType::Select,
    );
    over18.options = vec!["Yes".into(), "No".into()];
    let form = vec![
        q("resume", "Resume/CV", true, FormQuestionType::File),
        q(
            "cover_letter",
            "Cover Letter",
            false,
            FormQuestionType::File,
        ),
        text("first_name", "First Name", true),
        text("last_name", "Last Name", true),
        text("email", "Email", true),
        text("linkedin", "LinkedIn Profile", false),
        text("gh", "GitHub URL", false),
        text("city", "City", false),
        text("why", "Why do you want to work at Brindle Works?", true),
        text("pref", "What is your preference for team size?", false),
        text(
            "worked",
            "Have you worked at Brindle Works in any capacity before?",
            true,
        ),
        gender,
        over18,
        text("dob_opt", "Date of birth", false),
        text("race", "Race / Ethnicity", false),
    ];
    let p = build_fill_plan(
        &ws,
        &target("Brindle Works", "Boise, ID", form),
        Some(&version()),
        AnswerMode::SemiManual,
    );
    assert!(p.from_real_form);
    assert_eq!(p.rows.len(), 15, "only the form's own fields");
    assert_eq!(row(&p, "resume").value, "rowanashdown_platform.pdf");
    assert_eq!(row(&p, "resume").source, RowSource::Draft);
    assert_eq!(row(&p, "cover_letter").state, RowState::Blank);
    assert_eq!(row(&p, "first_name").value, "Rowan");
    assert_eq!(row(&p, "last_name").value, "Vale Ashdown");
    assert_eq!(row(&p, "email").source, RowSource::Identity);
    assert_eq!(
        row(&p, "linkedin").value,
        "https://linkedin.example/in/rowan-ashdown"
    );
    assert_eq!(row(&p, "gh").value, "https://code.example/rashdown");
    assert_eq!(row(&p, "city").value, "Boise, ID");
    assert_eq!(row(&p, "why").value, "A fictional reason.");
    assert_eq!(row(&p, "why").section, FillSection::Questions);
    // "preference" is not "reference"; an unknown optional is blank, never guessed.
    assert_eq!(row(&p, "pref").state, RowState::Blank);
    assert_eq!(row(&p, "pref").value, "");
    assert_eq!(row(&p, "worked").state, RowState::NeedsYou);
    // Self-ID uses the profile value, in the form's own spelling.
    assert_eq!(row(&p, "gender").value, "Decline to self-identify");
    assert_eq!(row(&p, "gender").section, FillSection::VoluntarySelfId);
    // Unknown self-ID stays blank; "ethnicity" is not "city".
    assert_eq!(row(&p, "race").state, RowState::Blank);
    assert_eq!(row(&p, "race").section, FillSection::VoluntarySelfId);
    assert_eq!(row(&p, "adult").value, "Yes");
    // A date of birth is only offered when required.
    assert_eq!(row(&p, "dob_opt").value, "");
    assert_eq!(row(&p, "dob_opt").state, RowState::Blank);
    // Sections are in fill order.
    let sections: Vec<FillSection> = p.rows.iter().map(|r| r.section).collect();
    let mut sorted = sections.clone();
    sorted.sort();
    assert_eq!(sections, sorted);
    assert!(
        !p.can_proceed,
        "the 'worked here before' question is required and unknown"
    );
    assert_eq!(p.needs_you.len(), 1);
    assert_eq!(
        p.ready as usize,
        p.rows.iter().filter(|r| r.state == RowState::Ready).count()
    );
}

#[test]
fn a_required_date_of_birth_comes_from_the_profile() {
    let ws = workspace();
    let p = build_fill_plan(
        &ws,
        &target(
            "Copperline",
            "Boise, ID",
            vec![text("dob", "Date of birth", true)],
        ),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "dob").value, "1990-01-01");
}

#[test]
fn a_value_outside_the_options_is_not_forced() {
    let ws = workspace();
    let mut h = q(
        "hear",
        "How did you hear about us?",
        true,
        FormQuestionType::Select,
    );
    h.options = vec!["LinkedIn".into(), "Referral".into()];
    let p = build_fill_plan(
        &ws,
        &target("Copperline", "Boise, ID", vec![h]),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "hear").state, RowState::NeedsYou);
    assert_eq!(row(&p, "hear").value, "");
}

#[test]
fn unknown_required_field_blocks_and_optional_is_flagged() {
    let ws = workspace();
    let form = vec![
        text("salary", "Salary expectation", true),
        text("email", "Email", true),
    ];
    let p = build_fill_plan(
        &ws,
        &target("Copperline", "Boise, ID", form),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "salary").state, RowState::NeedsYou);
    assert_eq!(row(&p, "email").value, "rowan@ashdown.example");
    assert!(!p.can_proceed);
    assert_eq!(p.needs_you[0].id, "salary");

    let p = build_fill_plan(
        &ws,
        &target(
            "Copperline",
            "Boise, ID",
            vec![text("salary", "Salary expectation", false)],
        ),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "salary").state, RowState::Blank);
    assert!(p.can_proceed);
    assert_eq!(p.flagged.len(), 1);
}

#[test]
fn generic_plan_without_a_published_form() {
    let ws = workspace();
    let mut t = target("Copperline", "Boise, ID", vec![]);
    t.questions = vec!["Tell us about a system you scaled.".into()];
    let p = build_fill_plan(&ws, &t, Some(&version()), AnswerMode::SemiManual);
    assert!(!p.from_real_form);
    assert_eq!(row(&p, "resume").state, RowState::Ready);
    assert_eq!(row(&p, "name").value, "Rowan Vale Ashdown");
    assert_eq!(row(&p, "auth").value, "Yes");
    assert_eq!(row(&p, "essay-0").state, RowState::NeedsYou);
    assert_eq!(
        row(&p, "work-history").value,
        "Software Engineer, Tallow Systems (2020 – Present)"
    );
    assert_eq!(row(&p, "consents").state, RowState::Consent);
    // Voluntary fields with no profile value stay blank.
    assert_eq!(row(&p, "race").state, RowState::Blank);
    assert!(!p.can_proceed);
}

#[test]
fn no_version_means_the_resume_row_needs_you() {
    let ws = workspace();
    let p = build_fill_plan(
        &ws,
        &target("Copperline", "Boise, ID", vec![]),
        None,
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "resume").state, RowState::NeedsYou);
    let mut v = version();
    v.approved_at = None;
    let p = build_fill_plan(
        &ws,
        &target("Copperline", "Boise, ID", vec![]),
        Some(&v),
        AnswerMode::SemiManual,
    );
    assert_eq!(row(&p, "resume").state, RowState::Review);
}

#[test]
fn the_demo_workspace_plans_without_panicking() {
    let demo = nv_core::demo::workspace();
    for posting in &demo.postings {
        let t = Target {
            company: posting.company.clone(),
            location: posting.location.clone(),
            form_questions: posting.questions.clone(),
            ..Target::default()
        };
        let p = build_fill_plan(
            &demo.view,
            &t,
            demo.versions.first(),
            AnswerMode::SemiManual,
        );
        assert_eq!(p.can_proceed, p.needs_you.is_empty());
    }
    // An empty workspace and an empty target never panic either.
    let p = build_fill_plan(
        &WorkspaceView::default(),
        &Target::default(),
        None,
        AnswerMode::SemiManual,
    );
    assert!(!p.rows.is_empty());
}
