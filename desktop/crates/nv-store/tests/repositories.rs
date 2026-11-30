//! The bank-side repositories on the demo workspace: notes, bullets, cover points, skills,
//! answers, versions, repositories.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use nv_core::demo::{DemoWorkspace, workspace};
use nv_core::{BankBullet, CoverPoint, Timestamp};
use nv_store::{Store, StoreError};

fn seeded() -> (Store, DemoWorkspace) {
    let mut s = Store::open_in_memory().unwrap();
    let ws = workspace();
    s.seed_demo(&ws).unwrap();
    (s, ws)
}

fn not_found<T: std::fmt::Debug>(r: Result<T, StoreError>) -> bool {
    matches!(r, Err(StoreError::NotFound { .. }))
}

#[test]
fn remove_note_takes_its_bullets_and_detaches_the_repo() {
    let (s, ws) = seeded();
    let repo = ws.repos[0].clone();
    let note_id = repo.note_id.clone();
    assert!(
        s.bank()
            .unwrap()
            .bullets
            .iter()
            .any(|b| b.project == note_id)
    );
    let in_themes = ws
        .view
        .bank
        .themes
        .iter()
        .filter(|t| t.projects.contains(&note_id))
        .count();
    assert!(in_themes > 0, "the fixture note is used by a theme");

    s.remove_note(&note_id).unwrap();
    assert_eq!(s.note(&note_id).unwrap(), None);
    let bank = s.bank().unwrap();
    assert!(bank.bullets.iter().all(|b| b.project != note_id));
    assert!(bank.themes.iter().all(|t| !t.projects.contains(&note_id)));
    assert_eq!(bank.themes.len(), ws.view.bank.themes.len());
    let detached = s.repo(&repo.id).unwrap().unwrap();
    assert_eq!(detached.note_id, "");
    assert_eq!(detached.head, repo.head);
    // Other notes and bullets are untouched.
    assert_eq!(s.notes().unwrap().len(), ws.view.notes.len() - 1);
    let others = ws
        .view
        .bank
        .bullets
        .iter()
        .filter(|b| b.project != note_id)
        .count();
    assert_eq!(bank.bullets.len(), others);
    assert!(not_found(s.remove_note(&note_id)));
}

#[test]
fn bank_bullets_and_cover_points_upsert_in_place_or_append() {
    let (s, ws) = seeded();
    let first = ws.view.bank.bullets[0].clone();
    let mut edited = first.clone();
    edited.keywords.push("Kafka".into());
    s.upsert_bank_bullet(&edited).unwrap();
    let new = BankBullet {
        id: "bb-new".into(),
        project: first.project.clone(),
        themes: vec![],
        text: "Built a **fictional** pipeline for test data.".into(),
        source: "import".into(),
        template: "jake".into(),
        keywords: vec![],
    };
    s.upsert_bank_bullet(&new).unwrap();
    let bullets = s.bank().unwrap().bullets;
    assert_eq!(bullets[0], edited, "an update keeps its place");
    assert_eq!(bullets.last(), Some(&new), "a new bullet goes last");
    assert_eq!(bullets.len(), ws.view.bank.bullets.len() + 1);
    s.remove_bank_bullet("bb-new").unwrap();
    assert!(not_found(s.remove_bank_bullet("bb-new")));

    let point = CoverPoint {
        id: "cp-new".into(),
        themes: vec!["platform".into()],
        skeleton: "At {company} I would start with the fictional thing.".into(),
        source: "import".into(),
    };
    s.upsert_cover_point(&point).unwrap();
    let mut changed = point.clone();
    changed.skeleton.push_str(" Then the next.");
    s.upsert_cover_point(&changed).unwrap();
    let cover = s.bank().unwrap().cover;
    assert_eq!(cover.len(), ws.view.bank.cover.len() + 1);
    assert_eq!(cover.last(), Some(&changed));
    s.remove_cover_point("cp-new").unwrap();
    assert_eq!(s.bank().unwrap().cover, ws.view.bank.cover);
    assert!(not_found(s.remove_cover_point("cp-new")));
}

#[test]
fn skills_confirm_and_remove() {
    let (s, ws) = seeded();
    let proposed = ws.view.skills.iter().find(|k| !k.confirmed).unwrap();
    let confirmed = s.set_skill_confirmed(&proposed.id, true).unwrap();
    assert!(confirmed.confirmed);
    assert_eq!(confirmed.sources, proposed.sources);
    assert!(s.skill(&proposed.id).unwrap().unwrap().confirmed);
    let unconfirmed = s.skills().unwrap().iter().filter(|k| !k.confirmed).count();
    assert_eq!(unconfirmed, 3);
    s.set_skill_confirmed(&proposed.id, false).unwrap();
    assert!(!s.skill(&proposed.id).unwrap().unwrap().confirmed);
    s.remove_skill(&proposed.id).unwrap();
    assert_eq!(s.skill(&proposed.id).unwrap(), None);
    assert_eq!(s.skills().unwrap().len(), ws.view.skills.len() - 1);
    assert!(not_found(s.remove_skill(&proposed.id)));
    assert!(not_found(s.set_skill_confirmed("no-such-skill", true)));
}

#[test]
fn answers_lookup_and_remove() {
    let (s, ws) = seeded();
    let a = &ws.view.library[0];
    assert_eq!(s.answer(&a.id).unwrap().as_ref(), Some(a));
    assert!(s.answers_for(&a.question_norm).unwrap().contains(a));
    s.remove_answer(&a.id).unwrap();
    assert_eq!(s.answer(&a.id).unwrap(), None);
    assert_eq!(s.library().unwrap().len(), ws.view.library.len() - 1);
    assert!(not_found(s.remove_answer(&a.id)));
}

#[test]
fn versions_approve_and_go_stale() {
    let (s, ws) = seeded();
    let mut draft = ws.versions[0].clone();
    draft.id = "ver-draft".into();
    draft.approved_at = None;
    draft.created = ws.now;
    s.upsert_version(&draft).unwrap();
    let at = Timestamp::from_unix(1_800_000_000);
    let approved = s.approve_version("ver-draft", at).unwrap();
    assert_eq!(approved.approved_at, Some(at));
    // Approving again keeps the first time.
    let again = s.approve_version("ver-draft", at.add_secs(60)).unwrap();
    assert_eq!(again.approved_at, Some(at));
    assert_eq!(
        s.version("ver-draft").unwrap().unwrap().approved_at,
        Some(at)
    );
    assert!(not_found(s.approve_version("nope", at)));

    let note = draft.doc.experience[0].note_id.clone();
    let expected: Vec<String> = s
        .versions()
        .unwrap()
        .iter()
        .filter(|v| v.note_ids().any(|n| n == note))
        .map(|v| v.id.clone())
        .collect();
    assert!(expected.contains(&"ver-draft".to_string()));
    let ids = s.mark_versions_stale(std::slice::from_ref(&note)).unwrap();
    assert_eq!(ids, expected);
    assert!(ids.iter().all(|id| s.version(id).unwrap().unwrap().stale));
    // Idempotent, and an unknown note marks nothing.
    assert_eq!(s.mark_versions_stale(&[note]).unwrap(), expected);
    assert!(
        s.mark_versions_stale(&["nobody".into()])
            .unwrap()
            .is_empty()
    );
    assert!(s.mark_versions_stale(&[]).unwrap().is_empty());
}

#[test]
fn repos_remove() {
    let (s, ws) = seeded();
    let r = &ws.repos[1];
    s.remove_repo(&r.id).unwrap();
    assert_eq!(s.repo(&r.id).unwrap(), None);
    assert_eq!(s.repos().unwrap().len(), ws.repos.len() - 1);
    // The note it fed stays.
    assert!(s.note(&r.note_id).unwrap().is_some());
    assert!(not_found(s.remove_repo(&r.id)));
}
