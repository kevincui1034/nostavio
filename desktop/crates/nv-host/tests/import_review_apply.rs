//! Round 5, area C: the review against the bank and applying it (`nostavio-round5-build.md` §2.1,
//! §3 C, §4): the fictional notes folder lands in the profile, the Forms answers, the jobs and
//! projects (bullets confirmed with their origin), the cover points, the voice and the history,
//! with the facts that have no home listed; every row state including a two-source fold; a
//! conflict ticked replaces and one left unticked keeps; applying the same review twice changes
//! nothing; the history is listed, removed, and exported with the tracker.
//!
//! Fictional data only; every host stays offline; no Claude Code run is expected.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;
mod import_support;

use std::sync::Arc;

use core_support::*;
use import_support::*;
use nv_core::{
    BulletOrigin, ImportBatch, ImportReview, ImportSource, LanguageLevel, NoteKind, PermitAnswer,
    ReviewItem, ReviewState, StartRule,
};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;

async fn host(dir: &std::path::Path) -> TestHost {
    let agent = ScriptedAgent::new(|spec| {
        Box::pin(async move { panic!("no AI expected: {:?}", spec.task) })
    });
    start_host(
        dir,
        Inject {
            claude: Some(Inject::signed_in_claude()),
            agent: Some(agent),
            feed: Some(Arc::new(nv_feed::FakeFeed::default())),
            browser: Some(BrowserChoice::Custom(MultiFake::new(greenhouse_like()))),
            renderer: None,
            tuning: Some(quick()),
        },
    )
    .await
}

async fn read_notes(t: &TestHost, dir: &std::path::Path) -> ImportBatch {
    let notes = dir.join("fiction-notes");
    if !notes.exists() {
        copy_tree(&fixtures().join("notes/resume-tailor"), &notes);
    }
    t.client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::NotesFolder {
                path: notes.to_string_lossy().into_owned(),
                layout: None,
            },
            path: None,
            upload: None,
            columns: None,
        })
        .await
        .unwrap()
}

async fn review(t: &TestHost, batches: Vec<ImportBatch>) -> ImportReview {
    t.client
        .call::<methods::ImportReviewBatches>(ImportReviewParams { batches })
        .await
        .unwrap()
}

async fn apply(t: &TestHost, review: &ImportReview) -> BankSnapshot {
    apply_full(t, review).await.bank
}

async fn apply_full(t: &TestHost, review: &ImportReview) -> nv_proto::ImportApplied {
    t.client
        .call::<methods::ImportApply>(ImportApplyParams {
            review: review.clone(),
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_notes_folder_lands_everywhere_and_twice_changes_nothing() {
    let dir = temp();
    let t = host(dir.path()).await;
    let batch = read_notes(&t, dir.path()).await;
    let r = review(&t, vec![batch]).await;
    assert!(
        r.rows.iter().all(|x| x.state == ReviewState::New),
        "an empty bank"
    );
    // Every row starts ticked except the self-identification answers and (round 5
    // correction) what is proposed: the working notes, under their entry, and the skills the
    // vocabulary does not know.
    assert!(
        r.rows
            .iter()
            .all(|x| x.selected != (x.sensitive || x.proposed))
    );
    assert!(r.rows.iter().any(|x| x.sensitive));
    let notes_rows: Vec<_> = r
        .rows
        .iter()
        .filter(|x| x.proposed && matches!(x.item, ReviewItem::Entry { .. }))
        .collect();
    assert!(!notes_rows.is_empty());
    for n in &notes_rows {
        let under = n.under.as_deref().unwrap();
        let main = r.rows.iter().find(|x| x.id == under).unwrap();
        let (ReviewItem::Entry { entry: a }, ReviewItem::Entry { entry: b }) =
            (&n.item, &main.item)
        else {
            panic!("not entries")
        };
        assert_eq!(a.name, b.name, "listed under its own entry");
        assert!(a.bullets.iter().all(|x| x.proposed));
        assert!(b.bullets.iter().all(|x| !x.proposed));
    }
    assert_eq!(r.drafts_skipped, 2);
    // Never dropped silently: the reader's skips and the facts with no home are listed.
    let skipped: Vec<String> = r.not_imported.iter().map(|s| s.what.clone()).collect();
    for w in [
        "Draft prefix",
        "applications: 2 drafts",
        "harborline.md: 3 working notes",
    ] {
        assert!(skipped.iter().any(|s| s.contains(w)), "{w}: {skipped:?}");
    }

    let full = apply_full(&t, &r).await;
    assert!(full.changed);
    // Each applied project row names its new note (the window drafts bullets by these ids).
    let projects: Vec<_> = full
        .notes
        .iter()
        .filter(|n| n.kind == nv_core::NoteKind::Project)
        .collect();
    assert!(!projects.is_empty() && projects.iter().all(|n| n.added));
    assert!(
        projects
            .iter()
            .all(|n| full.bank.view.notes.iter().any(|x| x.id == n.note_id))
    );
    let snap = full.bank;
    let v = &snap.view;
    // YOU: identity and Forms.
    assert_eq!(v.identity.name, "Wren Halloway");
    assert_eq!(v.identity.email, "wren@halloway.example");
    assert_eq!(v.identity.location, "Halifax, NS");
    assert_eq!(v.identity.coursework.len(), 4);
    assert_eq!(v.identity.address.postal_code, "B3K 0A1");
    let fr = v
        .identity
        .languages
        .iter()
        .find(|l| l.language == "French")
        .unwrap();
    assert_eq!(fr.spoken, LanguageLevel::Conversational);
    assert_eq!(v.identity.education.len(), 1);
    assert_eq!(v.identity.education[0].school, "Tidewater University");
    assert_eq!(
        v.identity.education[0].field_of_study,
        [
            "Computer Science",
            "Software Engineering",
            "Computer Engineering",
            "Information Technology",
            "Mathematics",
            "Engineering"
        ]
    );
    assert_eq!(
        v.profile.location_order,
        [
            "Halifax, NS",
            "Remote (Canada)",
            "Maritimes",
            "New Brunswick",
            "Prince Edward Island"
        ]
    );
    assert_eq!(
        v.profile.hear_about_order,
        ["Company website", "LinkedIn", "Indeed"]
    );
    let rating = v.profile.rating_rule.as_ref().unwrap();
    assert_eq!(rating.default, Some(nv_core::Rung::Advanced));
    assert_eq!(
        rating
            .overrides
            .iter()
            .map(|o| (o.subject.as_str(), o.rung))
            .collect::<Vec<_>>(),
        [
            ("Rust", nv_core::Rung::Expert),
            ("PostgreSQL", nv_core::Rung::Expert),
            ("Kafka", nv_core::Rung::Expert),
            ("distributed systems", nv_core::Rung::Expert)
        ]
    );
    assert_eq!(v.profile.citizenship[0].country, "Canada");
    assert_eq!(v.profile.citizenship[0].answer, PermitAnswer::Yes);
    assert_eq!(v.profile.work_permit[0].country, "Canada");
    assert_eq!(v.profile.work_permit[0].answer, PermitAnswer::NotApplicable);
    assert_eq!(
        v.profile.residence_permit[0].answer,
        PermitAnswer::NotApplicable
    );
    assert_eq!(
        v.profile.sponsorship_now, "",
        "the folder names no sponsorship answer"
    );
    let salary = v.profile.salary_rule.as_ref().unwrap();
    assert_eq!(
        (salary.figure, salary.low, salary.high),
        (Some(95_000), Some(95_000), Some(110_000))
    );
    assert_eq!(salary.currency, "CAD");
    assert_eq!(v.profile.start_rule, Some(StartRule::WeeksAfterOffer(2)));
    assert!(
        v.library
            .iter()
            .any(|a| a.question == "Work authorization" && a.answer == "Citizen of Canada")
    );
    assert_eq!(v.profile.gender, "", "sensitive: not ticked, not written");
    // WORK: jobs and projects, bullets confirmed with the notes' own origin; jobs paired.
    let job = v
        .notes
        .iter()
        .find(|n| n.name == "Harborline Freight")
        .unwrap();
    assert_eq!(job.kind, NoteKind::Job);
    // Round 5 correction: the bank's and the note's résumé bullets confirmed; the working
    // notes (unticked) kept, unconfirmed, never used; `(verify)` stays unverified.
    assert_eq!(job.bullets.len(), 7);
    assert!(job.bullets.iter().all(|b| b.origin == BulletOrigin::User));
    assert_eq!(job.bullets.iter().filter(|b| b.confirmed).count(), 3);
    assert!(
        job.bullets
            .iter()
            .filter(|b| !b.confirmed)
            .any(|b| b.text.ends_with("(verify)") && !b.verified)
    );
    assert_eq!(job.link, "harborline.example");
    assert!(v.identity.experiences.iter().any(|e| e.id == job.id));
    let tide = v.notes.iter().find(|n| n.name == "Tidewatch").unwrap();
    assert_eq!(tide.bullets.len(), 4);
    assert_eq!(tide.bullets.iter().filter(|b| b.confirmed).count(), 1);
    let ledger = v.notes.iter().find(|n| n.name == "Ledgerlite").unwrap();
    assert_eq!(ledger.link, "", "prose in `repo:` is never a link");
    // Confirmed bullets are banked, the bank's with its themes; working notes never.
    assert!(v.bank.bullets.iter().any(|b| b.project == job.id));
    assert!(
        v.bank
            .bullets
            .iter()
            .any(|b| b.text.contains("dispatch latency")
                && b.themes.first().map(String::as_str) == Some("reliability"))
    );
    assert!(
        !v.bank
            .bullets
            .iter()
            .any(|b| b.text.contains("Security hardening"))
    );
    assert_eq!(v.bank.cover.len(), 2);
    assert!(v.voice.notes.contains("Plain words"));
    // SKILLS: ticked, so confirmed; a name the vocabulary does not know stays proposed.
    assert!(v.skills.iter().any(|s| s.name == "Rust" && s.confirmed));
    assert!(
        v.skills
            .iter()
            .any(|s| s.name == "CloudKit" && !s.confirmed)
    );
    // APPLICATIONS: the history.
    let history = t
        .client
        .call::<methods::HistoryList>(Empty {})
        .await
        .unwrap();
    assert_eq!(history.len(), 5, "seven in the JSON, two of them drafts");
    assert!(
        history
            .iter()
            .all(|h| h.source_file.starts_with("notes folder"))
    );
    assert_eq!(v.resume_imports.len(), 1);

    // The same review again: nothing changes (and says so: no `bank.updated` follows).
    let again = apply_full(&t, &r).await;
    assert!(!again.changed);
    let again = again.bank;
    assert_eq!(again.view, snap.view);
    assert_eq!(
        t.client
            .call::<methods::HistoryList>(Empty {})
            .await
            .unwrap()
            .len(),
        5
    );
    // A fresh review of the same folder is all `Same`, but for what was left for the user:
    // the sensitive answers (never written unticked) and the proposed skills (still asking).
    let batch = read_notes(&t, dir.path()).await;
    let r2 = review(&t, vec![batch]).await;
    let not_same: Vec<_> = r2
        .rows
        .iter()
        .filter(|x| x.state != ReviewState::Same && !x.sensitive && !x.proposed)
        .map(|x| (x.state, x.item.clone()))
        .collect();
    assert!(not_same.is_empty(), "{not_same:?}");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_state_a_fold_and_conflicts_ticked_or_not() {
    let dir = temp();
    let t = host(dir.path()).await;
    let first = read_notes(&t, dir.path()).await;
    let r = review(&t, vec![first.clone()]).await;
    apply(&t, &r).await;

    // A résumé of the same person: a new phone (a conflict), the job under another title (a
    // conflict) with one more bullet (adds), a new project also in a second source (one row,
    // both sources), the same email (same).
    let mut resume = ImportBatch {
        source: ImportSource::Resume {
            file: "wren_cv.pdf".into(),
        },
        identity: first
            .identity
            .iter()
            .filter(|f| f.field == "email" || f.field == "phone")
            .cloned()
            .collect(),
        ..ImportBatch::default()
    };
    for f in &mut resume.identity {
        if f.field == "phone" {
            f.value = "+1 555 010 0000".into();
        }
    }
    let mut job = first
        .entries
        .iter()
        .find(|e| e.name == "Harborline Freight")
        .unwrap()
        .clone();
    job.role = "Senior Software Engineer".into();
    job.bullets.push(nv_core::FoundBullet {
        text: "Moved carrier billing onto the dispatch feed.".into(),
        origin: BulletOrigin::Resume {
            file: "wren_cv.pdf".into(),
        },
        ..nv_core::FoundBullet::default()
    });
    let new_project = nv_core::FoundEntry {
        kind: nv_core::EntryKind::Project,
        name: "Gullwing".into(),
        summary: "A ferry timetable app.".into(),
        bullets: vec![nv_core::FoundBullet {
            text: "Published ferry timetables for four islands.".into(),
            origin: BulletOrigin::Resume {
                file: "wren_cv.pdf".into(),
            },
            ..nv_core::FoundBullet::default()
        }],
        ..nv_core::FoundEntry::default()
    };
    resume.entries = vec![job, new_project.clone()];
    let linkedin = ImportBatch {
        source: ImportSource::LinkedIn {
            file: "export.zip".into(),
        },
        entries: vec![new_project],
        ..ImportBatch::default()
    };
    let mut r = review(&t, vec![resume, linkedin]).await;
    let state_of = |r: &ImportReview, pred: &dyn Fn(&ReviewItem) -> bool| -> Vec<ReviewState> {
        r.rows
            .iter()
            .filter(|x| pred(&x.item))
            .map(|x| x.state)
            .collect()
    };
    let fact = |name: &'static str| move |i: &ReviewItem| matches!(i, ReviewItem::Fact { fact } if fact.field == name);
    let entry = |name: &'static str| move |i: &ReviewItem| matches!(i, ReviewItem::Entry { entry } if entry.name == name);
    assert_eq!(state_of(&r, &fact("email")), [ReviewState::Same]);
    assert_eq!(state_of(&r, &fact("phone")), [ReviewState::Conflict]);
    assert_eq!(
        state_of(&r, &entry("Harborline Freight")),
        [ReviewState::Adds, ReviewState::Conflict]
    );
    let gull: Vec<_> = r
        .rows
        .iter()
        .filter(|x| entry("Gullwing")(&x.item))
        .collect();
    assert_eq!(gull.len(), 1, "two sources, one row");
    assert_eq!(gull[0].state, ReviewState::New);
    assert_eq!(gull[0].sources, ["wren_cv.pdf", "LinkedIn (export.zip)"]);
    let adds = r
        .rows
        .iter()
        .find(|x| x.state == ReviewState::Adds)
        .unwrap();
    assert_eq!(adds.adds[0], "+1 BULLETS");
    assert_eq!(
        adds.adds[1],
        "Moved carrier billing onto the dispatch feed."
    );
    let title = r
        .rows
        .iter()
        .find(|x| x.state == ReviewState::Conflict && entry("Harborline Freight")(&x.item))
        .unwrap();
    assert_eq!(title.conflicts[0].held, "Software Engineer II");
    assert_eq!(title.conflicts[0].found, "Senior Software Engineer");

    // Tick the phone conflict, leave the title unticked.
    for row in &mut r.rows {
        if fact("phone")(&row.item) {
            row.selected = true;
        }
    }
    let snap = apply(&t, &r).await;
    let v = &snap.view;
    assert_eq!(v.identity.phone, "+1 555 010 0000", "ticked: replaced");
    let job = v
        .notes
        .iter()
        .find(|n| n.name == "Harborline Freight")
        .unwrap();
    assert_eq!(job.role, "Software Engineer II", "unticked: kept");
    // The folder's 3 confirmed and 4 proposed, and the résumé's one.
    assert_eq!(job.bullets.len(), 8);
    let added = job.bullets.last().unwrap();
    assert_eq!(
        added.origin,
        BulletOrigin::Resume {
            file: "wren_cv.pdf".into()
        }
    );
    assert!(added.confirmed);
    assert!(v.notes.iter().any(|n| n.name == "Gullwing"));
    // Again: nothing.
    let again = apply(&t, &r).await;
    assert_eq!(again.view, snap.view);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_history_is_listed_removed_and_exported_with_the_tracker() {
    let dir = temp();
    let t = host(dir.path()).await;
    let b = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Applications {
                file: "odd-headers.csv".into(),
            },
            path: Some(
                fixtures()
                    .join("trackers/odd-headers.csv")
                    .to_string_lossy()
                    .into_owned(),
            ),
            upload: None,
            columns: None,
        })
        .await
        .unwrap();
    let n = b.applications.len();
    assert!(n > 0);
    let r = review(&t, vec![b.clone(), b]).await;
    assert_eq!(
        r.rows
            .iter()
            .filter(|x| matches!(x.item, ReviewItem::Application { .. }))
            .count(),
        n,
        "the same file twice folds"
    );
    apply(&t, &r).await;
    let history = t
        .client
        .call::<methods::HistoryList>(Empty {})
        .await
        .unwrap();
    assert_eq!(history.len(), n);
    let file = t
        .client
        .call::<methods::AppsExport>(ExportParams {
            format: ExportFormat::Csv,
        })
        .await
        .unwrap();
    let csv = String::from_utf8(file.data.0).unwrap();
    let marked = csv
        .lines()
        .filter(|l| l.contains("HISTORY · odd-headers.csv"))
        .count();
    assert_eq!(marked, n, "{csv}");
    // Remove one; a second removal is a sentence.
    t.client
        .call::<methods::HistoryRemove>(HistoryIdParams {
            id: history[0].id.clone(),
        })
        .await
        .unwrap();
    let e = t
        .client
        .call::<methods::HistoryRemove>(HistoryIdParams {
            id: history[0].id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(remote(e).code, ErrorCode::NotFound);
    assert_eq!(
        t.client
            .call::<methods::HistoryList>(Empty {})
            .await
            .unwrap()
            .len(),
        n - 1
    );
    t.shutdown().await;
}
