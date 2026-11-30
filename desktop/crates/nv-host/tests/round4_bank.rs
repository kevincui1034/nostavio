//! Round 4 bank fixes through the RPC surface (`nostavio-port-fixes.md` §4): two résumé imports
//! merge (D6), a repository named like a held project attaches to it and proposes unconfirmed
//! bullets that never reach a résumé until confirmed (D7), folders without git history connect
//! (D8), `repos.*` failures are sentences, the bulk confirm and bullet methods (D10) from the
//! window and from a paired device, and the settings change that re-ranks.
//!
//! Fictional data only; project folders are made in temp folders; the scripted Claude Code
//! stand-in answers every run (the real CLI never runs) and every host stays offline.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use core_support::*;
use futures::StreamExt;
use nv_agent::Task;
use nv_core::{
    BulletOrigin, NoteBullet, ResumeDoc, ResumeEntry, ResumeVersion, TailorInput, Target,
};
use nv_host::ctx::Principal;
use nv_host::services::bank::{
    NO_BULLET, NO_FOLDER, NO_NOTE, NO_PROJECT_FILES, NOT_A_REPO_LINK, NOT_CONNECTED,
};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;
use nv_render::Renderer as _;
use serde_json::json;

// ---------------------------------------------------------------- fixtures

/// The first résumé: one job, one project.
fn resume_a() -> serde_json::Value {
    json!({
        "identity": {
            "name": "Robin Vale",
            "phone": "555-0142",
            "email": "robin@vale.example",
            "website": "", "linkedin": "", "github": "",
            "location": "Olympia, WA",
            "education": [{"school": "Cascade Tech", "degree": "B.S. Computer Science", "dates": "2016 – 2020", "location": "Olympia, WA"}],
            "coursework": []
        },
        "notes": [
            {
                "name": "Kestrel Works", "kind": "job", "role": "Backend Engineer",
                "dates": "2021 – Present", "location": "Remote", "link": "", "summary": "",
                "skills": ["Rust"], "tech": ["Rust"], "domains": [],
                "bullets": [
                    "Built the **Rust** settlement service that clears 40,000 payouts a day",
                    "Ran the on-call rotation for the payments team"
                ]
            },
            {
                "name": "Tidewatch", "kind": "project", "role": "Author", "dates": "2022",
                "location": "", "link": "", "summary": "Tide tables for small harbours.",
                "skills": [], "tech": ["Rust"], "domains": ["maritime"],
                "bullets": ["Wrote a tide table generator for twelve harbours"]
            }
        ],
        "skills": [{"name": "Rust", "category": "Languages", "aliases": []}]
    })
}

/// A later résumé of the same person: the same job spelled differently with a new bullet and
/// another title, an internship at the same employer years earlier, a new employer, and the
/// same project under another spelling with one bullet repeated.
fn resume_b() -> serde_json::Value {
    json!({
        "identity": {
            "name": "Robin A. Vale",
            "phone": "",
            "email": "robin@vale.example",
            "website": "vale.example", "linkedin": "", "github": "",
            "location": "Tacoma, WA",
            "education": [], "coursework": ["Distributed Systems"]
        },
        "notes": [
            {
                "name": "Kestrel Works, Inc.", "kind": "job", "role": "Senior Backend Engineer",
                "dates": "Jan 2021 – Present", "location": "Remote", "link": "", "summary": "Payments backend.",
                "skills": [], "tech": ["PostgreSQL"], "domains": ["fintech"],
                "bullets": [
                    "built the **rust** settlement service that clears 40,000   payouts a day",
                    "Cut settlement time from two days to four hours"
                ]
            },
            {
                "name": "Kestrel Works", "kind": "job", "role": "Engineering Intern",
                "dates": "Jun 2018 – Aug 2018", "location": "Olympia, WA", "link": "", "summary": "",
                "skills": [], "tech": [], "domains": [],
                "bullets": ["Wrote reconciliation scripts for the ledger team"]
            },
            {
                "name": "Moss & Pine LLC", "kind": "job", "role": "Support Engineer",
                "dates": "2019 – 2020", "location": "Remote", "link": "", "summary": "",
                "skills": [], "tech": [], "domains": [],
                "bullets": ["Answered 300 support tickets a month"]
            },
            {
                "name": "tide-watch", "kind": "project", "role": "Maintainer", "dates": "2022 – 2023",
                "location": "", "link": "", "summary": "",
                "skills": [], "tech": [], "domains": [],
                "bullets": [
                    "Wrote a tide table generator for twelve harbours",
                    "Added moon phase predictions"
                ]
            }
        ],
        "skills": [{"name": "PostgreSQL", "category": "Database", "aliases": ["Postgres"]}]
    })
}

fn summary(n: usize) -> serde_json::Value {
    let bullets = match n {
        0 => vec![
            "Wrote a tide prediction CLI in Rust",
            "Added harbour charts rendered as SVG",
        ],
        _ => vec!["Published moon phase tables for every harbour"],
    };
    json!({
        "summary": "A command-line tide table for small harbours.",
        "role": "Author",
        "bullets": bullets,
        "domains": ["maritime"]
    })
}

/// Answers imports in order (`resumes[0]`, then `resumes[1]`...) and repository summaries in
/// order (`summary(0)`, `summary(1)`...).
fn agent(resumes: Vec<serde_json::Value>) -> Arc<ScriptedAgent> {
    let imports = Arc::new(AtomicUsize::new(0));
    let summaries = Arc::new(AtomicUsize::new(0));
    ScriptedAgent::new(move |spec| {
        let resumes = resumes.clone();
        let (imports, summaries) = (imports.clone(), summaries.clone());
        Box::pin(async move {
            match spec.task {
                Task::ImportResume => {
                    let i = imports.fetch_add(1, Ordering::SeqCst);
                    result(
                        Some(resumes[i.min(resumes.len() - 1)].clone()),
                        tokens(1_000),
                    )
                }
                Task::SummariseRepo => {
                    let i = summaries.fetch_add(1, Ordering::SeqCst);
                    result(Some(summary(i)), tokens(300))
                }
                other => panic!("unexpected task {other:?}"),
            }
        })
    })
}

async fn host(dir: &Path, agent: Arc<ScriptedAgent>) -> TestHost {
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

/// A fictional résumé PDF (the demo résumé through Typst) under `name`.
fn resume_file(dir: &Path, name: &str) -> String {
    let ws = nv_core::demo::workspace();
    let pdf = nv_render::TypstRenderer::new(dir.to_path_buf())
        .unwrap()
        .render(&ws.versions[0].doc, &nv_render::TemplateRef::jake())
        .unwrap()
        .pdf;
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    path.to_string_lossy().into_owned()
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.email=robin@vale.example",
            "-c",
            "user.name=Robin Vale",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git_available() -> bool {
    let ok = Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("SKIPPED the repository part: git was not found");
    }
    ok
}

/// A fictional Rust project folder (no git).
fn project_folder(dir: &Path, readme: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"tidewatch\"\nversion = \"0.1.0\"\n\n[dependencies]\ntokio = \"1\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("README.md"), readme).unwrap();
    for f in ["main.rs", "tide.rs"] {
        std::fs::write(dir.join("src").join(f), "fn main() {}\n").unwrap();
    }
}

fn message(e: &ClientError) -> String {
    match e {
        ClientError::Remote(p) => p.message.clone(),
        other => other.to_string(),
    }
}

async fn bank(t: &TestHost) -> BankSnapshot {
    t.client.call::<methods::BankGet>(Empty {}).await.unwrap()
}

/// Every bullet text in a résumé, without bold.
fn doc_texts(doc: &ResumeDoc) -> Vec<String> {
    doc.experience
        .iter()
        .chain(&doc.projects)
        .flat_map(|e| e.bullets.iter().map(|b| b.text.replace("**", "")))
        .collect()
}

/// The résumé the host would assemble from the bank as it stands: the base résumé (no posting)
/// and one tailored to a fictional posting asking for what the repository's bullets say.
fn resumes_now(t: &TestHost) -> Vec<ResumeDoc> {
    let store = t.host.ctx.store().unwrap();
    let ws = store.workspace_view().unwrap();
    let settings = store.get_settings().unwrap();
    drop(store);
    let aliases = nv_core::AliasTable::with_skills(&ws.skills);
    let tailored = Target {
        id: "fernway-tools".into(),
        company: "Fernway".into(),
        role: "Rust Engineer".into(),
        tech: vec!["Rust".into(), "SVG".into()],
        keywords: vec![
            "tide".into(),
            "harbour".into(),
            "moon".into(),
            "CLI".into(),
            "charts".into(),
        ],
        must_haves: vec!["Rust".into()],
        ..Target::default()
    };
    [Target::default(), tailored]
        .iter()
        .map(|target| {
            nv_core::plan_tailor(&TailorInput {
                ws: &ws,
                target,
                versions: &[],
                settings: &settings,
                aliases: &aliases,
            })
            .doc
        })
        .collect()
}

fn assert_never_used(t: &TestHost, snap: &BankSnapshot, bullets: &[NoteBullet]) {
    assert!(!bullets.is_empty());
    for b in bullets {
        let plain = b.text.replace("**", "");
        let core = plain.replace("(verify)", "");
        assert!(
            !snap.view.bank.bullets.iter().any(|x| x.id == b.id
                || x.text.replace("**", "").replace("(verify)", "").trim() == core.trim()),
            "a proposed bullet is never banked: {}",
            b.text
        );
        for doc in resumes_now(t) {
            assert!(
                !doc_texts(&doc)
                    .iter()
                    .any(|x| x.replace("(verify)", "").trim() == core.trim()),
                "a proposed bullet never reaches a résumé: {}",
                b.text
            );
        }
    }
}

// ---------------------------------------------------------------- D6: two imports

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_import_adds_and_the_history_keeps_both() {
    let dir = temp();
    let files = temp();
    let a = resume_file(files.path(), "robin_vale_2024.pdf");
    let b = resume_file(files.path(), "robin_vale_2026.pdf");
    let t = host(dir.path(), agent(vec![resume_a(), resume_b()])).await;

    t.client
        .call::<methods::BankImportResume>(ImportResumeParams { path: a })
        .await
        .unwrap();
    let first = bank(&t).await;
    assert_eq!(first.view.notes.len(), 2);
    let history = &first.view.resume_imports;
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].notes_added, history[0].bullets_added),
        (2, 3),
        "{history:?}"
    );
    let kw = first.view.note("kestrel-works").unwrap().clone();
    assert!(kw.bullets.iter().all(|b| b.confirmed
        && b.origin
            == BulletOrigin::Resume {
                file: "robin_vale_2024.pdf".into()
            }));

    // Versions: one built on the job, one on something else.
    {
        let store = t.host.ctx.store().unwrap();
        let mk = |id: &str, note: &str| ResumeVersion {
            id: id.into(),
            template: "jake".into(),
            doc: ResumeDoc {
                experience: vec![ResumeEntry {
                    note_id: note.into(),
                    ..ResumeEntry::default()
                }],
                ..ResumeDoc::default()
            },
            approved_at: Some(t.host.ctx.now()),
            ..ResumeVersion::default()
        };
        store
            .upsert_version(&mk("v-kestrel", "kestrel-works"))
            .unwrap();
        store.upsert_version(&mk("v-other", "elsewhere")).unwrap();
    }

    t.client
        .call::<methods::BankImportResume>(ImportResumeParams { path: b })
        .await
        .unwrap();
    let snap = bank(&t).await;
    let v = snap.view;

    // The job merged: every distinct bullet kept, the new one added with its file, the held
    // title and dates kept, the empty summary filled, the tech added.
    let kw = v.note("kestrel-works").unwrap();
    let texts: Vec<&str> = kw.bullets.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(texts[0].starts_with("Built the **Rust** settlement"));
    assert_eq!(texts[1], "Ran the on-call rotation for the payments team");
    assert_eq!(texts[2], "Cut settlement time from two days to four hours");
    assert_eq!(
        kw.bullets[0].origin,
        BulletOrigin::Resume {
            file: "robin_vale_2024.pdf".into()
        },
        "a held bullet keeps its origin"
    );
    assert_eq!(
        kw.bullets[2].origin,
        BulletOrigin::Resume {
            file: "robin_vale_2026.pdf".into()
        }
    );
    assert!(kw.bullets.iter().all(|b| b.confirmed));
    assert_eq!(kw.role, "Backend Engineer", "a differing title is kept");
    assert_eq!(kw.dates, "2021 – Present");
    assert_eq!(kw.summary, "Payments backend.");
    assert!(kw.tech.iter().any(|t| t == "PostgreSQL"));

    // The internship at the same employer years before is its own job; the new employer too.
    let intern = v.note("kestrel-works-2").unwrap();
    assert_eq!(intern.dates, "Jun 2018 – Aug 2018");
    assert_eq!(intern.bullets.len(), 1);
    assert!(v.note("moss-pine-llc").is_some());

    // The project merged under its other spelling, the repeated bullet once.
    let tw = v.note("tidewatch").unwrap();
    assert_eq!(tw.bullets.len(), 2);
    assert_eq!(tw.bullets[1].text, "Added moon phase predictions");
    assert_eq!(tw.role, "Author");
    assert_eq!(v.notes.len(), 4, "nothing removed, nothing duplicated");

    // Jobs: the held one kept its title, two new ones.
    let jobs: Vec<(&str, &str)> = v
        .identity
        .experiences
        .iter()
        .map(|e| (e.id.as_str(), e.title.as_str()))
        .collect();
    assert_eq!(
        jobs,
        vec![
            ("kestrel-works", "Backend Engineer"),
            ("kestrel-works-2", "Engineering Intern"),
            ("moss-pine-llc", "Support Engineer"),
        ]
    );
    // The identity keeps what it had and fills what it lacked.
    assert_eq!(v.identity.name, "Robin Vale");
    assert_eq!(v.identity.location, "Olympia, WA");
    assert_eq!(v.identity.website, "vale.example");
    assert_eq!(v.identity.phone, "555-0142");
    assert_eq!(v.identity.education.len(), 1);
    assert_eq!(
        v.identity.coursework,
        vec!["Distributed Systems".to_string()]
    );

    // Two history rows, newest first, with what each merge added.
    let h = &v.resume_imports;
    assert_eq!(h.len(), 2);
    assert_eq!(h[0].file_name, "robin_vale_2026.pdf");
    assert_eq!((h[0].notes_added, h[0].bullets_added), (2, 4), "{h:?}");
    assert_eq!(h[1].file_name, "robin_vale_2024.pdf");
    assert_eq!((h[1].notes_added, h[1].bullets_added), (2, 3));
    assert_eq!(
        v.last_resume_import().unwrap().file_name,
        "robin_vale_2026.pdf"
    );

    // Skills from an import stay proposed.
    let pg = v.skills.iter().find(|s| s.id == "postgresql").unwrap();
    assert!(!pg.confirmed);

    // Every confirmed bullet is banked; the version on the changed job is stale, the other not.
    for n in &v.notes {
        for b in n.bullets.iter().filter(|b| b.verified) {
            assert!(
                v.bank.bullets.iter().any(|x| x.id == b.id),
                "{} banked",
                b.id
            );
        }
    }
    let ver = |id: &str| snap.versions.iter().find(|x| x.id == id).unwrap().stale;
    assert!(ver("v-kestrel"));
    assert!(!ver("v-other"));
    t.shutdown().await;
}

// ---------------------------------------------------------------- D7: a repository merges

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repository_named_like_a_project_merges_and_waits_for_confirmation() {
    if !git_available() {
        return;
    }
    let dir = temp();
    let files = temp();
    let a = resume_file(files.path(), "robin_vale_2024.pdf");
    let agent = agent(vec![resume_a()]);
    let t = host(dir.path(), agent.clone()).await;
    t.client
        .call::<methods::BankImportResume>(ImportResumeParams { path: a })
        .await
        .unwrap();

    // A repository whose folder is named like the résumé's project.
    let repo_dir = files.path().join("tide_watch");
    project_folder(&repo_dir, "# Tide Watch\nTide tables for small harbours.\n");
    git(&repo_dir, &["init", "-q"]);
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-q", "-m", "First tide table"]);

    let r = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: repo_dir.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    assert_eq!(r.merged_into.as_deref(), Some("tidewatch"));
    assert_eq!(r.source.note_id, "tidewatch");
    assert_eq!(r.source.head.len(), 40);
    let snap = bank(&t).await;
    assert_eq!(snap.view.notes.len(), 2, "no second project");
    let tw = snap.view.note("tidewatch").unwrap().clone();
    // The résumé's facts stay; the detected tech is added.
    assert_eq!(tw.role, "Author");
    assert_eq!(tw.summary, "Tide tables for small harbours.");
    assert_eq!(tw.dates, "2022");
    assert!(tw.tech.iter().any(|x| x == "Tokio"));
    assert_eq!(tw.bullets.len(), 3);
    assert!(tw.bullets[0].confirmed, "the résumé's bullet is untouched");
    let proposed: Vec<NoteBullet> = tw
        .bullets
        .iter()
        .filter(|b| !b.confirmed)
        .cloned()
        .collect();
    assert_eq!(proposed.len(), 2);
    for b in &proposed {
        assert_eq!(
            b.origin,
            BulletOrigin::Repo {
                source_id: r.source.id.clone()
            }
        );
    }
    assert_never_used(&t, &snap, &proposed);

    // Confirm one; it is the user's word now: eligible and banked.
    let snap = t
        .client
        .call::<methods::BankConfirmBullets>(BulletIdsParams {
            note_id: "tidewatch".into(),
            bullet_ids: vec![proposed[0].id.clone()],
        })
        .await
        .unwrap();
    let tw = snap.view.note("tidewatch").unwrap().clone();
    let kept = tw
        .bullets
        .iter()
        .find(|b| b.id == proposed[0].id)
        .unwrap()
        .clone();
    assert!(kept.confirmed && kept.verified);
    assert_eq!(
        kept.text, "Wrote a tide prediction CLI in Rust",
        "no (verify) marker"
    );
    assert!(snap.view.bank.bullets.iter().any(|b| b.id == kept.id));
    let still: Vec<NoteBullet> = tw
        .bullets
        .iter()
        .filter(|b| !b.confirmed)
        .cloned()
        .collect();
    assert_eq!(still.len(), 1);
    assert_never_used(&t, &snap, &still);

    // A changed repository: the confirmed bullet stays as it is, the unconfirmed proposal is
    // replaced by the new one.
    std::fs::write(repo_dir.join("src").join("moon.rs"), "fn moon() {}\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-q", "-m", "Moon phases"]);
    let synced = t
        .client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: r.source.id.clone(),
        })
        .await
        .unwrap();
    assert_ne!(synced.head, r.source.head);
    let snap = bank(&t).await;
    let tw = snap.view.note("tidewatch").unwrap().clone();
    let texts: Vec<&str> = tw.bullets.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert_eq!(texts[0], "Wrote a tide table generator for twelve harbours");
    assert_eq!(texts[1], "Wrote a tide prediction CLI in Rust");
    assert!(texts[2].starts_with("Published moon phase tables"));
    assert!(tw.bullets[1].confirmed);
    assert!(!tw.bullets[2].confirmed);
    assert!(!texts.iter().any(|x| x.contains("harbour charts")));
    assert_never_used(&t, &snap, &tw.bullets[2..]);

    // Confirm every remaining proposal (empty list).
    let snap = t
        .client
        .call::<methods::BankConfirmBullets>(BulletIdsParams {
            note_id: "tidewatch".into(),
            bullet_ids: vec![],
        })
        .await
        .unwrap();
    let tw = snap.view.note("tidewatch").unwrap();
    assert!(tw.bullets.iter().all(|b| b.confirmed && b.verified));
    assert_eq!(snap.repos.len(), 1);
    assert_eq!(snap.repos[0].note_id, "tidewatch");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repository_matching_nothing_makes_a_project_of_proposals() {
    let dir = temp();
    let files = temp();
    let t = host(dir.path(), agent(vec![resume_a()])).await;
    // No git at all; the README title matches nothing held (the bank is empty).
    let folder = files.path().join("harbour-lights");
    project_folder(&folder, "# Harbour Lights\nLighthouse schedules.\n");
    let r = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: folder.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    assert_eq!(r.merged_into, None);
    assert_eq!(r.source.note_id, "harbour-lights");
    let snap = bank(&t).await;
    let n = snap.view.note("harbour-lights").unwrap();
    assert_eq!(n.bullets.len(), 2);
    assert!(n.bullets.iter().all(|b| !b.confirmed));
    assert_never_used(&t, &snap, &n.bullets);
    t.shutdown().await;
}

// ---------------------------------------------------------------- D8: no history

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn folders_without_git_or_without_commits_connect() {
    let dir = temp();
    let files = temp();
    let agent = agent(vec![resume_a()]);
    // No résumé imported and no git author: neither is needed without history.
    let t = host(dir.path(), agent.clone()).await;

    let plain = files.path().join("moonrise");
    project_folder(&plain, "# Moonrise\nPhases of the moon.\n");
    let r = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: plain.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    assert_eq!(r.source.head, "", "no history: no head");
    assert!(r.source.last_synced.is_some());
    assert!(
        !plain.join(".git").exists(),
        "nothing is written into the folder"
    );
    let n = bank(&t).await.view.note(&r.source.note_id).unwrap().clone();
    // Round 4 correction (item 7): no commits, so the dates come from the files' first and
    // last change (all written just now: this month, still changing).
    assert!(n.dates.ends_with("Present"), "{}", n.dates);
    assert!(n.tech.iter().any(|x| x == "Tokio"));
    let runs = agent.run_count();

    // Unchanged files: no AI.
    let again = t
        .client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: r.source.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(again, r.source);
    assert_eq!(
        agent.run_count(),
        runs,
        "an unchanged folder is not summarised again"
    );
    // A changed README: summarised again.
    std::fs::write(plain.join("README.md"), "# Moonrise\nPhases and tides.\n").unwrap();
    t.client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: r.source.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(agent.run_count(), runs + 1);

    if git_available() {
        let empty = files.path().join("saltmarsh");
        project_folder(&empty, "# Saltmarsh\nA marsh survey tool.\n");
        git(&empty, &["init", "-q"]);
        let r = t
            .client
            .call::<methods::ReposConnect>(RepoConnectParams {
                source: empty.to_string_lossy().into_owned(),
                kind: nv_core::RepoKind::Local,
            })
            .await
            .unwrap();
        assert_eq!(r.source.head, "");
        assert_eq!(r.merged_into, None);
        assert!(bank(&t).await.view.note(&r.source.note_id).is_some());
    }
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repository_failures_are_sentences() {
    let dir = temp();
    let files = temp();
    let agent = agent(vec![resume_a()]);
    let t = host(dir.path(), agent.clone()).await;
    let connect = |source: String, kind: nv_core::RepoKind| {
        let c = t.client.clone();
        async move {
            c.call::<methods::ReposConnect>(RepoConnectParams { source, kind })
                .await
                .unwrap_err()
        }
    };

    let e = connect(
        files.path().join("missing").to_string_lossy().into_owned(),
        nv_core::RepoKind::Local,
    )
    .await;
    assert_eq!(e.code(), Some(ErrorCode::BadRequest));
    assert_eq!(message(&e), NO_FOLDER);
    assert_eq!(NO_FOLDER, "That folder does not exist on this PC.");

    let pictures = files.path().join("pictures");
    std::fs::create_dir_all(&pictures).unwrap();
    std::fs::write(pictures.join("harbour.png"), [0x89, b'P', b'N', b'G']).unwrap();
    let e = connect(
        pictures.to_string_lossy().into_owned(),
        nv_core::RepoKind::Local,
    )
    .await;
    assert_eq!(message(&e), NO_PROJECT_FILES);
    assert_eq!(
        NO_PROJECT_FILES,
        "That folder has no project files we can read."
    );

    // Never a network call: these links are refused before git runs.
    for link in [
        "ftp://code.example/robin/tidewatch.git",
        "tidewatch",
        "file:///C:/code",
    ] {
        let e = connect(link.into(), nv_core::RepoKind::Github).await;
        assert_eq!(message(&e), NOT_A_REPO_LINK, "{link}");
    }
    assert_eq!(
        NOT_A_REPO_LINK,
        "That link is not a repository we can read."
    );

    let e = connect("  ".into(), nv_core::RepoKind::Local).await;
    assert_eq!(message(&e), "Choose a folder or paste a repository link.");

    let e = t
        .client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: "repo-nope".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::NotFound));
    assert_eq!(message(&e), NOT_CONNECTED);

    // A connected folder that is later deleted.
    let gone = files.path().join("driftwood");
    project_folder(&gone, "# Driftwood\n");
    let r = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: gone.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    std::fs::remove_dir_all(&gone).unwrap();
    let e = t
        .client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: r.source.id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(message(&e), NO_FOLDER);

    // From a paired device, a folder on the host is refused, in a sentence.
    let e = nv_host::rpc::dispatch(
        &t.host.ctx,
        &Principal::Device("dev-1".into()),
        methods::ReposConnect::NAME,
        json!({ "source": "C:\\code", "kind": "local" }),
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(
        e.message,
        "A folder can be connected only on the PC it is on."
    );

    // Every message is a sentence: a capital first letter, a full stop, no tool output.
    for m in [NO_FOLDER, NO_PROJECT_FILES, NOT_A_REPO_LINK, NOT_CONNECTED] {
        assert!(
            m.chars().next().unwrap().is_uppercase() && m.ends_with('.'),
            "{m}"
        );
        assert!(!m.contains("fatal") && !m.contains("git rev-parse"), "{m}");
    }
    t.shutdown().await;
}

// ---------------------------------------------------------------- D10: bulk methods

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bulk_confirm_dismiss_and_bullet_edits() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let mut t = host(dir.path(), agent(vec![resume_a()])).await;
    let start = bank(&t).await;
    let proposed: Vec<String> = start
        .view
        .skills
        .iter()
        .filter(|s| !s.confirmed)
        .map(|s| s.id.clone())
        .collect();
    assert!(proposed.len() >= 3, "the demo bank proposes skills");
    let confirmed_before = start.view.skills.iter().filter(|s| s.confirmed).count();

    // Confirm one by id (an unknown id is passed over).
    let snap = t
        .client
        .call::<methods::BankConfirmSkills>(SkillIdsParams {
            ids: vec![proposed[0].clone(), "no-such-skill".into()],
        })
        .await
        .unwrap();
    assert!(
        snap.view
            .skills
            .iter()
            .find(|s| s.id == proposed[0])
            .unwrap()
            .confirmed
    );
    assert_eq!(
        snap.view.skills.iter().filter(|s| !s.confirmed).count(),
        proposed.len() - 1
    );
    // The window hears about it.
    tokio::time::timeout(WAIT, async {
        loop {
            match t.events.next().await {
                Some(StreamItem::Event(e)) if matches!(e.event, Event::BankUpdated(_)) => break,
                Some(_) => continue,
                None => panic!("event stream ended"),
            }
        }
    })
    .await
    .unwrap();

    // Dismiss one from a paired device, then every remaining proposal (empty list).
    let device = Principal::Device("dev-1".into());
    let v = nv_host::rpc::dispatch(
        &t.host.ctx,
        &device,
        methods::BankDismissSkills::NAME,
        json!({ "ids": [proposed[1]] }),
    )
    .await
    .unwrap();
    let snap: BankSnapshot = serde_json::from_value(v).unwrap();
    assert!(!snap.view.skills.iter().any(|s| s.id == proposed[1]));
    let snap = t
        .client
        .call::<methods::BankDismissSkills>(SkillIdsParams { ids: vec![] })
        .await
        .unwrap();
    assert!(
        snap.view.skills.iter().all(|s| s.confirmed),
        "every proposal dismissed"
    );
    assert_eq!(
        snap.view.skills.len(),
        confirmed_before + 1,
        "confirmed skills are never dismissed"
    );
    // Nothing left to confirm: an empty list changes nothing.
    let same = t
        .client
        .call::<methods::BankConfirmSkills>(SkillIdsParams { ids: vec![] })
        .await
        .unwrap();
    assert_eq!(same.view.skills, snap.view.skills);

    // Bullets: the demo bank has proposed bullets in at least one note.
    let note = snap
        .view
        .notes
        .iter()
        .find(|n| n.bullets.iter().filter(|b| !b.confirmed).count() >= 2)
        .unwrap()
        .clone();
    let props: Vec<&NoteBullet> = note.bullets.iter().filter(|b| !b.confirmed).collect();
    // From a paired device, by id.
    let v = nv_host::rpc::dispatch(
        &t.host.ctx,
        &device,
        methods::BankConfirmBullets::NAME,
        json!({ "noteId": note.id, "bulletIds": [props[0].id] }),
    )
    .await
    .unwrap();
    let snap: BankSnapshot = serde_json::from_value(v).unwrap();
    let n = snap.view.note(&note.id).unwrap();
    assert!(
        n.bullets
            .iter()
            .find(|b| b.id == props[0].id)
            .unwrap()
            .confirmed
    );
    assert!(
        !n.bullets
            .iter()
            .find(|b| b.id == props[1].id)
            .unwrap()
            .confirmed
    );
    assert!(snap.view.bank.bullets.iter().any(|b| b.id == props[0].id));
    // Every remaining one (empty list).
    let snap = t
        .client
        .call::<methods::BankConfirmBullets>(BulletIdsParams {
            note_id: note.id.clone(),
            bullet_ids: vec![],
        })
        .await
        .unwrap();
    assert!(
        snap.view
            .note(&note.id)
            .unwrap()
            .bullets
            .iter()
            .all(|b| b.confirmed)
    );

    // Remove one (from a device), and its banked copy goes with it.
    let target = props[1].id.clone();
    let v = nv_host::rpc::dispatch(
        &t.host.ctx,
        &device,
        methods::BankRemoveBullet::NAME,
        json!({ "noteId": note.id, "bulletId": target }),
    )
    .await
    .unwrap();
    let snap: BankSnapshot = serde_json::from_value(v).unwrap();
    assert!(
        !snap
            .view
            .note(&note.id)
            .unwrap()
            .bullets
            .iter()
            .any(|b| b.id == target)
    );
    assert!(!snap.view.bank.bullets.iter().any(|b| b.id == target));
    let e = t
        .client
        .call::<methods::BankRemoveBullet>(BulletIdParams {
            note_id: note.id.clone(),
            bullet_id: target,
        })
        .await
        .unwrap_err();
    assert_eq!(e.code(), Some(ErrorCode::NotFound));
    assert_eq!(message(&e), NO_BULLET);
    let e = t
        .client
        .call::<methods::BankConfirmBullets>(BulletIdsParams {
            note_id: "no-such-note".into(),
            bullet_ids: vec![],
        })
        .await
        .unwrap_err();
    assert_eq!(message(&e), NO_NOTE);

    // The window's bullet editor: a bullet added or edited through `UpsertNote` is the
    // user's and confirmed, whatever the client sent; an untouched one keeps its origin.
    let mut edited = snap.view.note(&note.id).unwrap().clone();
    let untouched = edited.bullets[0].clone();
    edited.bullets[1].text = format!("{} Twice a day.", edited.bullets[1].text);
    edited.bullets.push(NoteBullet {
        id: String::new(),
        text: "Wrote the runbook for the **export** service".into(),
        verified: false,
        confirmed: false,
        origin: BulletOrigin::Repo {
            source_id: "repo-x".into(),
        },
    });
    let snap = t
        .client
        .call::<methods::BankUpdate>(BankUpdateParams {
            patch: BankPatch::UpsertNote { note: edited },
        })
        .await
        .unwrap();
    let n = snap.view.note(&note.id).unwrap();
    assert_eq!(n.bullets[0], untouched);
    assert_eq!(n.bullets[1].origin, BulletOrigin::User);
    assert!(n.bullets[1].confirmed);
    let added = n.bullets.last().unwrap();
    assert!(!added.id.is_empty());
    assert_eq!(added.origin, BulletOrigin::User);
    assert!(added.confirmed && added.verified);
    assert!(snap.view.bank.bullets.iter().any(|b| b.id == added.id));
    t.shutdown().await;
}

// ---------------------------------------------------------------- rules reach the engine

#[test]
fn only_a_ranking_change_reranks() {
    let base = test_settings();
    assert!(
        !nv_host::reads::settings_rerank(&base, &base),
        "an unchanged save"
    );
    let mut assembly = base.clone();
    assembly.assembly.max_bullets_per_entry = 2;
    assembly.assembly.fill_page = false;
    assert!(
        !nv_host::reads::settings_rerank(&base, &assembly),
        "assembly applies from the next tailoring run"
    );
    let mut rules = base.clone();
    rules.match_rules.weights.title = 10;
    assert!(nv_host::reads::settings_rerank(&base, &rules));
    let mut gap = base.clone();
    gap.match_rules.experience_gap_years = None;
    assert!(nv_host::reads::settings_rerank(&base, &gap));
    let mut prefs = base.clone();
    prefs.preferences.roles.push("Platform Engineer".into());
    assert!(nv_host::reads::settings_rerank(&base, &prefs));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_assembly_change_marks_nothing_stale() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let t = host(dir.path(), agent(vec![resume_a()])).await;
    {
        let store = t.host.ctx.store().unwrap();
        store
            .upsert_version(&ResumeVersion {
                id: "v-1".into(),
                template: "jake".into(),
                approved_at: Some(t.host.ctx.now()),
                ..ResumeVersion::default()
            })
            .unwrap();
    }
    let mut s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    s.assembly.keep_current_jobs = false;
    s.match_rules.rule_out_levels = false;
    let saved = t
        .client
        .call::<methods::SettingsSet>(SettingsSetParams { settings: s })
        .await
        .unwrap();
    assert!(!saved.assembly.keep_current_jobs);
    assert!(!saved.match_rules.rule_out_levels);
    let snap = bank(&t).await;
    assert!(snap.versions.iter().all(|v| !v.stale));
    t.shutdown().await;
}
