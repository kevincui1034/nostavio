//! Round 6 (`nostavio-automation-agents.md`): Nostavio's own uses on another agent, through the
//! host, against `fake-agent-chat-host` copied as `codex.exe` (never a real CLI). The text uses
//! on the Codex fake with the host's own checks (a valid answer, invalid then valid on retry,
//! invalid twice, signed out at run time), usage by agent, `ai_use.get`'s agent per use, the
//! capability gate on `automation.set` and `settings.set`, a chosen agent that is missing
//! (said, never swapped for Claude Code), and in a run: Codex filling an unknown field through
//! the host's tools, and a signed-out Codex raising its need. The scripted Claude Code is
//! asserted never to run. Fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;
mod import_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_support::*;
use import_support::*;
use nv_agent::chat::Launcher;
use nv_agent::chat::detect::Detected;
use nv_agent::{
    DraftBulletsInput, DraftBulletsOutput, GapFillInput, GapFillOutput, NarrativeAnswerInput,
    NarrativeAnswerOutput, RebuildTemplateInput, RebuildTemplateOutput, SummariseRepoInput,
    SummariseRepoOutput, Task, build_prompt, check_narrative_answer, check_rebuild_template,
    parse_output,
};
use nv_browser::FieldKind;
use nv_core::{
    AgentInfo, AgentKind, AiUseKind, AppStatus, AutomationSettings, CapState,
    FormQuestionType as T, NeedKind, SignedIn, UseAgent,
};
use nv_host::services::automation::{TRY_AGAIN, WITHOUT_IT, record_probe};
use nv_host::{BrowserChoice, Inject};
use nv_proto::*;
use serde_json::{Value, json};

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// The Codex fake beside its config, and where it records each run.
struct CodexFake {
    bin: tempfile::TempDir,
}

impl CodexFake {
    fn new() -> CodexFake {
        let bin = tempfile::tempdir().unwrap();
        std::fs::copy(
            env!("CARGO_BIN_EXE_fake-agent-chat-host"),
            bin.path().join(exe("codex")),
        )
        .unwrap();
        CodexFake { bin }
    }

    fn program(&self) -> PathBuf {
        self.bin.path().join(exe("codex"))
    }

    fn record(&self) -> PathBuf {
        self.bin.path().join("record.jsonl")
    }

    fn task(&self, mut task: Value) {
        task["record"] = json!(self.record().to_string_lossy());
        std::fs::write(
            self.bin.path().join("fake-agent.json"),
            json!({ "codex": { "task": task } }).to_string(),
        )
        .unwrap();
    }

    fn runs(&self) -> Vec<Value> {
        std::fs::read_to_string(self.record())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v.get("taskMode").is_some())
            .collect()
    }

    fn detected(&self, signed_in: SignedIn) -> Detected {
        Detected {
            info: AgentInfo {
                kind: AgentKind::Codex,
                name: "Codex CLI".into(),
                version: Some("0.172.0".into()),
                signed_in,
                tasks: AgentKind::Codex.task_caps(),
                ..AgentInfo::default()
            },
            launcher: Launcher::direct(self.program()),
        }
    }
}

fn fix(t: &TestHost, agents: Vec<Detected>) {
    t.host.ctx.services.agents.fix(agents);
}

/// The scripted Claude Code: any run is a failure of the test (counted, answers nothing).
fn claude() -> Arc<ScriptedAgent> {
    ScriptedAgent::new(|_spec| Box::pin(async move { result(None, tokens(1)) }))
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

fn resume_output() -> Value {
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

fn resume_pdf(dir: &Path) -> String {
    use nv_render::Renderer as _;
    let ws = nv_core::demo::workspace();
    let pdf = nv_render::TypstRenderer::new(dir.to_path_buf())
        .unwrap()
        .render(&ws.versions[0].doc, &nv_render::TemplateRef::jake())
        .unwrap()
        .pdf;
    let path = dir.join("cv.pdf");
    std::fs::write(&path, pdf).unwrap();
    path.to_string_lossy().into_owned()
}

fn read_ai(path: &str) -> ImportAiParams {
    ImportAiParams {
        file: "cv.pdf".into(),
        path: Some(path.to_string()),
        upload: None,
        confirm: true,
    }
}

async fn set_automation(
    t: &TestHost,
    a: AutomationSettings,
) -> Result<nv_core::Settings, ClientError> {
    t.client
        .call::<methods::AutomationSet>(AutomationSetParams { automation: a })
        .await
}

fn on(kind: AiUseKind, agent: AgentKind) -> AutomationSettings {
    let mut a = AutomationSettings::default();
    a.per_use.set(kind, UseAgent::from(agent));
    a
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_resume_fallback_on_codex_checked_retried_and_counted_per_agent() {
    let dir = temp();
    let a = claude();
    let t = host(dir.path(), a.clone()).await;
    let codex = CodexFake::new();
    fix(&t, vec![codex.detected(SignedIn::Yes)]);
    set_automation(&t, on(AiUseKind::ImportFallback, AgentKind::Codex))
        .await
        .unwrap();
    let cv = resume_pdf(dir.path());

    // A valid answer (inside prose and a fence): the same batch as Claude Code's.
    codex.task(json!({"scenario": "fenced", "answer": resume_output()}));
    let b = t
        .client
        .call::<methods::ImportReadWithAi>(read_ai(&cv))
        .await
        .unwrap();
    assert_eq!(b.entries.len(), 1);
    assert!(b.identity.iter().any(|f| f.field == "email"));
    let runs = codex.runs();
    assert_eq!(runs.len(), 1);
    let args: Vec<String> = serde_json::from_value(runs[0]["args"].clone()).unwrap();
    assert!(args.iter().any(|x| x == "--ignore-user-config"));
    assert!(
        !args
            .iter()
            .any(|x| x.contains("Kestrel") || x.contains("nostavio-data"))
    );
    assert!(
        runs[0]["prompt"]
            .as_str()
            .unwrap()
            .contains("TASK: IMPORT A RESUME")
    );
    assert_eq!(runs[0]["cwdEntries"], json!([]));

    // Invalid, then valid on the retry: the retry carries the rejection.
    codex.task(json!({"scenario": "invalid-then-valid", "invalid": {"identity": "not an object"}, "answer": resume_output()}));
    t.client
        .call::<methods::ImportReadWithAi>(read_ai(&cv))
        .await
        .unwrap();
    let runs = codex.runs();
    assert_eq!(runs.len(), 3);
    assert!(!runs[1]["prompt"].as_str().unwrap().contains("REJECTED"));
    assert!(
        runs[2]["prompt"]
            .as_str()
            .unwrap()
            .contains("YOUR PREVIOUS REPLY WAS REJECTED BY NOSTAVIO'S CHECKS"),
    );

    // Invalid twice: refused with the check's words, after exactly two runs.
    codex.task(json!({"scenario": "invalid", "invalid": "I cannot read this résumé, sorry."}));
    let e = t
        .client
        .call::<methods::ImportReadWithAi>(read_ai(&cv))
        .await
        .unwrap_err();
    let p = remote(e);
    assert_eq!(p.code, ErrorCode::Internal);
    assert!(p.message.contains("no JSON object"), "{}", p.message);
    assert_eq!(codex.runs().len(), 5);

    // Today's use, per agent: five Codex runs of 3,200 tokens each; Claude Code none.
    let v = t.client.call::<methods::AiUseGet>(Empty {}).await.unwrap();
    let row = v
        .today
        .iter()
        .find(|x| x.kind == AiUseKind::ImportFallback)
        .unwrap();
    assert_eq!(row.agent, Some(AgentKind::Codex));
    assert_eq!(row.problem, None);
    assert_eq!((row.runs, row.tokens), (5, 16_000));
    assert_eq!(row.by_agent.len(), 1);
    assert_eq!(row.by_agent[0].agent, AgentKind::Codex);
    assert_eq!(row.by_agent[0].runs, 5);
    let other = v
        .today
        .iter()
        .find(|x| x.kind == AiUseKind::GapFill)
        .unwrap();
    assert_eq!(
        other.agent,
        Some(AgentKind::Claude),
        "the others stay on Claude Code"
    );

    // Signed out at run time: the sentence, and the next call is refused before any run.
    codex.task(json!({"scenario": "signed-out"}));
    let e = t
        .client
        .call::<methods::ImportReadWithAi>(read_ai(&cv))
        .await
        .unwrap_err();
    let p = remote(e);
    assert_eq!(p.code, ErrorCode::Unavailable);
    assert_eq!(
        p.message,
        "Codex is signed out. Sign in, or choose another agent for reading résumés."
    );
    let before = codex.runs().len();
    let e = t
        .client
        .call::<methods::BankImportResume>(ImportResumeParams { path: cv.clone() })
        .await
        .unwrap_err();
    assert_eq!(
        remote(e).message,
        "Codex is signed out. Sign in, or choose another agent for reading résumés."
    );
    assert_eq!(codex.runs().len(), before, "refused before it ran");
    assert_eq!(a.run_count(), 0, "never switched to Claude Code");
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_chosen_agent_is_said_and_never_swapped() {
    let dir = temp();
    let a = claude();
    let t = host(dir.path(), a.clone()).await;
    let codex = CodexFake::new();
    fix(&t, vec![codex.detected(SignedIn::Yes)]);
    let mut auto = on(AiUseKind::DraftBullets, AgentKind::Codex);
    auto.per_use.set(AiUseKind::ImportFallback, UseAgent::Codex);
    set_automation(&t, auto).await.unwrap();
    // Codex is uninstalled.
    fix(&t, vec![]);
    let cv = resume_pdf(dir.path());
    let e = t
        .client
        .call::<methods::ImportReadWithAi>(read_ai(&cv))
        .await
        .unwrap_err();
    let p = remote(e);
    assert_eq!(p.code, ErrorCode::Unavailable);
    assert_eq!(
        p.message,
        "Codex is not on this PC. Install it and refresh the agents, or choose another agent for reading résumés."
    );
    let v = t.client.call::<methods::AiUseGet>(Empty {}).await.unwrap();
    let row = v
        .today
        .iter()
        .find(|x| x.kind == AiUseKind::DraftBullets)
        .unwrap();
    assert_eq!(row.agent, Some(AgentKind::Codex));
    assert!(
        row.problem
            .as_deref()
            .unwrap()
            .starts_with("Codex is not on this PC.")
    );
    assert_eq!(a.run_count(), 0);
    // Back on default: Claude Code runs it again (as before round 6).
    set_automation(&t, AutomationSettings::default())
        .await
        .unwrap();
    let v = t.client.call::<methods::AiUseGet>(Empty {}).await.unwrap();
    assert!(
        v.today
            .iter()
            .all(|x| x.agent == Some(AgentKind::Claude) && x.problem.is_none())
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_use_cannot_be_set_to_an_agent_that_is_not_ready() {
    let dir = temp();
    let t = host(dir.path(), claude()).await;
    let codex = CodexFake::new();
    let mut gemini = codex.detected(SignedIn::Unknown);
    gemini.info.kind = AgentKind::Gemini;
    gemini.info.tasks = AgentKind::Gemini.task_caps();
    fix(&t, vec![codex.detected(SignedIn::Yes), gemini]);

    let list: Vec<AgentInfo> = t
        .client
        .call::<methods::AgentsList>(Empty {})
        .await
        .unwrap();
    let caps = |k: AgentKind| list.iter().find(|i| i.kind == k).unwrap().tasks.clone();
    assert_eq!(caps(AgentKind::Claude).form_fill.state, CapState::Ready);
    assert_eq!(caps(AgentKind::Codex).text.state, CapState::Ready);
    assert_eq!(
        caps(AgentKind::Codex).form_fill.state,
        CapState::NotVerified
    );
    assert_eq!(
        caps(AgentKind::Codex).form_fill.reason.as_deref(),
        Some("Needs the confinement check on this PC")
    );
    assert_eq!(caps(AgentKind::Gemini).text.state, CapState::NotVerified);

    let e = set_automation(&t, on(AiUseKind::UnknownFields, AgentKind::Codex))
        .await
        .unwrap_err();
    let p = remote(e);
    assert_eq!(p.code, ErrorCode::Conflict);
    assert_eq!(
        p.message,
        "Codex cannot do form fields yet (Needs the confinement check on this PC). Choose another agent for form fields."
    );
    let e = set_automation(&t, on(AiUseKind::GapFill, AgentKind::Gemini))
        .await
        .unwrap_err();
    assert!(
        remote(e)
            .message
            .starts_with("Gemini cannot do gap bullets yet")
    );
    // `settings.set` is no way around it.
    let mut s = t
        .client
        .call::<methods::SettingsGet>(Empty {})
        .await
        .unwrap();
    s.automation = on(AiUseKind::UnknownFields, AgentKind::Codex);
    let e = t
        .client
        .call::<methods::SettingsSet>(SettingsSetParams {
            settings: s.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(remote(e).code, ErrorCode::Conflict);
    // A paired device may set it too, like the other preferences.
    let r = as_device(
        &t,
        "automation.set",
        json!({ "automation": on(AiUseKind::GapFill, AgentKind::Codex) }),
    )
    .await;
    assert!(r.is_ok(), "{r:?}");

    // The host's own test hook records a probe pass for this version: form filling is offered.
    record_probe(
        &t.host.ctx.store().unwrap(),
        AgentKind::Codex,
        "0.172.0",
        nv_core::Timestamp::from_unix(1),
    )
    .unwrap();
    let list: Vec<AgentInfo> = t
        .client
        .call::<methods::AgentsList>(Empty {})
        .await
        .unwrap();
    let codex_info = list.iter().find(|i| i.kind == AgentKind::Codex).unwrap();
    assert_eq!(codex_info.tasks.form_fill.state, CapState::Ready);
    let s = t
        .client
        .call::<methods::SettingsSet>(SettingsSetParams { settings: s })
        .await
        .unwrap();
    assert_eq!(
        s.automation.per_use.get(AiUseKind::UnknownFields),
        UseAgent::Codex
    );
    t.shutdown().await;
}

/// Each of the six text tasks through the one structured-answer function on the Codex fake:
/// the answer is extracted, schema-checked and honesty-checked by the host.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_six_text_tasks_on_codex_through_the_host_checks() {
    use nv_host::run::agent::{Unusable, run_checked};
    let dir = temp();
    let a = claude();
    let t = host(dir.path(), a.clone()).await;
    let codex = CodexFake::new();
    fix(&t, vec![codex.detected(SignedIn::Yes)]);
    let ctx = t.host.ctx.clone();
    let voice = nv_core::Voice::default();

    macro_rules! case {
        ($use_:expr, $task:expr, $input:expr, $answer:expr, $check:expr) => {{
            codex.task(json!({"scenario": "two", "answer": $answer}));
            let c = run_checked(
                &ctx,
                AgentKind::Codex,
                $use_,
                $task,
                build_prompt($task, &$input),
                "haiku",
                None,
                None,
                $check,
            )
            .await
            .unwrap();
            assert_eq!(c.runs.len(), 1, "{:?}", $task);
            assert_eq!(c.runs[0].agent, AgentKind::Codex);
            c.out
        }};
    }

    let gap = GapFillInput {
        requests: vec![nv_core::GapRequest {
            keyword: "Kafka".into(),
            note_id: "tidewatch".into(),
            facts: vec!["Streamed tide readings from 40 stations through Kafka".into()],
            replaces: None,
        }],
        voice: voice.clone(),
    };
    let out: Result<GapFillOutput, Unusable> = case!(
        AiUseKind::GapFill,
        Task::GapFill,
        gap,
        json!({"bullets": [{"keyword": "Kafka", "noteId": "tidewatch", "text": "Streamed readings from 40 stations through **Kafka** into one alerting pipeline that 3 harbours read"}]}),
        |v: &Value| parse_output::<GapFillOutput>(Task::GapFill, v).map_err(|e| e.to_string())
    );
    let checked = nv_agent::check_gap_fill(&gap, out.unwrap());
    assert!(
        checked.bullets[0].text.ends_with("(verify)"),
        "3 is not in the facts"
    );

    let repo = SummariseRepoInput {
        readme: "Tidewatch: tide alerts (fictional)".into(),
        manifests: vec![],
        commit_subjects: vec!["Add the harbour feed".into()],
        detected: vec![],
    };
    let out: Result<SummariseRepoOutput, Unusable> = case!(
        AiUseKind::DraftBullets,
        Task::SummariseRepo,
        repo,
        json!({"summary": "Tide alerts.", "role": "Author", "bullets": ["Added the harbour feed"], "domains": ["weather"]}),
        |v: &Value| parse_output::<SummariseRepoOutput>(Task::SummariseRepo, v)
            .map(nv_agent::check_summarise_repo)
            .map_err(|e| e.to_string())
    );
    assert_eq!(out.unwrap().bullets, ["Added the harbour feed (verify)"]);

    let draft = DraftBulletsInput {
        projects: vec![nv_agent::DraftProject {
            note_id: "tidewatch".into(),
            name: "Tidewatch".into(),
            files: 20,
            ..nv_agent::DraftProject::default()
        }],
    };
    let out: Result<DraftBulletsOutput, Unusable> = case!(
        AiUseKind::DraftBullets,
        Task::DraftBullets,
        draft,
        json!({"projects": [{"noteId": "tidewatch", "bullets": ["Built Tidewatch across 20 files", "Served 9,000 users"]}]}),
        |v: &Value| parse_output::<DraftBulletsOutput>(Task::DraftBullets, v)
            .map_err(|e| e.to_string())
    );
    let checked = nv_agent::check_draft_bullets(&draft, out.unwrap());
    assert_eq!(
        checked.projects[0].bullets,
        ["Built Tidewatch across 20 files (verify)"]
    );

    let narrative = NarrativeAnswerInput {
        question: "Why this team?".into(),
        company: "Fernway (fictional)".into(),
        facts: vec!["Ran the on-call rotation for the payments team".into()],
        voice: voice.clone(),
        max_words: None,
    };
    let out: Result<NarrativeAnswerOutput, Unusable> = case!(
        AiUseKind::WrittenAnswers,
        Task::NarrativeAnswer,
        narrative,
        json!({"answer": "I ran the on-call rotation for a payments team, so I know how much calm tooling matters."}),
        |v: &Value| parse_output::<NarrativeAnswerOutput>(Task::NarrativeAnswer, v)
            .map_err(|e| e.to_string())
            .and_then(|o| check_narrative_answer(&narrative, o).map_err(|e| e.to_string()))
    );
    assert!(out.unwrap().answer.starts_with("I ran"));

    let rebuild = RebuildTemplateInput {
        resume_text: "Robin Vale\nrobin@vale.example\nKestrel Works Backend Engineer".into(),
    };
    let out: Result<RebuildTemplateOutput, Unusable> = case!(
        AiUseKind::TemplateRebuild,
        Task::RebuildTemplate,
        rebuild,
        json!({"typstSource": "#let doc = sys.inputs.at(\"doc\", default: (name: \"\"))\n#text(doc.name)"}),
        |v: &Value| parse_output::<RebuildTemplateOutput>(Task::RebuildTemplate, v)
            .map_err(|e| e.to_string())
            .and_then(|o| check_rebuild_template(&rebuild, o).map_err(|e| e.to_string()))
    );
    assert!(out.unwrap().typst_source.contains("sys.inputs"));

    // The honesty check fails twice (the template copies the résumé): two runs, then the
    // rules' path (the caller refuses it).
    codex.task(json!({"scenario": "invalid", "invalid": {"typstSource": "#let doc = sys.inputs\nrobin@vale.example"}}));
    let c = run_checked(
        &ctx,
        AgentKind::Codex,
        AiUseKind::TemplateRebuild,
        Task::RebuildTemplate,
        build_prompt(Task::RebuildTemplate, &rebuild),
        "sonnet",
        None,
        None,
        |v: &Value| {
            parse_output::<RebuildTemplateOutput>(Task::RebuildTemplate, v)
                .map_err(|e| e.to_string())
                .and_then(|o| check_rebuild_template(&rebuild, o).map_err(|e| e.to_string()))
        },
    )
    .await
    .unwrap();
    assert_eq!(c.runs.len(), 2);
    assert!(matches!(&c.out, Err(Unusable::Invalid(m)) if m.contains("contact details")));
    let last = codex.runs().pop().unwrap();
    assert!(
        last["prompt"]
            .as_str()
            .unwrap()
            .contains("contact details from the resume")
    );

    let import = nv_agent::ImportResumeInput {
        file_name: "cv.pdf".into(),
        text: "Robin Vale (fictional)".into(),
    };
    let out: Result<nv_agent::ImportResumeOutput, Unusable> = case!(
        AiUseKind::ImportFallback,
        Task::ImportResume,
        import,
        resume_output(),
        |v: &Value| parse_output::<nv_agent::ImportResumeOutput>(Task::ImportResume, v)
            .map_err(|e| e.to_string())
    );
    assert_eq!(out.unwrap().notes.len(), 1);

    // A crash: no result, no retry.
    codex.task(json!({"scenario": "crash"}));
    let n = codex.runs().len();
    let c = run_checked(
        &ctx,
        AgentKind::Codex,
        AiUseKind::GapFill,
        Task::GapFill,
        build_prompt(Task::GapFill, &gap),
        "haiku",
        None,
        None,
        |v: &Value| parse_output::<GapFillOutput>(Task::GapFill, v).map_err(|e| e.to_string()),
    )
    .await
    .unwrap();
    assert_eq!(c.runs.len(), 1);
    assert!(matches!(c.out, Err(Unusable::NoResult)));
    assert_eq!(codex.runs().len(), n + 1);
    // The usage steps carry the agent.
    let mut r = c.runs[0].clone();
    r.usage = nv_core::StepUsage {
        input: 7,
        ..Default::default()
    };
    nv_host::run::agent::record_usage(&ctx, None, Task::GapFill, &r);
    let steps = ctx
        .store()
        .unwrap()
        .usage_by_step(nv_core::Timestamp::from_unix(0))
        .unwrap();
    assert!(
        steps.iter().any(|(s, _, _)| s == "gapFill.codex"),
        "{steps:?}"
    );
    assert!(!steps.iter().any(|(s, _, _)| s == "gapFill"));
    assert_eq!(a.run_count(), 0);
    t.shutdown().await;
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

/// A run to the fill step with unknown fields set to Codex (its probes recorded as passed).
async fn run_to_fill(
    codex: &CodexFake,
    signed_in: SignedIn,
) -> (TestHost, Arc<ScriptedAgent>, String, TempData) {
    let dir = temp();
    let mut settings = test_settings();
    settings.ai_use = nv_core::AiUse::default();
    settings
        .ai_use
        .set(AiUseKind::UnknownFields, nv_core::AiPosition::Automatic);
    settings.automation = on(AiUseKind::UnknownFields, AgentKind::Codex);
    seed(dir.path(), &settings);
    {
        let store = nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap();
        record_probe(
            &store,
            AgentKind::Codex,
            "0.172.0",
            nv_core::Timestamp::from_unix(1),
        )
        .unwrap();
    }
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
    let a = claude();
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(MultiFake::new(form)),
            Arc::new(nv_feed::FakeFeed::new(vec![p.clone()])),
            a.clone(),
        ),
    )
    .await;
    fix(&t, vec![codex.detected(signed_in)]);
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
async fn codex_fills_an_unknown_field_through_the_hosts_tools_only() {
    let codex = CodexFake::new();
    codex.task(json!({
        "scenario": "mcp",
        "calls": [
            {"name": "page_read", "arguments": {}},
            {"name": "field_set", "arguments": {"ref": "f9", "value": "Data Platform"}}
        ],
        "answer": {"filled": [{"fieldRef": "f9", "label": "(no label) f9", "value": "Data Platform"}], "asked": [], "notes": []}
    }));
    let (t, a, id, _dir) = run_to_fill(&codex, SignedIn::Yes).await;
    let x = t
        .wait_app(&id, "ready to submit", |x| {
            x.status == AppStatus::ReadyToSubmit
        })
        .await;
    assert!(
        x.answers
            .iter()
            .any(|ans| ans.question == "(no label) f9" && ans.answer == "Data Platform")
    );
    assert_eq!(a.run_count(), 0, "Claude Code never ran");
    let runs = codex.runs();
    assert_eq!(runs.len(), 1);
    let args: Vec<String> = serde_json::from_value(runs[0]["args"].clone()).unwrap();
    assert!(
        args.iter()
            .any(|x| x.starts_with("mcp_servers.nostavio.url=\"http://127.0.0.1:"))
    );
    assert!(args.iter().any(|x| x == "features.shell_tool=false"));
    let names: Vec<String> = serde_json::from_value(runs[0]["envNames"].clone()).unwrap();
    assert!(names.iter().any(|n| n == "NOSTAVIO_TASK_MCP_TOKEN"));
    let replies: Vec<Value> = std::fs::read_to_string(codex.record())
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("toolReply").is_some())
        .collect();
    assert_eq!(replies.len(), 2);
    assert!(
        replies.iter().all(|r| r["toolReply"]["isError"] == false),
        "{replies:?}"
    );
    let steps = t
        .host
        .ctx
        .store()
        .unwrap()
        .usage_by_step(nv_core::Timestamp::from_unix(0))
        .unwrap();
    assert!(steps.iter().any(|(s, _, _)| s == "fill.codex"), "{steps:?}");
    // Nothing was submitted: the submit still waits for the user's approval.
    assert!(
        x.needs.iter().any(|n| n.kind == NeedKind::ApproveSubmit)
            || x.status == AppStatus::ReadyToSubmit
    );
    t.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_codex_raises_its_need_and_is_never_swapped() {
    let codex = CodexFake::new();
    codex.task(json!({"scenario": "answer", "answer": {}}));
    let (t, a, id, _dir) = run_to_fill(&codex, SignedIn::No).await;
    let x = t
        .wait_app(&id, "the agent's need", |x| {
            x.needs
                .iter()
                .any(|n| n.options.iter().any(|o| o == TRY_AGAIN))
        })
        .await;
    let need = x
        .needs
        .iter()
        .find(|n| n.options.iter().any(|o| o == TRY_AGAIN))
        .unwrap()
        .clone();
    assert_eq!(
        need.prompt,
        "Codex is signed out. Sign in, or choose another agent for form fields."
    );
    assert_eq!(need.options, [TRY_AGAIN, WITHOUT_IT]);
    t.client
        .call::<methods::AppsAnswer>(AnswerParams {
            application_id: id.clone(),
            need_id: need.id,
            value: WITHOUT_IT.into(),
            save: false,
        })
        .await
        .unwrap();
    let x = t
        .wait_app(&id, "the field in the takeover view", |x| {
            x.needs
                .iter()
                .any(|n| n.kind == NeedKind::StepHelp && n.prompt.contains("in the takeover view"))
        })
        .await;
    assert!(
        log_lines(&x)
            .iter()
            .any(|l| l.contains("Codex is signed out")),
        "{:?}",
        log_lines(&x)
    );
    assert_eq!(a.run_count(), 0, "never switched to Claude Code");
    assert!(codex.runs().is_empty(), "never ran signed out");
    t.shutdown().await;
}
