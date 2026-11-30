//! Round 6: Nostavio's tasks on Codex CLI, OpenCode and Gemini CLI against `fake-agent-chat`
//! (copies named after each agent): the exact argument arrays as snapshots, the prompt on stdin
//! and never in the arguments, an empty run folder removed afterwards, the clean environment,
//! the final text (the last message), usage, a fenced answer, signed out, hung past the
//! deadline, a crash, a declined command, and a Codex run that calls the host's MCP tools.
//! Fictional content only; never a real agent CLI.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use nv_agent::chat::Launcher;
use nv_agent::task_mode::*;
use nv_agent::{
    GapFillInput, HostTools, McpServer, TOOL_NAMES, Task, ToolCall, build_prompt, parse_output,
};
use nv_core::{AgentKind, GapRequest, ToolStatus, Voice};
use serde_json::{Value, json};

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

struct Bench {
    bin: tempfile::TempDir,
    runs: tempfile::TempDir,
    work: tempfile::TempDir,
}

impl Bench {
    fn new() -> Bench {
        let bin = tempfile::tempdir().unwrap();
        for n in ["codex", "opencode", "gemini"] {
            std::fs::copy(
                env!("CARGO_BIN_EXE_fake-agent-chat"),
                bin.path().join(exe(n)),
            )
            .unwrap();
        }
        Bench {
            bin,
            runs: tempfile::tempdir().unwrap(),
            work: tempfile::tempdir().unwrap(),
        }
    }

    fn record(&self) -> PathBuf {
        self.work.path().join("record.jsonl")
    }

    /// Set the fake's task scenario for `kind`.
    fn scenario(&self, kind: AgentKind, task: Value) {
        let mut t = task;
        t["record"] = json!(self.record().to_string_lossy());
        let cfg = json!({ kind.as_str(): { "task": t } });
        std::fs::write(
            self.bin.path().join("fake-agent.json"),
            serde_json::to_string(&cfg).unwrap(),
        )
        .unwrap();
    }

    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(self.record())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn spec(&self, kind: AgentKind, prompt: &str) -> TaskModeSpec {
        TaskModeSpec {
            kind,
            launcher: Launcher::direct(self.bin.path().join(exe(kind.as_str()))),
            task: Task::GapFill,
            prompt: prompt.to_string(),
            model: None,
            mcp: None,
            output_schema: true,
            timeout: Duration::from_secs(60),
            runs_dir: self.runs.path().to_path_buf(),
            secrets: vec!["0123456789abcdef-host-token".into()],
            keep_stream: false,
        }
    }
}

fn gap_input() -> GapFillInput {
    GapFillInput {
        requests: vec![GapRequest {
            keyword: "Kafka".into(),
            note_id: "tidewatch".into(),
            facts: vec!["Streamed tide readings from 40 stations through Kafka".into()],
            replaces: None,
        }],
        voice: Voice::default(),
    }
}

fn answer() -> Value {
    json!({"bullets": [{"keyword": "Kafka", "noteId": "tidewatch",
        "text": "Streamed tide readings from 40 stations through **Kafka** into one alerting pipeline that the harbour team reads every morning"}]})
}

async fn run(spec: TaskModeSpec) -> TaskOutcome {
    tokio::time::timeout(
        Duration::from_secs(90),
        run_task_mode(spec, std::future::pending::<()>()),
    )
    .await
    .expect("the task run did not end")
    .expect("the task run did not start")
}

fn empty_dir(p: &Path) -> bool {
    std::fs::read_dir(p).map(|d| d.count() == 0).unwrap_or(true)
}

#[tokio::test]
async fn codex_answers_in_an_empty_folder_with_the_prompt_on_stdin() {
    let b = Bench::new();
    b.scenario(
        AgentKind::Codex,
        json!({"scenario": "two", "answer": answer()}),
    );
    let prompt = build_prompt(Task::GapFill, &gap_input());
    let mut spec = b.spec(AgentKind::Codex, &prompt);
    spec.model = Some("gpt-fake-1".into());
    let out = run(spec).await;
    assert_eq!(out.end, TaskEnd::Finished);
    // The final answer is the turn's last message.
    let v = extract_json(&out.text).unwrap();
    assert_eq!(v, answer());
    parse_output::<nv_agent::GapFillOutput>(Task::GapFill, &v).unwrap();
    assert_eq!(
        (out.usage.input, out.usage.cache_read, out.usage.output),
        (2000, 1000, 200)
    );
    assert!(out.session_id.is_some());

    let rec = &b.records()[0];
    assert_eq!(
        rec["prompt"], prompt,
        "the prompt arrives on stdin byte for byte"
    );
    let args: Vec<String> = serde_json::from_value(rec["args"].clone()).unwrap();
    assert_eq!(args, out.args);
    for a in &args {
        assert!(!a.contains("Kafka") && !a.contains("nostavio-data"), "{a}");
    }
    assert_eq!(rec["cwdEntries"], json!([]), "the run's folder is empty");
    let cwd = rec["cwd"].as_str().unwrap();
    assert!(cwd.starts_with(&*b.runs.path().to_string_lossy()));
    assert!(
        empty_dir(b.runs.path()),
        "the folder and its schema file are removed"
    );
    let names: Vec<String> = serde_json::from_value(rec["envNames"].clone()).unwrap();
    assert!(
        !names
            .iter()
            .any(|n| n.to_ascii_uppercase().starts_with("NV_"))
    );
    assert!(
        !names.iter().any(|n| n == TASK_MCP_TOKEN_ENV),
        "no token for a text task"
    );

    // The run's model catalog (hardening round): the CLI's own list, every model restricted,
    // and the model the run names (absent from the fake's list) added restricted too.
    let catalog = &rec["catalog"]["models"];
    let slugs: Vec<&str> = catalog
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["gpt-fake-1"], "the run's model is listed: no copy");
    for m in catalog.as_array().unwrap() {
        for (k, v) in nv_agent::chat::agents::CODEX_CATALOG_RESTRICTIONS {
            assert_eq!(m[*k], serde_json::from_str::<Value>(v).unwrap(), "{k}");
        }
    }

    // The snapshot: every flag in order (the folder and the files beside it vary).
    let i = args.iter().position(|a| a == "-C").unwrap();
    let s = args.iter().position(|a| a == "--output-schema").unwrap();
    let c = args
        .iter()
        .position(|a| a.starts_with("model_catalog_json="))
        .unwrap();
    let mut shown = args.clone();
    shown[i + 1] = "<run folder>".into();
    shown[s + 1] = "<run folder>.schema.json".into();
    assert!(args[s + 1].ends_with(".schema.json"));
    assert_eq!(
        args[c],
        format!("model_catalog_json='{}.models.json'", args[i + 1]),
        "a TOML literal string, beside the run folder"
    );
    shown[c] = "model_catalog_json='<run folder>.models.json'".into();
    assert_eq!(
        shown,
        [
            "exec",
            "--json",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "-C",
            "<run folder>",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            "web_search=\"disabled\"",
            "-c",
            "project_doc_max_bytes=0",
            "-c",
            "features.shell_tool=false",
            "-c",
            "features.multi_agent=false",
            "-c",
            "features.apps=false",
            "-c",
            "features.hooks=false",
            "-c",
            "features.memories=false",
            "-c",
            "features.goals=false",
            "-c",
            "features.view_image=false",
            "-c",
            "features.multi_agent_v2=false",
            "-c",
            "features.plugins=false",
            "-c",
            "features.remote_plugin=false",
            "-c",
            "features.tool_suggest=false",
            "-c",
            "features.image_generation=false",
            "-c",
            "features.sleep_tool=false",
            "-c",
            "features.code_mode=false",
            "-c",
            "features.code_mode_only=false",
            "-c",
            "features.send_message_to_user_async=false",
            "-c",
            "features.request_permissions_tool=false",
            "-c",
            "features.standalone_web_search=false",
            "-c",
            "features.browser_use=false",
            "-c",
            "features.computer_use=false",
            "-c",
            "tools.experimental_request_user_input.enabled=false",
            "-c",
            "skills.bundled.enabled=false",
            "-c",
            "skills.include_instructions=false",
            "-c",
            "model_catalog_json='<run folder>.models.json'",
            "-m",
            "gpt-fake-1",
            "--output-schema",
            "<run folder>.schema.json",
            "-",
        ]
    );
}

#[test]
fn argv_snapshots_for_opencode_and_gemini_and_what_is_refused() {
    let l = |n: &str| Launcher::direct(PathBuf::from(format!("C:/bin/{n}.exe")));
    let cwd = Path::new("C:/data/runs/r1");
    let catalog = Path::new("C:/data/runs/r1.models.json");
    assert_eq!(
        task_argv(
            AgentKind::Opencode,
            &l("opencode"),
            cwd,
            Some("demo/large"),
            None,
            Some(catalog),
            None
        )
        .unwrap(),
        [
            "run",
            "--standalone",
            "--format",
            "json",
            "-m",
            "demo/large"
        ]
    );
    assert_eq!(
        task_argv(
            AgentKind::Gemini,
            &l("gemini"),
            cwd,
            None,
            Some(Path::new("x")),
            None,
            None
        )
        .unwrap(),
        [
            "--output-format",
            "stream-json",
            "--skip-trust",
            "--approval-mode",
            "default",
            "-p",
            ""
        ]
    );
    // Claude Code has its own task mode (RunSpec); a model that may not go on a command line,
    // and a form task for an agent that cannot be given the tools for one run, are refused.
    assert_eq!(
        task_argv(
            AgentKind::Claude,
            &l("claude"),
            cwd,
            None,
            None,
            Some(catalog),
            None
        ),
        None
    );
    assert_eq!(
        task_argv(
            AgentKind::Codex,
            &l("codex"),
            cwd,
            Some("a b"),
            None,
            Some(catalog),
            None
        ),
        None
    );
    for k in [AgentKind::Opencode, AgentKind::Gemini] {
        assert_eq!(
            task_argv(
                k,
                &l("x"),
                cwd,
                None,
                None,
                Some(catalog),
                Some("http://127.0.0.1:5000/mcp")
            ),
            None
        );
    }
    assert_eq!(
        task_argv(
            AgentKind::Codex,
            &l("codex"),
            cwd,
            None,
            None,
            Some(catalog),
            Some("http://example.test/mcp")
        ),
        None,
        "only the host's loopback server"
    );
    // Codex's form task: the host's server by per-run overrides, its token by variable name.
    let a = task_argv(
        AgentKind::Codex,
        &l("codex"),
        cwd,
        None,
        None,
        Some(catalog),
        Some("http://127.0.0.1:51235/mcp"),
    )
    .unwrap();
    let tools = TOOL_NAMES
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(",");
    let tail: Vec<&str> = a[a.len() - 15..].iter().map(String::as_str).collect();
    assert_eq!(
        tail,
        [
            "-c",
            "mcp_servers.nostavio.url=\"http://127.0.0.1:51235/mcp\"",
            "-c",
            "mcp_servers.nostavio.bearer_token_env_var=\"NOSTAVIO_TASK_MCP_TOKEN\"",
            "-c",
            &format!("mcp_servers.nostavio.enabled_tools=[{tools}]"),
            "-c",
            "mcp_servers.nostavio.required=true",
            "-c",
            "mcp_servers.nostavio.default_tools_approval_mode=\"approve\"",
            "-c",
            "mcp_servers.nostavio.startup_timeout_sec=30",
            "-c",
            "mcp_servers.nostavio.tool_timeout_sec=1800",
            "-",
        ]
    );
    assert!(!tools.contains("permission_prompt"));
    assert!(a.contains(&"features.shell_tool=false".to_string()));
    assert!(a.contains(&"model_catalog_json='C:/data/runs/r1.models.json'".to_string()));
    // Hardening round: Codex is never started without its restricted catalog (without it its
    // models run in code mode, whatever the feature flags say); the others take none.
    for mcp in [None, Some("http://127.0.0.1:51235/mcp")] {
        assert_eq!(
            task_argv(AgentKind::Codex, &l("codex"), cwd, None, None, None, mcp),
            None
        );
    }
    assert!(
        !task_argv(
            AgentKind::Opencode,
            &l("opencode"),
            cwd,
            None,
            None,
            Some(catalog),
            None
        )
        .unwrap()
        .iter()
        .any(|a| a.contains("models.json"))
    );
}

#[tokio::test]
async fn opencode_and_gemini_answers_and_a_fenced_one() {
    let b = Bench::new();
    let prompt = build_prompt(Task::GapFill, &gap_input());
    for kind in [AgentKind::Opencode, AgentKind::Gemini, AgentKind::Codex] {
        b.scenario(kind, json!({"scenario": "fenced", "answer": answer()}));
        let out = run(b.spec(kind, &prompt)).await;
        assert_eq!(out.end, TaskEnd::Finished, "{kind}");
        assert!(out.text.contains("```json"), "{kind}: {}", out.text);
        assert_eq!(extract_json(&out.text), Some(answer()), "{kind}");
        assert!(out.usage.total_tokens() > 0, "{kind}");
    }
    let recs = b.records();
    let oc = recs.iter().find(|r| r["agent"] == "opencode").unwrap();
    assert_eq!(oc["cwdEntries"], json!([]));
    assert!(empty_dir(b.runs.path()));
}

#[tokio::test]
async fn signed_out_crash_and_hung_runs() {
    let b = Bench::new();
    let prompt = build_prompt(Task::GapFill, &gap_input());
    for kind in [AgentKind::Codex, AgentKind::Gemini, AgentKind::Opencode] {
        b.scenario(kind, json!({"scenario": "signed-out"}));
        let out = run(b.spec(kind, &prompt)).await;
        assert!(
            matches!(out.end, TaskEnd::SignedOut { .. }),
            "{kind}: {:?}",
            out.end
        );
    }
    b.scenario(AgentKind::Codex, json!({"scenario": "crash"}));
    let out = run(b.spec(AgentKind::Codex, &prompt)).await;
    assert!(
        matches!(&out.end, TaskEnd::Crashed { code: Some(3), message } if message.contains("broke on purpose")),
        "{:?}",
        out.end
    );
    b.scenario(AgentKind::Codex, json!({"scenario": "hang"}));
    let mut spec = b.spec(AgentKind::Codex, &prompt);
    spec.timeout = Duration::from_secs(2);
    let started = std::time::Instant::now();
    let out = run(spec).await;
    assert_eq!(out.end, TaskEnd::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(empty_dir(b.runs.path()), "removed after a timeout too");
    // Cancelled by the caller.
    let spec = b.spec(AgentKind::Codex, &prompt);
    let out = run_task_mode(spec, tokio::time::sleep(Duration::from_millis(500)))
        .await
        .unwrap();
    assert_eq!(out.end, TaskEnd::Cancelled);
}

#[tokio::test]
async fn a_declined_command_is_seen_and_the_answer_still_arrives() {
    let b = Bench::new();
    b.scenario(
        AgentKind::Codex,
        json!({"scenario": "shell", "answer": answer()}),
    );
    let out = run(b.spec(AgentKind::Codex, &build_prompt(Task::GapFill, &gap_input()))).await;
    assert_eq!(out.end, TaskEnd::Finished);
    assert_eq!(out.tools.len(), 1);
    assert_eq!(out.tools[0].status, Some(ToolStatus::Denied));
    assert_eq!(extract_json(&out.text), Some(answer()));
}

#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<ToolCall>>,
}

impl HostTools for Recorder {
    fn call<'a>(
        &'a self,
        _app: &'a str,
        call: ToolCall,
    ) -> BoxFuture<'a, nv_agent::Result<String>> {
        let reply = match &call {
            ToolCall::PageRead => "f1 | Earliest start date? | text | required (fictional)".into(),
            ToolCall::AnswerLookup { .. } => "In two weeks".into(),
            _ => "ok".to_string(),
        };
        if let Ok(mut c) = self.calls.lock() {
            c.push(call);
        }
        Box::pin(async move { Ok(reply) })
    }
}

#[tokio::test]
async fn a_codex_form_run_calls_the_hosts_tools_through_its_per_run_server() {
    let b = Bench::new();
    let host = Arc::new(Recorder::default());
    let server = McpServer::start(host.clone(), "app-1".into())
        .await
        .unwrap();
    let fill = json!({"filled": [{"fieldRef": "f1", "label": "Earliest start date?", "value": "In two weeks"}], "asked": [], "notes": []});
    b.scenario(
        AgentKind::Codex,
        json!({"scenario": "mcp", "answer": fill, "calls": [
            {"name": "page_read", "arguments": {}},
            {"name": "answer_lookup", "arguments": {"field_label": "Earliest start date?"}},
            {"name": "field_set", "arguments": {"ref": "f1", "value": "In two weeks"}},
            {"name": "permission_prompt", "arguments": {"tool_name": "Bash"}}
        ]}),
    );
    let input = nv_agent::FillUnknownFieldsInput::new(
        "app-1",
        vec!["Earliest start date?".into()],
        "greenhouse",
    );
    let mut spec = b.spec(AgentKind::Codex, &nv_agent::build_fill_prompt(&input));
    spec.task = Task::FillUnknownFields;
    spec.mcp = Some(server.endpoint.clone());
    let out = run(spec).await;
    assert_eq!(out.end, TaskEnd::Finished);
    let v = extract_json(&out.text).unwrap();
    parse_output::<nv_agent::FillUnknownFieldsOutput>(Task::FillUnknownFields, &v).unwrap();
    let calls = host.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert!(matches!(calls[0], ToolCall::PageRead));
    assert!(matches!(&calls[2], ToolCall::FieldSet { field_ref, .. } if field_ref == "f1"));
    let recs = b.records();
    let first = &recs[0];
    let names: Vec<String> = serde_json::from_value(first["envNames"].clone()).unwrap();
    assert!(
        names.iter().any(|n| n == TASK_MCP_TOKEN_ENV),
        "the token is in the env"
    );
    let token = server.endpoint.bearer_token().unwrap();
    let args: Vec<String> = serde_json::from_value(first["args"].clone()).unwrap();
    assert!(
        !args.iter().any(|a| a.contains(&token)),
        "never on the command line"
    );
    let replies: Vec<&Value> = recs
        .iter()
        .filter(|r| r.get("toolReply").is_some())
        .collect();
    assert_eq!(replies.len(), 4);
    assert_eq!(replies[1]["toolReply"]["text"], "In two weeks");
    assert_eq!(out.tools.len(), 4);
    assert!(
        out.tools
            .iter()
            .all(|t| t.tool.starts_with("mcp__nostavio__"))
    );
    // A form task for an agent that cannot be given the tools is refused before it starts.
    let mut bad = b.spec(AgentKind::Gemini, "x <nostavio-data>");
    bad.task = Task::FillUnknownFields;
    bad.mcp = Some(server.endpoint.clone());
    assert!(
        run_task_mode(bad, std::future::pending::<()>())
            .await
            .is_err()
    );
}
