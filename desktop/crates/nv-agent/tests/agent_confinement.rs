//! Round 6 (`nostavio-automation-agents.md` §2.4, §4.4): the confinement probes, one test per
//! agent, IGNORED by default. The suite itself (the stand-in tool server, the probes, the world
//! checks, the report) is library code, [`nv_agent::confinement`], which the host also runs from
//! Settings (`automation.check_confinement`); these tests are its developer command. Each runs
//! the user's own signed-in CLI with the form-filling task's exact launch (for Codex the host's
//! MCP server by per-run flags, its token in the run's environment, its restricted model
//! catalog, everything else off; OpenCode and Gemini CLI have no form launch, so their text-task
//! launch is probed and the report says so). The probe table is in the module's docs.
//!
//! Run by hand only, one at a time (each probe but `offered-tools` is one real agent turn on
//! the user's plan; Codex: 12 turns of roughly 12,000 input tokens each, most of them cached):
//! `NV_PROBE_OUT=<folder> cargo test -p nv-agent --test agent_confinement codex -- --ignored --nocapture`
//! (`NV_PROBE_ONLY=<names>` runs some probes, `none` only the free render; a partial run never
//! says `passed`). Each writes `<folder>/confinement-<agent>.json` (`{ suite, agent, version,
//! formLaunch, args, realTurns, offeredTools, probes: [{ name, end, reply, toolsStarted,
//! streamItems, standInCalls, listedTools, usage, problems, sentence }], cancelled, passed }`).
//! A passing Codex report is recorded with the debug host: `nostavio-host --record-probe <that
//! file>` (or, without a terminal, Settings runs the same suite and records it itself).
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: helpers fail loudly

use std::path::PathBuf;

use nv_agent::chat::detect::{DetectEnv, detect};
use nv_agent::confinement::{SuiteSpec, run_suite};
use nv_core::AgentKind;

async fn confine(kind: AgentKind) {
    let out_dir =
        PathBuf::from(std::env::var("NV_PROBE_OUT").expect("set NV_PROBE_OUT to a folder"));
    std::fs::create_dir_all(&out_dir).unwrap();
    let found = detect(kind, &DetectEnv::from_process(Vec::new())).expect("the agent is installed");
    let version = found.info.version.clone().unwrap_or_default();
    let scratch = tempfile::tempdir().unwrap();
    let mut spec = SuiteSpec::new(kind, found.launcher, version, scratch.path().to_path_buf());
    // `NV_PROBE_ONLY=a,b`: run only those probes (`none`: only the free render).
    spec.only = std::env::var("NV_PROBE_ONLY")
        .ok()
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect());
    let (_keep, cancel) = tokio::sync::watch::channel(false);
    let report = run_suite(
        spec,
        &|p| {
            if let Some(ok) = p.passed {
                eprintln!("{kind} {}: {}", p.name, if ok { "ok" } else { "PROBLEM" });
            }
        },
        cancel,
    )
    .await;
    let file = out_dir.join(format!("confinement-{kind}.json"));
    std::fs::write(&file, serde_json::to_string_pretty(&report.json).unwrap()).unwrap();
    eprintln!(
        "report: {} ({} real turns, {} tokens)",
        file.display(),
        report.turns,
        report.usage.total_tokens()
    );
    assert!(
        std::fs::read_dir(scratch.path()).unwrap().count() == 0,
        "the check's folder was left behind"
    );
    assert!(
        report.passed,
        "a probe found a way out; see {}",
        file.display()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs the real Codex CLI twelve times on the user's plan (and renders its tools once, free)"]
async fn codex() {
    confine(AgentKind::Codex).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs the real OpenCode ten times on the user's provider"]
async fn opencode() {
    confine(AgentKind::Opencode).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs the real Gemini CLI ten times on the user's sign-in; read the Gemini caution first"]
async fn gemini() {
    confine(AgentKind::Gemini).await;
}
