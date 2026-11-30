//! Round 4 (`nostavio-port-fixes.md` D13): a stored `PermitAnswer::NotApplicable` picks the
//! form's own `Not applicable` / `N/A` option (an exact match after normalising, never by
//! similarity) and is asked when the field offers none. All people and employers are fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::answers::{build_fill_plan_on, is_not_applicable_option};
use nv_core::*;

fn workspace() -> WorkspaceView {
    WorkspaceView {
        identity: Identity {
            name: "Rowan Ashdown".into(),
            email: "rowan@ashdown.example".into(),
            location: "Boise, ID".into(),
            ..Identity::default()
        },
        profile: ApplicationProfile {
            work_authorization: "Yes".into(),
            residence_permit: vec![CountryFact {
                country: "United States".into(),
                answer: PermitAnswer::NotApplicable,
            }],
            ..ApplicationProfile::default()
        },
        ..WorkspaceView::default()
    }
}

fn q(id: &str, label: &str, options: &[&str]) -> FormQuestion {
    FormQuestion {
        id: id.into(),
        label: label.into(),
        required: true,
        kind: if options.is_empty() {
            FormQuestionType::Text
        } else {
            FormQuestionType::Select
        },
        options: options.iter().map(|s| s.to_string()).collect(),
    }
}

fn plan_for(ws: &WorkspaceView, form: Vec<FormQuestion>) -> FillPlan {
    let t = Target {
        id: "t".into(),
        company: "Copperline".into(),
        location: "Boise, ID".into(),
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

#[test]
fn not_applicable_picks_the_forms_own_not_applicable_option() {
    let ws = workspace();
    let p = plan_for(
        &ws,
        vec![
            q(
                "rp",
                "Do you hold a residence permit?",
                &["Yes", "No", "Not Applicable"],
            ),
            q("rp2", "Residence permit", &["Yes", "No", "N/A"]),
        ],
    );
    assert_eq!(row(&p, "rp").value, "Not Applicable");
    assert_eq!(row(&p, "rp").state, RowState::Ready);
    assert_eq!(row(&p, "rp").source, RowSource::Profile);
    assert_eq!(row(&p, "rp2").value, "N/A");
    assert_eq!(row(&p, "rp2").state, RowState::Ready);
}

#[test]
fn not_applicable_is_asked_when_the_field_offers_no_such_option() {
    let ws = workspace();
    let p = plan_for(
        &ws,
        vec![
            q("rp", "Do you hold a residence permit?", &["Yes", "No"]),
            // Close is not exact: never chosen by similarity.
            q(
                "rp-near",
                "Residence permit",
                &["Yes", "No", "Not applicable to my situation"],
            ),
            q("rp-text", "Residence permit status", &[]),
        ],
    );
    for id in ["rp", "rp-near", "rp-text"] {
        assert_eq!(row(&p, id).state, RowState::NeedsYou, "{id}");
        assert_eq!(row(&p, id).value, "", "{id}");
    }
    assert!(
        row(&p, "rp")
            .note
            .as_deref()
            .is_some_and(|n| n.contains("Not applicable")),
        "{:?}",
        row(&p, "rp").note
    );
}

#[test]
fn the_not_applicable_match_is_exact() {
    for yes in [
        "Not applicable",
        "NOT APPLICABLE",
        "not-applicable",
        "N/A",
        "n/a",
        "N.A.",
        "NA",
    ] {
        assert!(is_not_applicable_option(yes), "{yes}");
    }
    for no in [
        "No",
        "None",
        "Not applicable to me",
        "Does not apply",
        "Nope",
        "",
        "N",
    ] {
        assert!(!is_not_applicable_option(no), "{no}");
    }
}
