//! Accepted `OptionName` portal notes as option synonyms (§5.5): "X sits under Y" for one
//! company site maps a standing answer to the site's own option text. Never a value that is not
//! on the page, never another site's note. All people, employers and answers are fictional.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use nv_core::answers::{OptionSynonym, build_fill_plan_on, build_fill_plan_with, option_synonyms};
use nv_core::*;

const HEARD: &str = "How did you hear about us?";

fn workspace(order: &[&str]) -> WorkspaceView {
    WorkspaceView {
        identity: Identity {
            name: "Rowan Ashdown".into(),
            email: "rowan@ashdown.example".into(),
            location: "Boise, ID".into(),
            ..Identity::default()
        },
        profile: ApplicationProfile {
            hear_about: "Company website".into(),
            hear_about_order: order.iter().map(|s| s.to_string()).collect(),
            ..ApplicationProfile::default()
        },
        ..WorkspaceView::default()
    }
}

fn target(label: &str, options: &[&str]) -> Target {
    Target {
        company: "Tallowind".into(),
        role: "Platform Engineer".into(),
        location: "Boise, ID".into(),
        form_questions: vec![FormQuestion {
            id: "heard".into(),
            label: label.into(),
            required: true,
            kind: FormQuestionType::Select,
            options: options.iter().map(|s| s.to_string()).collect(),
        }],
        ..Target::default()
    }
}

fn syn(field: &str, from: &str, to: &str) -> OptionSynonym {
    OptionSynonym {
        field: field.into(),
        from: from.into(),
        to: to.into(),
    }
}

fn plan(ws: &WorkspaceView, t: &Target, synonyms: &[OptionSynonym]) -> FillRow {
    build_fill_plan_with(ws, t, None, AnswerMode::SemiManual, None, synonyms)
        .rows
        .into_iter()
        .find(|r| r.id == "heard")
        .unwrap()
}

const SITE: [&str; 3] = ["Online", "Referral", "Career fair"];

#[test]
fn a_note_states_its_pair_in_a_few_fixed_phrasings() {
    let cases = [
        (
            "Company website sits under Online; open Online first.",
            Some(("Company website", "Online")),
        ),
        (
            "The mobile option is called Cell on this site.",
            Some(("mobile", "Cell")),
        ),
        (
            "\"Job board\" is listed as \"Internet job posting\".",
            Some(("Job board", "Internet job posting")),
        ),
        (
            "Referral appears as Employee referral",
            Some(("Referral", "Employee referral")),
        ),
        // Other wording, or the same thing on both sides: no pair.
        ("Open Online first, then pick the source.", None),
        ("The list loads slowly; wait for it.", None),
        ("Online is called online.", None),
        (" sits under Online", None),
    ];
    for (text, want) in cases {
        let got = OptionSynonym::from_note(HEARD, text);
        assert_eq!(
            got.as_ref().map(|s| (s.from.as_str(), s.to.as_str())),
            want,
            "{text}"
        );
        if let Some(s) = got {
            assert_eq!(s.field, HEARD);
        }
    }
    // A note about no field maps nothing.
    assert_eq!(
        OptionSynonym::from_note("  ", "Company website sits under Online"),
        None
    );
}

#[test]
fn a_standing_answer_takes_the_sites_name_for_it() {
    // The plain standing answer (no order set).
    let ws = workspace(&[]);
    let t = target(HEARD, &SITE);
    let without = plan(&ws, &t, &[]);
    assert_eq!(without.state, RowState::NeedsYou, "{without:?}");
    assert_eq!(without.value, "");
    let s = [syn(
        "How Did You Hear About Us?",
        "Company website",
        "online",
    )];
    let with = plan(&ws, &t, &s);
    assert_eq!(with.state, RowState::Ready);
    // The page's own spelling, never the note's.
    assert_eq!(with.value, "Online");
    assert!(with.note.is_some());
    // `build_fill_plan_on` is the same plan with no synonyms.
    let on = build_fill_plan_on(&ws, &t, None, AnswerMode::SemiManual, None);
    assert_eq!(on.rows.iter().find(|r| r.id == "heard"), Some(&without));
}

#[test]
fn an_ordered_preference_is_matched_before_the_next_one() {
    // The user prefers the company website, then a referral. The site files the website under
    // Online: Online, not Referral.
    let ws = workspace(&["Company website", "Referral"]);
    let t = target(HEARD, &SITE);
    assert_eq!(plan(&ws, &t, &[]).value, "Referral");
    let s = [syn(HEARD, "Company website", "Online")];
    let row = plan(&ws, &t, &s);
    assert_eq!((row.state, row.value.as_str()), (RowState::Ready, "Online"));
}

#[test]
fn a_synonym_never_invents_a_value() {
    let ws = workspace(&[]);
    let t = target(HEARD, &SITE);
    // Its option is not on this page.
    let row = plan(&ws, &t, &[syn(HEARD, "Company website", "Website")]);
    assert_eq!((row.state, row.value.as_str()), (RowState::NeedsYou, ""));
    // Another field's note.
    let row = plan(
        &ws,
        &t,
        &[syn("Phone device type", "Company website", "Online")],
    );
    assert_eq!((row.state, row.value.as_str()), (RowState::NeedsYou, ""));
    // A note for another answer.
    let row = plan(&ws, &t, &[syn(HEARD, "Job board", "Online")]);
    assert_eq!((row.state, row.value.as_str()), (RowState::NeedsYou, ""));
    // Two notes that disagree: neither.
    let row = plan(
        &ws,
        &t,
        &[
            syn(HEARD, "Company website", "Online"),
            syn(HEARD, "Company website", "Referral"),
        ],
    );
    assert_eq!((row.state, row.value.as_str()), (RowState::NeedsYou, ""));
    // The page names the answer itself: the page's option wins, the note is not used.
    let t = target(HEARD, &["Online", "Company Website", "Referral"]);
    let row = plan(&ws, &t, &[syn(HEARD, "Company website", "Online")]);
    assert_eq!(row.value, "Company Website");
}

fn note(tenant: &str, kind: PortalNoteKind, state: PortalNoteState, text: &str) -> PortalNote {
    PortalNote {
        id: format!("note-{tenant}-{text}"),
        portal: Portal::Workday,
        tenant: tenant.into(),
        kind,
        state,
        source: PortalNoteSource::Agent,
        field: HEARD.into(),
        text: text.into(),
        ..PortalNote::default()
    }
}

#[test]
fn only_the_sites_own_accepted_option_notes_count() {
    use PortalNoteKind::{OptionName, Widget};
    use PortalNoteState::{Accepted, Proposed, Rejected};
    let notes = vec![
        note(
            "tallowind.wd5",
            OptionName,
            Accepted,
            "Company website sits under Online.",
        ),
        note(
            "tallowind.wd5",
            OptionName,
            Proposed,
            "Job board sits under Online.",
        ),
        note(
            "tallowind.wd5",
            OptionName,
            Rejected,
            "Referral sits under Online.",
        ),
        note(
            "tallowind.wd5",
            Widget,
            Accepted,
            "Career fair sits under Online.",
        ),
        note(
            "cindervale.wd1",
            OptionName,
            Accepted,
            "Job board is called Career fair.",
        ),
        // Portal-wide: no company site, so never one site's option name.
        note("", OptionName, Accepted, "Referral is called Career fair."),
        note("tallowind.wd5", OptionName, Accepted, "Pick Online first."),
    ];
    let s = option_synonyms(&notes, Portal::Workday, "tallowind.wd5");
    assert_eq!(s, vec![syn(HEARD, "Company website", "Online")]);
    assert_eq!(
        option_synonyms(&notes, Portal::Lever, "tallowind.wd5"),
        vec![]
    );
    assert_eq!(option_synonyms(&notes, Portal::Workday, ""), vec![]);

    // Another site's note never reaches this site's plan.
    let ws = workspace(&[]);
    let t = target(HEARD, &SITE);
    let other = option_synonyms(&notes, Portal::Workday, "cindervale.wd1");
    let mut ws_board = ws.clone();
    ws_board.profile.hear_about = "Job board".into();
    assert_eq!(plan(&ws_board, &t, &s).value, "");
    assert_eq!(plan(&ws_board, &t, &other).value, "Career fair");
    assert_eq!(plan(&ws, &t, &s).value, "Online");
}
