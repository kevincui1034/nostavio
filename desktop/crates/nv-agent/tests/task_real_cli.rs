//! Round 6: one real run of each of the six text tasks on an agent's task mode, on fictional
//! input, IGNORED by default (each run spends a little of the user's plan). It confirms what only
//! the real CLI can: that the task-mode argument list is accepted (`--ignore-user-config`,
//! `--ephemeral`, the `-c` overrides, `--output-schema`), that the final message holds the JSON
//! object, and that it passes the host's schema and honesty checks.
//!
//! `NV_TASK_RECORD_OUT=<folder> cargo test -p nv-agent --test task_real_cli codex -- --ignored --nocapture`
//! writes `<folder>/tasks-codex.json` (`{ agent, version, runs: [{ task, args, end, text,
//! parsed, problem, usage }] }`).
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::path::PathBuf;
use std::time::Duration;

use nv_agent::chat::detect::{DetectEnv, detect};
use nv_agent::task_mode::{TaskModeSpec, extract_json, run_task_mode};
use nv_agent::*;
use nv_core::{AgentKind, GapRequest, Voice};
use serde_json::{Value, json};

fn inputs() -> Vec<(Task, String)> {
    let voice = Voice::default();
    vec![
        (
            Task::GapFill,
            build_prompt(
                Task::GapFill,
                &GapFillInput {
                    requests: vec![GapRequest {
                        keyword: "Kafka".into(),
                        note_id: "tidewatch".into(),
                        facts: vec![
                            "Tidewatch streams tide readings from 40 harbour stations through Kafka (fictional)".into(),
                        ],
                        replaces: None,
                    }],
                    voice: voice.clone(),
                },
            ),
        ),
        (
            Task::SummariseRepo,
            build_prompt(
                Task::SummariseRepo,
                &SummariseRepoInput {
                    readme: "# Tidewatch\nTide alerts for small harbours (fictional).".into(),
                    manifests: vec![],
                    commit_subjects: vec!["Add the harbour feed".into(), "Alert on surge".into()],
                    detected: vec![],
                },
            ),
        ),
        (
            Task::DraftBullets,
            build_prompt(
                Task::DraftBullets,
                &DraftBulletsInput {
                    projects: vec![DraftProject {
                        note_id: "tidewatch".into(),
                        name: "Tidewatch".into(),
                        languages: vec!["Rust (14 files)".into()],
                        stack: vec!["Axum".into()],
                        files: 20,
                        lines: 3400,
                        ..DraftProject::default()
                    }],
                },
            ),
        ),
        (
            Task::NarrativeAnswer,
            build_prompt(
                Task::NarrativeAnswer,
                &NarrativeAnswerInput {
                    question: "Why do you want to work on harbour tooling?".into(),
                    company: "Fernway (fictional)".into(),
                    facts: vec!["Ran the on-call rotation for a payments team (fictional)".into()],
                    voice: voice.clone(),
                    max_words: Some(80),
                },
            ),
        ),
        (
            Task::RebuildTemplate,
            build_prompt(
                Task::RebuildTemplate,
                &RebuildTemplateInput {
                    resume_text: "Robin Vale\nrobin@vale.example\nEXPERIENCE\nKestrel Works  Backend Engineer  2021 - Present\n- Ran the on-call rotation\nSKILLS\nRust, SQL (fictional)".into(),
                },
            ),
        ),
        (
            Task::ImportResume,
            build_prompt(
                Task::ImportResume,
                &ImportResumeInput {
                    file_name: "cv.pdf".into(),
                    text: "Robin Vale\nrobin@vale.example\nEXPERIENCE\nKestrel Works, Backend Engineer, 2021 - Present\n- Ran the on-call rotation for the payments team\nSKILLS\nRust (fictional)".into(),
                },
            ),
        ),
    ]
}

/// The host's own check for each task (schema, then the honesty rules).
fn check(task: Task, prompt: &str, v: &Value) -> std::result::Result<Value, String> {
    let data = |p: &str| -> Value {
        let s = p.find(DATA_OPEN).unwrap() + DATA_OPEN.len();
        let e = p.find(DATA_CLOSE).unwrap();
        serde_json::from_str(p[s..e].trim()).unwrap()
    };
    let e = |x: AgentError| x.to_string();
    match task {
        Task::GapFill => {
            let o: GapFillOutput = parse_output(task, v).map_err(e)?;
            let i: GapFillInput = serde_json::from_value(data(prompt)).unwrap();
            Ok(serde_json::to_value(check_gap_fill(&i, o)).unwrap())
        }
        Task::SummariseRepo => {
            let o: SummariseRepoOutput = parse_output(task, v).map_err(e)?;
            Ok(serde_json::to_value(check_summarise_repo(o)).unwrap())
        }
        Task::DraftBullets => {
            let o: DraftBulletsOutput = parse_output(task, v).map_err(e)?;
            let i: DraftBulletsInput = serde_json::from_value(data(prompt)).unwrap();
            Ok(serde_json::to_value(check_draft_bullets(&i, o)).unwrap())
        }
        Task::NarrativeAnswer => {
            let o: NarrativeAnswerOutput = parse_output(task, v).map_err(e)?;
            let i: NarrativeAnswerInput = serde_json::from_value(data(prompt)).unwrap();
            check_narrative_answer(&i, o)
                .map(|o| serde_json::to_value(o).unwrap())
                .map_err(e)
        }
        Task::RebuildTemplate => {
            let o: RebuildTemplateOutput = parse_output(task, v).map_err(e)?;
            let i: RebuildTemplateInput = serde_json::from_value(data(prompt)).unwrap();
            check_rebuild_template(&i, o)
                .map(|o| serde_json::to_value(o).unwrap())
                .map_err(e)
        }
        _ => {
            let o: ImportResumeOutput = parse_output(task, v).map_err(e)?;
            Ok(serde_json::to_value(o.notes.len()).unwrap())
        }
    }
}

async fn record(kind: AgentKind) {
    let out = PathBuf::from(std::env::var("NV_TASK_RECORD_OUT").expect("set NV_TASK_RECORD_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let found = detect(kind, &DetectEnv::from_process(Vec::new())).expect("the agent is installed");
    let runs_dir = tempfile::tempdir().unwrap();
    let mut runs = Vec::new();
    for (task, prompt) in inputs() {
        let spec = TaskModeSpec {
            kind,
            launcher: found.launcher.clone(),
            task,
            prompt: prompt.clone(),
            model: None,
            mcp: None,
            output_schema: true,
            timeout: Duration::from_secs(10 * 60),
            runs_dir: runs_dir.path().to_path_buf(),
            secrets: Vec::new(),
            keep_stream: false,
        };
        let o = run_task_mode(spec, std::future::pending::<()>())
            .await
            .unwrap();
        let parsed = extract_json(&o.text);
        let checked = parsed.as_ref().map(|v| check(task, &prompt, v));
        eprintln!(
            "{kind} {}: {:?} {}",
            task.name(),
            o.end,
            match &checked {
                Some(Ok(_)) => "passed the checks".to_string(),
                Some(Err(e)) => format!("REJECTED: {e}"),
                None => "NO JSON".to_string(),
            }
        );
        runs.push(json!({
            "task": task.name(),
            "args": o.args,
            "end": format!("{:?}", o.end),
            "text": o.text,
            "parsed": parsed,
            "problem": match &checked { Some(Err(e)) => Some(e.clone()), None => Some("no JSON object".into()), _ => None },
            "usage": { "input": o.usage.input, "cachedInput": o.usage.cache_read, "output": o.usage.output },
            "tools": o.tools.iter().map(|t| t.tool.clone()).collect::<Vec<_>>(),
        }));
    }
    let file = out.join(format!("tasks-{kind}.json"));
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&json!({
            "agent": kind,
            "version": found.info.version,
            "runs": runs,
        }))
        .unwrap(),
    )
    .unwrap();
    eprintln!("report: {}", file.display());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "six real Codex CLI runs on the user's plan"]
async fn codex() {
    record(AgentKind::Codex).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "six real OpenCode runs on the user's provider"]
async fn opencode() {
    record(AgentKind::Opencode).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "six real Gemini CLI runs on the user's sign-in; read the Gemini caution first"]
async fn gemini() {
    record(AgentKind::Gemini).await;
}
