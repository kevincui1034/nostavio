//! Which of a posting's application questions the user's facts cover (round 3, §4.3), for the
//! job detail's `FORM` sheet. Labels and states only, never values.
//!
//! Owner: C (fill engine).

use crate::answers::{LEFT_UNTICKED, RowState, build_fill_plan, standard_questions};
use crate::types::{
    AnswerMode, CoverageState, FillSection, FormQuestion, FormQuestionType, QuestionCoverage,
    RowSource, Target, WorkspaceView,
};

/// One row per form question (`target.form_questions`; the standard fields and the posting's
/// essay prompts when the board does not expose them), in form order: `Covered` with its
/// source, `NeedsYou`, `Consent` (a required box only the user agrees to, in either mode) or
/// `Optional` (optional and not on file, or an opt-in that stays unticked). Built from the
/// same plan the fill uses, so the sheet and the fill never disagree. Never carries a value.
pub fn question_coverage(
    ws: &WorkspaceView,
    target: &Target,
    mode: AnswerMode,
) -> Vec<QuestionCoverage> {
    let questions: Vec<FormQuestion> = if target.form_questions.is_empty() {
        let mut qs = standard_questions();
        qs.extend(
            target
                .questions
                .iter()
                .filter(|q| !q.trim().is_empty())
                .enumerate()
                .map(|(i, q)| FormQuestion {
                    id: format!("essay-{i}"),
                    label: q.clone(),
                    required: true,
                    kind: FormQuestionType::Longtext,
                    options: Vec::new(),
                }),
        );
        qs
    } else {
        target.form_questions.clone()
    };
    // The résumé row is covered whenever a version will be attached; coverage is about facts,
    // so it is planned as if one were approved.
    let plan = build_fill_plan(ws, target, None, mode);
    questions
        .iter()
        .map(|q| {
            let row = plan.rows.iter().find(|r| r.id == q.id);
            let (state, source) = match row {
                None => (CoverageState::NeedsYou, None),
                Some(r) if r.section == FillSection::Consents => {
                    if r.value == LEFT_UNTICKED {
                        (CoverageState::Optional, None)
                    } else {
                        (CoverageState::Consent, None)
                    }
                }
                Some(r) if r.section == FillSection::Documents => {
                    let resume = r.id == "resume" || r.label.to_lowercase().contains("resum");
                    match r.state {
                        RowState::Ready | RowState::Review => {
                            (CoverageState::Covered, Some(RowSource::Draft))
                        }
                        _ if resume => (CoverageState::Covered, Some(RowSource::Draft)),
                        _ if q.required => (CoverageState::NeedsYou, None),
                        _ => (CoverageState::Optional, None),
                    }
                }
                Some(r) => match r.state {
                    RowState::Ready | RowState::Review => (CoverageState::Covered, Some(r.source)),
                    RowState::NeedsYou => (CoverageState::NeedsYou, None),
                    RowState::Blank => (CoverageState::Optional, None),
                    RowState::Consent => (CoverageState::Consent, None),
                },
            };
            QuestionCoverage {
                label: q.label.clone(),
                required: q.required,
                kind: q.kind,
                state,
                source,
            }
        })
        .collect()
}
