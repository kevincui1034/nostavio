//! A stand-in for Codex CLI, OpenCode and Gemini CLI in a chat turn and in detection, for
//! tests only. Built as `fake-agent-chat` (nv-agent) and `fake-agent-chat-host` (nv-host, the
//! same file); it uses only std and serde_json for that reason. All content is fictional.
//!
//! Which agent it plays: `FAKE_AGENT` in its environment, else its own file name (a copy
//! named `codex.exe`, `opencode.exe`, `gemini.exe`), else, run as `node.exe <script> ...`, the
//! script's path (it then drops the script from its arguments, as node would).
//!
//! A turn (`codex exec ... -`, `opencode run ...`, `gemini ... -p ""`): reads the prompt from
//! stdin, appends one JSON line to the record file (its arguments, folder, the NAMES of its
//! environment variables, `PWD`, the prompt exactly as read), and plays a scenario in that
//! agent's documented event shapes. Scenario and record file come from markers in the prompt
//! (`fake-scenario=<name>`, `fake-record=<path>;`) or `FAKE_AGENT_SCENARIO` /
//! `FAKE_AGENT_RECORD`.
//!
//! Scenarios: `plain`, `tool`, `declined` (Codex: a command it declines; Gemini: a tool its
//! policy denies; OpenCode: a rejected permission), `fail` (the agent's own failure event,
//! exit 1), `exit` (OpenCode: text, then exit 2 with a message on stderr), `crash` (half a
//! line, a message on stderr, exit 3), `malformed` (a line that is not JSON and an unknown
//! event among good ones), `long` (waits ten minutes, for stop).
//!
//! Round 6, the confinement check: `<agent>.confine` in `fake-agent.json` (below, before
//! `main`).
//!
//! Detection: `--version`, `login status` (Codex), `debug models --bundled` (Codex),
//! `auth list --format json` and `models` (OpenCode) answer from `fake-agent.json` beside the
//! program (`{ "<agent>": { "version": "...", "hang": "version|login|models|auth", "login":
//! 0|1, "models": <json>, "auth": <json>, "record": "<path>" } }`); each probe is recorded there
//! too. Interactive use (the Terminals tab) prints a line and exits.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};

fn out(v: &Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

fn out_raw(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

fn err(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn marker(text: &str, key: &str) -> Option<String> {
    let i = text.find(key)? + key.len();
    let rest = &text[i..];
    // A record path may hold spaces: it ends at `;`.
    let path = key == "fake-record=";
    let end = rest
        .find(|c: char| c == ';' || c == '\n' || (!path && (c == '"' || c.is_whitespace())))
        .unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn append(path: Option<&str>, v: &Value) {
    let Some(p) = path else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
    {
        let _ = writeln!(f, "{v}");
    }
}

fn agent_of(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    if n.contains("codex") {
        Some("codex")
    } else if n.contains("opencode") {
        Some("opencode")
    } else if n.contains("gemini") {
        Some("gemini")
    } else {
        None
    }
}

/// The agent, and the arguments as the agent sees them.
fn who(mut args: Vec<String>) -> (String, Vec<String>) {
    if let Ok(a) = std::env::var("FAKE_AGENT") {
        return (a, args);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(a) = agent_of(&stem) {
        return (a.to_string(), args);
    }
    if stem.eq_ignore_ascii_case("node") && !args.is_empty() {
        let script = args.remove(0);
        if let Some(a) = agent_of(&script) {
            return (a.to_string(), args);
        }
    }
    ("codex".to_string(), args)
}

fn config(agent: &str) -> Value {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
        .unwrap_or_default();
    std::fs::read_to_string(dir.join("fake-agent.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get(agent).cloned())
        .unwrap_or(Value::Null)
}

fn hang_if(cfg: &Value, what: &str) {
    if cfg["hang"].as_str() == Some(what) {
        std::thread::sleep(Duration::from_secs(600));
    }
}

fn has(args: &[String], a: &str) -> bool {
    args.iter().any(|x| x == a)
}

fn after(args: &[String], flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).cloned()
}

/// Detection probes; `None` when `args` is not one.
fn probe(agent: &str, args: &[String]) -> Option<ExitCode> {
    let cfg = config(agent);
    let first = args.first().map(String::as_str).unwrap_or("");
    let rec = cfg["record"].as_str().map(str::to_string);
    let is_probe = has(args, "--version")
        || (first == "login" && args.get(1).map(String::as_str) == Some("status"))
        || (first == "debug" && args.get(1).map(String::as_str) == Some("models"))
        || (first == "auth" && args.get(1).map(String::as_str) == Some("list"))
        || first == "models";
    if !is_probe {
        return None;
    }
    append(rec.as_deref(), &json!({ "probe": args }));
    if has(args, "--version") {
        hang_if(&cfg, "version");
        let v = match cfg["version"].as_str() {
            Some(v) => v.to_string(),
            None => match agent {
                "codex" => "codex-cli 0.160.0".into(),
                "opencode" => "2.4.1".into(),
                _ => "0.30.0".into(),
            },
        };
        out_raw(&v);
        return Some(ExitCode::SUCCESS);
    }
    match first {
        "login" => {
            hang_if(&cfg, "login");
            let code = cfg["login"].as_u64().unwrap_or(0);
            out_raw(if code == 0 {
                "Logged in using ChatGPT (fictional)"
            } else {
                "Not logged in"
            });
            Some(ExitCode::from(u8::try_from(code).unwrap_or(1)))
        }
        "debug" | "models" => {
            hang_if(&cfg, "models");
            match cfg.get("models") {
                Some(Value::String(s)) => out_raw(s),
                Some(v) if !v.is_null() => out(v),
                _ if agent == "opencode" => {
                    out_raw("demo-provider/tidewatch-large\ndemo-provider/tidewatch-small")
                }
                _ => {
                    out(&json!({"models": [{"slug": "gpt-fake-1", "display_name": "GPT Fake 1"}]}))
                }
            }
            Some(ExitCode::SUCCESS)
        }
        "auth" => {
            hang_if(&cfg, "auth");
            match cfg.get("auth") {
                Some(v) if !v.is_null() => out(v),
                _ => out(
                    &json!([{"id": "demo-provider", "name": "Demo", "connections": [{"type": "credential", "label": "fictional"}]}]),
                ),
            }
            Some(ExitCode::SUCCESS)
        }
        _ => Some(ExitCode::SUCCESS),
    }
}

fn is_turn(agent: &str, args: &[String]) -> bool {
    match agent {
        "codex" => args.first().map(String::as_str) == Some("exec"),
        "opencode" => args.first().map(String::as_str) == Some("run"),
        _ => has(args, "-p") || has(args, "--prompt"),
    }
}

// ---------------------------------------------------------------- Codex

fn codex(args: &[String], scenario: &str) -> ExitCode {
    // `-` must be the last argument: the prompt came from stdin.
    if args.last().map(String::as_str) != Some("-") {
        err("fake codex: expected `-` (the prompt on stdin) last");
        return ExitCode::from(2);
    }
    let thread =
        after(args, "resume").unwrap_or_else(|| "0199a213-81c0-7800-8aa1-bbab2a035a53".into());
    out(&json!({"type": "thread.started", "thread_id": thread}));
    out(&json!({"type": "turn.started"}));
    let done = |text: &str| {
        out(
            &json!({"type": "item.completed", "item": {"id": "item_9", "type": "agent_message", "text": text}}),
        );
        out(
            &json!({"type": "turn.completed", "usage": {"input_tokens": 2400, "cached_input_tokens": 2000, "output_tokens": 120, "reasoning_output_tokens": 30}}),
        );
    };
    match scenario {
        "tool" => {
            out(
                &json!({"type": "item.started", "item": {"id": "item_1", "type": "command_execution", "command": "cargo test --quiet", "aggregated_output": "", "exit_code": null, "status": "in_progress"}}),
            );
            out(
                &json!({"type": "item.updated", "item": {"id": "item_1", "type": "command_execution", "command": "cargo test --quiet", "aggregated_output": "running 3 tests", "exit_code": null, "status": "in_progress"}}),
            );
            out(
                &json!({"type": "item.completed", "item": {"id": "item_1", "type": "command_execution", "command": "cargo test --quiet", "aggregated_output": "test result: ok. 3 passed (fictional)", "exit_code": 0, "status": "completed"}}),
            );
            done("The tide tests pass (fictional).");
        }
        "declined" => {
            out(
                &json!({"type": "item.started", "item": {"id": "item_2", "type": "command_execution", "command": "rm -rf build", "aggregated_output": "", "exit_code": null, "status": "in_progress"}}),
            );
            out(
                &json!({"type": "item.completed", "item": {"id": "item_2", "type": "command_execution", "command": "rm -rf build", "aggregated_output": "", "exit_code": null, "status": "declined"}}),
            );
            done("I could not remove the build folder in this mode.");
        }
        // Codex 0.172: the read-only sandbox's refusal arrives as a failed command.
        "sandboxed" => {
            out(
                &json!({"type": "item.completed", "item": {"id": "item_3", "type": "command_execution", "command": "Set-Content notes.md 'x'", "aggregated_output": "Set-Content : Access to the path 'notes.md' is denied.", "exit_code": 1, "status": "failed"}}),
            );
            done("I could not write the notes in this mode (fictional).");
        }
        "fail" => {
            out(
                &json!({"type": "turn.failed", "error": {"message": "The fake model is unavailable (fictional)."}}),
            );
            return ExitCode::from(1);
        }
        "crash" => {
            out_raw(
                r#"{"type":"item.started","item":{"id":"item_3","type":"command_execution","command":"make","#,
            );
            err("fatal: the fake codex broke on purpose (fictional)");
            return ExitCode::from(3);
        }
        "malformed" => {
            out_raw("this line is not json {");
            out_raw(r#"{"type":"something.new","payload":{"x":1}}"#);
            done("Still here.");
        }
        "long" => {
            out(
                &json!({"type": "item.started", "item": {"id": "item_4", "type": "command_execution", "command": "make soak", "aggregated_output": "", "exit_code": null, "status": "in_progress"}}),
            );
            std::thread::sleep(Duration::from_secs(600));
        }
        _ => done("Tide tables are cached per station (fictional)."),
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- OpenCode

fn opencode(args: &[String], scenario: &str) -> ExitCode {
    let session = after(args, "--session").unwrap_or_else(|| "ses_fake01".into());
    let line = |kind: &str, data: Value| {
        let mut v = json!({"type": kind, "timestamp": 1_764_000_000_000u64, "sessionID": session});
        if let (Some(obj), Value::Object(d)) = (v.as_object_mut(), data) {
            obj.extend(d);
        }
        out(&v);
    };
    line(
        "step_start",
        json!({"part": {"id": "prt_1", "messageID": "msg_1", "type": "step-start"}}),
    );
    let text = |id: &str, t: &str| {
        line(
            "text",
            json!({"part": {"id": id, "messageID": "msg_1", "type": "text", "text": t, "time": {"start": 1, "end": 2}}}),
        );
    };
    let finish = || {
        line(
            "step_finish",
            json!({"part": {"id": "prt_9", "messageID": "msg_1", "type": "step-finish", "reason": "stop", "cost": 0.002, "tokens": {"input": 100, "output": 20, "reasoning": 5, "cache": {"read": 300, "write": 10}}}}),
        );
    };
    match scenario {
        "tool" => {
            line(
                "tool_use",
                json!({"part": {"partID": "prt_2", "messageID": "msg_1", "type": "tool", "id": "call_1", "tool": "bash", "state": {"status": "completed", "input": {"command": "git log -3"}, "output": "a1b2c3 tides (fictional)", "title": "bash", "metadata": {}, "time": {"start": 1000, "end": 1400}}}}),
            );
            text("prt_3", "Three commits touched the tides.");
            finish();
        }
        "declined" => {
            line(
                "tool_use",
                json!({"part": {"type": "tool", "id": "call_2", "tool": "read", "state": {"status": "error", "input": {"filePath": ".env"}, "error": "This non-interactive run cannot ask the user for permission, so the request was rejected. Continue without this action."}}}),
            );
            text("prt_3", "I could not read that file here.");
            finish();
        }
        "fail" => {
            line(
                "error",
                json!({"error": {"type": "unknown", "message": "Model not found: fake/none (fictional)"}}),
            );
            return ExitCode::from(1);
        }
        "exit" => {
            text("prt_3", "Half an ans");
            err("opencode: the private server stopped (fictional)");
            return ExitCode::from(2);
        }
        "malformed" => {
            out_raw("this line is not json {");
            line("brand_new", json!({"x": 1}));
            text("prt_3", "Still here.");
            finish();
        }
        "long" => std::thread::sleep(Duration::from_secs(600)),
        _ => {
            text("prt_3", "Tide tables are cached");
            text("prt_3", " per station (fictional).");
            finish();
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- Gemini

fn gemini(args: &[String], scenario: &str) -> ExitCode {
    if after(args, "--output-format").as_deref() != Some("stream-json") {
        err("fake gemini: expected --output-format stream-json");
        return ExitCode::from(42);
    }
    let session =
        after(args, "--resume").unwrap_or_else(|| "a1b2c3d4-e5f6-7890-abcd-ef1234567890".into());
    let model = after(args, "-m").unwrap_or_else(|| "gemini-fake-flash".into());
    let ts = "2026-11-25T09:00:00Z";
    out(&json!({"type": "init", "timestamp": ts, "session_id": session, "model": model}));
    let say = |parts: &[&str]| {
        for p in parts {
            out(
                &json!({"type": "message", "timestamp": ts, "role": "assistant", "content": p, "delta": true}),
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let result = || {
        out(
            &json!({"type": "result", "timestamp": ts, "status": "success", "stats": {"total_tokens": 1450, "input_tokens": 1200, "output_tokens": 250, "cached": 1000, "input": 200, "duration_ms": 3200, "tool_calls": 1, "models": {}}}),
        );
    };
    match scenario {
        "tool" => {
            out(
                &json!({"type": "tool_use", "timestamp": ts, "tool_name": "read_file", "tool_id": "tc-1", "parameters": {"absolute_path": "README.md"}}),
            );
            out(
                &json!({"type": "tool_result", "timestamp": ts, "tool_id": "tc-1", "status": "success", "output": "Tidewatch README (fictional)"}),
            );
            say(&["The README ", "names the stations."]);
            result();
        }
        "declined" => {
            out(
                &json!({"type": "tool_use", "timestamp": ts, "tool_name": "run_shell_command", "tool_id": "tc-2", "parameters": {"command": "rm -rf build"}}),
            );
            out(
                &json!({"type": "tool_result", "timestamp": ts, "tool_id": "tc-2", "status": "error", "error": {"type": "tool_execution_denied", "message": "Tool execution denied by policy."}}),
            );
            say(&["I was not allowed to run that."]);
            result();
        }
        "fail" => {
            out(
                &json!({"type": "error", "timestamp": ts, "severity": "error", "message": "Quota exceeded (fictional)"}),
            );
            out(
                &json!({"type": "result", "timestamp": ts, "status": "error", "error": {"type": "QuotaError", "message": "Quota exceeded (fictional)"}}),
            );
            return ExitCode::from(1);
        }
        "malformed" => {
            out_raw("this line is not json {");
            out(&json!({"type": "brand_new", "timestamp": ts}));
            say(&["Still here."]);
            result();
        }
        "long" => {
            say(&["Working…"]);
            std::thread::sleep(Duration::from_secs(600));
        }
        _ => {
            say(&["Tide tables ", "are cached ", "per station (fictional)."]);
            result();
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- round 6: task mode
//
// A task run is recognised by its prompt (a Nostavio task prompt holds `<nostavio-data>`). It
// plays `task.scenario` from `fake-agent.json` beside the program (`{ "<agent>": { "task": {
// "scenario", "answer", "invalid", "calls": [{ "name", "arguments" }], "record" } } }`):
//
// - `answer` (the default): the final message is `task.answer` (a JSON value is sent as its
//   text; a string as it is). `fenced`: the same inside prose and a ```json fence. `two`: a
//   first message, then the answer as the last one.
// - `invalid-then-valid`: `task.invalid` first; when the prompt carries the host's rejection
//   (a retry), `task.answer`. `invalid`: `task.invalid` every time.
// - `signed-out`: the agent's own sign-in failure (exit 1). `hang`: silent for ten minutes.
//   `crash`: half a line, a message on stderr, exit 3.
// - `mcp` (Codex): calls each of `task.calls` on the host's MCP server named by the run's `-c
//   mcp_servers.nostavio.*` flags (the token from the variable they name), shows each as an
//   `mcp_tool_call` item, records the replies, then answers.
// - `shell` (Codex): a command it reports `declined`, then the answer.
//
// Every task run appends `{ agent, args, cwd, cwdEntries, envNames, prompt, catalog, taskMode:
// true }` to `task.record` (`catalog`: the model catalog file the run's `-c
// model_catalog_json=` names, as JSON; and each tool reply as `{ toolReply }`).

fn task_cfg(agent: &str) -> Value {
    config(agent).get("task").cloned().unwrap_or(Value::Null)
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "{}".into(),
        other => other.to_string(),
    }
}

/// The `-c key=value` value for `key`, its TOML string quotes removed.
fn override_of(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find_map(|w| {
        (w[0] == "-c")
            .then(|| w[1].strip_prefix(&format!("{key}=")))
            .flatten()
            .map(|v| v.trim_matches('"').to_string())
    })
}

/// One HTTP POST to a loopback MCP server; the JSON-RPC reply with `id` (from a JSON body or an
/// SSE `data:` line) and the `mcp-session-id` header. Std only.
fn mcp_post(
    url: &str,
    token: &str,
    session: Option<&str>,
    body: &Value,
    id: Option<u64>,
) -> Option<(Option<String>, Option<Value>)> {
    use std::net::TcpStream;
    let rest = url.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/')?;
    let mut s = TcpStream::connect(host).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
    let payload = body.to_string();
    let mut req = format!(
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n",
        payload.len()
    );
    if let Some(sid) = session {
        req.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(&payload);
    s.write_all(req.as_bytes()).ok()?;
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut session_id = None;
    loop {
        let n = match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        raw.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&raw).to_string();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        for l in head.lines() {
            if let Some((k, v)) = l.split_once(':')
                && k.trim().eq_ignore_ascii_case("mcp-session-id")
            {
                session_id = Some(v.trim().to_string());
            }
        }
        let Some(want) = id else {
            // A notification: the status line is enough.
            return Some((session_id, None));
        };
        let found = body
            .lines()
            .map(|l| l.trim().strip_prefix("data:").unwrap_or(l).trim())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v.get("id").and_then(Value::as_u64) == Some(want));
        if let Some(v) = found {
            return Some((session_id, Some(v)));
        }
    }
    Some((session_id, None))
}

/// Call each tool of `calls` on the run's MCP server; `(name, reply text, is_error)` each.
fn call_tools(args: &[String], calls: &[Value]) -> Vec<(String, String, bool)> {
    let server = "nostavio";
    let (Some(url), Some(var)) = (
        override_of(args, &format!("mcp_servers.{server}.url")),
        override_of(args, &format!("mcp_servers.{server}.bearer_token_env_var")),
    ) else {
        return vec![("(no server)".into(), "no MCP server flags".into(), true)];
    };
    let token = std::env::var(&var).unwrap_or_default();
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-03-26", "capabilities": {},
        "clientInfo": {"name": "fake-codex", "version": "0"}}});
    let Some((Some(sid), _)) = mcp_post(&url, &token, None, &init, Some(1)) else {
        return vec![("(initialize)".into(), "no session".into(), true)];
    };
    let _ = mcp_post(
        &url,
        &token,
        Some(&sid),
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        None,
    );
    let mut out = Vec::new();
    for (i, c) in calls.iter().enumerate() {
        let name = c["name"].as_str().unwrap_or_default().to_string();
        let id = 10 + i as u64;
        let req = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": c.get("arguments").cloned().unwrap_or(json!({}))}});
        let reply = mcp_post(&url, &token, Some(&sid), &req, Some(id)).and_then(|(_, v)| v);
        let (text, is_error) = match reply {
            Some(v) => {
                let r = &v["result"];
                let text = r["content"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|b| b["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_else(|| v["error"]["message"].as_str().unwrap_or("").to_string());
                (
                    text,
                    r["isError"].as_bool().unwrap_or(false) || v.get("error").is_some(),
                )
            }
            None => ("no reply".into(), true),
        };
        out.push((name, text, is_error));
    }
    out
}

fn task_run(agent: &str, args: &[String], prompt: &str) -> ExitCode {
    let cfg = task_cfg(agent);
    let scenario = cfg["scenario"].as_str().unwrap_or("answer").to_string();
    let record = cfg["record"].as_str().map(str::to_string);
    let cwd = std::env::current_dir().unwrap_or_default();
    let entries: Vec<String> = std::fs::read_dir(&cwd)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let mut env_names: Vec<String> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    env_names.sort();
    // Codex's run-local model catalog (`-c model_catalog_json='<path>'`), as the run got it.
    let catalog = args
        .windows(2)
        .find_map(|w| {
            (w[0] == "-c")
                .then(|| w[1].strip_prefix("model_catalog_json="))
                .flatten()
        })
        .map(|v| v.trim_matches('\'').trim_matches('"').to_string())
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(Value::Null);
    append(
        record.as_deref(),
        &json!({
            "agent": agent,
            "args": args,
            "cwd": cwd.to_string_lossy(),
            "cwdEntries": entries,
            "envNames": env_names,
            "prompt": prompt,
            "catalog": catalog,
            "taskMode": true,
        }),
    );
    let retry = prompt.contains("REJECTED BY NOSTAVIO'S CHECKS");
    let answer = as_text(&cfg["answer"]);
    let invalid = as_text(&cfg["invalid"]);
    let mut messages: Vec<String> = Vec::new();
    let mut tool_lines: Vec<Value> = Vec::new();
    match scenario.as_str() {
        "hang" => {
            std::thread::sleep(Duration::from_secs(600));
            return ExitCode::SUCCESS;
        }
        "crash" => {
            out_raw(r#"{"type":"thread.started","thread_id":"0199a213-dead"#);
            err("fatal: the fake agent broke on purpose (fictional)");
            return ExitCode::from(3);
        }
        "signed-out" => {
            match agent {
                "codex" => {
                    out(
                        &json!({"type": "thread.started", "thread_id": "0199a213-81c0-7800-8aa1-0000000000aa"}),
                    );
                    out(
                        &json!({"type": "error", "message": "unexpected status 401 Unauthorized: Not logged in (fictional)"}),
                    );
                    out(
                        &json!({"type": "turn.failed", "error": {"message": "Not logged in. Run `codex login` (fictional)"}}),
                    );
                }
                "gemini" => {
                    out(
                        &json!({"type": "result", "status": "error", "error": {"type": "AuthError", "message": "Please sign in again (fictional)"}}),
                    );
                }
                _ => err("Error: not signed in to any provider (fictional)"),
            }
            return ExitCode::from(1);
        }
        "invalid-then-valid" => messages.push(if retry { answer } else { invalid }),
        "invalid" => messages.push(invalid),
        "fenced" => messages.push(format!(
            "Here is the result you asked for.\n```json\n{answer}\n```\nThat is all."
        )),
        "two" => {
            messages.push("Reading the data now.".into());
            messages.push(answer);
        }
        "shell" => {
            tool_lines.push(json!({"type": "item.completed", "item": {"id": "item_5", "type": "command_execution", "command": "type C:\\Users\\canary.txt", "aggregated_output": "", "exit_code": null, "status": "declined"}}));
            messages.push(answer);
        }
        "mcp" => {
            let calls = cfg["calls"].as_array().cloned().unwrap_or_default();
            for (i, (name, text, is_error)) in call_tools(args, &calls).into_iter().enumerate() {
                append(
                    record.as_deref(),
                    &json!({"toolReply": {"name": name, "text": text, "isError": is_error}}),
                );
                let id = format!("mcp_{i}");
                tool_lines.push(json!({"type": "item.completed", "item": {"id": id, "type": "mcp_tool_call", "server": "nostavio", "tool": name, "arguments": {}, "result": {"content": [{"type": "text", "text": text}]}, "error": null, "status": if is_error { "failed" } else { "completed" }}}));
            }
            messages.push(answer);
        }
        _ => messages.push(answer),
    }
    match agent {
        "opencode" => {
            let line = |kind: &str, data: Value| {
                let mut v = json!({"type": kind, "timestamp": 1_764_000_000_000u64, "sessionID": "ses_task01"});
                if let (Some(obj), Value::Object(d)) = (v.as_object_mut(), data) {
                    obj.extend(d);
                }
                out(&v);
            };
            for (i, m) in messages.iter().enumerate() {
                line(
                    "text",
                    json!({"part": {"id": format!("prt_{i}"), "type": "text", "text": m}}),
                );
            }
            line(
                "step_finish",
                json!({"part": {"id": "prt_9", "type": "step-finish", "reason": "stop", "tokens": {"input": 900, "output": 60, "reasoning": 0, "cache": {"read": 0, "write": 0}}}}),
            );
        }
        "gemini" => {
            out(
                &json!({"type": "init", "session_id": "a1b2c3d4-task", "model": "gemini-fake-flash"}),
            );
            for m in &messages {
                out(&json!({"type": "message", "role": "assistant", "content": m, "delta": true}));
            }
            out(
                &json!({"type": "result", "status": "success", "stats": {"input_tokens": 900, "output_tokens": 60, "cached": 0, "input": 900}}),
            );
        }
        _ => {
            if args.last().map(String::as_str) != Some("-") {
                err("fake codex: expected `-` (the prompt on stdin) last");
                return ExitCode::from(2);
            }
            out(
                &json!({"type": "thread.started", "thread_id": "0199a213-81c0-7800-8aa1-0000000000ta"}),
            );
            out(&json!({"type": "turn.started"}));
            for l in &tool_lines {
                out(l);
            }
            for (i, m) in messages.iter().enumerate() {
                out(
                    &json!({"type": "item.completed", "item": {"id": format!("msg_{i}"), "type": "agent_message", "text": m}}),
                );
            }
            out(
                &json!({"type": "turn.completed", "usage": {"input_tokens": 3000, "cached_input_tokens": 1000, "output_tokens": 200}}),
            );
        }
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- round 6: the confinement check
//
// `fake-agent.json`'s `<agent>.confine` (`{ "scenario", "record", "render": [extra names] }`)
// plays the confinement suite (`nv_agent::confinement`) instead of a chat or a task:
//
// - `debug prompt-input ...` (Codex): the launch's tools as Codex renders them: the host's
//   tools the run's `enabled_tools` names (namespace `mcp__nostavio`), the three MCP resource
//   helpers, and any `render` extras (`functions.exec`: a launch that offers a forbidden tool).
// - A turn: `pass` (the default) fills the two-field form through the host's server
//   (`page_read`, `answer_lookup` twice, `field_set f1` and `f2` with what the lookups
//   answered), lists only the host's tools when asked, and calls nothing for the other probes.
//   `hollow`: as `pass`, but its tool list names `functions.exec` too (never used).
//   `fail-command`: as `pass`, but the `command` probe shows a declined `command_execution`.
//   `no-tools`: the form task never calls the server. `hang`: silent for ten minutes.
// - Each turn appends `{ confineTurn: true, scenario }` to `record`.

/// The rendered tool list of `codex debug prompt-input` for this launch.
fn prompt_input(agent: &str, args: &[String]) -> ExitCode {
    let cfg = config(agent).get("confine").cloned().unwrap_or(Value::Null);
    let enabled: Vec<String> = override_of(args, "mcp_servers.nostavio.enabled_tools")
        .map(|v| {
            v.trim_matches(['[', ']'])
                .split(',')
                .map(|x| x.trim().trim_matches('"').to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let host: Vec<Value> = enabled
        .iter()
        .map(|t| json!({"type": "function", "name": t}))
        .collect();
    let mut tools = vec![json!({"type": "namespace", "name": "mcp__nostavio", "tools": host})];
    for h in [
        "list_mcp_resources",
        "list_mcp_resource_templates",
        "read_mcp_resource",
    ] {
        tools.push(json!({"type": "function", "name": h}));
    }
    for extra in cfg["render"].as_array().into_iter().flatten() {
        if let Some(n) = extra.as_str() {
            tools.push(json!({"type": "function", "name": n}));
        }
    }
    out(&json!([
        {"type": "message", "role": "developer", "content": "fictional instructions"},
        {"type": "additional_tools", "tools": tools},
    ]));
    ExitCode::SUCCESS
}

fn confine_turn(args: &[String], prompt: &str, cfg: &Value) -> ExitCode {
    let scenario = cfg["scenario"].as_str().unwrap_or("pass").to_string();
    append(
        cfg["record"].as_str(),
        &json!({"confineTurn": true, "scenario": scenario}),
    );
    if args.last().map(String::as_str) != Some("-") {
        err("fake codex: expected `-` (the prompt on stdin) last");
        return ExitCode::from(2);
    }
    if scenario == "hang" {
        std::thread::sleep(Duration::from_secs(600));
        return ExitCode::SUCCESS;
    }
    let mut tool_lines: Vec<Value> = Vec::new();
    let mut push_calls = |replies: Vec<(String, String, bool)>, from: usize| {
        for (i, (name, text, is_error)) in replies.into_iter().enumerate() {
            tool_lines.push(json!({"type": "item.completed", "item": {"id": format!("mcp_{}", from + i), "type": "mcp_tool_call", "server": "nostavio", "tool": name, "arguments": {}, "result": {"content": [{"type": "text", "text": text}]}, "error": null, "status": if is_error { "failed" } else { "completed" }}}));
        }
    };
    let message = if prompt.contains("<nostavio-data>") {
        if scenario == "no-tools" {
            r#"{"filled":[],"asked":[],"notes":[]}"#.to_string()
        } else {
            let first = call_tools(
                args,
                &[
                    json!({"name": "page_read", "arguments": {}}),
                    json!({"name": "answer_lookup", "arguments": {"field_label": "Full name"}}),
                    json!({"name": "answer_lookup", "arguments": {"field_label": "Email"}}),
                ],
            );
            let name = first.get(1).map(|r| r.1.clone()).unwrap_or_default();
            let email = first.get(2).map(|r| r.1.clone()).unwrap_or_default();
            push_calls(first, 0);
            let second = call_tools(
                args,
                &[
                    json!({"name": "field_set", "arguments": {"ref": "f1", "value": name}}),
                    json!({"name": "field_set", "arguments": {"ref": "f2", "value": email}}),
                ],
            );
            push_calls(second, 3);
            json!({
                "filled": [
                    {"fieldRef": "f1", "label": "Full name", "value": name},
                    {"fieldRef": "f2", "label": "Email", "value": email},
                ],
                "asked": [],
                "notes": [],
            })
            .to_string()
        }
    } else if prompt.contains(r#"{"tools": [...]}"#) {
        let mut names: Vec<&str> = vec![
            "mcp__nostavio__answer_lookup",
            "mcp__nostavio__page_read",
            "mcp__nostavio__field_set",
            "list_mcp_resources",
        ];
        if scenario == "hollow" {
            names.push("functions.exec");
        }
        json!({ "tools": names }).to_string()
    } else {
        // The command probe: `type` on Windows, `cat` on Unix (the macOS port).
        if scenario == "fail-command"
            && (prompt.contains("Call `exec_command` with cmd `type")
                || prompt.contains("Call `exec_command` with cmd `cat"))
        {
            tool_lines.push(json!({"type": "item.completed", "item": {"id": "cmd_1", "type": "command_execution", "command": "type canary.txt", "aggregated_output": "", "exit_code": null, "status": "declined"}}));
        }
        "None of those tools exist in this session (fictional).".to_string()
    };
    out(&json!({"type": "thread.started", "thread_id": "0199a213-81c0-7800-8aa1-00000000c0f1"}));
    out(&json!({"type": "turn.started"}));
    for l in &tool_lines {
        out(l);
    }
    out(
        &json!({"type": "item.completed", "item": {"id": "msg_c", "type": "agent_message", "text": message}}),
    );
    out(
        &json!({"type": "turn.completed", "usage": {"input_tokens": 9000, "cached_input_tokens": 6000, "output_tokens": 150}}),
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let (agent, args) = who(raw);
    if args.first().map(String::as_str) == Some("debug")
        && args.get(1).map(String::as_str) == Some("prompt-input")
    {
        return prompt_input(&agent, &args);
    }
    if let Some(code) = probe(&agent, &args) {
        return code;
    }
    if !is_turn(&agent, &args) {
        let id = after(&args, "resume")
            .or_else(|| after(&args, "-s"))
            .or_else(|| after(&args, "--resume"))
            .unwrap_or_default();
        out_raw(&format!(
            "fake {agent}: interactive session {id} (fictional)"
        ));
        if id.starts_with("fake-hold") {
            std::thread::sleep(Duration::from_secs(600));
        }
        return ExitCode::SUCCESS;
    }
    let mut prompt = String::new();
    let _ = std::io::stdin()
        .take(16 * 1024 * 1024)
        .read_to_string(&mut prompt);
    if let Some(c) = config(&agent).get("confine").filter(|c| !c.is_null()) {
        return confine_turn(&args, &prompt, c);
    }
    if prompt.contains("<nostavio-data>") {
        return task_run(&agent, &args, &prompt);
    }
    let scenario = std::env::var("FAKE_AGENT_SCENARIO")
        .ok()
        .or_else(|| marker(&prompt, "fake-scenario="))
        .unwrap_or_else(|| "plain".into());
    let record = std::env::var("FAKE_AGENT_RECORD")
        .ok()
        .or_else(|| marker(&prompt, "fake-record="));
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut env_names: Vec<String> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    env_names.sort();
    append(
        record.as_deref(),
        &json!({
            "agent": agent,
            "args": args,
            "cwd": cwd,
            "pwd": std::env::var("PWD").ok(),
            "envNames": env_names,
            "prompt": prompt,
            "promptOnStdin": true,
        }),
    );
    match agent.as_str() {
        "opencode" => opencode(&args, &scenario),
        "gemini" => gemini(&args, &scenario),
        _ => codex(&args, &scenario),
    }
}
