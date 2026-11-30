//! A stand-in for the `claude` CLI, for tests only. It replays a stream-json transcript from
//! `tests/fixtures/` after reading the prompt from stdin the way the real CLI does
//! (`--input-format stream-json`: one `{"type":"user",...}` line).
//!
//! The scenario is chosen by the prompt text, so parallel tests need no shared state:
//! `fake-scenario=<name>` (`plain`, `structured`, `tools`, `error`, `garbage`, `hang`, `crash`)
//! and `fake-record=<path>;` (where to write the arguments, cwd, environment flags and prompt
//! it received, as JSON).
//!
//! `--version` prints a version; `auth status --json` answers from `fake-auth.txt` beside the
//! executable (`in`, `out`, `garbage`); `--sleep` sleeps (used as a grandchild by `hang`, to
//! prove the whole process tree is killed).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn out(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

fn replay(name: &str) {
    if let Ok(text) = std::fs::read_to_string(fixture(name)) {
        for line in text.lines() {
            out(line);
        }
    }
}

fn after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let i = text.find(key)? + key.len();
    let rest = &text[i..];
    let end = rest
        .find(|c: char| c == ';' || c.is_whitespace() || c == '"')
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

fn auth_status() -> ExitCode {
    let mode = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("fake-auth.txt")))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_else(|| "in".into());
    match mode.trim() {
        "out" => {
            out(r#"{"loggedIn":false,"authMethod":"none","apiProvider":"firstParty"}"#);
            ExitCode::from(1)
        }
        "garbage" => {
            out("this is not json");
            ExitCode::SUCCESS
        }
        _ => {
            out(
                r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","email":"someone@example.invalid","orgName":"Example Org","subscriptionType":"pro"}"#,
            );
            ExitCode::SUCCESS
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        out("9.9.9 (Claude Code fake)");
        return ExitCode::SUCCESS;
    }
    if args.first().map(String::as_str) == Some("auth") {
        return auth_status();
    }
    if args.first().map(String::as_str) == Some("--sleep") {
        std::thread::sleep(Duration::from_secs(600));
        return ExitCode::SUCCESS;
    }
    if !args.iter().any(|a| a == "-p") {
        let _ = writeln!(std::io::stderr(), "fake-claude: only -p runs are faked");
        return ExitCode::from(2);
    }

    // Like the real CLI with --input-format stream-json: read user messages until stdin closes.
    let mut input = String::new();
    let _ = std::io::stdin()
        .take(16 * 1024 * 1024)
        .read_to_string(&mut input);
    let text = input
        .lines()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["type"] == "user" && v["message"]["role"] == "user")
        .and_then(|v| {
            v["message"]["content"][0]["text"]
                .as_str()
                .map(str::to_string)
        });
    let Some(text) = text else {
        out(
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"errors":["stdin was not a stream-json user message"],"usage":{}}"#,
        );
        return ExitCode::from(1);
    };

    let mut grandchild_pid = None;
    let scenario = after(&text, "fake-scenario=")
        .unwrap_or("plain")
        .to_string();
    if scenario == "hang"
        && let Ok(exe) = std::env::current_exe()
        && let Ok(child) = std::process::Command::new(exe)
            .arg("--sleep")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    {
        grandchild_pid = Some(child.id());
    }

    if let Some(path) = after(&text, "fake-record=") {
        let record = serde_json::json!({
            "args": args,
            "cwd": std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned()),
            "stdinLines": input.lines().filter(|l| !l.trim().is_empty()).count(),
            "prompt": text,
            "disableClaudeMds": std::env::var("CLAUDE_CODE_DISABLE_CLAUDE_MDS").ok(),
            "disableAutoMemory": std::env::var("CLAUDE_CODE_DISABLE_AUTO_MEMORY").ok(),
            "grandchildPid": grandchild_pid,
        });
        let _ = std::fs::write(path, record.to_string());
    }

    match scenario.as_str() {
        "structured" => replay("real-structured.jsonl"),
        "tools" => replay("tool-use.jsonl"),
        "garbage" => replay("garbage.jsonl"),
        "error" => {
            replay("error-result.jsonl");
            return ExitCode::from(1);
        }
        "hang" => {
            if let Ok(t) = std::fs::read_to_string(fixture("real-plain.jsonl"))
                && let Some(first) = t.lines().find(|l| l.contains(r#""subtype":"init""#))
            {
                out(first);
            }
            std::thread::sleep(Duration::from_secs(600));
        }
        "crash" => {
            if let Ok(t) = std::fs::read_to_string(fixture("real-plain.jsonl"))
                && let Some(first) = t.lines().find(|l| l.contains(r#""subtype":"init""#))
            {
                out(first);
            }
            let _ = writeln!(std::io::stderr(), "fatal: the fake broke on purpose");
            return ExitCode::from(3);
        }
        _ => replay("real-plain.jsonl"),
    }
    ExitCode::SUCCESS
}
