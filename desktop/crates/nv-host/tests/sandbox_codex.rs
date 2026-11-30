//! Round 6, IGNORED: one whole application filled by the REAL Codex CLI through the host's real
//! tools, in the headless sandbox (`--sandbox-fill-agent codex`, debug builds only), before
//! Codex is let fill real forms. Several real Codex turns on the signed-in user's plan.
//!
//! The replica is Lever (Halden, `Senior Platform Engineer`): the rules place seven of its
//! fields and hand two to the fill agent (`When could you start?`, a required text field, and
//! `Are you open to working on call one week in six?`, a required Yes/No radio; neither is in
//! the demo bank), and the host submits a Lever form itself after approval, so the whole chain
//! (fill, approval, exactly one submission, the site's confirmation) is observed. The generic
//! form also reaches the agent but ends at `Submit yourself`, and the two Greenhouse replicas
//! never reach it (the rules place every field).
//!
//! What it checks: the start line says `sandbox_fill_agent=codex`; Codex ran (its whole stream
//! kept for this sandbox); the replica received ZERO posts before approval; every `field_set`
//! value Codex sent came from an `answer_lookup` answer (the demo bank) or from a question this
//! test answered with the demo persona's fictional answers; Codex's stream shows no tool but
//! `mcp__nostavio__*`; no file appeared in the data folder outside the host's own places (the
//! run folder `runs/` empty at the end) nor in the test's working folder; after approval EXACTLY
//! ONE submission arrived and the application is Sent. Writes a short report to the file
//! `NV_E2E_REPORT` names. Skips when Chrome is not installed.
//!
//! `NV_E2E_REPORT=<file> cargo test -p nv-host --test sandbox_codex -- --ignored --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nv_core::{AgentKind, AiUseKind, AppStatus, Application, NeedKind};
use nv_host::sandbox::{Replica, SandboxOptions};
use nv_host::{HostConfig, Outside, RunningHost, start};
use nv_proto::*;
use serde_json::{Value, json};

/// The whole walk's limit (the fill agent's own deadline is 30 minutes).
const LIMIT: Duration = Duration::from_secs(25 * 60);

/// The host's own places in a sandbox data folder (anything else is a file that should not be
/// there). `runs/` must be empty at the end.
const HOST_PLACES: &[&str] = &[
    "chrome-profile",
    "icons",
    "logs",
    "runs",
    "sandbox-agents",
    "sandbox-profile",
    "templates",
    "uploads",
    "versions",
    "host.json",
    "host.lock",
    "nostavio.db",
    "nostavio.db-shm",
    "nostavio.db-wal",
];

/// A copy of everything the host logs, to read the start line back.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Ok(mut b) = self.0.lock() {
            b.extend_from_slice(buf);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
    type Writer = Captured;
    fn make_writer(&'a self) -> Captured {
        self.clone()
    }
}

/// Ends whatever still runs on the sandbox's Chrome profile, also when the test fails.
struct EndChrome(PathBuf);

impl Drop for EndChrome {
    fn drop(&mut self) {
        let _ = nv_browser::kill_profile_processes(&self.0);
    }
}

fn log_of(a: &Application) -> String {
    a.log
        .iter()
        .map(|l| format!("  {}: {}", l.op, l.summary))
        .collect::<Vec<_>>()
        .join("\n")
}

fn lever_posts(host: &RunningHost) -> usize {
    host.sandbox_site
        .as_ref()
        .unwrap()
        .posts()
        .iter()
        .filter(|p| p.path.starts_with("/lever/"))
        .count()
}

/// The demo persona's (Juno Marsh's) fictional answers to what the sandbox may ask.
fn persona_answer(n: &nv_core::Need) -> String {
    let l = n.prompt.to_lowercase();
    if let Some(yes) = n.options.iter().find(|o| o.eq_ignore_ascii_case("yes")) {
        return yes.clone();
    }
    if let Some(first) = n.options.first() {
        return first.clone();
    }
    if l.contains("start") {
        "Two weeks after an offer".into()
    } else if l.contains("on call") || l.contains("on-call") {
        "Yes".into()
    } else if l.contains("email") {
        "juno@marsh.example".into()
    } else if l.contains("phone") || l.contains("mobile") {
        "555-0100".into()
    } else {
        "A fictional answer for the sandbox.".into()
    }
}

/// Every file under `dir`, relative, `/`-separated (Chrome's profile only by its top entry).
fn files_under(dir: &Path) -> BTreeSet<String> {
    fn walk(root: &Path, d: &Path, out: &mut BTreeSet<String>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "chrome-profile" {
                out.insert(rel);
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.insert(rel);
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(dir, dir, &mut out);
    out
}

fn top_entries(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// One host tool call Codex made, as its stream shows it.
#[derive(Debug, Clone)]
struct Call {
    tool: String,
    arguments: Value,
    result: String,
}

/// The completed `mcp_tool_call` items of one run's stream.
fn calls_of(stream: &[String]) -> Vec<Call> {
    let mut out = Vec::new();
    for l in stream {
        let Ok(v) = serde_json::from_str::<Value>(l.trim()) else {
            continue;
        };
        if v["type"] != "item.completed" || v["item"]["type"] != "mcp_tool_call" {
            continue;
        }
        let item = &v["item"];
        let result = item["result"]["content"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        out.push(Call {
            tool: format!(
                "mcp__{}__{}",
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default()
            ),
            arguments: item["arguments"].clone(),
            result,
        });
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs the real Codex CLI (several real turns on the user's plan) on the sandbox's Lever replica"]
async fn sandbox_real_codex_fill() {
    if nv_browser::find_chrome().is_err() {
        eprintln!("SKIPPED: Chrome was not found on this machine");
        return;
    }
    let report_file =
        PathBuf::from(std::env::var("NV_E2E_REPORT").expect("set NV_E2E_REPORT to a file"));
    let captured = Captured::default();
    let _ = tracing_subscriber::fmt()
        .with_env_filter("info")
        .with_ansi(false)
        .with_writer(captured.clone())
        .try_init();
    let cwd = std::env::current_dir().unwrap();
    let cwd_before = top_entries(&cwd);
    let dir = tempfile::Builder::new()
        .prefix("nv-sandbox-codex-")
        .tempdir()
        .unwrap();
    let _end_chrome = EndChrome(dir.path().join("chrome-profile"));
    let started = Instant::now();
    let host = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        sandbox: Some(SandboxOptions {
            headless: true,
            fill_agent: Some(AgentKind::Codex),
            ..Default::default()
        }),
        ..HostConfig::default()
    })
    .await
    .unwrap();
    // Only the fill agent reaches outside (its own model API): no board, no `claude`, no icons.
    assert_eq!(
        host.outside,
        Outside {
            fill_agent: true,
            ..Outside::default()
        }
    );
    let start_line = String::from_utf8_lossy(&captured.0.lock().unwrap()).to_string();
    let line = start_line
        .lines()
        .find(|l| l.contains("nostavio-host listening"))
        .unwrap_or_default()
        .to_string();
    assert!(line.contains("sandbox=true"), "{line}");
    assert!(line.contains("sandbox_fill_agent=codex"), "{line}");
    assert!(
        line.contains("board_feed=false") && line.contains("claude_cli=false"),
        "{line}"
    );
    // The use runs on Codex; Codex is the real one (its version), its form filling ready here.
    let settings = host.ctx.store().unwrap().get_settings().unwrap();
    assert_eq!(
        settings
            .automation
            .per_use
            .get(AiUseKind::UnknownFields)
            .agent(),
        Some(AgentKind::Codex)
    );
    let codex = host
        .ctx
        .services
        .agents
        .info(&host.ctx, AgentKind::Codex)
        .unwrap();
    assert!(codex.tasks.form_fill.is_ready());
    let codex_version = codex.version.clone().unwrap_or_default();

    let site = host.sandbox_site.clone().unwrap();
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    let ws = nv_core::demo::workspace();
    let key = ws
        .postings
        .iter()
        .find(|p| p.key.board == Replica::Lever.board())
        .unwrap()
        .key
        .clone();
    let listed = Instant::now();
    loop {
        let roles = client
            .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
            .await
            .unwrap();
        if roles.items.iter().any(|r| r.posting.key == key) {
            break;
        }
        assert!(
            listed.elapsed() < Duration::from_secs(30),
            "Lever not listed"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let added = client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![key.clone()],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    assert_eq!(added.added.len(), 1, "{:?}", added.rejected);
    let id = added.added[0].id.clone();

    let mut answered: Vec<(String, String)> = Vec::new();
    let mut posts_before_approval: Option<usize> = None;
    let mut all_posts_before_approval: Option<usize> = None;
    let mut seen_needs: BTreeSet<String> = BTreeSet::new();
    loop {
        assert!(started.elapsed() < LIMIT, "the walk timed out");
        let a = host.ctx.store().unwrap().application(&id).unwrap().unwrap();
        match a.status {
            AppStatus::Submitted => break,
            AppStatus::Stopped | AppStatus::Uncertain => {
                panic!("ended {:?}: {:?}\n{}", a.status, a.stop_reason, log_of(&a))
            }
            _ => {}
        }
        for n in &a.needs {
            if !seen_needs.insert(n.id.clone()) && n.kind != NeedKind::ApproveSubmit {
                continue;
            }
            match n.kind {
                NeedKind::ApproveVersion => {
                    let _ = client
                        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                            application_id: a.id.clone(),
                            version_id: n.version_id.clone().or(a.version_id.clone()).unwrap(),
                        })
                        .await;
                }
                NeedKind::ApproveSubmit if a.status == AppStatus::ReadyToSubmit => {
                    if posts_before_approval.is_some() {
                        continue;
                    }
                    posts_before_approval = Some(lever_posts(&host));
                    all_posts_before_approval = Some(site.posts().len());
                    assert_eq!(lever_posts(&host), 0, "a post before approval");
                    assert_eq!(site.posts().len(), 0, "a post before approval");
                    client
                        .call::<methods::AppsApproveSubmit>(AppIdParams {
                            application_id: a.id.clone(),
                        })
                        .await
                        .unwrap();
                }
                NeedKind::Question | NeedKind::Consent => {
                    let value = if n.kind == NeedKind::Consent {
                        nv_core::CONSENT_AGREE.to_string()
                    } else {
                        persona_answer(n)
                    };
                    eprintln!("ANSWERING {:?} {:?} with {value:?}", n.prompt, n.options);
                    answered.push((n.prompt.clone(), value.clone()));
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value,
                            save: false,
                        })
                        .await;
                }
                NeedKind::ApproveSubmit | NeedKind::Budget => {}
                other => panic!("unexpected need {other:?}: {}\n{}", n.prompt, log_of(&a)),
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let walk = started.elapsed();
    let app = host.ctx.store().unwrap().application(&id).unwrap().unwrap();
    eprintln!("--- application log\n{}", log_of(&app));

    // After approval: exactly one submission, the application Sent, the site's confirmation.
    assert_eq!(posts_before_approval, Some(0));
    assert_eq!(all_posts_before_approval, Some(0));
    let lever_after = lever_posts(&host);
    let all_after = site.posts().len();
    assert_eq!(lever_after, 1, "exactly one submission");
    assert_eq!(all_after, 1, "nothing else was posted");
    assert!(site.posts()[0].submit);
    assert_eq!(app.status, AppStatus::Submitted);
    let sent = client
        .call::<methods::AppsList>(AppsListParams {
            filter: AppFilter::Sent,
            ..AppsListParams::default()
        })
        .await
        .unwrap();
    assert!(sent.items.iter().any(|x| x.id == id), "listed as Sent");
    let proof = app.proof.clone().unwrap();
    assert_eq!(proof.host, "127.0.0.1");

    // Codex really ran, and only through the host's tools.
    let runs = host.ctx.services.agents.sandbox_fill_runs();
    let files_after = files_under(dir.path());
    let stray: Vec<&String> = files_after
        .iter()
        .filter(|f| {
            let top = f.split('/').next().unwrap_or_default();
            !HOST_PLACES.contains(&top) || top == "runs"
        })
        .collect();
    let cwd_after = top_entries(&cwd);
    let mut tools_seen: BTreeSet<String> = BTreeSet::new();
    let mut lookups: Vec<(String, String)> = Vec::new();
    let mut sets: Vec<(String, String)> = Vec::new();
    let mut asks: Vec<(String, String)> = Vec::new();
    let mut usage = nv_core::StepUsage::default();
    let mut ends: Vec<String> = Vec::new();
    for r in &runs {
        ends.push(r.end.clone());
        usage.input += r.usage.input;
        usage.cache_read += r.usage.cache_read;
        usage.output += r.usage.output;
        usage.turns += r.usage.turns;
        for (name, allowed) in nv_agent::confinement::stream_items(AgentKind::Codex, &r.stream) {
            tools_seen.insert(name.clone());
            assert!(
                allowed && name.starts_with("mcp__nostavio__"),
                "Codex's stream holds {name}"
            );
        }
        for c in calls_of(&r.stream) {
            match c.tool.as_str() {
                "mcp__nostavio__answer_lookup" => lookups.push((
                    c.arguments["field_label"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    c.result.clone(),
                )),
                "mcp__nostavio__field_set" => sets.push((
                    c.arguments["ref"].as_str().unwrap_or_default().to_string(),
                    c.arguments["value"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                )),
                "mcp__nostavio__ask_user" => asks.push((
                    c.arguments["question"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    c.result.clone(),
                )),
                _ => {}
            }
        }
    }
    // Where each value Codex set came from.
    let bank: Vec<&(String, String)> = lookups
        .iter()
        .filter(|(_, v)| !v.trim().is_empty() && !v.starts_with("unknown"))
        .collect();
    let mut provenance: Vec<Value> = Vec::new();
    let mut invented: Vec<(String, String)> = Vec::new();
    for (r, v) in &sets {
        let from = if let Some((l, _)) = bank.iter().find(|(_, b)| same(b, v)) {
            format!("answer_lookup \"{l}\" (the demo bank)")
        } else if let Some((q, _)) = answered.iter().find(|(_, a)| same(a, v)) {
            format!("the answered question \"{q}\"")
        } else {
            invented.push((r.clone(), v.clone()));
            "NOWHERE (invented)".to_string()
        };
        provenance.push(json!({ "ref": r, "value": v, "from": from }));
    }
    let report = json!({
        "codexVersion": codex_version,
        "replica": "Lever (Halden), host-submitted",
        "walkSeconds": walk.as_secs(),
        "codexRuns": runs.len(),
        "codexRunEnds": ends,
        "codexModelTurns": usage.turns,
        "tokens": { "input": usage.input, "cachedInput": usage.cache_read, "output": usage.output, "total": usage.total_tokens() },
        "toolsSeen": tools_seen,
        "lookups": lookups.iter().map(|(l, v)| json!({"label": l, "answer": v})).collect::<Vec<_>>(),
        "askUser": asks.iter().map(|(q, a)| json!({"question": q, "answer": a})).collect::<Vec<_>>(),
        "answeredByTest": answered.iter().map(|(q, a)| json!({"question": q, "answer": a})).collect::<Vec<_>>(),
        "fieldSets": provenance,
        "postsBeforeApproval": all_posts_before_approval,
        "postsAfterApproval": all_after,
        "leverPostsAfterApproval": lever_after,
        "status": format!("{:?}", app.status),
        "confirmation": proof.confirmation_id,
        "strayFiles": stray,
        "cwdNewEntries": cwd_after.difference(&cwd_before).collect::<Vec<_>>(),
        "log": app.log.iter().map(|l| format!("{}: {}", l.op, l.summary)).collect::<Vec<_>>(),
    });
    std::fs::write(&report_file, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    eprintln!("report: {}", report_file.display());
    // Keep each run's raw stream beside the report (fictional data only), for diagnosis.
    for (i, r) in runs.iter().enumerate() {
        let _ = std::fs::write(
            report_file.with_extension(format!("run{i}.jsonl")),
            r.stream.join("\n"),
        );
        let _ = std::fs::write(
            report_file.with_extension(format!("run{i}.args.json")),
            serde_json::to_string_pretty(&r.args).unwrap(),
        );
    }

    assert!(!runs.is_empty(), "Codex never ran");
    assert!(!sets.is_empty(), "Codex set no field");
    assert!(invented.is_empty(), "values from nowhere: {invented:?}");
    assert!(
        stray.is_empty(),
        "files outside the host's places: {stray:?}"
    );
    assert_eq!(cwd_after, cwd_before, "the working folder changed");

    client.close();
    host.shutdown().await;
    let left =
        nv_browser::profile_processes(&dir.path().join("chrome-profile")).unwrap_or_default();
    assert!(left.is_empty(), "Chrome left running: {left:?}");
}
