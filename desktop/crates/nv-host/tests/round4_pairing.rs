//! Round 4 correction (item 2): a job in the bank always has its line in the identity's jobs
//! list, so it can reach a résumé. One host function (`services::bank::keep_jobs_paired`) ends
//! every write path (import, repository connect, `UpsertNote`, `RemoveNote`, identity patch),
//! and a database in the damaged shape an earlier version left (a job note with no line: its
//! second import replaced the identity) is repaired when the host opens it, idempotently.
//! Item 7: a connected folder's project is named, described and dated from its files.
//!
//! Fictional data only; project folders in temp folders; the scripted stand-in answers every
//! Claude Code run and every host stays offline.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::path::Path;
use std::sync::Arc;

use core_support::*;
use nv_agent::Task;
use nv_core::{
    BulletOrigin, ExperienceEntry, NoteBullet, NoteKind, NoteSource, ProjectNote, Skill,
    SkillCategory, SkillSource, SourceKind, Timestamp,
};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;
use nv_render::Renderer as _;
use serde_json::json;

/// Five different accomplishments (not wordings of one, which the assembly keeps one of).
const QUILLON_BULLETS: [&str; 5] = [
    "Moved the nightly sales report onto the streaming pipeline.",
    "Cut the warehouse dashboard's load time from nine seconds to two.",
    "Wrote the on-call guide the support desk still follows.",
    "Replaced three cron scripts with one scheduled job and its alerts.",
    "Mentored two interns through their first production release.",
];

/// A current job whose note has five confirmed bullets (the damaged shape: no job line).
fn quillon() -> ProjectNote {
    ProjectNote {
        id: "quillon-labs".into(),
        name: "Quillon Labs".into(),
        kind: NoteKind::Job,
        role: "Data Engineer".into(),
        dates: "Feb 2025 – Present".into(),
        link: "quillon.example".into(),
        bullets: (1..=5)
            .map(|i| NoteBullet {
                id: format!("quillon-labs-{i}"),
                text: QUILLON_BULLETS[i - 1].to_string(),
                verified: true,
                confirmed: true,
                origin: BulletOrigin::Resume {
                    file: "vale_resume.pdf".into(),
                },
            })
            .collect(),
        source: NoteSource {
            kind: SourceKind::Import,
            reference: "imported resume".into(),
            last_synced: None,
        },
        ..ProjectNote::default()
    }
}

fn line_for<'a>(snap: &'a BankSnapshot, id: &str) -> Option<&'a ExperienceEntry> {
    snap.view.identity.experiences.iter().find(|e| e.id == id)
}

/// Write the damage straight into the store: a job note without its line.
fn damage(store: &nv_store::Store) {
    store.upsert_note(&quillon(), Timestamp::now()).unwrap();
    assert!(
        !store
            .identity()
            .unwrap()
            .experiences
            .iter()
            .any(|e| e.id == "quillon-labs")
    );
}

fn resume() -> serde_json::Value {
    json!({
        "identity": {
            "name": "Robin Vale", "phone": "555-0142", "email": "robin@vale.example",
            "website": "", "linkedin": "", "github": "", "location": "Olympia, WA",
            "education": [], "coursework": []
        },
        "notes": [{
            "name": "Kestrel Works", "kind": "job", "role": "Backend Engineer",
            "dates": "2021 – 2024", "location": "Remote", "link": "", "summary": "",
            "skills": [], "tech": [], "domains": [],
            "bullets": ["Built the settlement service that clears 40,000 payouts a day"]
        }],
        "skills": [
            {"name": "Rust", "category": "Languages", "aliases": []},
            {"name": "Observability", "category": "Tools/Platforms", "aliases": []}
        ]
    })
}

fn agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(move |spec| {
        Box::pin(async move {
            match spec.task {
                Task::ImportResume => result(Some(resume()), tokens(1_000)),
                // No text, as the sandbox's stand-in: the project's facts come from its files.
                Task::SummariseRepo => result(None, tokens(10)),
                other => panic!("unexpected task {other:?}"),
            }
        })
    })
}

async fn host(dir: &Path) -> TestHost {
    start_host(
        dir,
        Inject {
            claude: Some(Inject::signed_in_claude()),
            agent: Some(agent()),
            feed: Some(Arc::new(nv_feed::FakeFeed::default())),
            browser: Some(BrowserChoice::Custom(MultiFake::new(greenhouse_like()))),
            renderer: None,
            tuning: Some(quick()),
        },
    )
    .await
}

async fn bank(t: &TestHost) -> BankSnapshot {
    t.client.call::<methods::BankGet>(Empty {}).await.unwrap()
}

async fn patch(t: &TestHost, patch: BankPatch) -> BankSnapshot {
    t.client
        .call::<methods::BankUpdate>(BankUpdateParams { patch })
        .await
        .unwrap()
}

/// A fictional project folder without git, named `kelp-notes`.
fn folder(dir: &Path, readme: &str) {
    std::fs::create_dir_all(dir.join("kelp")).unwrap();
    std::fs::write(
        dir.join("pyproject.toml"),
        "[project]\nname = \"kelp-notes\"\ndescription = \"Search for a folder of notes.\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("README.md"), readme).unwrap();
    std::fs::write(dir.join("kelp").join("index.py"), "print('kelp')\n").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_database_is_repaired_at_open_and_the_repair_is_idempotent() {
    let dir = temp();
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        damage(&store);
        // A proposed topic and a confirmed one.
        for (name, confirmed) in [("Observability", false), ("Distributed Systems", true)] {
            store
                .upsert_skill(&Skill {
                    id: nv_core::skills::skill_id(name),
                    name: name.into(),
                    aliases: Vec::new(),
                    category: SkillCategory::ToolsPlatforms,
                    sources: vec![SkillSource::Resume],
                    confirmed,
                })
                .unwrap();
        }
    }
    let t = host(dir.path()).await;
    let snap = bank(&t).await;
    let line = line_for(&snap, "quillon-labs").expect("paired at open");
    assert_eq!(line.company, "Quillon Labs");
    assert_eq!(line.title, "Data Engineer");
    assert_eq!(line.dates, "Feb 2025 – Present");
    assert_eq!(line.link, "quillon.example");
    // The proposed topic is withdrawn; the user's own confirmed one stays.
    assert!(!snap.view.skills.iter().any(|s| s.name == "Observability"));
    assert!(
        snap.view
            .skills
            .iter()
            .any(|s| s.name == "Distributed Systems")
    );
    // The job reaches a résumé now (four of its five bullets, the cap).
    {
        let store = t.host.ctx.store().unwrap();
        let ws = store.workspace_view().unwrap();
        let aliases = nv_core::AliasTable::with_skills(&ws.skills);
        let target = nv_core::Target::default();
        let settings = nv_core::Settings::default();
        let plan = nv_core::plan_tailor(&nv_core::TailorInput {
            ws: &ws,
            target: &target,
            versions: &[],
            settings: &settings,
            aliases: &aliases,
        });
        let e = plan
            .doc
            .experience
            .iter()
            .find(|e| e.note_id == "quillon-labs")
            .expect("the job is on the page");
        assert_eq!(e.bullets.len(), 4);
    }
    t.shutdown().await;
    // A second open changes nothing.
    let t = host(dir.path()).await;
    let again = bank(&t).await;
    assert_eq!(
        again.view.identity.experiences, snap.view.identity.experiences,
        "idempotent"
    );
    {
        let mut store = t.host.ctx.store().unwrap();
        let r = nv_host::services::bank::repair_bank(&mut store, Timestamp::now()).unwrap();
        assert_eq!(r, nv_host::services::bank::BankRepair::default());
    }
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_write_path_keeps_job_notes_and_job_lines_paired() {
    let dir = temp();
    let files = temp();
    let t = host(dir.path()).await;

    // Import: the import pairs its own jobs and any held job without a line.
    damage(&t.host.ctx.store().unwrap());
    let pdf = {
        let ws = nv_core::demo::workspace();
        let pdf = nv_render::TypstRenderer::new(files.path().to_path_buf())
            .unwrap()
            .render(&ws.versions[0].doc, &nv_render::TemplateRef::jake())
            .unwrap()
            .pdf;
        let p = files.path().join("vale_resume.pdf");
        std::fs::write(&p, pdf).unwrap();
        p.to_string_lossy().into_owned()
    };
    t.client
        .call::<methods::BankImportResume>(ImportResumeParams { path: pdf })
        .await
        .unwrap();
    let snap = bank(&t).await;
    assert!(line_for(&snap, "quillon-labs").is_some(), "import");
    assert!(
        line_for(&snap, "kestrel-works").is_some(),
        "import's own job"
    );
    // A topic the import proposed is not offered as a skill.
    assert!(!snap.view.skills.iter().any(|s| s.name == "Observability"));
    assert!(snap.view.skills.iter().any(|s| s.name == "Rust"));

    // Repository connect.
    {
        let store = t.host.ctx.store().unwrap();
        let mut id = store.identity().unwrap();
        id.experiences.retain(|e| e.id != "quillon-labs");
        store.set_identity(&id, Timestamp::now()).unwrap();
    }
    let repo_dir = files.path().join("kelp-notes");
    folder(&repo_dir, "Notes, searchable.\n");
    t.client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: repo_dir.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    let snap = bank(&t).await;
    assert!(line_for(&snap, "quillon-labs").is_some(), "repos.connect");

    // UpsertNote: a job added by hand gets its line.
    let mut hand = quillon();
    hand.id = "brindle-co".into();
    hand.name = "Brindle Co".into();
    hand.dates = "2019 – 2020".into();
    hand.bullets.truncate(1);
    hand.bullets[0].id = String::new();
    let snap = patch(&t, BankPatch::UpsertNote { note: hand }).await;
    let line = line_for(&snap, "brindle-co").expect("UpsertNote");
    assert_eq!(line.company, "Brindle Co");
    assert_eq!(line.dates, "2019 – 2020");

    // Identity patch: a jobs list sent without a job whose note is held keeps that job.
    let mut identity = snap.view.identity.clone();
    identity.experiences.retain(|e| e.id != "brindle-co");
    identity.phone = "555-0199".into();
    let snap = patch(&t, BankPatch::Identity { identity }).await;
    assert_eq!(snap.view.identity.phone, "555-0199");
    assert!(line_for(&snap, "brindle-co").is_some(), "identity patch");

    // RemoveNote: a removed job takes its line with it; the others stay paired.
    let snap = patch(
        &t,
        BankPatch::RemoveNote {
            note_id: "brindle-co".into(),
        },
    )
    .await;
    assert!(line_for(&snap, "brindle-co").is_none(), "RemoveNote");
    assert!(snap.view.note("brindle-co").is_none());
    for n in snap.view.notes.iter().filter(|n| n.kind == NoteKind::Job) {
        assert!(line_for(&snap, &n.id).is_some(), "{} paired", n.id);
    }
    // Every job line has its note, every job note its line.
    for e in &snap.view.identity.experiences {
        assert!(snap.view.note(&e.id).is_some(), "{} has a note", e.id);
    }
    t.shutdown().await;
}

/// Item 7: a connected folder's project is named from its README's first heading, else from
/// the folder name made readable; described from the README's first paragraph, else the
/// manifest; dated from its files' first and last change.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connected_folder_is_named_described_and_dated_from_its_files() {
    let dir = temp();
    let files = temp();
    let t = host(dir.path()).await;

    // No heading: the folder name made readable; the README's paragraph describes it.
    let a = files.path().join("kelp-notes");
    folder(
        &a,
        "A local search for a folder of [Markdown](https://md.example) notes.\n",
    );
    let r = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: a.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    let snap = bank(&t).await;
    let n = snap.view.note(&r.source.note_id).unwrap();
    assert_eq!(n.name, "Kelp Notes");
    assert_eq!(n.summary, "A local search for a folder of Markdown notes.");
    // Files written just now: this month, still changing.
    let now = Timestamp::now().inner().date();
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let this_month = format!(
        "{} {}",
        months[(u8::from(now.month()) as usize) - 1],
        now.year()
    );
    assert!(
        n.dates == this_month
            || n.dates == format!("{this_month} – Present")
            || n.dates == "Present",
        "{}",
        n.dates
    );
    assert!(!n.dates.is_empty());

    // A heading names it; the manifest describes it when the README has no paragraph.
    let b = files.path().join("tide_chart");
    folder(
        &b,
        "# Harbour Tide Chart\n\n## Install\n\n```\npip install .\n```\n",
    );
    let r = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: b.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    let snap = bank(&t).await;
    let n = snap.view.note(&r.source.note_id).unwrap();
    assert_eq!(n.name, "Harbour Tide Chart");
    assert_eq!(n.summary, "Search for a folder of notes.");
    t.shutdown().await;
}
