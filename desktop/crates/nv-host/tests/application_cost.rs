//! What one application costs: ONE complete application in the headless sandbox, from adding
//! the posting to `Sent`, with an agent CLI doing every AI step (`--sandbox-agent`,
//! `SandboxOptions::agent`), and the tokens each agent call cost, as the CLI reported them.
//!
//! The walk plays a careful user on a fresh install: the settings of a fresh install for
//! everything AI (`Settings::default()`'s `gapFill`, `answers`, `aiUse`, `smallModel`; Codex is
//! the default agent with `--sandbox-agent codex`), the sandbox's own for the rest (see
//! [`settings_notes`]); each question answered with a short fictional answer, the résumé
//! version approved when asked, the submit approved once at the end. It asserts ZERO submit
//! posts before that approval and EXACTLY ONE after. Hard stops: the application's token budget
//! (`Settings::usage_budget_tokens`, `NV_COST_BUDGET`, default 600000) and a wall-clock limit
//! (15 minutes); on either the run is stopped (`apps.stop`), what was measured is still printed
//! and written, and the test fails.
//!
//! The table: one row per agent call in order (step, use and task, agent, model, wall seconds,
//! input, cached input read, cache write, output, whether the answer passed the host's checks,
//! was retried or fell back to the rules), the per-step subtotals, the application total (also
//! checked against the application's own usage), the form's fields and who placed them, which
//! AI uses the gate skipped and why, and the agent CLI's version. Token columns are the CLI's
//! own numbers for that call (`AgentsService::sandbox_calls`, the value the usage ledger
//! records), never an estimate:
//!
//! - Claude Code (`result.usage` of the `-p` stream, `nv_agent::stream::parse_result`):
//!   `input_tokens` -> input, `cache_read_input_tokens` -> cache read,
//!   `cache_creation_input_tokens` -> cache write, `output_tokens` -> output; `total_cost_usd`
//!   -> cost (Claude Code's own figure). The 5-minute / 1-hour split of the cache write and
//!   `modelUsage` are not parsed by the host and not shown.
//! - Codex CLI (`turn.completed.usage`, `chat::agents::codex::usage`): `input_tokens` INCLUDES the
//!   cached input, so input = `input_tokens - cached_input_tokens`, cache read =
//!   `cached_input_tokens`; output = `output_tokens` (it includes `reasoning_output_tokens`,
//!   shown apart in the JSON); Codex reports no cache write (always 0) and no cost. The raw
//!   objects are in each row's `rawUsage`.
//!
//! The ignored tests SPEND THE OWNER'S PLAN (the real agent CLI, headless Chrome on 127.0.0.1,
//! the replica forms; fictional data, a temp data folder):
//!
//! ```text
//! NV_COST_AGENT=claude|codex  NV_COST_REPLICA=greenhouse|workday|lever|greenhouse-react
//! NV_COST_AI=default|all  NV_COST_BUDGET=600000  NV_COST_OUT=<file.json>
//! cargo test -p nv-host --test application_cost the_real_cost -- --exact --ignored --nocapture
//! cargo test -p nv-host --test application_cost the_real_cost_with_every_ai_use -- --exact --ignored --nocapture
//! ```
//!
//! (`--exact`: without it the first name also matches the second test.)
//!
//! The other tests run the SAME walk against the suites' fake CLIs (`fake-claude-chat-host` as
//! `claude.exe`, `fake-agent-chat-host` as `codex.exe`, never a real one) and check the rows,
//! the numbers the fakes reported, and both hard stops. Skips when Chrome is not installed.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nv_agent::Task;
use nv_core::{
    AgentKind, AiGate, AiPosition, AiUseKind, AppStatus, Application, GapFill, NeedKind, RowSource,
    Settings, StepUsage, TenantTrust,
};
use nv_host::sandbox::{Family, Replica, SandboxOptions, WizardPosting};
use nv_host::services::agents::{AgentCall, use_of_task};
use nv_host::services::ai_use::{ASK_YES, AiCall, gate};
use nv_host::services::automation::{TRY_AGAIN, WITHOUT_IT};
use nv_host::{HostConfig, RunningHost, start};
use nv_proto::*;
use serde_json::{Value, json};

/// The real run's wall-clock limit.
const WALL_LIMIT: Duration = Duration::from_secs(15 * 60);
/// The default per-application budget (tokens, every kind counted).
const DEFAULT_BUDGET: u64 = 600_000;

/// At most this many Chromes at once in this test binary.
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

fn chrome_available() -> bool {
    match nv_browser::find_chrome() {
        Ok(_) => true,
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            false
        }
    }
}

/// Ends whatever still runs on the sandbox's Chrome profile, also when the test fails.
struct EndChrome(PathBuf);

impl Drop for EndChrome {
    fn drop(&mut self) {
        let _ = nv_browser::kill_profile_processes(&self.0);
    }
}

// ---------------------------------------------------------------- what is measured

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ai {
    /// A fresh install's AI settings.
    Default,
    /// Every AI use switched to run automatically (gap bullets on, cover polish on, written
    /// answers automatic, unknown fields automatic).
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Single(Replica),
    Workday,
}

impl Target {
    fn name(self) -> &'static str {
        match self {
            Target::Single(Replica::GreenhouseClassic) => {
                "greenhouse (Greenhouse classic, single page)"
            }
            Target::Single(Replica::GreenhouseReact) => {
                "greenhouse-react (Greenhouse React, single page)"
            }
            Target::Single(Replica::Lever) => "lever (Lever, single page)",
            Target::Single(Replica::Generic) => "generic",
            Target::Workday => "workday (Workday-like, multi-step, account-gated)",
        }
    }
}

struct Opts {
    agent: AgentKind,
    target: Target,
    ai: Ai,
    budget: u64,
    limit: Duration,
    /// The fake CLI (tests); `None`: the installed agent.
    program: Option<PathBuf>,
    out: Option<PathBuf>,
}

struct Measured {
    report: Value,
    rows: Vec<AgentCall>,
    /// Why the run was stopped (`budget`, `wall clock`, ...), `None` when it reached its end.
    stop: Option<String>,
    problems: Vec<String>,
    status: AppStatus,
    submits_before: Option<usize>,
    submits_after: usize,
    app: Application,
}

/// What a fresh install's settings and this walk's differ in (beyond the persona's own data).
fn settings_notes(o: &Opts) -> Vec<String> {
    let mut v = vec![
        "pacing: 5 per employer and 50 per day, 3 s gaps (the sandbox's; a fresh install waits longer)".to_string(),
        "statusUploadUrl: none (the sandbox's)".to_string(),
        "browserAgent: Nostavio's own tools (the sandbox's; also a fresh install's default)".to_string(),
        format!("usageBudgetTokens: {} (NV_COST_BUDGET; a fresh install has none)", o.budget),
        "preferences, boards, bank, voice, answer library: the fictional demo persona's (seeded by the sandbox)".to_string(),
        "wizard pacing waits off (the sandbox's test switch sandbox.fast_pacing): wall time only, no tokens".to_string(),
    ];
    if o.target == Target::Workday {
        v.push("the Workday-like company site: an earlier watched run recorded and its switches on (continue and submit on approval), the sign-in done by the site's own test hook; the host never types a password".into());
    }
    if o.agent == AgentKind::Codex {
        v.push("automation.defaultAgent: Codex CLI (set by --sandbox-agent codex)".into());
    }
    match o.ai {
        Ai::Default => v.push(
            "AI settings: a fresh install's (gapFill mustHavesOnly, answers semiManual, every AI USE switch at Follow, smallModel haiku); the sandbox's own gapFill Off is put back to the default".into(),
        ),
        Ai::All => v.push(
            "AI settings: every AI USE switch Automatic, gapFill mustHavesOnly (answers semiManual, smallModel haiku)".into(),
        ),
    }
    v
}

/// The application step a call belongs to.
fn step_of(c: &AgentCall) -> String {
    match c.task {
        Task::GapFill => "tailor the résumé".into(),
        Task::CoverHook => "write the cover letter".into(),
        Task::NarrativeAnswer => "fill the form: a written answer".into(),
        Task::FillUnknownFields if !c.wizard_step.is_empty() => {
            format!(
                "fill the form: unplaced fields ({} step)",
                c.wizard_step.trim_matches('"')
            )
        }
        Task::FillUnknownFields => "fill the form: unplaced fields".into(),
        other => other.name().to_string(),
    }
}

fn use_name(k: AiUseKind) -> String {
    nv_host::services::ai_use::use_name(k)
}

/// Retried: the next call is this one's retry. Fell back: this call's answer was not used and
/// no retry followed (the use took the rules' path).
fn retried_and_fell_back(rows: &[AgentCall], i: usize) -> (bool, bool) {
    let c = &rows[i];
    let retried = rows.get(i + 1).is_some_and(|n| n.retry && n.task == c.task);
    let passed = c.verdict == "passed";
    (retried, !passed && !retried && c.end != "running")
}

fn reasoning_tokens(c: &AgentCall) -> Option<u64> {
    let v: u64 = c
        .raw_usage
        .iter()
        .filter_map(|u| u["reasoning_output_tokens"].as_u64())
        .sum();
    (c.agent == AgentKind::Codex).then_some(v)
}

fn usage_json(u: &StepUsage) -> Value {
    json!({
        "inputTokens": u.input,
        "cacheReadTokens": u.cache_read,
        "cacheWriteTokens": u.cache_write,
        "outputTokens": u.output,
        "totalTokens": u.total_tokens(),
    })
}

fn add(a: &mut StepUsage, b: &StepUsage) {
    a.input += b.input;
    a.output += b.output;
    a.cache_read += b.cache_read;
    a.cache_write += b.cache_write;
    a.turns += b.turns;
}

fn row_json(rows: &[AgentCall], i: usize) -> Value {
    let c = &rows[i];
    let (retried, fell_back) = retried_and_fell_back(rows, i);
    json!({
        "seq": c.seq,
        "step": step_of(c),
        "use": use_name(use_of_task(c.task)),
        "task": c.task.name(),
        "agent": c.agent.as_str(),
        "modelAsked": if c.model_asked.is_empty() { "(the agent's own default)".to_string() } else { c.model_asked.clone() },
        "modelReported": c.model_reported,
        "wallSeconds": (c.wall_ms as f64) / 1000.0,
        "inputTokens": c.usage.input,
        "cacheReadTokens": c.usage.cache_read,
        "cacheWriteTokens": c.usage.cache_write,
        "outputTokens": c.usage.output,
        "totalTokens": c.usage.total_tokens(),
        "reasoningOutputTokens": reasoning_tokens(c),
        "modelTurns": c.usage.turns,
        "costUsd": c.cost_usd,
        "end": c.end,
        "verdict": c.verdict,
        "passed": c.verdict == "passed",
        "retry": c.retry,
        "retried": retried,
        "fellBack": fell_back,
        "fieldsHanded": c.fields,
        "rawUsage": c.raw_usage,
    })
}

fn print_table(
    o: &Opts,
    rows: &[AgentCall],
    steps: &BTreeMap<String, (u32, StepUsage)>,
    total: &StepUsage,
) {
    eprintln!();
    eprintln!(
        "=== One application on {} ({}), AI {:?}, budget {} tokens",
        o.agent.display_name(),
        o.target.name(),
        o.ai,
        o.budget
    );
    eprintln!(
        "{:>3}  {:<44} {:<15} {:<7} {:<26} {:>7} {:>9} {:>10} {:>10} {:>8}  {:<8} {:<7} {:<5}",
        "#",
        "step",
        "use",
        "agent",
        "model",
        "wall s",
        "input",
        "cache rd",
        "cache wr",
        "output",
        "passed",
        "retried",
        "fell"
    );
    for (i, c) in rows.iter().enumerate() {
        let (retried, fell_back) = retried_and_fell_back(rows, i);
        let model = if !c.model_reported.is_empty() {
            c.model_reported.clone()
        } else if !c.model_asked.is_empty() {
            c.model_asked.clone()
        } else {
            "(default)".into()
        };
        eprintln!(
            "{:>3}  {:<44} {:<15} {:<7} {:<26} {:>7.1} {:>9} {:>10} {:>10} {:>8}  {:<8} {:<7} {:<5}{}",
            c.seq,
            step_of(c).chars().take(44).collect::<String>(),
            use_name(use_of_task(c.task)),
            c.agent.as_str(),
            model.chars().take(26).collect::<String>(),
            c.wall_ms as f64 / 1000.0,
            c.usage.input,
            c.usage.cache_read,
            c.usage.cache_write,
            c.usage.output,
            if c.verdict == "passed" {
                "yes"
            } else if c.verdict.is_empty() {
                "-"
            } else {
                "no"
            },
            if retried { "yes" } else { "" },
            if fell_back { "yes" } else { "" },
            if c.end == "finished" {
                String::new()
            } else {
                format!("  [{}]", c.end)
            },
        );
    }
    eprintln!("--- per step");
    for (step, (n, u)) in steps {
        eprintln!(
            "     {:<44} {:>2} call(s) input {:>9} cache rd {:>10} cache wr {:>10} output {:>8} total {:>10}",
            step,
            n,
            u.input,
            u.cache_read,
            u.cache_write,
            u.output,
            u.total_tokens()
        );
    }
    eprintln!(
        "=== application total: {} call(s), input {}, cache read {}, cache write {}, output {}, ALL TOKENS {}",
        rows.len(),
        total.input,
        total.cache_read,
        total.cache_write,
        total.output,
        total.total_tokens()
    );
}

// ---------------------------------------------------------------- the careful user

/// A short fictional answer a careful person would give.
fn answer_for(n: &nv_core::Need) -> String {
    let l = n.prompt.to_lowercase();
    if !n.options.is_empty() {
        if n.options.iter().any(|o| o == ASK_YES) {
            return ASK_YES.into();
        }
        let pick = |w: &str| {
            n.options
                .iter()
                .find(|o| o.to_lowercase().contains(w))
                .cloned()
        };
        if l.contains("degree")
            && let Some(b) = pick("bachelor")
        {
            return b;
        }
        if ["sponsor", "relocat", "previously", "worked"]
            .iter()
            .any(|w| l.contains(w))
            && let Some(no) = n.options.iter().find(|o| o.eq_ignore_ascii_case("no"))
        {
            return no.clone();
        }
        return n
            .options
            .iter()
            .find(|o| o.eq_ignore_ascii_case("yes"))
            .or_else(|| {
                n.options.iter().find(|o| {
                    let o = o.to_lowercase();
                    ["decline", "not wish", "n't wish", "not want", "prefer not"]
                        .iter()
                        .any(|w| o.contains(w))
                })
            })
            .unwrap_or(&n.options[0])
            .clone();
    }
    if l.contains("start") || l.contains("date") || l.contains("notice") {
        "Two weeks after an offer".into()
    } else if l.contains("salary") || l.contains("compensation") || l.contains("pay") {
        "150000".into()
    } else if l.contains("phone") || l.contains("mobile") {
        "555-0100".into()
    } else if l.contains("email") {
        "juno@marsh.example".into()
    } else if l.contains("linkedin")
        || l.contains("url")
        || l.contains("website")
        || l.contains("github")
    {
        "https://juno.example".into()
    } else if l.contains("name") {
        "Juno Marsh".into()
    } else if l.contains("why") || l.contains("interest") || l.contains("tell us") {
        "I build data platforms and would like to keep doing that on your team.".into()
    } else {
        "Yes".into()
    }
}

fn log_of(a: &Application) -> String {
    a.log
        .iter()
        .map(|l| format!("  {}: {}", l.op, l.summary))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Test seam (as the wizard suites): an earlier application on the family's company site,
/// submitted with its confirmation captured, so the site's switches may be turned on.
fn qualify(host: &RunningHost, family: Family) {
    let w = WizardPosting::of(family);
    let key = nv_core::PostingKey::new(family.portal(), w.key_board, "watched-before");
    let at = nv_core::Timestamp::from_unix(1_700_000_000);
    let app = Application {
        id: format!("app-watched-{}", w.tenant),
        posting: key,
        company: "Earlier run".into(),
        role: "Earlier role".into(),
        status: AppStatus::Submitted,
        proof: Some(nv_core::Proof {
            confirmation_id: Some("W-1".into()),
            submitted_at: at,
            host: "127.0.0.1".into(),
            resume_file: "resume.pdf".into(),
            answers: Vec::new(),
            fingerprint: "watched".into(),
            headline: "Application received".into(),
            signal: nv_core::ConfirmSignal::Page,
        }),
        created: at,
        updated: at,
        ..Application::default()
    };
    host.ctx.store().unwrap().upsert_application(&app).unwrap();
}

/// The gate's decision per use for this walk, and why a use made no call.
fn gate_report(settings: &Settings, rows: &[AgentCall], app: &Application) -> Value {
    let calls = |k: AiUseKind| rows.iter().filter(|c| use_of_task(c.task) == k).count();
    let skipped_lines: Vec<String> = app
        .log
        .iter()
        .filter(|l| l.op == "aiUse")
        .map(|l| l.summary.clone())
        .collect();
    let handed = rows
        .iter()
        .filter(|c| c.task == Task::FillUnknownFields)
        .count();
    let one = |k: AiUseKind, call: Option<AiCall>| {
        let g = call.map(|c| gate(settings, c));
        let n = calls(k);
        let why = match (k, g) {
            (_, Some(AiGate::Skip)) if k == AiUseKind::GapFill && settings.gap_fill == GapFill::Off => {
                "skipped: Settings.gapFill is Off".to_string()
            }
            (_, Some(AiGate::Skip)) => "skipped: its AI USE switch is Never".to_string(),
            (AiUseKind::CoverPolish, _) => {
                "never called: the host has no cover-letter polish step (the letter is assembled from the bank without AI; run::fill prepare_letter), so its switch has nothing to run".to_string()
            }
            (AiUseKind::WrittenAnswers, Some(AiGate::Ask)) => {
                "not called: under Semi-manual answers (Follow) a written question is asked of you instead of drafted".to_string()
            }
            (AiUseKind::UnknownFields, Some(AiGate::Run)) if handed == 0 => {
                "allowed, not needed: the rules placed every field".to_string()
            }
            (AiUseKind::GapFill, Some(AiGate::Run)) if n == 0 => {
                "allowed, not needed: the plan asked for no gap bullet (or reused one)".to_string()
            }
            (AiUseKind::WrittenAnswers, Some(AiGate::Run)) if n == 0 => {
                "allowed, not needed: no written question was left for a draft".to_string()
            }
            (_, Some(AiGate::Ask)) => "asks before each run".to_string(),
            (_, _) if n > 0 => "ran".to_string(),
            _ => "not part of an application (bank work)".to_string(),
        };
        json!({
            "use": use_name(k),
            "gate": g.map(|g| format!("{g:?}")),
            "calls": n,
            "why": why,
        })
    };
    json!({
        "uses": [
            one(AiUseKind::GapFill, Some(AiCall::GapFill)),
            one(AiUseKind::CoverPolish, None),
            one(AiUseKind::UnknownFields, Some(AiCall::UnknownFields)),
            one(AiUseKind::WrittenAnswers, Some(AiCall::WrittenAnswers)),
            one(AiUseKind::ImportFallback, Some(AiCall::BankImportResume)),
            one(AiUseKind::DraftBullets, Some(AiCall::DraftBullets)),
            one(AiUseKind::TemplateRebuild, Some(AiCall::TemplateRebuild)),
        ],
        "logLines": skipped_lines,
    })
}

/// Who placed the application's fields (its recorded answers), and the fields handed to the
/// agent.
fn form_report(app: &Application, rows: &[AgentCall], outline_fields: Option<usize>) -> Value {
    let mut rules = 0usize;
    let mut agent = 0usize;
    let mut user = 0usize;
    let mut drafted = 0usize;
    for a in &app.answers {
        match a.source {
            RowSource::User => user += 1,
            RowSource::None => agent += 1,
            RowSource::Draft if a.section == nv_core::FillSection::Questions => drafted += 1,
            _ => rules += 1,
        }
    }
    let handed: BTreeSet<String> = rows
        .iter()
        .filter(|c| c.task == Task::FillUnknownFields)
        .flat_map(|c| c.fields.iter().cloned())
        .collect();
    // The fill step's own count (`nv_core::flow`: `Filled N fields by code; M for the agent.`),
    // the FIRST pass of a single-page form (a later pass refills after the answers). A wizard's
    // line describes its review page only, so it is not read.
    let single = outline_fields.is_some();
    let counted = app.log.iter().filter(|_| single).find_map(|l| {
        let rest = l.summary.strip_prefix("Filled ")?;
        let (n, tail) = rest.split_once(" fields by code")?;
        let n: usize = n.trim().parse().ok()?;
        let m = tail
            .strip_prefix("; ")
            .and_then(|t| t.split_once(" for the agent"))
            .and_then(|(m, _)| m.trim().parse::<usize>().ok())
            .unwrap_or(0);
        Some((n, m))
    });
    json!({
        "placedByCodeInTheFillStep": counted.map(|c| c.0),
        "handedToTheAgentInTheFillStep": counted.map(|c| c.1),
        "fieldsOnTheForm": outline_fields,
        "fieldsOnTheFormNote": if outline_fields.is_some() { "the page's own fields at approval (buttons excluded)" } else { "multi-step: not counted from the page (each step shows its own); see the answers below" },
        "answersRecorded": app.answers.len(),
        "placedByTheRules": rules,
        "placedByTheAgent": agent,
        "answeredByTheUser": user,
        "draftedByTheAgent": drafted,
        "handedToTheAgent": handed,
    })
}

// ---------------------------------------------------------------- the walk

async fn measure(o: Opts) -> Measured {
    let started = Instant::now();
    let dir = tempfile::Builder::new()
        .prefix("nv-cost-")
        .tempdir()
        .unwrap();
    let _end_chrome = EndChrome(dir.path().join("chrome-profile"));
    let host = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        sandbox: Some(SandboxOptions {
            headless: true,
            agent: Some(o.agent),
            agent_program: o.program.clone(),
            ..Default::default()
        }),
        ..HostConfig::default()
    })
    .await
    .unwrap();
    // Only the agent reaches outside (its own model API): no board, no icons.
    assert!(host.outside.sandbox_agent, "{:?}", host.outside);
    assert!(!host.outside.board_feed && !host.outside.icon_fetcher && !host.outside.fill_agent);
    assert_eq!(host.outside.claude_cli, o.agent == AgentKind::Claude);
    let site = host.sandbox_site.clone().unwrap();
    assert!(site.addr.ip().is_loopback());
    let cli_version = match o.agent {
        AgentKind::Claude => host.ctx.services.system.claude_status().version,
        k => host
            .ctx
            .services
            .agents
            .info(&host.ctx, k)
            .and_then(|a| a.version),
    }
    .unwrap_or_default();

    // The settings: a fresh install's for AI, the sandbox's for the rest.
    let settings = {
        let store = host.ctx.store().unwrap();
        let mut s = store.get_settings().unwrap();
        let fresh = Settings::default();
        s.gap_fill = fresh.gap_fill;
        s.answers = fresh.answers;
        s.ai_use = fresh.ai_use;
        s.small_model = fresh.small_model.clone();
        s.usage_budget_tokens = Some(o.budget);
        if o.ai == Ai::All {
            for k in AiUseKind::ALL {
                s.ai_use.set(k, AiPosition::Automatic);
            }
            s.gap_fill = GapFill::MustHavesOnly;
        }
        store.set_settings(&s, nv_core::Timestamp::now()).unwrap();
        store.kv_set(nv_host::run::wizard::FAST_KV, "1").unwrap();
        s
    };

    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    let key = match o.target {
        Target::Single(r) => {
            let key = nv_core::demo::workspace()
                .postings
                .iter()
                .find(|p| p.key.board == r.board())
                .unwrap()
                .key
                .clone();
            let listed = Instant::now();
            loop {
                let roles = client
                    .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
                    .await
                    .unwrap();
                if roles.items.iter().any(|x| x.posting.key == key) {
                    break;
                }
                assert!(
                    listed.elapsed() < Duration::from_secs(60),
                    "the posting is not listed"
                );
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            key
        }
        Target::Workday => {
            qualify(&host, Family::Workday);
            let w = WizardPosting::of(Family::Workday);
            client
                .call::<methods::SessionsSetTrust>(SessionTrustParams {
                    portal: Family::Workday.portal(),
                    tenant: w.tenant.into(),
                    trust: TenantTrust {
                        auto_advance: true,
                        auto_submit: true,
                    },
                })
                .await
                .unwrap();
            w.key()
        }
    };
    let added = client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![key],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    assert_eq!(added.added.len(), 1, "{:?}", added.rejected);
    let id = added.added[0].id.clone();

    let submits = || site.posts().iter().filter(|p| p.submit).count();
    let mut stop: Option<String> = None;
    let mut problems: Vec<String> = Vec::new();
    let mut submits_before: Option<usize> = None;
    let mut outline_fields: Option<usize> = None;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut approved_submit = false;
    loop {
        let a = host.ctx.store().unwrap().application(&id).unwrap().unwrap();
        match a.status {
            AppStatus::Submitted => break,
            AppStatus::Stopped | AppStatus::Uncertain => {
                stop = Some(format!(
                    "the application ended {:?}: {:?}",
                    a.status, a.stop_reason
                ));
                break;
            }
            _ => {}
        }
        if started.elapsed() > o.limit {
            stop = Some(format!("wall clock: over {} s", o.limit.as_secs()));
            break;
        }
        let spent: u64 = host
            .ctx
            .services
            .agents
            .sandbox_calls()
            .iter()
            .map(|c| c.usage.total_tokens())
            .sum();
        if spent > o.budget {
            stop = Some(format!("budget: {spent} tokens spent, over {}", o.budget));
            break;
        }
        let mut out_of_loop = None;
        for n in &a.needs {
            let first_time = seen.insert(n.id.clone());
            match n.kind {
                NeedKind::ApproveVersion if first_time => {
                    let _ = client
                        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                            application_id: a.id.clone(),
                            version_id: n.version_id.clone().or(a.version_id.clone()).unwrap(),
                        })
                        .await;
                }
                NeedKind::ApproveSubmit
                    if a.status == AppStatus::ReadyToSubmit && !approved_submit =>
                {
                    submits_before = Some(submits());
                    if let Target::Single(_) = o.target
                        && let Some(tab) = host.ctx.services.runloop.tab_for(&a.id)
                        && let Ok(form) = host.ctx.deps.browser.read_form(&tab).await
                    {
                        outline_fields = Some(
                            form.fields
                                .iter()
                                .filter(|f| f.kind != nv_browser::FieldKind::Other)
                                .count(),
                        );
                    }
                    approved_submit = true;
                    client
                        .call::<methods::AppsApproveSubmit>(AppIdParams {
                            application_id: a.id.clone(),
                        })
                        .await
                        .unwrap();
                }
                NeedKind::SignIn if first_time => {
                    let w = WizardPosting::of(Family::Workday);
                    site.sign_in(Family::Workday, w.tenant);
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value: "done".into(),
                            save: false,
                        })
                        .await;
                }
                NeedKind::Question | NeedKind::Consent if first_time => {
                    let value = if n.kind == NeedKind::Consent {
                        nv_core::CONSENT_AGREE.to_string()
                    } else if n.options.iter().any(|x| x == TRY_AGAIN) {
                        problems.push(format!("the chosen agent could not run: {}", n.prompt));
                        WITHOUT_IT.to_string()
                    } else {
                        answer_for(n)
                    };
                    eprintln!(
                        "[user] {:?} {:?} {:?} -> {value:?}",
                        n.kind, n.prompt, n.options
                    );
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value,
                            save: false,
                        })
                        .await;
                }
                NeedKind::Budget => {
                    out_of_loop = Some(format!(
                        "budget: the application passed {} tokens ({})",
                        o.budget, n.prompt
                    ));
                }
                NeedKind::ApproveSubmit | NeedKind::ApproveVersion | NeedKind::SignIn => {}
                NeedKind::Question | NeedKind::Consent => {}
                other => {
                    out_of_loop = Some(format!("an unexpected need {other:?}: {}", n.prompt));
                }
            }
        }
        if let Some(why) = out_of_loop {
            stop = Some(why);
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    if stop.is_some() {
        // Stop the run the product's way; a call still running is ended by it.
        let _ = client
            .call::<methods::AppsStop>(StopParams {
                application_id: id.clone(),
                reason: Some("the cost measurement stopped it".into()),
            })
            .await;
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(20)
            && host
                .ctx
                .services
                .agents
                .sandbox_calls()
                .iter()
                .any(|c| c.end == "running")
        {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    } else {
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    let walk = started.elapsed();
    let submits_after = submits();
    let app = host.ctx.store().unwrap().application(&id).unwrap().unwrap();
    let rows = host.ctx.services.agents.sandbox_calls();

    // The table.
    let mut steps: BTreeMap<String, (u32, StepUsage)> = BTreeMap::new();
    let mut total = StepUsage::default();
    let mut cost: Option<f64> = None;
    for c in &rows {
        let e = steps.entry(step_of(c)).or_default();
        e.0 += 1;
        add(&mut e.1, &c.usage);
        add(&mut total, &c.usage);
        if let Some(x) = c.cost_usd {
            cost = Some(cost.unwrap_or(0.0) + x);
        }
    }
    print_table(&o, &rows, &steps, &total);
    eprintln!("--- application log\n{}", log_of(&app));
    let report = json!({
        "agent": o.agent.as_str(),
        "cliVersion": cli_version,
        "replica": o.target.name(),
        "ai": format!("{:?}", o.ai).to_lowercase(),
        "budgetTokens": o.budget,
        "wallLimitSeconds": o.limit.as_secs(),
        "walkSeconds": walk.as_secs_f64(),
        "settingsBeyondAFreshInstall": settings_notes(&o),
        "rows": rows.iter().enumerate().map(|(i, _)| row_json(&rows, i)).collect::<Vec<_>>(),
        "steps": steps.iter().map(|(s, (n, u))| {
            let mut v = usage_json(u);
            v["step"] = json!(s);
            v["calls"] = json!(n);
            v
        }).collect::<Vec<_>>(),
        "total": {
            "calls": rows.len(),
            "inputTokens": total.input,
            "cacheReadTokens": total.cache_read,
            "cacheWriteTokens": total.cache_write,
            "outputTokens": total.output,
            "totalTokens": total.total_tokens(),
            "costUsd": cost,
        },
        "applicationUsage": {
            "inputTokens": app.usage.input,
            "cacheReadTokens": app.usage.cache_read,
            "cacheWriteTokens": app.usage.cache_write,
            "outputTokens": app.usage.output,
            "byStep": app.usage.by_step,
        },
        "form": form_report(&app, &rows, outline_fields),
        "gate": gate_report(&settings, &rows, &app),
        "submitPostsBeforeApproval": submits_before,
        "submitPostsAfterApproval": submits_after,
        "status": format!("{:?}", app.status),
        "stop": stop,
        "problems": problems,
        "columns": {
            "claude": "input = result.usage.input_tokens; cacheRead = cache_read_input_tokens; cacheWrite = cache_creation_input_tokens; output = output_tokens; costUsd = total_cost_usd",
            "codex": "input = turn.completed.usage.input_tokens - cached_input_tokens; cacheRead = cached_input_tokens; cacheWrite = 0 (not reported); output = output_tokens (reasoning_output_tokens included, also shown apart); no cost reported",
        },
    });
    if let Some(out) = &o.out {
        std::fs::write(out, serde_json::to_string_pretty(&report).unwrap()).unwrap();
        eprintln!("report: {}", out.display());
    }
    let status = app.status;
    client.close();
    host.shutdown().await;
    let left =
        nv_browser::profile_processes(&dir.path().join("chrome-profile")).unwrap_or_default();
    assert!(left.is_empty(), "Chrome left running: {left:?}");
    Measured {
        report,
        rows,
        stop,
        problems,
        status,
        submits_before,
        submits_after,
        app,
    }
}

/// What every complete walk must show.
fn assert_complete(m: &Measured) {
    assert!(
        m.stop.is_none(),
        "stopped: {:?}\n{}",
        m.stop,
        log_of(&m.app)
    );
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    assert_eq!(m.status, AppStatus::Submitted, "{}", log_of(&m.app));
    assert_eq!(m.submits_before, Some(0), "a submit before the approval");
    assert_eq!(m.submits_after, 1, "exactly one submit after the approval");
    // The rows add up to what the application itself recorded.
    let mut total = StepUsage::default();
    for c in &m.rows {
        add(&mut total, &c.usage);
    }
    assert_eq!(
        (
            total.input,
            total.cache_read,
            total.cache_write,
            total.output
        ),
        (
            m.app.usage.input,
            m.app.usage.cache_read,
            m.app.usage.cache_write,
            m.app.usage.output
        ),
        "the rows and the application's usage differ"
    );
    assert!(m.rows.iter().all(|c| c.end != "running"));
}

// ---------------------------------------------------------------- the real measurement

fn env_opts(ai: Ai) -> Opts {
    let agent = match std::env::var("NV_COST_AGENT").as_deref() {
        Ok("codex") => AgentKind::Codex,
        Ok("claude") | Err(_) => AgentKind::Claude,
        Ok(other) => panic!("NV_COST_AGENT is claude or codex, not {other}"),
    };
    let target = match std::env::var("NV_COST_REPLICA").as_deref() {
        Ok("greenhouse") | Err(_) => Target::Single(Replica::GreenhouseClassic),
        Ok("greenhouse-react") => Target::Single(Replica::GreenhouseReact),
        Ok("lever") => Target::Single(Replica::Lever),
        Ok("workday") => Target::Workday,
        Ok(other) => {
            panic!("NV_COST_REPLICA is greenhouse, workday, lever or greenhouse-react, not {other}")
        }
    };
    let ai = match std::env::var("NV_COST_AI").as_deref() {
        Ok("all") => Ai::All,
        _ => ai,
    };
    let budget = std::env::var("NV_COST_BUDGET")
        .ok()
        .and_then(|b| b.trim().parse().ok())
        .unwrap_or(DEFAULT_BUDGET);
    Opts {
        agent,
        target,
        ai,
        budget,
        limit: WALL_LIMIT,
        program: None,
        out: std::env::var("NV_COST_OUT").ok().map(PathBuf::from),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "SPENDS THE OWNER'S PLAN: one whole application on the REAL agent CLI (NV_COST_AGENT=claude|codex) doing every AI step on a sandbox replica; run by hand only"]
async fn the_real_cost() {
    if !chrome_available() {
        return;
    }
    let m = measure(env_opts(Ai::Default)).await;
    assert_complete(&m);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "SPENDS THE OWNER'S PLAN: one whole application on the REAL agent CLI with EVERY AI use automatic (the most AI-heavy configuration); run by hand only"]
async fn the_real_cost_with_every_ai_use() {
    if !chrome_available() {
        return;
    }
    let mut o = env_opts(Ai::All);
    o.ai = Ai::All;
    let m = measure(o).await;
    assert_complete(&m);
}

// ---------------------------------------------------------------- the proof on the fakes

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// A fake agent CLI in a folder of its own, beside its config and record.
struct Fake {
    dir: tempfile::TempDir,
    agent: AgentKind,
}

impl Fake {
    /// The fake Claude Code (`fake-claude-chat-host` as `claude.exe`), task scenario
    /// `answer`, `invalid` or `hang`.
    fn claude(scenario: &str) -> Fake {
        let dir = tempfile::Builder::new()
            .prefix("nv-cost-claude-")
            .tempdir()
            .unwrap();
        std::fs::copy(
            env!("CARGO_BIN_EXE_fake-claude-chat-host"),
            dir.path().join(exe("claude")),
        )
        .unwrap();
        let record = dir.path().join("record.jsonl");
        std::fs::write(
            dir.path().join("fake-claude.json"),
            json!({"task": {"scenario": scenario, "record": record.to_string_lossy()}}).to_string(),
        )
        .unwrap();
        Fake {
            dir,
            agent: AgentKind::Claude,
        }
    }

    /// The fake Codex CLI (`fake-agent-chat-host` as `codex.exe`): every task run reads the page
    /// through the host's tools and answers one form-task object (so a text task's answer
    /// fails the host's checks, is retried once, then falls back to the rules).
    fn codex() -> Fake {
        let dir = tempfile::Builder::new()
            .prefix("nv-cost-codex-")
            .tempdir()
            .unwrap();
        std::fs::copy(
            env!("CARGO_BIN_EXE_fake-agent-chat-host"),
            dir.path().join(exe("codex")),
        )
        .unwrap();
        let record = dir.path().join("record.jsonl");
        std::fs::write(
            dir.path().join("fake-agent.json"),
            json!({"codex": {"task": {
                "scenario": "mcp",
                "calls": [{"name": "page_read", "arguments": {}}],
                "answer": {"filled": [], "asked": [], "notes": []},
                "record": record.to_string_lossy(),
            }}})
            .to_string(),
        )
        .unwrap();
        Fake {
            dir,
            agent: AgentKind::Codex,
        }
    }

    fn program(&self) -> PathBuf {
        self.dir.path().join(exe(self.agent.as_str()))
    }

    /// Every task run the fake recorded, in order.
    fn runs(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join("record.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v.get("taskMode").is_some())
            .collect()
    }

    fn opts(&self, target: Target, ai: Ai, out: &Path) -> Opts {
        Opts {
            agent: self.agent,
            target,
            ai,
            budget: DEFAULT_BUDGET,
            limit: Duration::from_secs(240),
            program: Some(self.program()),
            out: Some(out.to_path_buf()),
        }
    }
}

/// Each row's numbers are the ones the fake printed for that run, in the same order.
fn assert_rows_match_the_fake(fake: &Fake, m: &Measured) {
    let runs = fake.runs();
    assert_eq!(
        runs.len(),
        m.rows.len(),
        "one row per run of the fake: {runs:?}"
    );
    for (c, r) in m.rows.iter().zip(&runs) {
        match fake.agent {
            AgentKind::Claude => {
                assert_eq!(r["task"], c.task.name(), "row {}", c.seq);
                let u = &r["usage"];
                assert_eq!(c.usage.input, u["input_tokens"].as_u64().unwrap());
                assert_eq!(
                    c.usage.cache_read,
                    u["cache_read_input_tokens"].as_u64().unwrap()
                );
                assert_eq!(
                    c.usage.cache_write,
                    u["cache_creation_input_tokens"].as_u64().unwrap()
                );
                assert_eq!(c.usage.output, u["output_tokens"].as_u64().unwrap());
                assert_eq!(c.cost_usd, r["costUsd"].as_f64());
                assert_eq!(c.model_reported, r["model"].as_str().unwrap());
                assert_eq!(c.model_asked, "haiku", "Settings::small_model");
                assert_eq!(c.retry, r["retry"].as_bool().unwrap());
                // The lockdown is the product's (`RunSpec::args`).
                for flag in [
                    "--no-chrome",
                    "--strict-mcp-config",
                    "--disable-slash-commands",
                    "--no-session-persistence",
                ] {
                    assert!(
                        c.args.iter().any(|a| a == flag),
                        "{flag} missing: {:?}",
                        c.args
                    );
                }
                let tools = c.args.iter().position(|a| a == "--tools").unwrap();
                assert_eq!(c.args[tools + 1], "");
            }
            _ => {
                // Codex: the raw `turn.completed.usage` it printed, read the host's way.
                assert_eq!(c.raw_usage.len(), 1, "{:?}", c.raw_usage);
                let u = &c.raw_usage[0];
                let (input, cached, output) = (
                    u["input_tokens"].as_u64().unwrap(),
                    u["cached_input_tokens"].as_u64().unwrap(),
                    u["output_tokens"].as_u64().unwrap(),
                );
                assert_eq!(
                    (input, cached, output),
                    (3000, 1000, 200),
                    "the fake's numbers"
                );
                assert_eq!(c.usage.input, input - cached);
                assert_eq!(c.usage.cache_read, cached);
                assert_eq!(c.usage.output, output);
                assert_eq!(c.usage.cache_write, 0);
                assert_eq!(c.cost_usd, None);
                assert!(
                    c.model_asked.is_empty(),
                    "no model in Settings: Codex's own default"
                );
                let args = r["args"].as_array().unwrap();
                let has = |s: &str| {
                    args.iter()
                        .any(|a| a.as_str().is_some_and(|x| x.contains(s)))
                };
                for flag in [
                    "--ignore-user-config",
                    "--ephemeral",
                    "read-only",
                    "model_catalog_json=",
                    "approval_policy=\"never\"",
                ] {
                    assert!(has(flag), "{flag} missing: {args:?}");
                }
                assert_eq!(
                    has("mcp_servers.nostavio.url"),
                    c.task == Task::FillUnknownFields
                );
                assert_eq!(
                    r["prompt"]
                        .as_str()
                        .unwrap()
                        .contains("REJECTED BY NOSTAVIO'S CHECKS"),
                    c.retry
                );
            }
        }
        assert_eq!(c.end, "finished", "row {}", c.seq);
        assert!(c.wall_ms > 0, "row {} has no wall time", c.seq);
    }
}

/// The written report has the table's parts and the same rows.
fn assert_report(m: &Measured, out: &Path) {
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap();
    // A float may come back one ulp off from the file (`3.6904592` / `3.6904592000000003`).
    let secs = |r: &Value| r["walkSeconds"].as_f64().unwrap_or(-1.0);
    assert!((secs(&v) - secs(&m.report)).abs() < 1e-9, "walkSeconds");
    v["walkSeconds"] = m.report["walkSeconds"].clone();
    assert_eq!(v, m.report);
    for k in [
        "rows",
        "steps",
        "total",
        "form",
        "gate",
        "cliVersion",
        "settingsBeyondAFreshInstall",
        "columns",
    ] {
        assert!(!v[k].is_null(), "{k} missing");
    }
    assert_eq!(v["rows"].as_array().unwrap().len(), m.rows.len());
    let total: u64 = m.rows.iter().map(|c| c.usage.total_tokens()).sum();
    assert_eq!(v["total"]["totalTokens"], total);
    let per_step: u64 = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["totalTokens"].as_u64().unwrap())
        .sum();
    assert_eq!(per_step, total);
    assert_eq!(v["gate"]["uses"].as_array().unwrap().len(), 7);
}

fn tasks_of(m: &Measured) -> Vec<(&'static str, bool, String)> {
    m.rows
        .iter()
        .map(|c| {
            (
                c.task.name(),
                c.retry,
                c.verdict.split(':').next().unwrap_or("").to_string(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_the_fake_claude_the_default_application_is_measured() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let fake = Fake::claude("answer");
    let out = fake.dir.path().join("report.json");
    let m = measure(fake.opts(Target::Single(Replica::Lever), Ai::Default, &out)).await;
    assert_complete(&m);
    assert_rows_match_the_fake(&fake, &m);
    assert_report(&m, &out);
    eprintln!("form: {}", m.report["form"]);
    // Lever (round 7): `When could you start?` is answered from the start rule and the on-call
    // question is asked of the user directly, so the agent is never called; every required
    // keyword is covered, so no gap bullet is asked for either: no agent call at all. (Before
    // round 7: one form-agent call for those two fields.)
    assert_eq!(tasks_of(&m), Vec::<(&str, bool, String)>::new());
    assert_eq!(m.report["form"]["handedToTheAgentInTheFillStep"], 0);
    assert_eq!(m.report["form"]["placedByTheAgent"], 0);
    assert_eq!(m.report["form"]["answeredByTheUser"], 1);
    assert_eq!(m.report["form"]["handedToTheAgent"], json!([]));
    // The one fill pass that ends the step places ten: nine by the rules (with the optional
    // Gender select's decline option, from the persona's saved "prefer not to say") and the
    // user's one answer.
    assert_eq!(m.report["form"]["placedByCodeInTheFillStep"], 10);
    assert_eq!(m.report["form"]["placedByTheRules"], 9);
    assert_eq!(m.report["cliVersion"], "9.9.9");
    assert_eq!(m.report["total"]["totalTokens"], 0);
    let gate = m.report["gate"]["uses"].as_array().unwrap();
    let cover = gate.iter().find(|u| u["use"] == "coverPolish").unwrap();
    assert!(
        cover["why"]
            .as_str()
            .unwrap()
            .contains("no cover-letter polish step")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_the_fake_claude_every_ai_use_is_measured() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let fake = Fake::claude("answer");
    let out = fake.dir.path().join("report.json");
    let m = measure(fake.opts(Target::Single(Replica::GreenhouseClassic), Ai::All, &out)).await;
    assert_complete(&m);
    assert_rows_match_the_fake(&fake, &m);
    assert_report(&m, &out);
    eprintln!("form: {}", m.report["form"]);
    // Greenhouse classic: one gap bullet asked for (a required keyword no bullet says); the
    // rules (and the answer library) place every field, so nothing reaches the form agent.
    assert_eq!(tasks_of(&m), vec![("gapFill", false, "passed".to_string())]);
    let gate = m.report["gate"]["uses"].as_array().unwrap();
    let unknown = gate.iter().find(|u| u["use"] == "unknownFields").unwrap();
    assert_eq!(unknown["gate"], "Run");
    assert!(
        unknown["why"]
            .as_str()
            .unwrap()
            .contains("the rules placed every field")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_the_fake_codex_rows_retries_and_fallbacks_are_measured() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let fake = Fake::codex();
    let out = fake.dir.path().join("report.json");
    let m = measure(fake.opts(
        Target::Single(Replica::GreenhouseClassic),
        Ai::Default,
        &out,
    ))
    .await;
    assert_complete(&m);
    assert_rows_match_the_fake(&fake, &m);
    assert_report(&m, &out);
    // The gap bullet on Codex: its answer fails the host's checks, one retry with the
    // rejection, still failing: the résumé stays as assembled (the rules' path).
    assert_eq!(
        tasks_of(&m),
        vec![
            ("gapFill", false, "rejected".to_string()),
            ("gapFill", true, "rejected".to_string()),
        ]
    );
    let rows = m.report["rows"].as_array().unwrap();
    assert_eq!(rows[0]["retried"], true);
    assert_eq!(rows[0]["fellBack"], false);
    assert_eq!(rows[1]["retried"], false);
    assert_eq!(rows[1]["fellBack"], true);
    assert_eq!(rows[0]["reasoningOutputTokens"], 0);
    assert_eq!(m.report["total"]["totalTokens"], 2 * 3200);
    assert_eq!(m.report["agent"], "codex");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_the_fake_claude_the_workday_like_wizard_is_measured() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let fake = Fake::claude("answer");
    let out = fake.dir.path().join("report.json");
    let m = measure(fake.opts(Target::Workday, Ai::Default, &out)).await;
    assert_complete(&m);
    assert_rows_match_the_fake(&fake, &m);
    assert_report(&m, &out);
    eprintln!("form: {}", m.report["form"]);
    // The Workday-like posting: one gap bullet, and (round 7) the self-identify step's
    // disability box is asked of the user directly: no form-agent call. (Before round 7: a
    // second call, for that one box.)
    assert_eq!(tasks_of(&m), vec![("gapFill", false, "passed".to_string())]);
    assert!(m.rows.iter().all(|c| c.task != Task::FillUnknownFields));
}

/// `--sandbox-agent` refuses what it cannot do (no Chrome, no agent runs).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_option_refuses_what_it_cannot_do() {
    let cases = [
        (
            Some(AgentKind::Codex),
            Some(AgentKind::Codex),
            None,
            "cannot be combined",
        ),
        (Some(AgentKind::Opencode), None, None, "claude, codex"),
        (Some(AgentKind::Gemini), None, None, "claude, codex"),
        (
            Some(AgentKind::Claude),
            None,
            Some(PathBuf::from("no-such-folder").join(exe("claude"))),
            "Claude Code is not usable here",
        ),
    ];
    for (agent, fill_agent, agent_program, words) in cases {
        let dir = tempfile::Builder::new()
            .prefix("nv-cost-refuse-")
            .tempdir()
            .unwrap();
        let r = start(HostConfig {
            data_dir: Some(dir.path().to_path_buf()),
            sandbox: Some(SandboxOptions {
                headless: true,
                agent,
                fill_agent,
                agent_program,
                ..Default::default()
            }),
            ..HostConfig::default()
        })
        .await;
        let err = r.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(err.contains(words), "{agent:?} {fill_agent:?}: {err:?}");
    }
}

/// The budget is a hard stop: the run is stopped, what was measured is still written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_budget_stops_the_run_and_the_measurement_is_kept() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let fake = Fake::claude("answer");
    let out = fake.dir.path().join("report.json");
    // Round 7: Lever no longer calls an agent, so the one call is Greenhouse's gap bullet with
    // every AI use automatic (10,380 tokens on the fake).
    let mut o = fake.opts(Target::Single(Replica::GreenhouseClassic), Ai::All, &out);
    o.budget = 10_000;
    let m = measure(o).await;
    let stop = m.stop.clone().unwrap_or_default();
    assert!(stop.starts_with("budget"), "{stop:?}");
    assert_eq!(m.status, AppStatus::Stopped, "{}", log_of(&m.app));
    assert_eq!(m.submits_after, 0, "nothing was submitted");
    assert_eq!(m.rows.len(), 1);
    assert_rows_match_the_fake(&fake, &m);
    assert_report(&m, &out);
    assert_eq!(m.report["stop"], json!(stop));
}

/// The wall clock is a hard stop: a call that never ends is stopped with the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_wall_clock_stops_a_hanging_call() {
    if !chrome_available() {
        return;
    }
    let _slot = SLOTS.acquire().await.unwrap();
    let fake = Fake::claude("hang");
    let out = fake.dir.path().join("report.json");
    // Round 7: the call that hangs is Greenhouse's gap bullet (Lever calls no agent now).
    let mut o = fake.opts(Target::Single(Replica::GreenhouseClassic), Ai::All, &out);
    o.limit = Duration::from_secs(25);
    let m = measure(o).await;
    let stop = m.stop.clone().unwrap_or_default();
    assert!(stop.starts_with("wall clock"), "{stop:?}");
    assert_eq!(m.status, AppStatus::Stopped, "{}", log_of(&m.app));
    assert_eq!(m.submits_after, 0);
    assert_eq!(m.rows.len(), 1, "{:?}", m.rows);
    let c = &m.rows[0];
    assert_eq!(c.task, Task::GapFill);
    assert_eq!(c.end, "cancelled", "the hanging call was ended by the stop");
    assert_eq!(
        c.usage,
        StepUsage::default(),
        "a call that never ended reported nothing"
    );
    assert_report(&m, &out);
}
