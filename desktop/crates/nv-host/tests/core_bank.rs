//! Bank operations through the RPC surface: résumé import with a scripted Claude Code stand-in,
//! skills, a note edit marking versions stale, and a connected repository (sync skipped when
//! unchanged, dismissed proposals stay dismissed). Fictional data; a local git repository in a
//! temp folder.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use core_support::*;
use nv_agent::Task;
use nv_core::{
    ApplicationProfile, ResumeDoc, ResumeEntry, ResumeVersion, SkillCategory, SkillSource,
};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;
use nv_render::Renderer as _;
use serde_json::json;

fn import_output() -> serde_json::Value {
    json!({
        "identity": {
            "name": "Robin Vale",
            "phone": "555-0142",
            "email": "robin@vale.example",
            "website": "vale.example",
            "linkedin": "",
            "github": "code.example/robin-vale",
            "location": "Olympia, WA",
            "education": [{"school": "Cascade Tech", "degree": "B.S. Computer Science", "dates": "2016 – 2020", "location": "Olympia, WA"}],
            "coursework": ["Databases"]
        },
        "notes": [{
            "name": "Kestrel Works",
            "kind": "job",
            "role": "Backend Engineer",
            "dates": "2021 – Present",
            "location": "Remote",
            "link": "",
            "summary": "Payments backend.",
            "skills": ["Rust"],
            "tech": ["Rust", "PostgreSQL"],
            "domains": ["fintech"],
            "bullets": [
                "Built the **Rust** settlement service that clears 40,000 payouts a day",
                "Led the move to event sourcing (verify)"
            ]
        }],
        "skills": [
            {"name": "Rust", "category": "Languages", "aliases": []},
            {"name": "PostgreSQL", "category": "Database", "aliases": ["Postgres"]}
        ]
    })
}

fn summary_output() -> serde_json::Value {
    json!({
        "summary": "A command-line tide table for small harbours.",
        "role": "Author",
        "bullets": ["Wrote a tide prediction CLI in Rust"],
        "domains": ["maritime"]
    })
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
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn import_skills_notes_and_repositories() {
    let dir = temp();
    let files = temp();
    // A fictional résumé PDF with real text (the demo résumé through Typst).
    let ws = nv_core::demo::workspace();
    let pdf = nv_render::TypstRenderer::new(files.path().to_path_buf())
        .unwrap()
        .render(&ws.versions[0].doc, &nv_render::TemplateRef::jake())
        .unwrap()
        .pdf;
    let resume = files.path().join("robin_resume.pdf");
    std::fs::write(&resume, pdf).unwrap();

    let agent = ScriptedAgent::new(|spec| {
        Box::pin(async move {
            match spec.task {
                Task::ImportResume => {
                    assert!(
                        spec.effective_allowed_tools().is_empty(),
                        "a text task has no tools"
                    );
                    assert!(spec.mcp.is_none());
                    result(Some(import_output()), tokens(9_000))
                }
                Task::SummariseRepo => result(Some(summary_output()), tokens(700)),
                other => panic!("unexpected task {other:?}"),
            }
        })
    });
    let t = start_host(
        dir.path(),
        Inject {
            claude: Some(Inject::signed_in_claude()),
            agent: Some(agent.clone()),
            feed: Some(Arc::new(nv_feed::FakeFeed::default())),
            browser: Some(BrowserChoice::Custom(MultiFake::new(greenhouse_like()))),
            renderer: None,
            tuning: Some(quick()),
        },
    )
    .await;

    // Import.
    t.client
        .call::<methods::BankImportResume>(ImportResumeParams {
            path: resume.to_string_lossy().into_owned(),
        })
        .await
        .unwrap();
    let bank = t.client.call::<methods::BankGet>(Empty {}).await.unwrap();
    assert_eq!(bank.view.identity.name, "Robin Vale");
    assert_eq!(bank.view.identity.experiences.len(), 1);
    assert_eq!(
        bank.view.profile,
        ApplicationProfile::default(),
        "never filled from a résumé"
    );
    let note = bank
        .view
        .notes
        .iter()
        .find(|n| n.id == "kestrel-works")
        .unwrap();
    assert!(note.bullets[0].verified);
    assert!(
        !note.bullets[1].verified,
        "an inferred bullet stays unconfirmed"
    );
    let rust = bank.view.skills.iter().find(|s| s.id == "rust").unwrap();
    assert!(!rust.confirmed, "imported skills wait for the user");
    assert_eq!(rust.sources, vec![SkillSource::Resume]);
    assert!(
        bank.view
            .bank
            .themes
            .iter()
            .any(|th| th.id == "kestrel-works"),
        "seeded"
    );
    assert_eq!(
        bank.view.last_resume_import().unwrap().file_name,
        "robin_resume.pdf"
    );
    let usage = t.client.call::<methods::UsageGet>(Empty {}).await.unwrap();
    assert_eq!(
        usage.total.by_step.get("importResume").map(|u| u.input),
        Some(9_000)
    );
    let runs = std::fs::read_dir(dir.path().join("runs")).unwrap().count();
    assert_eq!(runs, 0, "the run folder is removed");

    // Skills.
    let r = t
        .client
        .call::<methods::SkillsConfirm>(SkillConfirmParams {
            skill_id: "rust".into(),
            confirmed: true,
        })
        .await
        .unwrap();
    assert!(r.confirmed);
    let tf = t
        .client
        .call::<methods::SkillsAdd>(SkillAddParams {
            name: "Terraform".into(),
            category: None,
            aliases: vec![],
        })
        .await
        .unwrap();
    assert_eq!(tf.category, SkillCategory::ToolsPlatforms);
    assert!(tf.confirmed && tf.sources == vec![SkillSource::User]);
    let pg = t
        .client
        .call::<methods::SkillsAdd>(SkillAddParams {
            name: "PostgreSQL".into(),
            category: None,
            aliases: vec!["Postgres".into()],
        })
        .await
        .unwrap();
    assert_eq!(pg.category, SkillCategory::Database);
    assert!(pg.confirmed);
    assert!(pg.sources.contains(&SkillSource::Resume) && pg.sources.contains(&SkillSource::User));

    // A note edit marks the versions built on it stale (and only those).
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
    let mut edited = note.clone();
    edited.summary = "Payments and payouts backend.".into();
    let snap = t
        .client
        .call::<methods::BankUpdate>(BankUpdateParams {
            patch: BankPatch::UpsertNote { note: edited },
        })
        .await
        .unwrap();
    let v = |id: &str| snap.versions.iter().find(|v| v.id == id).unwrap().clone();
    assert!(v("v-kestrel").stale);
    assert!(!v("v-other").stale);

    // Answers.
    let a = t
        .client
        .call::<methods::AnswersSet>(AnswersSetParams {
            answer: nv_core::LibraryAnswer {
                question: "What's your notice period?".into(),
                answer: "Two weeks".into(),
                confirmed: true,
                ..Default::default()
            },
            remove: false,
        })
        .await
        .unwrap();
    assert!(!a.id.is_empty());
    assert_eq!(a.question_norm, "what is your notice period");

    if !git_available() {
        eprintln!("SKIPPED the repository part: git was not found");
        t.shutdown().await;
        return;
    }
    // A local repository.
    let repo_dir = files.path().join("tidewatch");
    std::fs::create_dir_all(repo_dir.join("src")).unwrap();
    std::fs::write(
        repo_dir.join("Cargo.toml"),
        "[package]\nname = \"tidewatch\"\nversion = \"0.1.0\"\n\n[dependencies]\ntokio = \"1\"\nserde = \"1\"\naxum = \"0.8\"\n",
    )
    .unwrap();
    std::fs::write(
        repo_dir.join("README.md"),
        "# Tidewatch\nTide tables for small harbours.\n",
    )
    .unwrap();
    for f in ["main.rs", "tide.rs", "harbour.rs"] {
        std::fs::write(repo_dir.join("src").join(f), "fn main() {}\n").unwrap();
    }
    git(&repo_dir, &["init", "-q"]);
    git(&repo_dir, &["config", "user.email", "robin@vale.example"]);
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-q", "-m", "First tide table"]);

    let repo = t
        .client
        .call::<methods::ReposConnect>(RepoConnectParams {
            source: repo_dir.to_string_lossy().into_owned(),
            kind: nv_core::RepoKind::Local,
        })
        .await
        .unwrap();
    assert_eq!(repo.merged_into, None, "a new project");
    let repo = repo.source;
    assert_eq!(repo.head.len(), 40);
    assert_eq!(
        agent
            .tasks()
            .iter()
            .filter(|t| **t == Task::SummariseRepo)
            .count(),
        1
    );
    let bank = t.client.call::<methods::BankGet>(Empty {}).await.unwrap();
    let rnote = bank
        .view
        .notes
        .iter()
        .find(|n| n.id == repo.note_id)
        .unwrap();
    assert!(
        rnote
            .bullets
            .iter()
            .all(|b| !b.verified && b.text.contains("(verify)"))
    );
    assert!(rnote.tech.iter().any(|t| t == "Tokio"));
    let tokio_skill = bank
        .view
        .skills
        .iter()
        .find(|s| s.name == "Tokio")
        .unwrap()
        .clone();
    assert!(!tokio_skill.confirmed, "a repository skill is a proposal");
    assert_eq!(
        tokio_skill.sources,
        vec![SkillSource::Repo {
            note_id: repo.note_id.clone()
        }]
    );
    let rust = bank.view.skills.iter().find(|s| s.id == "rust").unwrap();
    assert!(rust.confirmed, "a confirmed skill stays confirmed");
    assert!(rust.sources.contains(&SkillSource::Repo {
        note_id: repo.note_id.clone()
    }));

    // Unchanged head: no scan, no AI.
    let before = agent.run_count();
    let again = t
        .client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: repo.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(again.head, repo.head);
    assert_eq!(
        agent.run_count(),
        before,
        "zero agent calls on an unchanged repository"
    );

    // Dismiss a proposal; a changed repository does not propose it again.
    // Round 5: repository connect reads the one dependency table (`nv_import::deps`), which
    // names Axum and not Serde (a library, not a skill): the proposal to dismiss is Axum.
    assert!(!bank.view.skills.iter().any(|s| s.name == "Serde"));
    let serde_skill = bank
        .view
        .skills
        .iter()
        .find(|s| s.name == "Axum")
        .unwrap()
        .clone();
    t.client
        .call::<methods::SkillsDismiss>(SkillIdParams {
            skill_id: serde_skill.id.clone(),
        })
        .await
        .unwrap();
    let err = t
        .client
        .call::<methods::SkillsDismiss>(SkillIdParams {
            skill_id: "rust".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(
        err.code(),
        Some(ErrorCode::Conflict),
        "a confirmed skill is removed, not dismissed"
    );
    std::fs::write(repo_dir.join("src").join("moon.rs"), "fn moon() {}\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-q", "-m", "Moon phases"]);
    let synced = t
        .client
        .call::<methods::ReposSync>(RepoIdParams {
            repo_id: repo.id.clone(),
        })
        .await
        .unwrap();
    assert_ne!(synced.head, repo.head);
    assert_eq!(
        agent.run_count(),
        before + 1,
        "a changed repository is summarised again"
    );
    let bank = t.client.call::<methods::BankGet>(Empty {}).await.unwrap();
    assert!(
        !bank.view.skills.iter().any(|s| s.id == serde_skill.id),
        "a dismissed proposal does not come back"
    );
    assert!(bank.view.skills.iter().any(|s| s.name == "Tokio"));
    t.client
        .call::<methods::ReposRemove>(RepoIdParams { repo_id: repo.id })
        .await
        .unwrap();
    let bank = t.client.call::<methods::BankGet>(Empty {}).await.unwrap();
    assert!(bank.repos.is_empty());
    assert!(
        bank.view.notes.iter().any(|n| n.id == repo.note_id),
        "the note stays"
    );
    t.shutdown().await;
}

const TEMPLATE: &str = r#"#let doc = sys.inputs.doc
#set page(paper: "us-letter", margin: 0.6in)
#set text(size: 10pt)
#text(size: 16pt)[#doc.name]
#for e in doc.experience [
  #block[#e.heading #h(1fr) #e.dates]
]
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rebuilt_template_is_previewed_then_approved() {
    let dir = temp();
    let files = temp();
    seed(dir.path(), &test_settings());
    let original = files.path().join("my_layout.txt");
    std::fs::write(
        &original,
        "Sam Ridley\nsam@ridley.example\nExperience\nHarbor Labs, Engineer, 2022 to now\nShipped the tide sensor network firmware\n",
    )
    .unwrap();
    let agent = ScriptedAgent::new(|spec| {
        Box::pin(async move {
            assert_eq!(spec.task, Task::RebuildTemplate);
            assert!(spec.effective_allowed_tools().is_empty());
            result(Some(json!({ "typstSource": TEMPLATE })), tokens(4_000))
        })
    });
    let t = start_host(
        dir.path(),
        Inject {
            claude: Some(Inject::signed_in_claude()),
            agent: Some(agent.clone()),
            feed: Some(Arc::new(nv_feed::FakeFeed::default())),
            browser: Some(BrowserChoice::Custom(MultiFake::new(greenhouse_like()))),
            renderer: None,
            tuning: Some(quick()),
        },
    )
    .await;
    let preview = t
        .client
        .call::<methods::BankRebuildTemplate>(RebuildTemplateParams {
            path: original.to_string_lossy().into_owned(),
            confirm: false,
        })
        .await
        .unwrap();
    assert!(preview.template_id.starts_with("tpl-"));
    // Typst draws the rebuilt layout's first page; there is no rasteriser for the original, so
    // its picture is empty and its path is given instead (with the preview PDF's).
    assert_eq!(&preview.rebuilt_png.0[..4], &[0x89, b'P', b'N', b'G']);
    assert!(preview.original_png.0.is_empty());
    assert_eq!(
        preview.original_path.as_deref(),
        Some(original.to_string_lossy().as_ref())
    );
    let preview_pdf = std::path::PathBuf::from(preview.preview_path.clone().unwrap());
    assert!(preview_pdf.is_file());
    assert_eq!(&std::fs::read(&preview_pdf).unwrap()[..4], b"%PDF");
    let templates = dir.path().join("templates");
    assert!(
        templates
            .join(format!("{}.typ", preview.template_id))
            .is_file()
    );
    assert!(
        templates
            .join(format!("{}.preview.pdf", preview.template_id))
            .is_file()
    );
    // Stored, not active.
    let s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    assert_eq!(s.template, "jake");
    let s = t
        .client
        .call::<methods::BankApproveTemplate>(ApproveTemplateParams {
            template_id: preview.template_id.clone(),
            full_line_bullets: true,
        })
        .await
        .unwrap();
    assert_eq!(s.template, preview.template_id);
    // The choice travels with the template every render uses.
    let tref = nv_host::run::tailor::template_ref(&t.host.ctx, &s.template);
    assert!(tref.full_line_bullets);
    assert_eq!(tref.id, preview.template_id);
    assert!(!nv_host::run::tailor::template_ref(&t.host.ctx, "jake").full_line_bullets);
    let err = t
        .client
        .call::<methods::BankApproveTemplate>(ApproveTemplateParams {
            template_id: "../escape".into(),
            full_line_bullets: false,
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));
    t.shutdown().await;
}
