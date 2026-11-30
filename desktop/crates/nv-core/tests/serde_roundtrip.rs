//! Every main type survives JSON and keeps the camelCase wire form.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::demo::workspace;
use nv_core::*;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) -> String {
    let json = serde_json::to_string(v).unwrap();
    let back: T = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, v, "round trip changed the value: {json}");
    json
}

#[test]
fn workspace_view_and_bank() {
    let ws = workspace();
    let json = round_trip(&ws.view);
    assert!(json.contains("\"selfIntro\""));
    assert!(json.contains("\"Frameworks/Libraries\""));
    assert!(json.contains("{\"kind\":\"repo\",\"noteId\":\"tidewatch\"}"));
    assert!(json.contains("\"questionNorm\""));
    for skill in &ws.view.skills {
        round_trip(skill);
    }
    round_trip(&ws.view.bank);
    round_trip(&ws.view.library);
}

#[test]
fn applications_versions_postings() {
    let ws = workspace();
    for a in &ws.applications {
        let json = round_trip(a);
        assert!(
            json.contains("\"posting\":\""),
            "posting key is a string: {json}"
        );
    }
    let json = round_trip(&ws.applications);
    assert!(json.contains("\"needsYou\""));
    assert!(json.contains("\"readyToSubmit\""));
    assert!(json.contains("\"approveSubmit\""));
    for v in &ws.versions {
        round_trip(v);
    }
    for p in &ws.postings {
        round_trip(p);
    }
    for r in &ws.ranked {
        round_trip(r);
    }
    round_trip(&ws.devices);
    round_trip(&ws.grants);
    round_trip(&ws.repos);
    round_trip(&ws.usage);
}

#[test]
fn settings_defaults_and_partial_input() {
    let s = Settings::default();
    assert_eq!(s.reuse_slack, 1);
    assert_eq!(s.template, "jake");
    let json = round_trip(&s);
    assert!(json.contains("\"skillMatching\":\"mySkills\""));
    assert!(json.contains("\"submission\":\"reviewEach\""));
    assert!(json.contains("\"browserAgent\":\"nostavioTools\""));
    // Older stored settings with missing fields keep loading.
    let partial: Settings =
        serde_json::from_str(r#"{"skillMatching":"allPostingKeywords"}"#).unwrap();
    assert_eq!(partial.skill_matching, SkillMatching::AllPostingKeywords);
    assert_eq!(partial.pacing, Pacing::default());
    round_trip(&workspace().settings);
}

#[test]
fn posting_key_display_and_parse() {
    let k = PostingKey::new(Portal::Greenhouse, "acme", "12345");
    assert_eq!(k.to_string(), "greenhouse:acme:12345");
    assert_eq!("greenhouse:acme:12345".parse::<PostingKey>().unwrap(), k);
    assert_eq!(
        serde_json::to_string(&k).unwrap(),
        "\"greenhouse:acme:12345\""
    );
    let with_colon: PostingKey = "lever:halden:a:b".parse().unwrap();
    assert_eq!(with_colon.id, "a:b");
    assert!("greenhouse:acme".parse::<PostingKey>().is_err());
    assert!("myspace:acme:1".parse::<PostingKey>().is_err());
    assert!("greenhouse::1".parse::<PostingKey>().is_err());
}

#[test]
fn flow_enums_round_trip() {
    let ws = workspace();
    let need = ws.application("app-fernway").unwrap().needs[0].clone();
    let events = vec![
        AppEvent::Started,
        AppEvent::NeedRaised { need },
        AppEvent::NeedAnswered {
            need_id: "n1".into(),
            value: "Two weeks".into(),
            save: true,
        },
        AppEvent::SubmitApproved { grant_id: None },
        AppEvent::Recovered {
            intent_without_proof: true,
        },
        AppEvent::UsageReported {
            step: "fill".into(),
            usage: StepUsage::default(),
            cost_usd: Some(0.1),
        },
    ];
    let json = round_trip(&events);
    assert!(json.contains("\"type\":\"needAnswered\",\"needId\":\"n1\""));
    let effects = vec![
        Effect::PlanTailor,
        Effect::RaiseNeed {
            kind: NeedKind::ApproveVersion,
            prompt: "Approve".into(),
            field_label: None,
            options: vec![],
            version_id: Some("v-1".into()),
        },
        Effect::WriteSubmitIntent {
            grant_id: Some("g".into()),
        },
        Effect::ReadPosting {
            key: PostingKey::new(Portal::Lever, "halden", "x"),
            url: "https://careers.halden.example/jobs/x".into(),
        },
    ];
    let json = round_trip(&effects);
    assert!(json.contains("\"type\":\"writeSubmitIntent\",\"grantId\":\"g\""));
    assert!(json.contains("\"versionId\":\"v-1\""));
}

#[test]
fn frames_from_before_the_new_fields_still_parse() {
    // An answer without `save`, a need without `versionId`/`required`, an application without
    // the run state or the listing fields, a workspace without `resumeImport`.
    let e: AppEvent =
        serde_json::from_str(r#"{"type":"needAnswered","needId":"n1","value":"Yes"}"#).unwrap();
    assert_eq!(
        e,
        AppEvent::NeedAnswered {
            need_id: "n1".into(),
            value: "Yes".into(),
            save: false
        }
    );
    let ws = workspace();
    let mut app = serde_json::to_value(ws.application("app-fernway").unwrap()).unwrap();
    let obj = app.as_object_mut().unwrap();
    for k in [
        "takenOver",
        "intentWritten",
        "held",
        "budgetAck",
        "grantName",
        "queuePosition",
    ] {
        assert!(obj.remove(k).is_some(), "{k} is on the wire");
    }
    for n in obj["needs"].as_array_mut().unwrap() {
        let n = n.as_object_mut().unwrap();
        n.remove("versionId");
        n.remove("required");
    }
    for a in obj["answers"].as_array_mut().unwrap() {
        let a = a.as_object_mut().unwrap();
        a.remove("source");
        a.remove("section");
    }
    let old: Application = serde_json::from_value(app).unwrap();
    assert!(!old.taken_over && old.held.is_empty() && !old.budget_ack);
    assert!(
        old.intent_written,
        "an old row counts the intent as written (the safe side)"
    );
    assert_eq!(old.answers[0].source, RowSource::None);
    assert_eq!(old.answers[0].section, FillSection::Questions);
    let mut view = serde_json::to_value(&ws.view).unwrap();
    view.as_object_mut().unwrap().remove("resumeImports");
    let old: WorkspaceView = serde_json::from_value(view).unwrap();
    assert!(old.resume_imports.is_empty());
}

// ---- round 4: every new field reads its default from an old-shape value

#[test]
fn round4_old_bullet_reads_as_confirmed_with_the_user_origin() {
    let b: NoteBullet =
        serde_json::from_str(r#"{"id":"b1","text":"Built a thing.","verified":true}"#).unwrap();
    assert!(b.confirmed, "a bullet stored before round 4 was in use");
    assert_eq!(b.origin, BulletOrigin::User);
    // The new shape round-trips, origins tagged by `kind`.
    for origin in [
        BulletOrigin::Resume {
            file: "juno_resume.pdf".into(),
        },
        BulletOrigin::Repo {
            source_id: "repo-1".into(),
        },
        BulletOrigin::User,
    ] {
        let b = NoteBullet {
            id: "b1".into(),
            text: "x".into(),
            verified: true,
            confirmed: false,
            origin,
        };
        let back: NoteBullet = serde_json::from_value(serde_json::to_value(&b).unwrap()).unwrap();
        assert_eq!(back, b);
    }
    assert_eq!(
        serde_json::to_value(BulletOrigin::Repo {
            source_id: "repo-1".into()
        })
        .unwrap(),
        serde_json::json!({ "kind": "repo", "sourceId": "repo-1" })
    );
}

#[test]
fn round4_old_country_fact_reads_holds_as_a_permit_answer() {
    let yes: CountryFact =
        serde_json::from_str(r#"{"country":"United States","holds":true}"#).unwrap();
    assert_eq!(yes.answer, PermitAnswer::Yes);
    let no: CountryFact = serde_json::from_str(r#"{"country":"Canada","holds":false}"#).unwrap();
    assert_eq!(no.answer, PermitAnswer::No);
    let bare: CountryFact = serde_json::from_str(r#"{"country":"Canada"}"#).unwrap();
    assert_eq!(
        bare.answer,
        PermitAnswer::No,
        "the old default (holds: false)"
    );
    let na: CountryFact =
        serde_json::from_str(r#"{"country":"Canada","answer":"notApplicable"}"#).unwrap();
    assert_eq!(na.answer, PermitAnswer::NotApplicable);
    assert_eq!(
        serde_json::to_value(&na).unwrap(),
        serde_json::json!({ "country": "Canada", "answer": "notApplicable" }),
        "written in the new shape only"
    );
    assert_eq!(PermitAnswer::NotApplicable.holds(), None);
    // A whole profile from before round 4.
    let p: ApplicationProfile = serde_json::from_str(
        r#"{"workPermit":[{"country":"United States","holds":true}],"citizenship":[{"country":"United States","holds":false}]}"#,
    )
    .unwrap();
    assert_eq!(p.work_permit[0].answer, PermitAnswer::Yes);
    assert_eq!(p.citizenship[0].answer, PermitAnswer::No);
}

#[test]
fn round4_old_resume_import_reads_zero_counts() {
    let r: ResumeImport =
        serde_json::from_str(r#"{"fileName":"cv.pdf","importedAt":"2026-11-01T09:00:00Z"}"#)
            .unwrap();
    assert_eq!((r.notes_added, r.bullets_added), (0, 0));
    // A view that still carries the single `resumeImport` reads as an empty history.
    let mut view = serde_json::to_value(WorkspaceView::default()).unwrap();
    let obj = view.as_object_mut().unwrap();
    obj.remove("resumeImports");
    obj.insert(
        "resumeImport".into(),
        serde_json::json!({ "fileName": "cv.pdf", "importedAt": "2026-11-01T09:00:00Z" }),
    );
    let old: WorkspaceView = serde_json::from_value(view).unwrap();
    assert!(old.resume_imports.is_empty());
    assert_eq!(old.last_resume_import(), None);
}

#[test]
fn round4_old_preferences_and_settings_read_the_defaults() {
    let p: Preferences = serde_json::from_str(r#"{"roles":["Platform Engineer"]}"#).unwrap();
    assert!(p.levels.is_empty());
    assert_eq!(Preferences::MAX_ROLES, 10);
    assert_eq!(Preferences::MAX_LOCATIONS, 10);
    let s: Settings = serde_json::from_str(r#"{"reuseSlack":1}"#).unwrap();
    assert_eq!(s.match_rules, MatchRules::default());
    assert_eq!(s.assembly, AssemblyRules::default());
    let levels: Preferences = serde_json::from_str(r#"{"levels":["entry","mid"]}"#).unwrap();
    assert_eq!(levels.levels, [Seniority::Entry, Seniority::Mid]);
}

#[test]
fn answer_scope_and_currency_wire_forms() {
    assert_eq!(
        serde_json::to_string(&AnswerScope::Global).unwrap(),
        r#"{"kind":"global"}"#
    );
    assert_eq!(
        serde_json::to_string(&AnswerScope::Employer("Fernway".into())).unwrap(),
        r#"{"kind":"employer","value":"Fernway"}"#
    );
    assert_eq!(serde_json::to_string(&Currency::Usd).unwrap(), "\"USD\"");
    assert_eq!(
        serde_json::to_string(&Direction::StepUp).unwrap(),
        "\"step-up\""
    );
    assert_eq!(
        serde_json::to_string(&Confidence::NeedsYou).unwrap(),
        "\"needs-you\""
    );
}
