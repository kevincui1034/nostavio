//! `answer_rules` on their own: ordered preferences, ratings, start, pay, currency, phone type,
//! languages, worked-here-before, standing answers, and reconciling parsed rows. Fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::answer_rules::*;
use nv_core::wizard::{
    FieldAction, Repeater, RepeaterKind, StepField, StepFieldKind, StepOutline, repeater_actions,
};
use nv_core::*;

fn s(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|x| x.to_string()).collect()
}

#[test]
fn first_offered_takes_the_first_unique_match() {
    let opts = s(&["Online > Company Website", "Online > Job Board", "Referral"]);
    assert_eq!(
        first_offered(&s(&["Company website", "Referral"]), &opts).as_deref(),
        Some("Online > Company Website")
    );
    assert_eq!(
        first_offered(&s(&["Newspaper", "Referral"]), &opts).as_deref(),
        Some("Referral")
    );
    // "Online" matches two options: skipped, never a guess.
    assert_eq!(first_offered(&s(&["Online"]), &opts), None);
    assert_eq!(first_offered(&s(&["Newspaper"]), &opts), None);
    assert_eq!(first_offered(&[], &opts), None);
    // An exact option wins over a longer one holding the words.
    let o = s(&["Remote", "Remote - Canada"]);
    assert_eq!(
        first_offered(&s(&["Remote"]), &o).as_deref(),
        Some("Remote")
    );
}

#[test]
fn rating_scales() {
    let rule = SelfRatingRule {
        default: Some(Rung::Advanced),
        overrides: vec![],
        keep_prefilled: true,
    };
    let a = s(&[
        "No Experience",
        "Limited",
        "Demonstrated",
        "Extensive",
        "Expert. I have mastered this skill",
    ]);
    assert_eq!(
        rate_on_scale(&rule, "Git", &a, "").as_deref(),
        Some("Extensive")
    );
    // A value the site already shows is kept.
    assert_eq!(
        rate_on_scale(&rule, "Git", &a, "Expert. I have mastered this skill").as_deref(),
        Some("Expert. I have mastered this skill")
    );
    let no_keep = SelfRatingRule {
        keep_prefilled: false,
        ..rule.clone()
    };
    assert_eq!(
        rate_on_scale(&no_keep, "Git", &a, "Limited").as_deref(),
        Some("Extensive")
    );
    // A placeholder does not count as an option; an option no phrase names makes it needs-you.
    let with_placeholder = s(&[
        "Select one",
        "No Experience",
        "Limited",
        "Demonstrated",
        "Extensive",
        "Expert",
    ]);
    assert_eq!(
        rate_on_scale(&rule, "Git", &with_placeholder, "").as_deref(),
        Some("Extensive")
    );
    assert_eq!(
        rate_on_scale(&rule, "Git", &s(&["Low", "Medium", "High"]), ""),
        None
    );
    // Two options on one rung: incomplete mapping.
    assert_eq!(
        rate_on_scale(&rule, "Git", &s(&["Basic", "Limited", "Expert"]), ""),
        None
    );
    // A scale without the wanted rung: needs you.
    assert_eq!(
        rate_on_scale(
            &rule,
            "Git",
            &s(&["No experience", "Limited", "Expert"]),
            ""
        ),
        None
    );
    // No default: needs you.
    let none = SelfRatingRule::default();
    assert_eq!(rate_on_scale(&none, "Git", &a, ""), None);
    assert_eq!(
        rung_of("Considered an expert by others"),
        Some(Rung::Expert)
    );
}

#[test]
fn start_rules() {
    let today = Timestamp::parse("2026-11-23T15:00:00Z").unwrap();
    let r = StartRule::WeeksAfterOffer(2).resolve(today, None);
    assert_eq!(
        r,
        ResolvedStart {
            date: "2026-12-07".into(),
            phrase: "Two weeks after an offer".into()
        }
    );
    assert_eq!(
        StartRule::WeeksAfterOffer(1).resolve(today, None).phrase,
        "One week after an offer"
    );
    assert_eq!(
        StartRule::WeeksAfterOffer(20).resolve(today, None).phrase,
        "20 weeks after an offer"
    );
    // Never before the picker's minimum.
    let min = Timestamp::parse("2026-12-15").unwrap();
    assert_eq!(
        StartRule::WeeksAfterOffer(2).resolve(today, Some(min)).date,
        "2026-12-15"
    );
    assert_eq!(
        StartRule::Immediately.resolve(today, None),
        ResolvedStart {
            date: "2026-11-23".into(),
            phrase: "Immediately".into()
        }
    );
    assert_eq!(
        StartRule::Date("2027-01-04".into()).resolve(today, None),
        ResolvedStart {
            date: "2027-01-04".into(),
            phrase: "January 4, 2027".into()
        }
    );
    let bad = StartRule::Date("after the holidays".into()).resolve(today, None);
    assert!(bad.date.is_empty());
    assert_eq!(bad.phrase, "after the holidays");
}

#[test]
fn salary_fields_and_currencies() {
    let rule = SalaryRule {
        figure: Some(110_000),
        low: Some(105_000),
        high: Some(125_000),
        currency: "USD".into(),
    };
    assert_eq!(
        salary_for(&rule, "Salary expectation").as_deref(),
        Some("110000")
    );
    assert_eq!(
        salary_for(&rule, "Minimum salary").as_deref(),
        Some("105000")
    );
    assert_eq!(
        salary_for(&rule, "Salary range - From").as_deref(),
        Some("105000")
    );
    assert_eq!(
        salary_for(&rule, "Salary range - To").as_deref(),
        Some("125000")
    );
    assert_eq!(salary_for(&rule, "Maximum").as_deref(), Some("125000"));
    // "to" inside a sentence is not the range's end.
    assert_eq!(
        salary_for(&rule, "What salary would you like to earn?").as_deref(),
        Some("110000")
    );
    assert_eq!(salary_for(&SalaryRule::default(), "Salary"), None);

    let replica = s(&[
        "US Dollar (USD)",
        "USD - US Dollar",
        "USN - US Dollar (Next day)",
        "USS - US Dollar (Same day)",
        "AUD - Australian Dollar",
    ]);
    assert_eq!(
        currency_option("USD", &replica).as_deref(),
        Some("USD - US Dollar")
    );
    assert_eq!(
        currency_option("usd", &s(&["USD", "USN"])).as_deref(),
        Some("USD")
    );
    assert_eq!(
        currency_option(
            "USD",
            &s(&["US Dollar Ledger", "US Dollar", "US Dollar Q1"])
        )
        .as_deref(),
        Some("US Dollar")
    );
    assert_eq!(
        currency_option("USD", &s(&["US Dollar Ledger", "US Dollar Q1"])),
        None
    );
    assert_eq!(
        currency_option("EUR", &s(&["Euro", "EUR - Euro"])).as_deref(),
        Some("Euro")
    );
    assert_eq!(currency_option("XYZ", &s(&["XYZ"])), None);
    assert_eq!(
        currency_option("USD", &s(&["USD", "usd"])),
        None,
        "two options in one tier"
    );
}

#[test]
fn phone_types_and_language_levels_by_their_names() {
    use PhoneDevice::*;
    assert_eq!(
        phone_device_option(Mobile, &s(&["Home", "Mobile", "Work"])).as_deref(),
        Some("Mobile")
    );
    assert_eq!(
        phone_device_option(Mobile, &s(&["Landline", "Cell"])).as_deref(),
        Some("Cell")
    );
    assert_eq!(
        phone_device_option(Mobile, &s(&["Pers Cellular", "Work Mobile", "Home"])).as_deref(),
        Some("Pers Cellular")
    );
    assert_eq!(
        phone_device_option(Mobile, &s(&["Work Mobile", "Home"])),
        None,
        "a work mobile is not a personal one"
    );
    assert_eq!(
        phone_device_option(Home, &s(&["Mobile", "Home Phone"])).as_deref(),
        Some("Home Phone")
    );
    assert_eq!(
        phone_device_option(Work, &s(&["Business", "Mobile"])).as_deref(),
        Some("Business")
    );
    assert_eq!(
        phone_device_option(Mobile, &s(&["Primary", "Secondary"])),
        None
    );

    use LanguageLevel as L;
    let o = s(&[
        "None",
        "Basic",
        "Conversational",
        "Fluent",
        "Native or bilingual",
    ]);
    assert_eq!(
        language_level_option(L::Native, &o).as_deref(),
        Some("Native or bilingual")
    );
    assert_eq!(language_level_option(L::None, &o).as_deref(), Some("None"));
    assert_eq!(
        language_level_option(
            L::Conversational,
            &s(&["Beginner", "Intermediate", "Advanced"])
        )
        .as_deref(),
        Some("Intermediate")
    );
    assert_eq!(language_level_option(L::Fluent, &s(&["1", "2", "3"])), None);
}

#[test]
fn worked_before_and_standing_answers() {
    let rule = WorkedBefore {
        default: None,
        employers: s(&["Fernway, Inc."]),
    };
    assert_eq!(worked_before(&rule, "fernway"), Some(true));
    assert_eq!(worked_before(&rule, "Halden"), None);
    assert_eq!(
        worked_before(
            &WorkedBefore {
                default: Some(false),
                ..rule.clone()
            },
            "Halden"
        ),
        Some(false)
    );
    assert_eq!(worked_before(&rule, ""), None);

    let legal = vec![
        StandingAnswer {
            id: "a".into(),
            topic: "Non-compete".into(),
            answer: "No".into(),
        },
        StandingAnswer {
            id: "b".into(),
            topic: "Non-compete agreement".into(),
            answer: "No".into(),
        },
        StandingAnswer {
            id: "c".into(),
            topic: "Family member employed here".into(),
            answer: "No".into(),
        },
        StandingAnswer {
            id: "d".into(),
            topic: "Blank answer".into(),
            answer: " ".into(),
        },
    ];
    assert_eq!(
        standing_answer(&legal, "Are you subject to a non-compete agreement?")
            .map(|a| a.id.as_str()),
        Some("b")
    );
    assert_eq!(
        standing_answer(&legal, "Do you have a family member employed here?")
            .map(|a| a.id.as_str()),
        Some("c")
    );
    assert_eq!(
        standing_answer(&legal, "Do you have a relative who works here?"),
        None
    );
    assert_eq!(standing_answer(&legal, "Blank answer"), None);
    assert_eq!(standing_answer(&legal, ""), None);
}

fn rf(
    row: u16,
    title: &str,
    org: &str,
    location: &str,
    start: &str,
    end: &str,
    extra: &str,
) -> RowFields {
    RowFields {
        row,
        title: title.into(),
        org: org.into(),
        location: location.into(),
        start: start.into(),
        end: end.into(),
        extra: extra.into(),
    }
}

fn identity() -> Identity {
    Identity {
        experiences: vec![
            ExperienceEntry {
                id: "t".into(),
                company: "Tallow Systems".into(),
                title: "Software Engineer".into(),
                dates: "2020 – Present".into(),
                location: "Boise, ID".into(),
                link: String::new(),
            },
            ExperienceEntry {
                id: "b".into(),
                company: "Brindle Works".into(),
                title: "Junior Developer".into(),
                dates: "2018 – 2020".into(),
                location: "Remote".into(),
                link: String::new(),
            },
        ],
        education: vec![Education {
            school: "Lakeshore Institute".into(),
            degree: "Bachelor of Science".into(),
            dates: "2014 – 2018".into(),
            location: "Boise, ID".into(),
            field_of_study: vec!["Computer Science".into()],
            country: String::new(),
        }],
        ..Identity::default()
    }
}

#[test]
fn real_rows_come_from_identity() {
    let id = identity();
    let jobs = real_rows(&id, RowKind::Experience);
    assert_eq!(
        jobs[0],
        rf(
            0,
            "Software Engineer",
            "Tallow Systems",
            "Boise, ID",
            "2020",
            "Present",
            ""
        )
    );
    assert_eq!(jobs[1].end, "2020");
    let edu = real_rows(&id, RowKind::Education);
    assert_eq!(
        edu,
        vec![rf(
            0,
            "Bachelor of Science",
            "Lakeshore Institute",
            "Boise, ID",
            "2014",
            "2018",
            "Computer Science"
        )]
    );
}

#[test]
fn parser_rows_are_reconciled() {
    let real = real_rows(&identity(), RowKind::Experience);
    let parsed = vec![
        // Mangled employer (`Name | domain`), the end date missing.
        rf(
            0,
            "Software Engineer",
            "Tallow Systems | tallow.example",
            "Boise, ID",
            "2020",
            "",
            "A description",
        ),
        // A project hoisted into work history: no title.
        rf(1, "", "Kiln Notes", "", "2021", "", ""),
        // An employer that is not a real job.
        rf(
            2,
            "Contractor",
            "Somewhere Else LLC",
            "",
            "2019",
            "2019",
            "",
        ),
        // A second row for a job already matched.
        rf(3, "Software Engineer", "Tallow Systems", "", "", "", ""),
    ];
    let acts = reconcile_rows(RowKind::Experience, &parsed, &real);
    assert_eq!(
        acts,
        vec![
            RowAction::Fix {
                row: 0,
                set: vec![
                    ("org".into(), "Tallow Systems".into()),
                    ("end".into(), "Present".into())
                ]
            },
            RowAction::Delete { row: 1 },
            RowAction::Delete { row: 2 },
            RowAction::Delete { row: 3 },
            RowAction::Add {
                fields: real[1].clone()
            },
        ]
    );
    // A trailing URL is mangling too; matching rows are kept.
    let ok = vec![
        rf(
            0,
            "Software Engineer",
            "Tallow Systems",
            "Boise, ID",
            "2020",
            "Present",
            "",
        ),
        rf(
            1,
            "Junior Developer",
            "Brindle Works https://brindle.example",
            "Remote",
            "2018",
            "2020",
            "",
        ),
    ];
    assert_eq!(
        reconcile_rows(RowKind::Experience, &ok, &real),
        vec![
            RowAction::Keep { row: 0 },
            RowAction::Fix {
                row: 1,
                set: vec![("org".into(), "Brindle Works".into())]
            }
        ]
    );
    // A blank row (a fresh Add) is filled with the missing job; with none missing it goes.
    let blank = vec![ok[0].clone(), rf(1, "", "", "", "", "", "")];
    match &reconcile_rows(RowKind::Experience, &blank, &real)[1] {
        RowAction::Fix { row: 1, set } => assert!(
            set.contains(&("org".into(), "Brindle Works".into())),
            "{set:?}"
        ),
        a => panic!("{a:?}"),
    }
    let mut full = ok.clone();
    full[1].org = "Brindle Works".into();
    full.push(rf(2, "", "", "", "", "", ""));
    assert_eq!(
        reconcile_rows(RowKind::Experience, &full, &real)[2],
        RowAction::Delete { row: 2 }
    );

    // Education: the degree in the field-of-study box, the degree left empty.
    let edu_real = real_rows(&identity(), RowKind::Education);
    let parsed = vec![
        rf(
            0,
            "",
            "Lakeshore Institute",
            "",
            "2014",
            "2018",
            "Bachelor of Science",
        ),
        rf(1, "Diploma", "Made-up Academy", "", "", "", ""),
    ];
    assert_eq!(
        reconcile_rows(RowKind::Education, &parsed, &edu_real),
        vec![
            RowAction::Fix {
                row: 0,
                set: vec![
                    ("title".into(), "Bachelor of Science".into()),
                    ("location".into(), "Boise, ID".into()),
                    ("extra".into(), "Computer Science".into()),
                ],
            },
            RowAction::Delete { row: 1 },
        ]
    );
}

/// A KNOWN LIMIT, not the intended end state: a row fix on a choice list is emitted with the
/// real row's text as is, even when no option names it (`Bachelor of Science` for a list of
/// `Bachelor's Degree` / `Master's Degree`). `repeater_actions` does not fit values to options;
/// its caller must never force such a `Set` (the host's `run::wizard::fit_actions` takes the
/// option that names it, else the user's own answer for the label, else asks the user). If
/// this test starts failing because the library now fits or drops the value, update it and
/// the host's workaround together.
#[test]
fn a_row_fix_on_a_choice_list_is_emitted_raw_for_the_caller_to_fit() {
    let field = |r: &str, label: &str, value: &str, options: &[&str]| StepField {
        field_ref: r.into(),
        label: label.into(),
        value: value.into(),
        kind: if options.is_empty() {
            StepFieldKind::Text
        } else {
            StepFieldKind::Select
        },
        options: s(options),
        repeater: Some("edu".into()),
        row: Some(0),
        ..StepField::default()
    };
    let degrees = ["Bachelor's Degree", "Master's Degree"];
    let o = StepOutline {
        headings: vec!["Education".into()],
        fields: vec![
            field("sch0", "School", "Lakeshore Institute", &[]),
            field("deg0", "Degree", "", &degrees),
            field("from0", "From", "2014", &[]),
            field("to0", "To", "2018", &[]),
        ],
        repeaters: vec![Repeater {
            id: "edu".into(),
            kind: RepeaterKind::Education,
            rows: 1,
            ..Repeater::default()
        }],
        ..StepOutline::default()
    };
    let acts = repeater_actions(&o, &identity());
    let degree = acts
        .iter()
        .find_map(|a| match a {
            FieldAction::Set { field_ref, value } if field_ref == "deg0" => Some(value.clone()),
            _ => None,
        })
        .expect("the empty degree is fixed");
    assert_eq!(degree, "Bachelor of Science");
    assert!(
        !degrees.contains(&degree.as_str()),
        "the value is not one of the list's options: the caller must fit it or ask"
    );
}

#[test]
fn repeater_actions_turn_row_actions_into_field_actions() {
    let field = |r: &str, label: &str, row: u16, value: &str| StepField {
        field_ref: r.into(),
        label: label.into(),
        value: value.into(),
        repeater: Some("work".into()),
        row: Some(row),
        ..StepField::default()
    };
    let mut o = StepOutline {
        headings: vec!["My Experience".into()],
        fields: vec![
            field("t0", "Job Title", 0, "Software Engineer"),
            field("c0", "Company", 0, "Tallow Systems | tallow.example"),
            field("t1", "Job Title", 1, ""),
            field("c1", "Company", 1, "Kiln Notes"),
        ],
        repeaters: vec![Repeater {
            id: "work".into(),
            kind: RepeaterKind::Experience,
            rows: 2,
            add_ref: Some("add".into()),
            delete_refs: vec!["d0".into(), "d1".into()],
            ..Repeater::default()
        }],
        ..StepOutline::default()
    };
    // Sets first, then one structural click (rows move after it).
    assert_eq!(
        repeater_actions(&o, &identity()),
        vec![
            FieldAction::Set {
                field_ref: "c0".into(),
                value: "Tallow Systems".into()
            },
            FieldAction::Click {
                field_ref: "d1".into()
            },
        ]
    );
    // Without a delete control, the invented row is cleared.
    o.repeaters[0].delete_refs.clear();
    let acts = repeater_actions(&o, &identity());
    assert!(
        acts.contains(&FieldAction::Set {
            field_ref: "c1".into(),
            value: String::new()
        }),
        "{acts:?}"
    );

    // Languages row by row.
    let lang = |r: &str, label: &str, row: u16, opts: &[&str]| StepField {
        field_ref: r.into(),
        label: label.into(),
        options: s(opts),
        repeater: Some("lang".into()),
        row: Some(row),
        ..StepField::default()
    };
    let mut id = identity();
    id.languages = vec![
        LanguageSkill {
            language: "English".into(),
            spoken: LanguageLevel::Native,
            written: LanguageLevel::Native,
        },
        LanguageSkill {
            language: "Spanish".into(),
            spoken: LanguageLevel::Conversational,
            written: LanguageLevel::None,
        },
    ];
    let o = StepOutline {
        fields: vec![
            lang("l0", "Language", 0, &["English", "Spanish"]),
            lang(
                "s0",
                "Spoken",
                0,
                &["None", "Basic", "Conversational", "Fluent", "Native"],
            ),
            lang(
                "w0",
                "Written",
                0,
                &["None", "Basic", "Conversational", "Fluent", "Native"],
            ),
        ],
        repeaters: vec![Repeater {
            id: "lang".into(),
            kind: RepeaterKind::Language,
            rows: 1,
            add_ref: Some("ladd".into()),
            ..Repeater::default()
        }],
        ..StepOutline::default()
    };
    assert_eq!(
        repeater_actions(&o, &id),
        vec![
            FieldAction::Set {
                field_ref: "l0".into(),
                value: "English".into()
            },
            FieldAction::Set {
                field_ref: "s0".into(),
                value: "Native".into()
            },
            FieldAction::Set {
                field_ref: "w0".into(),
                value: "Native".into()
            },
            FieldAction::Click {
                field_ref: "ladd".into()
            },
        ]
    );
}
