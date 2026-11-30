//! Round 3 answer kinds (§4.4): one regression test per wrong-fill fix, and the new kinds
//! through `build_fill_plan`. All people, employers and answers are fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::answers::{KEEP_IF_PREFILLED, build_fill_plan_on};
use nv_core::*;

fn workspace() -> WorkspaceView {
    WorkspaceView {
        identity: Identity {
            name: "Rowan Ashdown".into(),
            email: "rowan@ashdown.example".into(),
            phone: "555-0142".into(),
            location: "Boise, ID".into(),
            education: vec![Education {
                school: "Lakeshore Institute".into(),
                degree: "Bachelor of Science".into(),
                dates: "2014 – 2018".into(),
                location: "Boise, ID".into(),
                field_of_study: vec!["Data Engineering".into(), "Computer Science".into()],
                country: "United States".into(),
            }],
            experiences: vec![
                ExperienceEntry {
                    id: "tallow".into(),
                    company: "Tallow Systems".into(),
                    title: "Software Engineer".into(),
                    dates: "2020 – Present".into(),
                    location: "Boise, ID".into(),
                    link: String::new(),
                },
                ExperienceEntry {
                    id: "brindle".into(),
                    company: "Brindle Works".into(),
                    title: "Junior Developer".into(),
                    dates: "2018 – 2020".into(),
                    location: "Remote".into(),
                    link: String::new(),
                },
            ],
            ..Identity::default()
        },
        profile: ApplicationProfile {
            work_authorization: "Yes".into(),
            sponsorship_now: "No".into(),
            sponsorship_future: "No".into(),
            salary: "Negotiable".into(),
            start_date: "Two weeks".into(),
            hear_about: "Company website".into(),
            ..ApplicationProfile::default()
        },
        ..WorkspaceView::default()
    }
}

fn q(id: &str, label: &str, required: bool, options: &[&str]) -> FormQuestion {
    FormQuestion {
        id: id.into(),
        label: label.into(),
        required,
        kind: if options.is_empty() {
            FormQuestionType::Text
        } else {
            FormQuestionType::Select
        },
        options: options.iter().map(|s| s.to_string()).collect(),
    }
}

fn plan_for(ws: &WorkspaceView, location: &str, form: Vec<FormQuestion>) -> FillPlan {
    let t = Target {
        id: "t".into(),
        company: "Copperline".into(),
        location: location.into(),
        form_questions: form,
        ..Target::default()
    };
    build_fill_plan_on(
        ws,
        &t,
        None,
        AnswerMode::SemiManual,
        Some(Timestamp::parse("2026-11-23").unwrap()),
    )
}

fn row<'a>(p: &'a FillPlan, id: &str) -> &'a FillRow {
    p.rows
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

// ---------------------------------------------------------------------------------------------
// The four wrong-fill fixes

#[test]
fn fix_1_a_bare_address_never_gets_the_city_level_location() {
    let mut ws = workspace();
    let form = vec![
        q("addr", "Address", true, &[]),
        q("home", "Home address", false, &[]),
        q("city", "City", false, &[]),
        q("loc", "Where are you based?", false, &[]),
    ];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "addr").state, RowState::NeedsYou);
    assert_eq!(row(&p, "addr").value, "");
    assert_eq!(row(&p, "home").state, RowState::Blank);
    // City and "where are you based" keep the city-level place.
    assert_eq!(row(&p, "city").value, "Boise, ID");
    assert_eq!(row(&p, "loc").value, "Boise, ID");

    ws.identity.address = MailingAddress {
        line1: "12 Example Way".into(),
        line2: "Unit 4".into(),
        city: "Boise".into(),
        region: "ID".into(),
        postal_code: "83702".into(),
        country: "United States".into(),
    };
    let mut form = form;
    form.extend([
        q("l1", "Address Line 1", true, &[]),
        q("l2", "Address Line 2", false, &[]),
        q("st", "State", true, &[]),
        q("zip", "Postal Code", true, &[]),
        q("ctry", "Country", true, &["Canada", "United States"]),
        q("email", "Email address", true, &[]),
    ]);
    let p = plan_for(&ws, "Boise, ID", form);
    assert_eq!(
        row(&p, "addr").value,
        "12 Example Way, Unit 4, Boise, ID 83702, United States"
    );
    assert_eq!(row(&p, "l1").value, "12 Example Way");
    assert_eq!(row(&p, "l2").value, "Unit 4");
    assert_eq!(row(&p, "st").value, "ID");
    assert_eq!(row(&p, "zip").value, "83702");
    assert_eq!(row(&p, "ctry").value, "United States");
    assert_eq!(row(&p, "email").value, "rowan@ashdown.example");
    // Beside a postal address's first line, `City` is that address's city box (live walkthrough:
    // `Tacoma, WA` went into the Workday-like replica's City next to its own State select).
    assert_eq!(row(&p, "city").value, "Boise");
}

/// Live walkthrough, Workday-like replica steps 2 and 5: a short degree on a list of levels is
/// asked of the user (option fitting is exact, a leading yes/no, or the one option containing
/// the value). Round 7 correction: a recorded refusal takes the list's own decline option.
#[test]
fn live_degree_and_refusal_wordings_still_ask_the_user() {
    let mut ws = workspace();
    ws.identity.education[0].degree = "B.S. in Computer Science".into();
    ws.profile.gender = "prefer not to say".into();
    ws.profile.veteran = "prefer not to say".into();
    let form = vec![
        q(
            "deg",
            "Degree",
            true,
            &["Associate's Degree", "Bachelor's Degree", "Master's Degree"],
        ),
        q(
            "g",
            "Gender",
            true,
            &["Female", "Male", "I don't wish to answer"],
        ),
        q(
            "v",
            "Veteran Status",
            true,
            &["I am a protected veteran", "Decline to self-identify"],
        ),
    ];
    let p = plan_for(&ws, "Boise, ID", form);
    assert_eq!(row(&p, "deg").state, RowState::NeedsYou);
    assert_eq!(row(&p, "deg").value, "");
    // Round 7 correction: a recorded refusal is the user's answer, so it takes the form's own
    // decline option however the list words it (exact option text, never position).
    assert_eq!(row(&p, "g").value, "I don't wish to answer");
    assert_eq!(row(&p, "g").source, RowSource::Profile);
    assert_eq!(row(&p, "v").value, "Decline to self-identify");
    assert_eq!(row(&p, "v").source, RowSource::Profile);
    // An answer worded as the option is taken as before.
    ws.profile.gender = "Female".into();
    let p = plan_for(
        &ws,
        "Boise, ID",
        vec![q(
            "g",
            "Gender",
            true,
            &["Female", "Male", "I don't wish to answer"],
        )],
    );
    assert_eq!(row(&p, "g").value, "Female");
}

/// Live walkthrough, careers-site-like replica step 1: its privacy checkbox came to the user as
/// a typed question instead of a consent.
#[test]
fn fix_live_read_and_accept_privacy_agreement_is_a_consent() {
    let ws = workspace();
    let mut agree = q(
        "pa",
        "I have read and accept the privacy agreement",
        true,
        &[],
    );
    agree.kind = FormQuestionType::Boolean;
    let p = plan_for(&ws, "Boise, ID", vec![agree]);
    assert_eq!(row(&p, "pa").state, RowState::Consent);
    assert_eq!(row(&p, "pa").section, FillSection::Consents);
}

/// Live walkthrough, iCIMS-like replica step 3: `Are you legally eligible to work in the country
/// of this position?` (Yes / No) was asked although the bank says `Authorized to work in the
/// United States`. A statement is not an option: it stays the user's.
#[test]
fn live_an_authorization_statement_on_a_yes_no_list_still_asks() {
    let mut ws = workspace();
    ws.profile.work_authorization = "Authorized to work in the United States".into();
    let p = plan_for(
        &ws,
        "Tacoma, WA",
        vec![q(
            "el",
            "Are you legally eligible to work in the country of this position?",
            true,
            &["Yes", "No"],
        )],
    );
    assert_eq!(row(&p, "el").state, RowState::NeedsYou);
}

/// Live walkthrough, Workday-like replica step 6: `Today's Date` was asked of the user.
#[test]
fn fix_live_todays_date_is_known() {
    let ws = workspace();
    let p = plan_for(
        &ws,
        "Boise, ID",
        vec![
            q("td", "Today's Date", true, &[]),
            q("us", "Date signed (MM/DD/YYYY)", true, &[]),
            q("start", "Interview date", false, &[]),
        ],
    );
    assert_eq!(row(&p, "td").value, "2026-11-23");
    assert_eq!(row(&p, "td").state, RowState::Ready);
    assert_eq!(row(&p, "us").value, "11/23/2026");
    // Only today's own date: another date is never today.
    assert_eq!(row(&p, "start").value, "");
}

/// Live walkthrough, Workday-like replica step 1: the City box of a postal-address block, a
/// state list spelled out in names, and the phone's extension.
#[test]
fn fix_live_address_block_city_state_names_and_phone_extension() {
    let mut ws = workspace();
    let form = vec![
        q("l1", "Address Line 1", true, &[]),
        q("city", "City", true, &[]),
        q(
            "st",
            "State",
            true,
            &["Alabama", "Idaho", "Oregon", "Washington"],
        ),
        q("phone", "Phone Number", true, &[]),
        q("ext", "Phone Extension", false, &[]),
    ];
    // No postal address recorded: the place's own city, never `Boise, ID`.
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "city").value, "Boise");
    assert_eq!(row(&p, "l1").state, RowState::NeedsYou);
    assert_eq!(row(&p, "ext").value, "");
    assert_eq!(row(&p, "ext").state, RowState::Blank);
    assert!(!row(&p, "phone").value.is_empty());

    ws.identity.address = MailingAddress {
        line1: "12 Example Way".into(),
        line2: String::new(),
        city: "Boise".into(),
        region: "ID".into(),
        postal_code: "83702".into(),
        country: "United States".into(),
    };
    // The careers-site-like replica's shape: a bare `Address` beside `City` and `Postal code` (no
    // line boxes) is the street, not the whole address on one line.
    let mut ws2 = ws.clone();
    ws2.identity.address.line2 = "Unit 4".into();
    let p2 = plan_for(
        &ws2,
        "Boise, ID",
        vec![
            q("addr", "Address", true, &[]),
            q("city", "City", true, &[]),
            q("zip", "Postal code", true, &[]),
        ],
    );
    assert_eq!(row(&p2, "addr").value, "12 Example Way, Unit 4");
    assert_eq!(row(&p2, "city").value, "Boise");
    assert_eq!(row(&p2, "zip").value, "83702");

    let p = plan_for(&ws, "Boise, ID", form);
    assert_eq!(row(&p, "city").value, "Boise");
    // The recorded code `ID` is not the option `Idaho`: a state list spelled in names stays the
    // user's (no code-to-name table in option fitting).
    assert_eq!(row(&p, "st").state, RowState::NeedsYou);
    assert_eq!(row(&p, "ext").value, "");
}

#[test]
fn fix_2_work_and_residence_permits_are_their_own_country_bound_kind() {
    let mut ws = workspace();
    let form = vec![
        q(
            "wp",
            "Do you hold a valid work permit?",
            true,
            &["Yes", "No", "Not Applicable"],
        ),
        q(
            "rp",
            "Do you hold a residence permit?",
            true,
            &["Yes", "No", "Not Applicable"],
        ),
        q(
            "wp-de",
            "Do you have a work permit for Germany?",
            true,
            &["Yes", "No"],
        ),
    ];
    // Work authorization says yes; that is not a permit answer.
    let p = plan_for(&ws, "Boise, ID", form.clone());
    for id in ["wp", "rp", "wp-de"] {
        assert_eq!(row(&p, id).state, RowState::NeedsYou, "{id}");
        assert_eq!(row(&p, id).section, FillSection::Eligibility, "{id}");
    }
    ws.profile.work_permit = vec![CountryFact {
        country: "US".into(),
        answer: PermitAnswer::No,
    }];
    ws.profile.residence_permit = vec![CountryFact {
        country: "United States".into(),
        answer: PermitAnswer::No,
    }];
    ws.profile.citizenship = vec![CountryFact {
        country: "United States".into(),
        answer: PermitAnswer::Yes,
    }];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    // A citizen holds no permit: "Not Applicable" when the form offers it.
    assert_eq!(row(&p, "wp").value, "Not Applicable");
    assert_eq!(row(&p, "rp").value, "Not Applicable");
    // A permit for another country is asked.
    assert_eq!(row(&p, "wp-de").state, RowState::NeedsYou);
    // The role abroad: the home facts do not carry over.
    let p = plan_for(&ws, "Toronto, Canada", form);
    assert_eq!(row(&p, "wp").state, RowState::NeedsYou);
    // A role whose country is unknown is not assumed to be home.
    let p = plan_for(
        &ws,
        "Remote",
        vec![q("wp", "Work permit", true, &["Yes", "No"])],
    );
    assert_eq!(row(&p, "wp").state, RowState::NeedsYou);
}

#[test]
fn fix_3_citizenship_is_its_own_country_bound_kind() {
    let mut ws = workspace();
    let form = vec![
        q(
            "cit",
            "Are you a citizen of the United States?",
            true,
            &["Yes", "No"],
        ),
        q(
            "which",
            "Citizenship",
            true,
            &["Canada", "United States of America", "Mexico"],
        ),
        q(
            "cit-role",
            "Are you a citizen of the country of this role?",
            true,
            &["Yes", "No"],
        ),
    ];
    // Before: the work-authorization "Yes" leaked into citizenship. Now it needs you.
    let p = plan_for(&ws, "Boise, ID", form.clone());
    for id in ["cit", "which", "cit-role"] {
        assert_eq!(row(&p, id).state, RowState::NeedsYou, "{id}");
    }
    ws.profile.citizenship = vec![CountryFact {
        country: "US".into(),
        answer: PermitAnswer::Yes,
    }];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "cit").value, "Yes");
    assert_eq!(row(&p, "which").value, "United States of America");
    assert_eq!(row(&p, "cit-role").value, "Yes");
    let p = plan_for(&ws, "Berlin, Germany", form);
    assert_eq!(row(&p, "cit-role").state, RowState::NeedsYou);
    // The work-authorization question still answers from the profile.
    let p = plan_for(
        &ws,
        "Boise, ID",
        vec![q(
            "auth",
            "Are you legally authorized to work here?",
            true,
            &["Yes", "No"],
        )],
    );
    assert_eq!(row(&p, "auth").value, "Yes");
}

#[test]
fn fix_4_self_ratings_by_exact_option_text_never_position() {
    let mut ws = workspace();
    // A scale whose options are NOT in ascending order.
    let scale = [
        "Considered an expert by others",
        "No experience but willing to learn",
        "Performed independently across a wide range of situations",
        "Limited experience",
        "Experience across routine or predictable situations",
    ];
    let form = vec![
        q("r1", "Rate your experience with Kubernetes", true, &scale),
        q("r2", "Rate your experience with SQL", true, &scale),
        q(
            "r3",
            "Rate your experience with Go",
            true,
            &["1", "2", "3", "4", "5"],
        ),
    ];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "r1").state, RowState::NeedsYou, "no rule: ask");
    ws.profile.rating_rule = Some(SelfRatingRule {
        default: Some(Rung::Working),
        overrides: vec![RatingOverride {
            subject: "SQL".into(),
            rung: Rung::Advanced,
        }],
        keep_prefilled: true,
    });
    let p = plan_for(&ws, "Boise, ID", form);
    // Position 3 would be "Limited experience"; the rung's own text is chosen.
    assert_eq!(
        row(&p, "r1").value,
        "Experience across routine or predictable situations"
    );
    assert_eq!(
        row(&p, "r2").value,
        "Performed independently across a wide range of situations"
    );
    assert_eq!(row(&p, "r1").note.as_deref(), Some(KEEP_IF_PREFILLED));
    // A numbered scale does not map: needs you.
    assert_eq!(row(&p, "r3").state, RowState::NeedsYou);
}

// ---------------------------------------------------------------------------------------------
// New kinds

#[test]
fn phone_type_field_of_study_location_and_how_heard_follow_their_order() {
    let mut ws = workspace();
    ws.identity.phone_device = Some(PhoneDevice::Mobile);
    ws.profile.location_order = vec!["Austin, TX".into(), "Remote".into()];
    ws.profile.hear_about_order = vec!["Company website".into(), "Job board".into()];
    let form = vec![
        q(
            "dev",
            "Phone Device Type",
            true,
            &["Home", "Pers Cellular", "Work"],
        ),
        q("dev2", "Phone type", true, &["Landline", "Office"]),
        q("phone", "Phone Number", true, &[]),
        q(
            "fos",
            "Field of Study",
            true,
            &["Computer Science", "Computer Engineering", "Statistics"],
        ),
        q(
            "pref",
            "Preferred location",
            true,
            &["New York, NY", "Remote", "Seattle, WA"],
        ),
        q(
            "hear",
            "How did you hear about us?",
            true,
            &["Online > Company Website", "Online > Job Board", "Referral"],
        ),
    ];
    let p = plan_for(&ws, "Boise, ID", form);
    // The site's own name for a mobile phone is read off the options.
    assert_eq!(row(&p, "dev").value, "Pers Cellular");
    assert_eq!(row(&p, "dev2").state, RowState::NeedsYou);
    assert_eq!(row(&p, "phone").value, "555-0142");
    // Fallback order: the first entry is not offered, the second is.
    assert_eq!(row(&p, "fos").value, "Computer Science");
    assert_eq!(row(&p, "pref").value, "Remote");
    assert_eq!(row(&p, "hear").value, "Online > Company Website");
    // Without an order the legacy string is the fallback (FROM BEFORE).
    let ws = workspace();
    let p = plan_for(
        &ws,
        "Boise, ID",
        vec![q(
            "hear",
            "How did you hear about us?",
            true,
            &["Company website", "LinkedIn"],
        )],
    );
    assert_eq!(row(&p, "hear").value, "Company website");
}

#[test]
fn pay_rule_with_range_currency_and_the_decoy_guard() {
    let mut ws = workspace();
    let currency = ["US Dollar Ledger", "US Dollar", "US Dollar Q1", "Euro"];
    let form = vec![
        q("sal", "Salary expectation", true, &[]),
        q("from", "Annual Gross Salary Expectation - From", true, &[]),
        q("to", "Annual Gross Salary Expectation - To", true, &[]),
        q("cur", "Salary Expectation - Currency", true, &currency),
    ];
    // No rule: the legacy string.
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "sal").value, "Negotiable");
    assert_eq!(row(&p, "cur").state, RowState::NeedsYou);
    ws.profile.salary_rule = Some(SalaryRule {
        figure: Some(120_000),
        low: Some(120_000),
        high: Some(140_000),
        currency: "USD".into(),
    });
    let p = plan_for(&ws, "Boise, ID", form);
    assert_eq!(row(&p, "sal").value, "120000");
    assert_eq!(row(&p, "from").value, "120000");
    assert_eq!(row(&p, "to").value, "140000");
    assert_eq!(row(&p, "cur").value, "US Dollar");
    // Only decoys offered: needs you, never a near match.
    let p = plan_for(
        &ws,
        "Boise, ID",
        vec![q(
            "cur",
            "Currency",
            true,
            &["US Dollar Ledger", "USN - US Dollar (Next day)"],
        )],
    );
    assert_eq!(row(&p, "cur").state, RowState::NeedsYou);
}

#[test]
fn start_rule_gives_a_concrete_date_or_its_phrase() {
    let mut ws = workspace();
    let form = vec![
        q("date", "Earliest start date", true, &[]),
        q("us", "Available start date (MM/DD/YYYY)", true, &[]),
        q("when", "When can you start?", true, &[]),
    ];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "when").value, "Two weeks", "legacy fallback");
    ws.profile.start_rule = Some(StartRule::WeeksAfterOffer(2));
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "date").value, "2026-12-07");
    assert_eq!(row(&p, "us").value, "12/07/2026");
    assert_eq!(row(&p, "when").value, "Two weeks after an offer");
    // Without today, a date that counts from today is the user's.
    let t = Target {
        company: "Copperline".into(),
        location: "Boise, ID".into(),
        form_questions: form,
        ..Target::default()
    };
    let p = build_fill_plan(&ws, &t, None, AnswerMode::SemiManual);
    assert_eq!(row(&p, "date").state, RowState::NeedsYou);
    assert_eq!(row(&p, "when").value, "Two weeks after an offer");
}

#[test]
fn worked_here_before_is_employer_scoped_and_legal_answers_need_the_exact_topic() {
    let mut ws = workspace();
    ws.profile.worked_before = WorkedBefore {
        default: Some(false),
        employers: vec!["Copperline Inc.".into()],
    };
    ws.profile.legal = vec![
        StandingAnswer {
            id: "nc".into(),
            topic: "non-compete agreement".into(),
            answer: "No".into(),
        },
        StandingAnswer {
            id: "gov".into(),
            topic: "government employment".into(),
            answer: "No".into(),
        },
    ];
    let form = vec![
        q(
            "wb",
            "Have you previously worked for us?",
            true,
            &["Yes", "No"],
        ),
        q(
            "nc",
            "Are you bound by a non-compete agreement with a current employer?",
            true,
            &["Yes", "No"],
        ),
        q(
            "nc2",
            "Are you bound by any agreement that restricts you?",
            true,
            &["Yes", "No"],
        ),
    ];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "wb").value, "Yes", "Copperline is listed");
    assert_eq!(row(&p, "nc").value, "No");
    assert_eq!(row(&p, "nc2").state, RowState::NeedsYou, "no near matches");
    let t = Target {
        company: "Fernway".into(),
        location: "Boise, ID".into(),
        form_questions: form,
        ..Target::default()
    };
    let p = build_fill_plan(&ws, &t, None, AnswerMode::SemiManual);
    assert_eq!(row(&p, "wb").value, "No");
}

#[test]
fn languages_and_employment_history_on_a_real_form() {
    let mut ws = workspace();
    ws.identity.languages = vec![LanguageSkill {
        language: "Spanish".into(),
        spoken: LanguageLevel::Fluent,
        written: LanguageLevel::None,
    }];
    let form = vec![
        q("lang", "Language", true, &["English", "Spanish"]),
        q("spk", "Spoken level", true, &["Basic", "Fluent", "Native"]),
        q("wrt", "Written level", true, &["None", "Basic", "Fluent"]),
        FormQuestion {
            kind: FormQuestionType::Longtext,
            ..q("hist", "Employment history", true, &[])
        },
        q("cur", "Current company", false, &[]),
    ];
    let p = plan_for(&ws, "Boise, ID", form.clone());
    assert_eq!(row(&p, "lang").value, "Spanish");
    assert_eq!(row(&p, "spk").value, "Fluent");
    assert_eq!(row(&p, "wrt").value, "None");
    assert_eq!(
        row(&p, "hist").value,
        "Software Engineer, Tallow Systems (2020 – Present)\nJunior Developer, Brindle Works (2018 – 2020)"
    );
    assert_eq!(row(&p, "cur").value, "Tallow Systems");
    // Two languages: rows are filled on the step itself (wizard::repeater_actions).
    ws.identity.languages.push(LanguageSkill {
        language: "English".into(),
        spoken: LanguageLevel::Native,
        written: LanguageLevel::Native,
    });
    let p = plan_for(&ws, "Boise, ID", form);
    assert_eq!(row(&p, "spk").state, RowState::NeedsYou);
}
