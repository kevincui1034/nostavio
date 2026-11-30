//! Round 5, area C: the one AI gate (`nostavio-round5-build.md` §2.4, §3 C). Through the host:
//! the résumé fallback and draft bullets ask (refused with `gate: "ask"` until `confirm`), run,
//! or say what happens instead; the round 4 requests run at `Follow` and are refused at `Never`;
//! in a run, unknown fields at `Never` become questions with the reason in the log and at `Ask`
//! raise one question before Claude runs; draft bullets send fact cards and names only (checked
//! on the prompt the stand-in receives) and store unconfirmed `(verify)` proposals; `ai_use.get`
//! counts today's runs and tokens per use. (Every call in every position under both answer
//! modes is the gate's unit test, `services::ai_use::tests`.)
//!
//! Fictional data only; every host stays offline; Claude Code is the scripted stand-in.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;
mod import_support;

use std::sync::{Arc, Mutex};

use core_support::*;
use import_support::*;
use nv_agent::Task;
use nv_browser::FieldKind;
use nv_core::{
    AiPosition, AiUse, AiUseKind, AnswerMode, AppStatus, FormQuestionType as T, ImportSource,
    NeedKind, NoteKind,
};
use nv_host::services::ai_use::{ASK_NO, ASK_YES};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;
use serde_json::json;

fn resume_output() -> serde_json::Value {
    json!({
        "identity": {
            "name": "Robin Vale", "phone": "555-0142", "email": "robin@vale.example",
            "website": "", "linkedin": "", "github": "", "location": "Olympia, WA",
            "education": [], "coursework": []
        },
        "notes": [{
            "name": "Kestrel Works", "kind": "job", "role": "Backend Engineer",
            "dates": "2021 – Present", "location": "Remote", "link": "", "summary": "",
            "skills": ["Rust"], "tech": [], "domains": [],
            "bullets": ["Ran the on-call rotation for the payments team"]
        }],
        "skills": [{"name": "Rust", "category": "Languages", "aliases": []}]
    })
}

/// Answers the résumé import and draft bullets; records every prompt.
fn agent(prompts: Arc<Mutex<Vec<(Task, String)>>>) -> Arc<ScriptedAgent> {
    ScriptedAgent::new(move |spec| {
        let prompts = prompts.clone();
        Box::pin(async move {
            prompts
                .lock()
                .unwrap()
                .push((spec.task, spec.prompt.clone()));
            match spec.task {
                Task::ImportResume => result(Some(resume_output()), tokens(1_200)),
                Task::DraftBullets => {
                    let start = spec.prompt.find(nv_agent::tasks::DATA_OPEN).unwrap()
                        + nv_agent::tasks::DATA_OPEN.len();
                    let end = spec.prompt.find(nv_agent::tasks::DATA_CLOSE).unwrap();
                    let input: serde_json::Value =
                        serde_json::from_str(spec.prompt[start..end].trim()).unwrap();
                    let projects: Vec<serde_json::Value> = input["projects"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|p| {
                            json!({
                                "noteId": p["noteId"],
                                "bullets": [format!("Built {} as a small tool", p["name"].as_str().unwrap())]
                            })
                        })
                        .collect();
                    result(Some(json!({ "projects": projects })), tokens(300))
                }
                _ => result(None, tokens(1)),
            }
        })
    })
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

async fn set_use(t: &TestHost, kind: AiUseKind, pos: AiPosition) {
    let mut v = t.client.call::<methods::AiUseGet>(Empty {}).await.unwrap();
    v.ai_use.set(kind, pos);
    let after = t
        .client
        .call::<methods::AiUseSet>(AiUseSetParams { ai_use: v.ai_use })
        .await
        .unwrap();
    assert_eq!(after.ai_use.position(kind), pos);
}

fn gate_of(e: ClientError) -> (ErrorCode, String, String) {
    let p = remote(e);
    let d = p.data.clone().unwrap_or_default();
    (
        p.code,
        d["aiUse"].as_str().unwrap_or_default().to_string(),
        d["gate"].as_str().unwrap_or_default().to_string(),
    )
}

fn fallback(path: &str, confirm: bool) -> ImportAiParams {
    ImportAiParams {
        file: "cv.txt".into(),
        path: Some(path.to_string()),
        upload: None,
        confirm,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_resume_fallback_asks_runs_or_says_why_not() {
    let dir = temp();
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let a = agent(prompts.clone());
    let t = host(dir.path(), a.clone()).await;
    // A fictional résumé PDF (the demo résumé through Typst): round 4's extraction reads PDF
    // and DOCX.
    let cv = {
        use nv_render::Renderer as _;
        let ws = nv_core::demo::workspace();
        let pdf = nv_render::TypstRenderer::new(dir.path().to_path_buf())
            .unwrap()
            .render(&ws.versions[0].doc, &nv_render::TemplateRef::jake())
            .unwrap()
            .pdf;
        let path = dir.path().join("cv.pdf");
        std::fs::write(&path, pdf).unwrap();
        path.to_string_lossy().into_owned()
    };

    // Follow under "Ask me": asked first.
    let e = t
        .client
        .call::<methods::ImportReadWithAi>(fallback(&cv, false))
        .await
        .unwrap_err();
    assert_eq!(
        gate_of(e),
        (ErrorCode::Conflict, "importFallback".into(), "ask".into())
    );
    assert_eq!(a.run_count(), 0);
    // Confirmed: one run, the same task as round 4, as a batch.
    let b = t
        .client
        .call::<methods::ImportReadWithAi>(fallback(&cv, true))
        .await
        .unwrap();
    assert_eq!(a.tasks(), [Task::ImportResume]);
    assert_eq!(
        b.source,
        ImportSource::Resume {
            file: "cv.txt".into()
        }
    );
    assert_eq!(b.entries.len(), 1);
    assert!(b.identity.iter().any(|f| f.field == "email"));
    // Never: refused with what happens instead; no run.
    set_use(&t, AiUseKind::ImportFallback, AiPosition::Never).await;
    let e = t
        .client
        .call::<methods::ImportReadWithAi>(fallback(&cv, true))
        .await
        .unwrap_err();
    assert_eq!(
        gate_of(e),
        (ErrorCode::Conflict, "importFallback".into(), "skip".into())
    );
    // The round 4 request at Never: refused too.
    let e = t
        .client
        .call::<methods::BankImportResume>(ImportResumeParams { path: cv.clone() })
        .await
        .unwrap_err();
    assert_eq!(gate_of(e).2, "skip");
    // Automatic: no question.
    set_use(&t, AiUseKind::ImportFallback, AiPosition::Automatic).await;
    t.client
        .call::<methods::ImportReadWithAi>(fallback(&cv, false))
        .await
        .unwrap();
    // Follow under "Automatic": no question either.
    set_use(&t, AiUseKind::ImportFallback, AiPosition::Follow).await;
    let mut s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    s.answers = AnswerMode::Automatic;
    t.client
        .call::<methods::SettingsSet>(SettingsSetParams { settings: s })
        .await
        .unwrap();
    t.client
        .call::<methods::ImportReadWithAi>(fallback(&cv, false))
        .await
        .unwrap();
    assert_eq!(a.run_count(), 3);
    // Today's count and tokens per use.
    let v = t.client.call::<methods::AiUseGet>(Empty {}).await.unwrap();
    let today = v
        .today
        .iter()
        .find(|x| x.kind == AiUseKind::ImportFallback)
        .unwrap();
    assert_eq!((today.runs, today.tokens), (3, 3_600));
    assert_eq!(v.today.len(), AiUseKind::ALL.len());
    assert_eq!(v.answers, AnswerMode::Automatic);
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn draft_bullets_send_fact_cards_only_and_stay_unconfirmed() {
    let dir = temp();
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let a = agent(prompts.clone());
    let t = host(dir.path(), a.clone()).await;
    let home = dir.path().join("profile");
    copy_tree(&fixtures().join("projects/tree"), &home);
    t.host.ctx.services.import.use_profile_root(home.clone());
    let found = t
        .client
        .call::<methods::ImportFindProjects>(Empty {})
        .await
        .unwrap();
    let review = t
        .client
        .call::<methods::ImportReviewBatches>(ImportReviewParams {
            batches: vec![found],
        })
        .await
        .unwrap();
    let snap = t
        .client
        .call::<methods::ImportApply>(ImportApplyParams { review })
        .await
        .unwrap()
        .bank;
    let projects: Vec<String> = snap
        .view
        .notes
        .iter()
        .filter(|n| n.kind == NoteKind::Project)
        .map(|n| n.id.clone())
        .collect();
    assert!(projects.len() >= 3);
    for p in &projects {
        assert!(
            t.host.ctx.store().unwrap().fact_card(p).unwrap().is_some(),
            "{p} keeps its card"
        );
    }
    let ids: Vec<String> = projects.iter().take(3).cloned().collect();

    let e = t
        .client
        .call::<methods::ImportDraftBullets>(DraftBulletsParams {
            note_ids: ids.clone(),
            confirm: false,
        })
        .await
        .unwrap_err();
    assert_eq!(gate_of(e).1, "draftBullets");
    let snap = t
        .client
        .call::<methods::ImportDraftBullets>(DraftBulletsParams {
            note_ids: ids.clone(),
            confirm: true,
        })
        .await
        .unwrap();
    assert_eq!(a.tasks(), [Task::DraftBullets], "one batched run");
    let (task, prompt) = prompts.lock().unwrap()[0].clone();
    assert_eq!(task, Task::DraftBullets);
    // Never a path on the PC, never a file's contents.
    let home_s = home.to_string_lossy().to_string();
    assert!(!prompt.contains(&home_s), "the prompt names a folder");
    assert!(!prompt.contains(&home_s.replace('\\', "\\\\")));
    assert!(!prompt.contains("\"folder\""), "no folder field");
    assert!(!prompt.contains("\"remote\""), "no remote field");
    for id in &ids {
        let note = snap.view.notes.iter().find(|n| n.id == *id).unwrap();
        assert!(prompt.contains(&note.name), "{}", note.name);
        let card = t.host.ctx.store().unwrap().fact_card(id).unwrap().unwrap();
        let folder = std::path::PathBuf::from(card.folder.unwrap());
        // No line of any source file is in the prompt.
        for entry in walk(&folder) {
            let ext = entry.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !matches!(ext, "rs" | "ts" | "js" | "py" | "go" | "dart" | "ex" | "rb") {
                continue;
            }
            let text = std::fs::read_to_string(&entry).unwrap_or_default();
            for line in text.lines().map(str::trim).filter(|l| l.len() > 12) {
                assert!(!prompt.contains(line), "{line:?} from {}", entry.display());
            }
        }
        let drafted: Vec<_> = note.bullets.iter().filter(|b| !b.confirmed).collect();
        assert_eq!(drafted.len(), 1);
        assert!(drafted[0].text.ends_with("(verify)"));
        assert!(!drafted[0].verified);
    }
    // A note without a fact card is skipped with a reason.
    t.client
        .call::<methods::BankUpdate>(BankUpdateParams {
            patch: BankPatch::UpsertNote {
                note: nv_core::ProjectNote {
                    id: "bare-project".into(),
                    name: "Bare Project".into(),
                    kind: NoteKind::Project,
                    ..nv_core::ProjectNote::default()
                },
            },
        })
        .await
        .unwrap();
    let e = t
        .client
        .call::<methods::ImportDraftBullets>(DraftBulletsParams {
            note_ids: vec!["bare-project".into()],
            confirm: true,
        })
        .await
        .unwrap_err();
    assert_eq!(message(&e), nv_host::services::import::NO_CARDS);
    // Never: refused, no run.
    set_use(&t, AiUseKind::DraftBullets, AiPosition::Never).await;
    let e = t
        .client
        .call::<methods::ImportDraftBullets>(DraftBulletsParams {
            note_ids: ids,
            confirm: true,
        })
        .await
        .unwrap_err();
    assert_eq!(gate_of(e).2, "skip");
    assert_eq!(a.run_count(), 1);
    let v = t.client.call::<methods::AiUseGet>(Empty {}).await.unwrap();
    let today = v
        .today
        .iter()
        .find(|x| x.kind == AiUseKind::DraftBullets)
        .unwrap();
    assert_eq!((today.runs, today.tokens), (1, 300));
    t.shutdown().await;
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- in a run

fn questions() -> Vec<nv_core::FormQuestion> {
    vec![
        q("first_name", "First Name", true, T::Text, &[]),
        q("last_name", "Last Name", true, T::Text, &[]),
        q("email", "Email", true, T::Text, &[]),
        q("resume", "Resume/CV", true, T::File, &[]),
    ]
}

/// The fill agent places the one field code cannot.
fn fill_agent() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|spec| {
        Box::pin(async move {
            assert_eq!(spec.task, Task::FillUnknownFields);
            result(
                Some(json!({
                    "filled": [{"fieldRef": "f9", "label": "(no label) f9", "value": "Data Platform"}],
                    "asked": []
                })),
                tokens(50),
            )
        })
    })
}

async fn run_to_fill(position: AiPosition) -> (TestHost, Arc<ScriptedAgent>, String, TempData) {
    let dir = temp();
    let mut settings = test_settings();
    settings.ai_use = AiUse::default();
    settings.ai_use.set(AiUseKind::UnknownFields, position);
    seed(dir.path(), &settings);
    let mut form = greenhouse_like();
    form.fields.insert(
        4,
        field(
            "f9",
            "question_9001",
            "",
            FieldKind::Select,
            true,
            &["Infrastructure", "Data Platform"],
        ),
    );
    let mut p = demo_posting("fernway", "https://fake.example/fernway/apply", questions());
    p.questions = questions();
    let a = fill_agent();
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(MultiFake::new(form)),
            Arc::new(nv_feed::FakeFeed::new(vec![p.clone()])),
            a.clone(),
        ),
    )
    .await;
    let r = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![p.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap();
    let id = r.added[0].id.clone();
    let x = t
        .wait_app(&id, "version approval", |x| {
            x.needs.iter().any(|n| n.kind == NeedKind::ApproveVersion)
        })
        .await;
    t.client
        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
            application_id: id.clone(),
            version_id: x.version_id.unwrap(),
        })
        .await
        .unwrap();
    (t, a, id, dir)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_fields_at_never_go_to_the_takeover_view_and_are_logged() {
    let (t, a, id, _dir) = run_to_fill(AiPosition::Never).await;
    let x = t
        .wait_app(&id, "the field in the takeover view", |x| {
            x.needs
                .iter()
                .any(|n| n.kind == NeedKind::StepHelp && n.prompt.contains("in the takeover view"))
        })
        .await;
    assert_eq!(a.run_count(), 0, "Claude was not called");
    assert!(
        log_lines(&x)
            .iter()
            .any(|l| l.contains("switched off for unknown fields")),
        "{:?}",
        log_lines(&x)
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_fields_at_ask_ask_once_then_claude_fills_them() {
    let (t, a, id, _dir) = run_to_fill(AiPosition::Ask).await;
    let x = t
        .wait_app(&id, "the AI question", |x| {
            x.needs
                .iter()
                .any(|n| n.options.iter().any(|o| o == ASK_YES))
        })
        .await;
    assert_eq!(a.run_count(), 0, "asked before the run");
    let need = x
        .needs
        .iter()
        .find(|n| n.options.iter().any(|o| o == ASK_YES))
        .unwrap()
        .clone();
    assert!(need.prompt.contains("(no label) f9"), "{}", need.prompt);
    assert_eq!(need.options, [ASK_YES, ASK_NO]);
    t.client
        .call::<methods::AppsAnswer>(AnswerParams {
            application_id: id.clone(),
            need_id: need.id,
            value: ASK_YES.into(),
            save: false,
        })
        .await
        .unwrap();
    let x = t
        .wait_app(&id, "ready to submit", |x| {
            x.status == AppStatus::ReadyToSubmit
        })
        .await;
    assert_eq!(a.run_count(), 1);
    assert!(
        x.answers
            .iter()
            .any(|ans| ans.question == "(no label) f9" && ans.answer == "Data Platform")
    );
    t.shutdown().await;
}
