//! `coverage::question_coverage`: labels and states only, never values. Fictional data.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::coverage::question_coverage;
use nv_core::*;

fn workspace() -> WorkspaceView {
    WorkspaceView {
        identity: Identity {
            name: "Rowan Ashdown".into(),
            email: "rowan@ashdown.example".into(),
            phone: "555-0142".into(),
            location: "Boise, ID".into(),
            ..Identity::default()
        },
        profile: ApplicationProfile {
            work_authorization: "Yes".into(),
            sponsorship_now: "No".into(),
            gender: "Decline to self-identify".into(),
            ..ApplicationProfile::default()
        },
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

#[test]
fn every_question_gets_a_state_and_no_value() {
    let ws = workspace();
    let t = Target {
        company: "Copperline".into(),
        location: "Boise, ID".into(),
        form_questions: vec![
            q("resume", "Resume/CV", true, FormQuestionType::File),
            q("cover", "Cover Letter", false, FormQuestionType::File),
            q("email", "Email", true, FormQuestionType::Text),
            q(
                "auth",
                "Are you legally authorized to work in the United States?",
                true,
                FormQuestionType::Text,
            ),
            q(
                "why",
                "Why do you want to work here?",
                true,
                FormQuestionType::Longtext,
            ),
            q("pref", "Anything else?", false, FormQuestionType::Longtext),
            q(
                "terms",
                "I agree to the privacy policy",
                true,
                FormQuestionType::Boolean,
            ),
            q(
                "tn",
                "Join our talent network",
                false,
                FormQuestionType::Boolean,
            ),
            q("gender", "Gender", false, FormQuestionType::Select),
        ],
        ..Target::default()
    };
    let cov = question_coverage(&ws, &t, AnswerMode::SemiManual);
    let states: Vec<(&str, CoverageState, Option<RowSource>)> = cov
        .iter()
        .map(|c| (c.label.as_str(), c.state, c.source))
        .collect();
    assert_eq!(
        states,
        vec![
            ("Resume/CV", CoverageState::Covered, Some(RowSource::Draft)),
            ("Cover Letter", CoverageState::Optional, None),
            ("Email", CoverageState::Covered, Some(RowSource::Identity)),
            (
                "Are you legally authorized to work in the United States?",
                CoverageState::Covered,
                Some(RowSource::Profile)
            ),
            (
                "Why do you want to work here?",
                CoverageState::NeedsYou,
                None
            ),
            ("Anything else?", CoverageState::Optional, None),
            (
                "I agree to the privacy policy",
                CoverageState::Consent,
                None
            ),
            ("Join our talent network", CoverageState::Optional, None),
            ("Gender", CoverageState::Covered, Some(RowSource::Profile)),
        ]
    );
    // Automatic mode still shows the required box as a consent.
    let auto = question_coverage(&ws, &t, AnswerMode::Automatic);
    assert_eq!(auto[6].state, CoverageState::Consent);
    // Never a value: no recorded fact appears anywhere in the output.
    let json = serde_json::to_string(&cov).unwrap();
    for secret in [
        "rowan@ashdown.example",
        "555-0142",
        "Decline to self-identify",
        "Boise",
    ] {
        assert!(!json.contains(secret), "{secret} leaked: {json}");
    }
}

#[test]
fn standard_fields_when_the_board_does_not_expose_its_form() {
    let ws = workspace();
    let t = Target {
        company: "Copperline".into(),
        location: "Boise, ID".into(),
        questions: vec!["Tell us about a system you scaled.".into()],
        ..Target::default()
    };
    let cov = question_coverage(&ws, &t, AnswerMode::SemiManual);
    assert!(cov.len() > 15);
    assert!(
        cov.iter()
            .any(|c| c.label == "Full name" && c.state == CoverageState::Covered)
    );
    let essay = cov.iter().find(|c| c.label.starts_with("Tell us")).unwrap();
    assert_eq!(essay.state, CoverageState::NeedsYou);
    assert_eq!(essay.kind, FormQuestionType::Longtext);
    // The synthetic rows of the fill plan are not questions.
    assert!(!cov.iter().any(|c| c.label == "Employment history"));
    // Empty inputs never panic.
    let _ = question_coverage(
        &WorkspaceView::default(),
        &Target::default(),
        AnswerMode::Automatic,
    );
}
