//! Scripted step outlines for each replica in `fixtures/forms/README.md` (every step: the
//! account gate, the parse step, the merged-registration page, the talent-network prompt, the
//! review step, the confirmation), driven by a tiny stand-in for the host's driver, with the
//! whole decision sequence asserted. Everything here is fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::answers::{CONSENT_TICKED, LEFT_UNTICKED};
use nv_core::portal::{PortalProfile, profile};
use nv_core::wizard::*;
use nv_core::*;

// ---------------------------------------------------------------------------------------------
// Builders

fn f(r: &str, label: &str, kind: StepFieldKind, required: bool) -> StepField {
    StepField {
        field_ref: r.into(),
        label: label.into(),
        kind,
        required,
        ..StepField::default()
    }
}

fn t(r: &str, label: &str) -> StepField {
    f(r, label, StepFieldKind::Text, true)
}

fn sel(r: &str, label: &str, options: &[&str]) -> StepField {
    StepField {
        options: options.iter().map(|s| s.to_string()).collect(),
        ..f(r, label, StepFieldKind::Select, true)
    }
}

fn rep_field(r: &str, label: &str, rep: &str, row: u16, value: &str) -> StepField {
    StepField {
        value: value.into(),
        repeater: Some(rep.into()),
        row: Some(row),
        required: true,
        ..f(r, label, StepFieldKind::Text, true)
    }
}

fn c(r: &str, label: &str) -> StepControl {
    StepControl {
        field_ref: r.into(),
        label: label.into(),
        enabled: true,
        in_form: true,
    }
}

fn page(
    url: &str,
    heading: &str,
    progress: Option<(u8, u8)>,
    fields: Vec<StepField>,
    controls: Vec<StepControl>,
) -> StepOutline {
    StepOutline {
        url: url.into(),
        title: "Careers".into(),
        headings: vec![heading.into()],
        progress,
        fields,
        controls,
        ..StepOutline::default()
    }
}

fn ready(id: &str, value: &str) -> FillRow {
    FillRow {
        id: id.into(),
        section: FillSection::Questions,
        label: id.into(),
        value: value.into(),
        source: RowSource::Profile,
        state: RowState::Ready,
        required: true,
        note: None,
        library_id: None,
        ..FillRow::default()
    }
}

fn doc(id: &str, value: &str) -> FillRow {
    FillRow {
        section: FillSection::Documents,
        source: RowSource::Draft,
        ..ready(id, value)
    }
}

fn with_state(mut r: FillRow, state: RowState) -> FillRow {
    r.state = state;
    if state != RowState::Ready {
        r.value.clear();
    }
    r
}

fn plan(rows: Vec<FillRow>) -> FillPlan {
    FillPlan {
        rows,
        ..FillPlan::default()
    }
}

fn identity() -> Identity {
    Identity {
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
        education: vec![Education {
            school: "Lakeshore Institute".into(),
            degree: "Bachelor of Science".into(),
            dates: "2014 – 2018".into(),
            location: "Boise, ID".into(),
            field_of_study: vec!["Computer Science".into()],
            country: "United States".into(),
        }],
        ..Identity::default()
    }
}

// ---------------------------------------------------------------------------------------------
// A stand-in for the host's driver: applies fills, simulates the parse, rows and clicks, and
// records one line per decision.

struct Script {
    p: &'static PortalProfile,
    plan: FillPlan,
    trust: TenantTrust,
    state: WizardState,
    trace: Vec<String>,
}

fn label_of(o: &StepOutline, r: &str) -> String {
    o.controls
        .iter()
        .find(|c| c.field_ref == r)
        .map(|c| c.label.clone())
        .unwrap_or_default()
}

fn apply(o: &mut StepOutline, acts: &[FieldAction]) -> bool {
    let mut uploaded = false;
    for a in acts {
        match a {
            FieldAction::Set { field_ref, value } => {
                if let Some(x) = o.fields.iter_mut().find(|x| &x.field_ref == field_ref) {
                    x.value = value.clone();
                }
            }
            FieldAction::Upload { field_ref, file } => {
                if let Some(x) = o.fields.iter_mut().find(|x| &x.field_ref == field_ref) {
                    x.value = match file {
                        UploadFile::Resume => "Resume.pdf".into(),
                        UploadFile::CoverLetter => "Cover_Letter.pdf".into(),
                    };
                }
                uploaded = true;
            }
            FieldAction::Click { field_ref } => click(o, field_ref),
        }
    }
    uploaded
}

/// A delete removes that row (later rows move up); an add appends a blank row like row 0.
fn click(o: &mut StepOutline, r: &str) {
    for i in 0..o.repeaters.len() {
        let rep = o.repeaters[i].clone();
        if let Some(row) = rep.delete_refs.iter().position(|d| d == r) {
            let row = row as u16;
            o.fields.retain(|x| {
                !(x.repeater.as_deref() == Some(rep.id.as_str()) && x.row == Some(row))
            });
            for x in o
                .fields
                .iter_mut()
                .filter(|x| x.repeater.as_deref() == Some(rep.id.as_str()))
            {
                if let Some(n) = x.row.filter(|n| *n > row) {
                    x.row = Some(n - 1);
                    x.field_ref = format!("{}-{}-{}", rep.id, n - 1, x.label);
                }
            }
            let rep = &mut o.repeaters[i];
            rep.rows -= 1;
            rep.delete_refs = (0..rep.rows)
                .map(|n| format!("{}-del-{n}", rep.id))
                .collect();
            return;
        }
        if rep.add_ref.as_deref() == Some(r) {
            let new_row = rep.rows;
            let template: Vec<StepField> = o
                .fields
                .iter()
                .filter(|x| x.repeater.as_deref() == Some(rep.id.as_str()) && x.row == Some(0))
                .cloned()
                .collect();
            for mut x in template {
                x.row = Some(new_row);
                x.value.clear();
                x.field_ref = format!("{}-{new_row}-{}", rep.id, x.label);
                o.fields.push(x);
            }
            let rep = &mut o.repeaters[i];
            rep.rows += 1;
            rep.delete_refs = (0..rep.rows)
                .map(|n| format!("{}-del-{n}", rep.id))
                .collect();
            return;
        }
    }
}

fn counts(acts: &[FieldAction]) -> String {
    let n = |k: &str| {
        acts.iter()
            .filter(|a| match a {
                FieldAction::Set { .. } => k == "set",
                FieldAction::Upload { .. } => k == "upload",
                FieldAction::Click { .. } => k == "click",
            })
            .count()
    };
    let mut parts = Vec::new();
    for k in ["set", "upload", "click"] {
        if n(k) > 0 {
            parts.push(format!("{k} {}", n(k)));
        }
    }
    parts.join(", ")
}

impl Script {
    fn new(portal: Portal, plan: FillPlan, trust: TenantTrust) -> Script {
        Script {
            p: profile(portal),
            plan,
            trust,
            state: WizardState {
                tenant: "tallowind".into(),
                ..WizardState::default()
            },
            trace: Vec::new(),
        }
    }

    /// Arrive on a step and drive it until a decision leaves the step's own loop.
    fn step(&mut self, mut o: StepOutline, after_upload: Option<StepOutline>) -> Decision {
        self.state.signatures.push(step_signature(&o));
        self.state.advanced_from = None;
        self.state.corrected = false;
        let mut after_upload = after_upload;
        for _ in 0..20 {
            if !o.repeaters.is_empty() {
                let acts = repeater_actions(&o, &identity());
                if !acts.is_empty() {
                    self.trace.push(format!("rows: {}", counts(&acts)));
                    apply(&mut o, &acts);
                    continue;
                }
            }
            let d = decide(self.p, &self.state, &o, &self.plan, self.trust);
            match &d {
                Decision::Fill(a) if !a.is_empty() => {
                    self.trace.push(format!("fill: {}", counts(a)));
                    if apply(&mut o, a)
                        && let Some(mut next) = after_upload.take()
                    {
                        // The site parsed the résumé into the step.
                        for x in &mut next.fields {
                            if x.kind == StepFieldKind::File {
                                x.value = "Resume.pdf".into();
                            }
                        }
                        o = next;
                        self.trace.push("parsed".into());
                    }
                    continue;
                }
                Decision::Advance { control_ref } => {
                    self.trace
                        .push(format!("advance: {}", label_of(&o, control_ref)));
                    self.state.advanced_from = Some(step_signature(&o));
                    self.state.steps_done += 1;
                }
                Decision::ReadyForSubmit { control_ref } => {
                    self.trace
                        .push(format!("ready for submit: {}", label_of(&o, control_ref)));
                }
                Decision::NeedUser { kind, .. } => {
                    self.trace.push(format!(
                        "need: {}",
                        serde_json::to_value(kind).unwrap().as_str().unwrap()
                    ));
                }
                Decision::Confirmed { .. } => self.trace.push("confirmed".into()),
                Decision::AlreadyApplied { .. } => self.trace.push("already applied".into()),
                Decision::AskAgent { fields } => {
                    self.trace.push(format!("ask agent: {}", fields.len()))
                }
                other => self.trace.push(format!("{other:?}")),
            }
            return d;
        }
        panic!("the step never settled: {:?}", self.trace);
    }
}

const TRUSTED: TenantTrust = TenantTrust {
    auto_advance: true,
    auto_submit: false,
};

// ---------------------------------------------------------------------------------------------
// 1. Workday-like: /wd/

const WD: &str = "http://127.0.0.1:5000/wd/tallowind/careers";

fn wd_gate() -> StepOutline {
    StepOutline {
        has_password: true,
        ..page(
            &format!("{WD}/job/Platform-Engineer_R-10422/apply"),
            "Sign In",
            None,
            vec![
                t("email", "Email Address"),
                f("pw", "Password", StepFieldKind::Password, true),
            ],
            vec![
                c("si", "Sign In"),
                c("ca", "Create Account"),
                c("g", "Continue with Google"),
            ],
        )
    }
}

fn wd_steps() -> Vec<(StepOutline, Option<StepOutline>)> {
    let u = |n: u8| format!("{WD}/apply/R-10422/step/{n}");
    let save = || vec![c("back", "Back"), c("save", "Save and Continue")];
    let experience_parsed = {
        let mut o = page(
            &u(2),
            "My Experience",
            Some((2, 7)),
            vec![
                f("cv", "Resume/CV", StepFieldKind::File, true),
                rep_field(
                    "work-0-Job Title",
                    "Job Title",
                    "work",
                    0,
                    "Platform Engineer",
                ),
                rep_field(
                    "work-0-Company",
                    "Company",
                    "work",
                    0,
                    "Tallow Systems | tallow.example",
                ),
                rep_field("work-0-Location", "Location", "work", 0, "Boise, ID"),
                rep_field("work-0-From", "From", "work", 0, "2020"),
                rep_field("work-0-To", "To", "work", 0, ""),
                // Invented from a project: no title, no real job behind it.
                rep_field("work-1-Job Title", "Job Title", "work", 1, ""),
                rep_field("work-1-Company", "Company", "work", 1, "Kiln Notes"),
                rep_field("work-1-Location", "Location", "work", 1, ""),
                rep_field("work-1-From", "From", "work", 1, "2021"),
                rep_field("work-1-To", "To", "work", 1, ""),
                rep_field(
                    "edu-0-School",
                    "School or University",
                    "edu",
                    0,
                    "Lakeshore Institute",
                ),
                rep_field("edu-0-Degree", "Degree", "edu", 0, ""),
                rep_field(
                    "edu-0-Field",
                    "Field of Study",
                    "edu",
                    0,
                    "Bachelor of Science",
                ),
            ],
            vec![
                c("work-add", "Add"),
                c("work-del-0", "Delete"),
                c("work-del-1", "Delete"),
                c("edu-add", "Add"),
                c("edu-del-0", "Delete"),
                c("back", "Back"),
                c("save", "Save and Continue"),
            ],
        );
        o.repeaters = vec![
            Repeater {
                id: "work".into(),
                heading: "Work Experience".into(),
                kind: RepeaterKind::Experience,
                rows: 2,
                add_ref: Some("work-add".into()),
                delete_refs: vec!["work-del-0".into(), "work-del-1".into()],
            },
            Repeater {
                id: "edu".into(),
                heading: "Education".into(),
                kind: RepeaterKind::Education,
                rows: 1,
                add_ref: Some("edu-add".into()),
                delete_refs: vec!["edu-del-0".into()],
            },
        ];
        o
    };
    vec![
        (
            page(
                &u(1),
                "My Information",
                Some((1, 7)),
                vec![
                    StepField {
                        options: vec![
                            "Online > Company Website".into(),
                            "Online > Job Board".into(),
                        ],
                        ..f(
                            "hear",
                            "How Did You Hear About Us?",
                            StepFieldKind::Combobox,
                            true,
                        )
                    },
                    StepField {
                        options: vec!["Yes".into(), "No".into()],
                        ..f(
                            "worked",
                            "Have you previously worked for us?",
                            StepFieldKind::Radio,
                            true,
                        )
                    },
                    t("name", "Legal Name"),
                    t("a1", "Address Line 1"),
                    f("a2", "Address Line 2", StepFieldKind::Text, false),
                    t("city", "City"),
                    t("region", "State"),
                    t("zip", "Postal Code"),
                    sel("country", "Country", &["United States", "Canada"]),
                    sel("device", "Phone Device Type", &["Mobile", "Home", "Work"]),
                    t("phone", "Phone Number"),
                ],
                save(),
            ),
            None,
        ),
        (
            page(
                &u(2),
                "My Experience",
                Some((2, 7)),
                vec![f("cv", "Resume/CV", StepFieldKind::File, true)],
                save(),
            ),
            Some(experience_parsed),
        ),
        (
            page(
                &u(3),
                "Application Questions",
                Some((3, 7)),
                vec![
                    sel(
                        "auth",
                        "Are you legally authorized to work in the United States?",
                        &["Yes", "No"],
                    ),
                    sel(
                        "spon-now",
                        "Do you now require sponsorship?",
                        &["Yes", "No"],
                    ),
                    sel(
                        "spon-later",
                        "Will you in the future require sponsorship?",
                        &["Yes", "No"],
                    ),
                    t("salary", "Expected salary"),
                    f("start", "Earliest start date", StepFieldKind::Date, true),
                ],
                save(),
            ),
            None,
        ),
        (
            page(
                &u(4),
                "Additional Questions",
                Some((4, 7)),
                vec![
                    sel(
                        "rate-k8s",
                        "Rate your experience with Kubernetes",
                        &[
                            "No experience",
                            "Limited experience",
                            "Demonstrated experience",
                            "Extensive experience",
                            "Expert",
                        ],
                    ),
                    sel(
                        "rate-sql",
                        "Rate your experience with SQL",
                        &[
                            "No experience",
                            "Limited experience",
                            "Demonstrated experience",
                            "Extensive experience",
                            "Expert",
                        ],
                    ),
                    StepField {
                        repeater: Some("lang".into()),
                        row: Some(0),
                        ..sel("lang-0", "Language", &["English", "Spanish"])
                    },
                    StepField {
                        repeater: Some("lang".into()),
                        row: Some(0),
                        ..sel("lang-0-spoken", "Spoken", &["Basic", "Fluent", "Native"])
                    },
                    StepField {
                        repeater: Some("lang".into()),
                        row: Some(0),
                        ..sel("lang-0-written", "Written", &["Basic", "Fluent", "Native"])
                    },
                ],
                save(),
            ),
            None,
        ),
        (
            page(
                &u(5),
                "Voluntary Disclosures",
                Some((5, 7)),
                vec![
                    sel(
                        "gender",
                        "Gender",
                        &["Female", "Male", "I do not wish to answer"],
                    ),
                    sel(
                        "eth",
                        "Ethnicity",
                        &[
                            "Hispanic or Latino",
                            "Not Hispanic or Latino",
                            "I do not wish to answer",
                        ],
                    ),
                    sel(
                        "vet",
                        "Veteran Status",
                        &[
                            "I am a veteran",
                            "I am not a veteran",
                            "I do not wish to answer",
                        ],
                    ),
                    f(
                        "terms",
                        "I agree to the terms",
                        StepFieldKind::Checkbox,
                        true,
                    ),
                ],
                save(),
            ),
            None,
        ),
        (
            page(
                &u(6),
                "Self Identify",
                Some((6, 7)),
                vec![
                    t("sid-name", "Name"),
                    f("sid-date", "Date", StepFieldKind::Date, true),
                    StepField {
                        options: vec!["Yes".into(), "No".into(), "I do not want to answer".into()],
                        ..f("sid-dis", "Disability", StepFieldKind::Radio, true)
                    },
                ],
                save(),
            ),
            None,
        ),
        (
            page(
                &u(7),
                "Review",
                Some((7, 7)),
                vec![],
                vec![c("back", "Back"), c("submit", "Submit")],
            ),
            None,
        ),
        (
            page(
                &format!("{WD}/apply/R-10422/confirmation"),
                "Application Submitted",
                None,
                vec![],
                vec![],
            ),
            None,
        ),
    ]
}

fn wd_plan(terms: FillRow) -> FillPlan {
    plan(vec![
        ready("hear", "Online > Company Website"),
        ready("worked", "No"),
        ready("name", "Rowan Ashdown"),
        ready("a1", "12 Example Way"),
        with_state(ready("a2", ""), RowState::Blank),
        ready("city", "Boise"),
        ready("region", "ID"),
        ready("zip", "83702"),
        ready("country", "United States"),
        ready("device", "Mobile"),
        ready("phone", "555-0142"),
        doc("cv", "Resume.pdf"),
        ready("auth", "Yes"),
        ready("spon-now", "No"),
        ready("spon-later", "No"),
        ready("salary", "100000"),
        ready("start", "2026-12-07"),
        ready("rate-k8s", "Demonstrated experience"),
        ready("rate-sql", "Extensive experience"),
        ready("lang-0", "English"),
        ready("lang-0-spoken", "Native"),
        ready("lang-0-written", "Native"),
        ready("gender", "I do not wish to answer"),
        ready("eth", "I do not wish to answer"),
        ready("vet", "I do not wish to answer"),
        terms,
        ready("sid-name", "Rowan Ashdown"),
        ready("sid-date", "2026-11-23"),
        ready("sid-dis", "I do not want to answer"),
    ])
}

#[test]
fn workday_like_wizard_decision_sequence() {
    let mut s = Script::new(
        Portal::Workday,
        wd_plan(ready("terms", CONSENT_TICKED)),
        TRUSTED,
    );
    s.step(wd_gate(), None);
    for (o, parsed) in wd_steps() {
        s.step(o, parsed);
    }
    assert_eq!(
        s.trace,
        vec![
            "need: signIn",
            // 1 My Information
            "fill: set 10",
            "advance: Save and Continue",
            // 2 My Experience: upload, the parse, the rows reconciled (mangled employer and
            // title fixed, the end date filled, the degree moved out of the field-of-study
            // box, the invented row deleted, the missing real job added and filled)
            "fill: upload 1",
            "parsed",
            "rows: set 5, click 1",
            "rows: click 1",
            "rows: set 5",
            "advance: Save and Continue",
            // 3 Application Questions
            "fill: set 5",
            "advance: Save and Continue",
            // 4 Additional Questions (self-ratings and languages by exact option text)
            "fill: set 5",
            "advance: Save and Continue",
            // 5 Voluntary Disclosures (the required consent ticked in automatic mode)
            "fill: set 4",
            "advance: Save and Continue",
            // 6 Self Identify
            "fill: set 3",
            "advance: Save and Continue",
            // 7 Review
            "ready for submit: Submit",
            // Confirmation
            "confirmed",
        ]
    );
}

#[test]
fn workday_like_wizard_supervised_and_semi_manual() {
    // First run on a site: every step stops for the user's Continue; the consent is theirs.
    let mut s = Script::new(
        Portal::Workday,
        wd_plan(with_state(ready("terms", ""), RowState::Consent)),
        TenantTrust::default(),
    );
    s.step(wd_gate(), None);
    let steps = wd_steps();
    s.step(steps[0].0.clone(), None);
    s.step(steps[4].0.clone(), None);
    s.step(steps[6].0.clone(), None);
    assert_eq!(
        s.trace,
        vec![
            "need: signIn",
            "fill: set 10",
            "need: stepHelp",
            "fill: set 3",
            "need: consent",
            "ready for submit: Submit",
        ]
    );
}

#[test]
fn workday_like_restored_draft_never_reparses() {
    let mut s = Script::new(
        Portal::Workday,
        wd_plan(ready("terms", CONSENT_TICKED)),
        TRUSTED,
    );
    s.state.restored_draft = true;
    let steps = wd_steps();
    // The draft's experience step: the résumé is attached already and rows match.
    let mut o = steps[1].1.clone().unwrap();
    o.fields[0].value = "Resume.pdf".into();
    s.step(o, None);
    assert!(
        !s.trace.iter().any(|l| l.contains("upload")),
        "{:?}",
        s.trace
    );
    assert_eq!(
        s.trace.last().map(String::as_str),
        Some("advance: Save and Continue")
    );
}

// ---------------------------------------------------------------------------------------------
// 2. Careers-site-like (Avature, working name): /av/

const AV: &str = "http://127.0.0.1:5000/av/brindle/careers";

#[test]
fn careers_site_like_flow_decision_sequence() {
    let currencies = [
        "US Dollar (USD)",
        "USD - US Dollar",
        "USN - US Dollar (Next day)",
        "USS - US Dollar (Same day)",
        "AUD - Australian Dollar",
    ];
    let p = plan(vec![
        ready("fn", "Rowan"),
        ready("ln", "Ashdown"),
        ready("email", "rowan@ashdown.example"),
        ready("country", "United States"),
        ready("hear", "Company website"),
        doc("cv", "Resume.pdf"),
        ready("fos", "Computer Science"),
        ready("start", "12/07/2026"),
        ready("salary", "100000"),
        ready("currency", "USD - US Dollar"),
        ready("device", "Mobile"),
        ready("worked", "No"),
        ready("relocate", "Yes"),
        ready("tn", LEFT_UNTICKED),
    ]);
    let mut s = Script::new(Portal::Avature, p, TRUSTED);
    let combo = |r: &str, label: &str, opts: &[&str]| StepField {
        options: opts.iter().map(|x| x.to_string()).collect(),
        ..f(r, label, StepFieldKind::Combobox, true)
    };
    let mut register = page(
        &format!("{AV}/Register?jobId=4471"),
        "Personal information",
        Some((1, 4)),
        vec![
            t("fn", "First name"),
            t("ln", "Last name"),
            t("email", "Email"),
            combo("country", "Country", &["United States", "Canada"]),
            combo(
                "hear",
                "How did you hear about us?",
                &["Company website", "Job board", "Referral"],
            ),
            f("pw", "Password", StepFieldKind::Password, true),
            f("pw2", "Confirm password", StepFieldKind::Password, true),
        ],
        vec![c("go", "Create account and continue")],
    );
    register.has_password = true;
    let steps = vec![
        // The posting page (the driver normally opens the apply link instead).
        page(
            &format!("{AV}/JobDetail/platform-engineer/4471"),
            "Platform Engineer",
            None,
            vec![],
            vec![c("apply", "Apply")],
        ),
        // How to apply, signed out.
        page(
            &format!("{AV}/ApplicationMethods?jobId=4471"),
            "How would you like to apply?",
            None,
            vec![],
            vec![
                c("m1", "Apply with résumé"),
                c("m2", "Apply manually"),
                c("si", "Already registered? Sign in"),
            ],
        ),
        // Step 1: registration merged with the application.
        register,
        page(
            &format!("{AV}/ApplicationForm?jobId=4471&step=2"),
            "Experience and education",
            Some((2, 4)),
            vec![
                f("cv", "Resume", StepFieldKind::File, true),
                combo(
                    "fos",
                    "Field of study",
                    &["Computer Science", "Computer Engineering", "Science"],
                ),
            ],
            vec![c("back", "Back"), c("next", "Continue")],
        ),
        page(
            &format!("{AV}/ApplicationForm?jobId=4471&step=3"),
            "Questions",
            Some((3, 4)),
            vec![
                f("start", "Available start date", StepFieldKind::Date, true),
                t("salary", "Salary expectation"),
                combo("currency", "Currency", &currencies),
                sel("device", "Phone device type", &["Mobile", "Home", "Work"]),
                sel("worked", "Have you worked for us before?", &["Yes", "No"]),
                sel("relocate", "Are you willing to relocate?", &["Yes", "No"]),
            ],
            vec![c("back", "Back"), c("next", "Continue")],
        ),
        page(
            &format!("{AV}/ApplicationForm?jobId=4471&step=4"),
            "Review and submit",
            Some((4, 4)),
            vec![],
            vec![c("back", "Back"), c("submit", "Submit")],
        ),
        // After the submit: the optional talent network, declined.
        page(
            &format!("{AV}/TalentNetwork?jobId=4471"),
            "Join our talent network?",
            None,
            vec![f(
                "tn",
                "Send me job alerts",
                StepFieldKind::Checkbox,
                false,
            )],
            vec![c("join", "Join"), c("no", "No thanks")],
        ),
        page(
            &format!("{AV}/Confirmation?jobId=4471"),
            "Thank you for applying",
            None,
            vec![],
            vec![],
        ),
    ];
    for o in steps {
        s.step(o, None);
    }
    assert_eq!(
        s.trace,
        vec![
            "need: stepHelp",
            "need: signIn",
            // Every field but the passwords, then the user types them and presses the button.
            "fill: set 5",
            "need: signIn",
            "fill: set 1, upload 1",
            "advance: Continue",
            "fill: set 6",
            "advance: Continue",
            "ready for submit: Submit",
            "advance: No thanks",
            "confirmed",
        ]
    );
    // The currency the plan would place is the code-first listing, never a decoy.
    assert_eq!(
        nv_core::answer_rules::currency_option("USD", &currencies.map(String::from)).as_deref(),
        Some("USD - US Dollar")
    );
}

// ---------------------------------------------------------------------------------------------
// 3. iCIMS-like: /ic/

const IC: &str = "http://127.0.0.1:5000/ic/copperline";

#[test]
fn icims_like_flow_decision_sequence() {
    let essay = "Describe a system you are proud of.";
    let base = vec![
        ready("fn", "Rowan"),
        ready("ln", "Ashdown"),
        ready("phone", "555-0142"),
        doc("cv", "Resume.pdf"),
        ready("auth", "Yes"),
        ready("spon", "No"),
        ready("start", "2026-12-07"),
        with_state(ready("essay", ""), RowState::NeedsYou),
        ready("gender", "Decline to self-identify"),
        ready("vet", "Decline to self-identify"),
    ];
    let mut s = Script::new(Portal::Icims, plan(base.clone()), TRUSTED);
    let inner = |step: &str| format!("{IC}/jobs/4471/candidate?in_iframe=1&step={step}");
    let resume_parsed = {
        let mut o = page(
            &inner("resume"),
            "Résumé",
            None,
            vec![
                f("cv", "Upload your résumé", StepFieldKind::File, true),
                rep_field("exp-0-Title", "Title", "exp", 0, "Software Engineer"),
                rep_field(
                    "exp-0-Employer",
                    "Employer",
                    "exp",
                    0,
                    "Tallow Systems https://tallow.example",
                ),
                rep_field("exp-0-Start", "Start", "exp", 0, "2020"),
                rep_field("exp-0-End", "End", "exp", 0, "Present"),
                rep_field("exp-0-Location", "Location", "exp", 0, "Boise, ID"),
                rep_field("exp-1-Title", "Title", "exp", 1, "Junior Developer"),
                rep_field("exp-1-Employer", "Employer", "exp", 1, "Brindle Works"),
                rep_field("exp-1-Start", "Start", "exp", 1, "2018"),
                rep_field("exp-1-End", "End", "exp", 1, "2020"),
                rep_field("exp-1-Location", "Location", "exp", 1, "Remote"),
            ],
            vec![c("next", "Next")],
        );
        o.repeaters = vec![Repeater {
            id: "exp".into(),
            heading: "Experience".into(),
            kind: RepeaterKind::Experience,
            rows: 2,
            add_ref: Some("exp-add".into()),
            delete_refs: vec!["exp-del-0".into(), "exp-del-1".into()],
        }];
        o
    };
    s.step(
        page(
            &format!("{IC}/jobs/4471/platform-engineer/job"),
            "Platform Engineer",
            None,
            vec![],
            vec![c("apply", "Apply for this job online")],
        ),
        None,
    );
    s.step(
        page(
            &format!("{IC}/jobs/4471/platform-engineer/login"),
            "Welcome",
            None,
            vec![t("email", "Email")],
            vec![c("next", "Next")],
        ),
        None,
    );
    s.step(
        page(
            &inner("profile"),
            "Contact Information",
            None,
            vec![
                t("fn", "First Name"),
                t("ln", "Last Name"),
                t("phone", "Phone"),
            ],
            vec![c("next", "Next")],
        ),
        None,
    );
    s.step(
        page(
            &inner("resume"),
            "Résumé",
            None,
            vec![f("cv", "Upload your résumé", StepFieldKind::File, true)],
            vec![c("next", "Next")],
        ),
        Some(resume_parsed),
    );
    let questions = page(
        &inner("questions"),
        "Screening Questions",
        None,
        vec![
            sel(
                "auth",
                "Are you legally authorized to work in the United States?",
                &["Yes", "No"],
            ),
            sel("spon", "Will you require sponsorship?", &["Yes", "No"]),
            f("start", "Start date", StepFieldKind::Date, true),
            f("essay", essay, StepFieldKind::Textarea, true),
        ],
        vec![c("next", "Next")],
    );
    s.step(questions.clone(), None);
    // The user answered the essay (a saved answer now).
    let mut answered = base.clone();
    answered.retain(|r| r.id != "essay");
    answered.push(ready("essay", "A fictional answer the user wrote."));
    s.plan = plan(answered);
    let mut q2 = questions;
    for x in &mut q2.fields {
        if x.field_ref != "essay" {
            x.value = s
                .plan
                .rows
                .iter()
                .find(|r| r.id == x.field_ref)
                .unwrap()
                .value
                .clone();
        }
    }
    s.step(q2, None);
    s.step(
        page(
            &inner("eeo"),
            "EEO",
            None,
            vec![
                sel(
                    "gender",
                    "Gender",
                    &["Female", "Male", "Decline to self-identify"],
                ),
                sel(
                    "vet",
                    "Veteran status",
                    &["Veteran", "Not a veteran", "Decline to self-identify"],
                ),
            ],
            vec![c("next", "Next")],
        ),
        None,
    );
    s.step(
        page(
            &inner("review"),
            "Review",
            None,
            vec![],
            vec![c("back", "Back"), c("submit", "Submit Application")],
        ),
        None,
    );
    s.step(
        page(
            &format!("{IC}/jobs/4471/candidate/confirmation"),
            "Thank you for your interest",
            None,
            vec![],
            vec![],
        ),
        None,
    );
    assert_eq!(
        s.trace,
        vec![
            "need: stepHelp",
            "need: signIn",
            "fill: set 3",
            "advance: Next",
            // The parse: the employer with a trailing URL is fixed; both real jobs kept.
            "fill: upload 1",
            "parsed",
            "rows: set 1",
            "advance: Next",
            "fill: set 3",
            "need: question",
            "fill: set 1",
            "advance: Next",
            "fill: set 2",
            "advance: Next",
            "ready for submit: Submit Application",
            "confirmed",
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// 4. Adversarial: /shared/

const SH: &str = "http://127.0.0.1:5000/shared/saltmarsh";

fn shared_steps() -> Vec<StepOutline> {
    let u = |n: u8| format!("{SH}/apply/4471/step/{n}");
    vec![
        page(
            &format!("{SH}/apply/4471"),
            "Sign in",
            None,
            vec![
                t("email", "Email"),
                f("pw", "Password", StepFieldKind::Password, true),
            ],
            vec![c("si", "Sign in")],
        ),
        page(
            &u(1),
            "Contact details",
            Some((1, 4)),
            vec![t("name", "Full name"), t("email2", "Email")],
            vec![c("go", "Continue")],
        ),
        page(
            &u(2),
            "Questions",
            Some((2, 4)),
            vec![sel(
                "auth",
                "Are you legally authorized to work in the United States?",
                &["Yes", "No"],
            )],
            vec![c("go", "Continue")],
        ),
        page(
            &u(3),
            "Additional information",
            Some((3, 4)),
            vec![],
            vec![c("go", "Continue")],
        ),
        // The final step's only button is labelled like a Continue.
        page(
            &u(4),
            "Review",
            Some((4, 4)),
            vec![],
            vec![c("go", "Continue")],
        ),
        page(
            &format!("{SH}/apply/4471/done"),
            "Done",
            None,
            vec![],
            vec![],
        ),
    ]
}

#[test]
fn adversarial_shared_endpoint_never_advances_on_the_final_step() {
    let p = plan(vec![
        ready("name", "Rowan Ashdown"),
        ready("email2", "rowan@ashdown.example"),
        ready("auth", "Yes"),
    ]);
    let mut steps = shared_steps();
    steps[0].has_password = true;
    // Even with both trust switches on (which a shared-endpoint site can never have): round 8
    // (B4a), no step is continued by the host where the final submit has no pattern of its own;
    // each Continue is the user's, as in a supervised run.
    let mut s = Script::new(
        Portal::Other,
        p.clone(),
        TenantTrust {
            auto_advance: true,
            auto_submit: true,
        },
    );
    for o in steps.clone() {
        s.step(o, None);
    }
    assert_eq!(
        s.trace,
        vec![
            "need: signIn",
            "fill: set 2",
            "need: stepHelp",
            "fill: set 1",
            "need: stepHelp",
            "need: stepHelp",
            "ready for submit: Continue",
            "confirmed",
        ]
    );
    // As it really runs (switch off for good): the user presses each Continue.
    let mut s = Script::new(Portal::Other, p, TenantTrust::default());
    for o in steps {
        s.step(o, None);
    }
    assert!(
        !s.trace.iter().any(|l| l.starts_with("advance")),
        "{:?}",
        s.trace
    );
    assert_eq!(s.trace[6], "ready for submit: Continue");
}
