//! Round 5, area C: every source read end to end through `import.read`, `import.find_projects`
//! and `import.github` (`nostavio-round5-build.md` §3 C, §4): the fictional fixtures under
//! `desktop/fixtures/import/` give the readers' golden output through the host, with no Claude
//! Code run; the project finder scans a temp copy of the fixture tree with the profile root
//! pointed at it; GitHub is the loopback stand-in. A paired device uploads a résumé and reviews
//! it, and may not scan the PC or change the scan rules.
//!
//! Fictional data only; every host stays offline; the scripted Claude Code stand-in fails any
//! run it is given (none is expected).

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;
mod import_support;

use std::sync::Arc;

use core_support::*;
use import_support::*;
use nv_core::{EntryKind, ImportBatch, ImportSource, ReviewState};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;
use serde_json::{Value, json};

fn no_ai() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|spec| Box::pin(async move { panic!("no AI expected: {:?}", spec.task) }))
}

async fn host(dir: &std::path::Path, agent: Arc<ScriptedAgent>) -> TestHost {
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

fn golden(rel: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixtures().join("expected").join(rel)).unwrap())
        .unwrap()
}

fn path_of(rel: &str) -> String {
    fixtures().join(rel).to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_file_source_reads_as_its_reader_does_with_no_ai() {
    let dir = temp();
    let agent = no_ai();
    let t = host(dir.path(), agent.clone()).await;

    // A résumé from a host path: the reader's golden output.
    let b = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Resume {
                file: "01-backend-classic.txt".into(),
            },
            path: Some(path_of("resumes/01-backend-classic.txt")),
            upload: None,
            columns: None,
        })
        .await
        .unwrap();
    let want = golden("resumes/01-backend-classic.json");
    let got = serde_json::to_value(&b).unwrap();
    for part in ["identity", "entries", "skills", "reader"] {
        assert_eq!(got[part], want[part], "résumé {part}");
    }

    // The LinkedIn export, uploaded.
    let b = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::LinkedIn {
                file: "Basic_LinkedInDataExport.zip".into(),
            },
            path: None,
            upload: Some(Bytes(linkedin_zip())),
            columns: None,
        })
        .await
        .unwrap();
    let want = golden("linkedin.json");
    let got = serde_json::to_value(&b).unwrap();
    for part in ["identity", "entries", "skills"] {
        assert_eq!(got[part], want[part], "linkedin {part}");
    }
    assert_eq!(b.reader.score, 100);

    // A tracker with awkward headers, its columns shown.
    let b = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Applications {
                file: "odd-headers.csv".into(),
            },
            path: Some(path_of("trackers/odd-headers.csv")),
            upload: None,
            columns: None,
        })
        .await
        .unwrap();
    let want = golden("trackers/odd-headers.json");
    let got = serde_json::to_value(&b).unwrap();
    assert_eq!(got["applications"], want["applications"]);
    assert!(b.columns.is_some());

    // A notes folder (a temp copy).
    let notes = dir.path().join("fiction-notes");
    copy_tree(&fixtures().join("notes/resume-tailor"), &notes);
    let b = t
        .client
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
        .unwrap();
    let want = golden("notes/resume-tailor.json");
    let got = serde_json::to_value(&b).unwrap();
    for part in [
        "identity",
        "entries",
        "applications",
        "answers",
        "coverPoints",
        "voice",
    ] {
        assert_eq!(got[part], want[part], "notes {part}");
    }

    // Plain sentences for what cannot be read.
    let e = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Resume {
                file: "cv.pdf".into(),
            },
            path: Some(dir.path().join("nope.pdf").to_string_lossy().into_owned()),
            upload: None,
            columns: None,
        })
        .await
        .unwrap_err();
    assert_eq!(message(&e), nv_host::services::import::NO_FILE);
    let e = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Resume {
                file: "cv.pdf".into(),
            },
            path: Some(notes.to_string_lossy().into_owned()),
            upload: None,
            columns: None,
        })
        .await
        .unwrap_err();
    assert_eq!(
        message(&e),
        nv_host::services::import::NO_FILE,
        "a folder is not a file"
    );
    let e = t
        .client
        .call::<methods::ImportRead>(ImportReadParams {
            source: ImportSource::Projects,
            path: None,
            upload: None,
            columns: None,
        })
        .await
        .unwrap_err();
    assert_eq!(message(&e), nv_host::services::import::NOT_A_READ_SOURCE);

    assert_eq!(agent.run_count(), 0, "no source called Claude Code");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_finder_reads_the_temp_tree_and_keeps_held_cards() {
    let dir = temp();
    let t = host(dir.path(), no_ai()).await;
    let home = dir.path().join("profile");
    copy_tree(&fixtures().join("projects/tree"), &home);
    t.host.ctx.services.import.use_profile_root(home.clone());
    // A project the bank already holds by name gets its card at once.
    t.client
        .call::<methods::BankUpdate>(BankUpdateParams {
            patch: BankPatch::UpsertNote {
                note: nv_core::ProjectNote {
                    id: "tidewatch".into(),
                    name: "Tidewatch".into(),
                    kind: nv_core::NoteKind::Project,
                    ..nv_core::ProjectNote::default()
                },
            },
        })
        .await
        .unwrap();
    let b: ImportBatch = t
        .client
        .call::<methods::ImportFindProjects>(Empty {})
        .await
        .unwrap();
    assert_eq!(b.source, ImportSource::Projects);
    assert!(b.entries.len() >= 10, "{}", b.entries.len());
    assert!(
        b.entries
            .iter()
            .all(|e| e.kind == EntryKind::Project && e.facts.is_some())
    );
    assert!(
        b.entries.iter().all(|e| e.bullets.is_empty()),
        "no bullets, only facts"
    );
    let tide = b
        .entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case("tidewatch"));
    assert!(
        tide.is_some(),
        "{:?}",
        b.entries.iter().map(|e| &e.name).collect::<Vec<_>>()
    );
    // Every folder is under the temp profile.
    for e in &b.entries {
        let f = e.facts.as_ref().unwrap().folder.clone().unwrap();
        assert!(
            std::path::Path::new(&f).starts_with(&home),
            "{f} is outside the temp profile"
        );
    }
    assert!(!b.skills.is_empty());
    let card = t.host.ctx.store().unwrap().fact_card("tidewatch").unwrap();
    assert!(card.is_some(), "the held project's card is kept");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn github_through_the_stand_in_and_its_rate_limit_in_a_sentence() {
    let dir = temp();
    let t = host(dir.path(), no_ai()).await;
    let s = github_stand_in(false);
    t.host.ctx.services.import.use_github_api(&s.base);
    let b = t
        .client
        .call::<methods::ImportGithub>(ImportGithubParams {
            user: "juno-marsh".into(),
            private: false,
        })
        .await
        .unwrap();
    assert_eq!(
        b.source,
        ImportSource::GitHub {
            user: "juno-marsh".into()
        }
    );
    assert!(!b.entries.is_empty());
    assert!(b.entries.iter().all(|e| e.facts.is_some()));
    assert!(s.seen().iter().all(|r| r.path.starts_with('/')));
    // The answers are cached under the data folder.
    assert!(dir.path().join("github-cache").exists());

    let limited = github_stand_in(true);
    t.host.ctx.services.import.use_github_api(&limited.base);
    let e = t
        .client
        .call::<methods::ImportGithub>(ImportGithubParams {
            user: "juno-marsh".into(),
            private: false,
        })
        .await
        .unwrap_err();
    let p = remote(e);
    assert_eq!(p.code, ErrorCode::RateLimited);
    assert!(
        p.message
            .starts_with("GitHub asked us to wait before reading more. Try again in about"),
        "{}",
        p.message
    );
    // Private repositories only through `gh`, which is not on this test PC: a sentence.
    t.host
        .ctx
        .services
        .import
        .use_gh(dir.path().join("no-gh-here.exe"));
    let e = t
        .client
        .call::<methods::ImportGithub>(ImportGithubParams {
            user: String::new(),
            private: true,
        })
        .await
        .unwrap_err();
    assert!(!message(&e).is_empty());
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paired_device_uploads_and_reviews_but_never_scans() {
    let dir = temp();
    let t = host(dir.path(), no_ai()).await;
    let resume = std::fs::read(fixtures().join("resumes/04-sales-dates-left.txt")).unwrap();
    let v = as_device(
        &t,
        "import.read",
        json!({
            "source": { "kind": "resume", "file": "cv.txt" },
            "upload": Bytes(resume).to_base64(),
        }),
    )
    .await
    .unwrap();
    let batch: ImportBatch = serde_json::from_value(v).unwrap();
    assert!(!batch.entries.is_empty());
    let v = as_device(&t, "import.review", json!({ "batches": [batch] }))
        .await
        .unwrap();
    let review: nv_core::ImportReview = serde_json::from_value(v).unwrap();
    assert!(review.rows.iter().any(|r| r.state == ReviewState::New));
    // Applying from the device works the same.
    let v = as_device(&t, "import.apply", json!({ "review": review }))
        .await
        .unwrap();
    let snap: BankSnapshot = serde_json::from_value(v).unwrap();
    assert!(!snap.view.notes.is_empty());

    // Not a host path, not the PC's projects, not the scan rules.
    let e = as_device(
        &t,
        "import.read",
        json!({
            "source": { "kind": "resume", "file": "cv.txt" },
            "path": path_of("resumes/04-sales-dates-left.txt"),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let e = as_device(&t, "import.find_projects", json!({}))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let e = as_device(
        &t,
        "rules.set",
        json!({ "rules": { "scan": { "mode": "pickedFolders", "folders": ["D:\\fiction"] } } }),
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let e = as_device(&t, "rules.reset", json!({ "tables": ["scan"] }))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    // The stored scan rules are untouched; a word list from the device is fine.
    let v = as_device(
        &t,
        "rules.set",
        json!({ "rules": { "skillWords": { "add": ["Phlebotomy"] } } }),
    )
    .await
    .unwrap();
    let view: nv_core::RulesView = serde_json::from_value(v).unwrap();
    assert!(view.set.scan.is_none());
    assert!(view.effective.skill_words.iter().any(|w| w == "Phlebotomy"));
    t.shutdown().await;
}
