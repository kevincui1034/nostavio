//! `read_form`, `fill_known`, `set_field` and `upload` against the local fixtures (headless).
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::*;
use nv_browser::{Browser, FieldKind, FillValue, FormField, FormOutline};
use nv_core::Portal;

fn field<'a>(o: &'a FormOutline, name: &str) -> &'a FormField {
    o.fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field `{name}` in\n{}", o.to_text()))
}

fn by_label<'a>(o: &'a FormOutline, label: &str) -> &'a FormField {
    o.fields
        .iter()
        .find(|f| f.label == label)
        .unwrap_or_else(|| panic!("no field labelled `{label}` in\n{}", o.to_text()))
}

fn fv(name: &str, value: &str) -> FillValue {
    FillValue {
        name: name.into(),
        value: value.into(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_greenhouse_classic() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-gh", &server.form("greenhouse-classic.html"))
        .await
        .unwrap();
    let o = b.read_form(&tab).await.unwrap();
    eprintln!("{}", o.to_text());
    assert!(o.title.contains("Fernway Labs"));

    let first = field(&o, "job_application[first_name]");
    assert_eq!(
        (first.label.as_str(), first.kind, first.required),
        ("First Name", FieldKind::Text, true)
    );
    assert!(!field(&o, "job_application[phone]").required);
    let resume = field(&o, "job_application[resume]");
    assert_eq!(
        (resume.label.as_str(), resume.kind, resume.required),
        ("Resume/CV", FieldKind::File, true)
    );
    let auth = field(&o, "job_application[answers_attributes][1][boolean_value]");
    assert_eq!(auth.kind, FieldKind::Select);
    assert_eq!(auth.options, vec!["Yes", "No"]);
    assert!(auth.required);
    assert!(auth.label.starts_with("Are you legally authorized"));
    assert_eq!(
        field(&o, "job_application[answers_attributes][2][text_value]").kind,
        FieldKind::Textarea
    );
    // Hidden inputs (question ids, tokens) are not fields.
    assert!(
        !o.fields
            .iter()
            .any(|f| f.name.contains("question_id") || f.name == "authenticity_token")
    );
    // The submit button is listed so it can be clicked by ref.
    assert!(
        o.fields
            .iter()
            .any(|f| f.kind == FieldKind::Other && f.label == "Submit Application")
    );

    // Refs are stable across reads and reloads of an unchanged page.
    let again = b.read_form(&tab).await.unwrap();
    assert_eq!(o, again);
    b.reload(&tab).await.unwrap();
    let after = b.read_form(&tab).await.unwrap();
    let refs = |o: &FormOutline| {
        o.fields
            .iter()
            .map(|f| f.field_ref.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(refs(&o), refs(&after));
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_greenhouse_react() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-ghr", &server.form("greenhouse-react.html"))
        .await
        .unwrap();
    let o = b.read_form(&tab).await.unwrap();
    eprintln!("{}", o.to_text());
    assert_eq!(field(&o, "first_name").label, "First Name");
    assert!(field(&o, "first_name").required);
    let resume = field(&o, "resume");
    assert_eq!(
        (resume.label.as_str(), resume.kind, resume.required),
        ("Resume/CV", FieldKind::File, true)
    );
    let used = field(&o, "question_5003[]");
    assert_eq!(used.kind, FieldKind::Checkbox);
    assert_eq!(used.label, "Which of these have you used in production?");
    assert_eq!(used.options, vec!["Rust", "Go", "TypeScript"]);
    let visa = field(&o, "question_5002");
    assert_eq!(visa.options, vec!["Yes", "No"]);
    assert!(visa.required);
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_lever() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-lever", &server.form("lever.html"))
        .await
        .unwrap();
    let o = b.read_form(&tab).await.unwrap();
    eprintln!("{}", o.to_text());
    assert_eq!(field(&o, "name").label, "Full name");
    assert!(field(&o, "name").required);
    assert_eq!(field(&o, "urls[LinkedIn]").label, "LinkedIn URL");
    assert_eq!(field(&o, "resume").kind, FieldKind::File);
    let oncall = field(&o, "cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field1]");
    assert_eq!(oncall.kind, FieldKind::Radio);
    assert_eq!(oncall.options, vec!["Yes", "No"]);
    assert!(oncall.required);
    assert_eq!(
        oncall.label,
        "Are you open to working on call one week in six?"
    );
    assert_eq!(field(&o, "comments").kind, FieldKind::Textarea);
    assert_eq!(field(&o, "consent[store]").kind, FieldKind::Checkbox);
    assert_eq!(field(&o, "eeo[gender]").options.len(), 4);
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_generic_widgets() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-gen", &server.form("generic.html"))
        .await
        .unwrap();
    let o = b.read_form(&tab).await.unwrap();
    eprintln!("{}", o.to_text());
    // Label sources: placeholder, aria-label, aria-labelledby, nearby text.
    assert_eq!(field(&o, "full_name").label, "Full name");
    assert_eq!(field(&o, "contact_email").label, "Email address");
    assert_eq!(field(&o, "mobile").label, "Mobile number");
    assert_eq!(field(&o, "preferred_name").label, "Preferred name");
    // Custom select, with its options and required mark.
    let team = field(&o, "team");
    assert_eq!(team.kind, FieldKind::Select);
    assert_eq!(team.label, "Team you are applying to");
    assert!(team.required);
    assert_eq!(
        team.options,
        vec!["Infrastructure", "Data Platform", "Applications"]
    );
    assert_eq!(team.value, "");
    // Radio group merged into one field.
    let mode = field(&o, "work_mode");
    assert_eq!(
        (mode.kind, mode.label.as_str()),
        (FieldKind::Radio, "Preferred work mode")
    );
    assert_eq!(mode.options, vec!["Remote", "Hybrid", "In the office"]);
    assert_eq!(o.fields.iter().filter(|f| f.name == "work_mode").count(), 1);
    assert_eq!(
        field(&o, "motivation").label,
        "In 150 words or fewer, why this role?"
    );
    // Visually hidden consent checkbox and an ARIA checkbox.
    assert_eq!(field(&o, "privacy_consent").kind, FieldKind::Checkbox);
    assert!(
        field(&o, "privacy_consent")
            .label
            .starts_with("I agree that Ostrander")
    );
    assert_eq!(
        by_label(&o, "Send me alerts for similar roles").kind,
        FieldKind::Checkbox
    );
    // Shadow root and same-origin iframe.
    assert_eq!(field(&o, "city_shadow").label, "City you live in");
    assert_eq!(
        field(&o, "expected_salary").label,
        "Expected salary (EUR, yearly)"
    );
    assert_eq!(
        field(&o, "notice_period").options,
        vec!["None", "One month", "Three months"]
    );
    // Excluded: template row, honeypot, display:none, <template>, hidden inputs.
    for name in [
        "ref_name[]",
        "ref_email[]",
        "website",
        "legacy_id",
        "never_rendered",
        "city",
        "alerts",
    ] {
        assert!(
            !o.fields.iter().any(|f| f.name == name),
            "`{name}` should not be listed"
        );
    }
    // Adding a reference row shows a real row, which is then listed.
    let add = by_label(&o, "Add a reference").field_ref.clone();
    b.click(&tab, &add).await.unwrap();
    let o2 = b.read_form(&tab).await.unwrap();
    assert_eq!(
        o2.fields.iter().filter(|f| f.name == "ref_name[]").count(),
        1
    );
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fills_greenhouse_classic_and_uploads() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let files = tempfile::tempdir().unwrap();
    let pdf = sample_pdf(files.path());
    let tab = b
        .open("app-gh", &server.form("greenhouse-classic.html"))
        .await
        .unwrap();
    let report = b
        .fill_known(
            &tab,
            Portal::Greenhouse,
            vec![
                fv("first_name", "Juno"),
                fv("last_name", "Marsh"),
                fv("email", "juno.marsh@example.com"),
                fv("phone", "+1 555 0100"),
                fv(
                    "question_4001",
                    "https://www.linkedin.com/in/juno-marsh-example",
                ),
                fv("question_4002", "Yes"),
                fv(
                    "question_4003",
                    "I like small teams.\nAnd tidy infrastructure.",
                ),
                fv("question_9999", "nobody asked"),
            ],
        )
        .await
        .unwrap();
    eprintln!("{report:?}");
    assert_eq!(report.missing, vec!["question_9999"]);
    assert!(report.mismatched.is_empty(), "{report:?}");
    assert_eq!(report.verified.len(), 7);
    // The résumé, through the upload entry point only.
    attach(&b, &tab, "job_application[resume]", &pdf, files.path()).await;
    let o = b.read_form(&tab).await.unwrap();
    assert_eq!(field(&o, "job_application[first_name]").value, "Juno");
    assert_eq!(
        field(&o, "job_application[resume]").value,
        "juno-marsh-resume.pdf"
    );
    assert_eq!(
        field(&o, "job_application[answers_attributes][1][boolean_value]").value,
        "Yes"
    );
    // The page shows the attached file's name.
    let shown = b
        .eval(
            &tab,
            "document.getElementById('resume_filename').textContent",
        )
        .await
        .unwrap();
    assert_eq!(shown, "juno-marsh-resume.pdf");
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fills_greenhouse_react_controlled_inputs() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let files = tempfile::tempdir().unwrap();
    let pdf = sample_pdf(files.path());
    let tab = b
        .open("app-ghr", &server.form("greenhouse-react.html"))
        .await
        .unwrap();

    // A plain `el.value = x` does not stick on a React-style input: the fixture is faithful.
    b.eval(&tab, "(() => { const e = document.getElementById('first_name'); e.value = 'Wrong'; e.dispatchEvent(new Event('input', {bubbles: true})); })()")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let o = b.read_form(&tab).await.unwrap();
    assert_eq!(
        field(&o, "first_name").value,
        "",
        "the fixture should revert a plain set"
    );

    let report = b
        .fill_known(
            &tab,
            Portal::Greenhouse,
            vec![
                fv("first_name", "Juno"),
                fv("last_name", "Marsh"),
                fv("email", "juno.marsh@example.com"),
                fv(
                    "question_5001",
                    "https://www.linkedin.com/in/juno-marsh-example",
                ),
                fv("question_5002", "No"),
                fv("question_5003", "Rust | TypeScript"),
                fv("question_5004", "A calmer on-call."),
            ],
        )
        .await
        .unwrap();
    eprintln!("{report:?}");
    assert!(
        report.missing.is_empty() && report.mismatched.is_empty(),
        "{report:?}"
    );
    assert_eq!(report.verified.len(), 7);
    attach(&b, &tab, "resume", &pdf, files.path()).await;
    // State (what the page would send) agrees with the DOM after several re-renders.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let o = b.read_form(&tab).await.unwrap();
    assert_eq!(field(&o, "first_name").value, "Juno");
    assert_eq!(field(&o, "question_5002").value, "No");
    assert_eq!(field(&o, "question_5003[]").value, "Rust | TypeScript");
    assert_eq!(field(&o, "resume").value, "juno-marsh-resume.pdf");
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fills_lever() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let files = tempfile::tempdir().unwrap();
    let pdf = sample_pdf(files.path());
    let tab = b
        .open("app-lever", &server.form("lever.html"))
        .await
        .unwrap();
    let report = b
        .fill_known(
            &tab,
            Portal::Lever,
            vec![
                fv("name", "Juno Marsh"),
                fv("email", "juno.marsh@example.com"),
                fv("phone", "+1 555 0100"),
                fv("org", "Brightwater Example Co"),
                fv(
                    "urls[LinkedIn]",
                    "https://www.linkedin.com/in/juno-marsh-example",
                ),
                fv(
                    "cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field0]",
                    "In four weeks",
                ),
                fv("cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field1]", "Yes"),
                fv("eeo[gender]", "Decline to self-identify"),
                fv("consent[store]", "true"),
                fv("comments", "Thank you for reading."),
            ],
        )
        .await
        .unwrap();
    eprintln!("{report:?}");
    assert!(
        report.missing.is_empty() && report.mismatched.is_empty(),
        "{report:?}"
    );
    assert_eq!(report.verified.len(), 10);
    attach(&b, &tab, "resume", &pdf, files.path()).await;
    let o = b.read_form(&tab).await.unwrap();
    assert_eq!(field(&o, "resume").value, "juno-marsh-resume.pdf");
    assert_eq!(
        field(&o, "cards[8d2c4b1a-77e0-4c59-b0a2-5f6e9a3d2b10][field1]").value,
        "Yes"
    );
    assert_eq!(field(&o, "consent[store]").value, "true");
    finish(b, guard).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fills_generic_widgets() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some((b, guard)) = browser().await else {
        return;
    };
    let server = Server::start().await;
    let tab = b
        .open("app-gen", &server.form("generic.html"))
        .await
        .unwrap();
    let report = b
        .fill_known(
            &tab,
            Portal::Other,
            vec![
                fv("full_name", "Juno Marsh"),
                fv("contact_email", "juno.marsh@example.com"),
                fv("team", "Data Platform"),
                fv("work_mode", "Hybrid"),
                fv("motivation", "Pipelines that people trust."),
                fv("privacy_consent", "yes"),
                fv("city_shadow", "Porto"),
                fv("expected_salary", "60000"),
                fv("notice_period", "One month"),
            ],
        )
        .await
        .unwrap();
    eprintln!("{report:?}");
    assert!(
        report.missing.is_empty() && report.mismatched.is_empty(),
        "{report:?}"
    );
    assert_eq!(report.verified.len(), 9);

    // set_field by ref: the ARIA checkbox, and a wrong option is refused.
    let o = b.read_form(&tab).await.unwrap();
    let alerts = by_label(&o, "Send me alerts for similar roles")
        .field_ref
        .clone();
    b.set_field(&tab, &alerts, "true").await.unwrap();
    let mode = field(&o, "work_mode").field_ref.clone();
    assert!(b.set_field(&tab, &mode, "On the moon").await.is_err());
    assert!(b.set_field(&tab, "f-not-a-ref", "x").await.is_err());
    let o = b.read_form(&tab).await.unwrap();
    assert_eq!(
        by_label(&o, "Send me alerts for similar roles").value,
        "true"
    );
    assert_eq!(field(&o, "team").value, "Data Platform");
    assert_eq!(field(&o, "work_mode").value, "Hybrid");
    let hidden_team = b
        .eval(&tab, "document.querySelector('input[name=team]').value")
        .await
        .unwrap();
    assert_eq!(hidden_team, "data");
    finish(b, guard).await;
}
