//! A stand-in for the `claude` CLI in a chat turn, for tests only. Built as `fake-claude-chat`
//! (nv-agent) and `fake-claude-chat-host` (nv-host, the same file) so both crates' tests can
//! name it; it uses only std and serde_json for that reason.
//!
//! It takes the flags the chat runner passes (`-p`, `--output-format stream-json`, `--verbose`,
//! `--include-partial-messages`, `--session-id` / `--resume`, `--settings`, `--mcp-config`,
//! `--permission-prompt-tool`, `--model`, the prompt, or the prompt on stdin), appends one JSON
//! line per run to the record file (its arguments, folder, the NAMES of its environment
//! variables, the prompt, the parsed settings), and plays a scenario as documented stream-json:
//! `system` init, `stream_event` deltas, `assistant` / `user` messages with `tool_use` /
//! `tool_result` blocks, `result` with `session_id` and usage. All content is fictional.
//!
//! Scenario and record file: the environment (`FAKE_CLAUDE_SCENARIO`, `FAKE_CLAUDE_RECORD`) or,
//! so parallel tests need no shared state, markers in the prompt (`fake-scenario=<name>`,
//! `fake-record=<path>;`, `fake-command=<command>;`, `fake-shape=<flat|nested|none>`).
//!
//! Scenarios: `plain` (text only), `tool` (a Read card), `permission` (a Bash call that asks
//! the permission tool over MCP exactly as a client would: initialize, initialized,
//! tools/call, then obeys the answer), `long` (starts a grandchild and waits ten minutes, for
//! stop), `crash` (dies mid-turn with a message on stderr), `malformed` (a line that is not
//! JSON and an unknown event among good ones), `error` (a `result` with an error).
//!
//! Without `-p` (the Terminals tab's `claude --resume <id>`) it prints a line and exits, or
//! stays for ten minutes when the session id starts with `fake-hold`.
//! `--version` prints a version; `--sleep` sleeps (the grandchild); `auth status --json`
//! answers signed in with a subscription (fictional).
//!
//! Task mode (a Nostavio task run: `-p` with `--json-schema` and a prompt holding
//! `<nostavio-data>`, as the automation runner sends it on stdin): it answers the task the
//! schema names with a fixed, valid `structured_output` and fixed usage per task (see
//! `task_usage`). The form task works through the host's MCP server named in `--mcp-config`
//! the way the sandbox's stand-in does (`answer_lookup`, `page_read`, `ask_user` when there is
//! no saved answer, `field_set`), each call shown as `tool_use` / `tool_result` lines. Gap
//! bullets: none; a written answer: one fictional sentence. `fake-claude.json` beside the
//! program (`{ "task": { "scenario": "answer" | "invalid" | "hang", "record": "<file>" } }`)
//! picks the scenario and the file each task run appends `{ taskMode, task, model, usage,
//! costUsd, retry, args }` to.

use std::io::{Read, Write};
use std::net::TcpStream;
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

/// The value after `key` in the prompt, up to `;`, a quote or the end (`fake-command=` keeps
/// spaces).
fn marker(text: &str, key: &str) -> Option<String> {
    let i = text.find(key)? + key.len();
    let rest = &text[i..];
    let stop_at_space = key != "fake-command=";
    let end = rest
        .find(|c: char| c == ';' || c == '"' || (stop_at_space && c.is_whitespace()))
        .unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

#[derive(Default)]
struct Args {
    print: bool,
    verbose: bool,
    partial: bool,
    output_format: Option<String>,
    session_id: Option<String>,
    resume: Option<String>,
    settings: Option<String>,
    mcp_config: Option<String>,
    permission_tool: Option<String>,
    model: Option<String>,
    positional: Vec<String>,
}

fn parse(args: &[String]) -> Args {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut value = || it.next().cloned();
        match x.as_str() {
            "-p" | "--print" => a.print = true,
            "--verbose" => a.verbose = true,
            "--include-partial-messages" => a.partial = true,
            "--output-format" => a.output_format = value(),
            "--session-id" => a.session_id = value(),
            "--resume" | "-r" => a.resume = value(),
            "--settings" => a.settings = value(),
            "--mcp-config" => a.mcp_config = value(),
            "--permission-prompt-tool" => a.permission_tool = value(),
            "--model" => a.model = value(),
            other => a.positional.push(other.to_string()),
        }
    }
    a
}

// ---------------------------------------------------------------- the stream

struct Stream {
    session: String,
    model: String,
    msg: u32,
}

impl Stream {
    fn init(&self, cwd: &str) {
        out(&json!({
            "type": "system", "subtype": "init", "cwd": cwd, "session_id": self.session,
            "tools": ["Bash", "Edit", "Glob", "Grep", "Read", "WebFetch", "WebSearch", "Write"],
            "mcp_servers": [{"name": "nostavio", "status": "connected"}],
            "model": self.model, "permissionMode": "default", "apiKeySource": "none",
            "claude_code_version": "9.9.9", "brand_new_field": {"x": 1}
        }));
    }

    fn event(&self, event: Value) {
        out(
            &json!({"type": "stream_event", "event": event, "session_id": self.session, "parent_tool_use_id": null}),
        );
    }

    /// One assistant text block: deltas, then the whole message.
    fn say(&mut self, parts: &[&str]) {
        self.msg += 1;
        self.event(json!({"type": "message_start", "message": {"id": format!("msg_fake_{}", self.msg), "role": "assistant", "content": []}}));
        self.event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
        for p in parts {
            self.event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": p}}));
            std::thread::sleep(Duration::from_millis(5));
        }
        self.event(json!({"type": "content_block_stop", "index": 0}));
        out(&json!({
            "type": "assistant", "session_id": self.session, "parent_tool_use_id": null,
            "message": {"id": format!("msg_fake_{}", self.msg), "role": "assistant", "model": self.model,
                        "content": [{"type": "text", "text": parts.concat()}],
                        "usage": {"input_tokens": 3, "output_tokens": 9}}
        }));
        self.event(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}));
        self.event(json!({"type": "message_stop"}));
    }

    fn tool_use(&mut self, id: &str, name: &str, input: Value) {
        self.msg += 1;
        self.event(
            json!({"type": "message_start", "message": {"id": format!("msg_fake_{}", self.msg)}}),
        );
        self.event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}}));
        self.event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": input.to_string()}}));
        self.event(json!({"type": "content_block_stop", "index": 0}));
        out(&json!({
            "type": "assistant", "session_id": self.session, "parent_tool_use_id": null,
            "message": {"id": format!("msg_fake_{}", self.msg), "role": "assistant", "model": self.model,
                        "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}
        }));
    }

    fn tool_result(&self, id: &str, is_error: bool, text: &str) {
        out(&json!({
            "type": "user", "session_id": self.session, "parent_tool_use_id": null,
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "is_error": is_error,
                         "content": [{"type": "text", "text": text}]}]}
        }));
    }

    fn result(&self, text: &str, is_error: bool) {
        let mut r = json!({
            "type": "result", "subtype": if is_error { "error_during_execution" } else { "success" },
            "is_error": is_error, "duration_ms": 1234, "num_turns": 2, "result": text,
            "session_id": self.session, "total_cost_usd": 0.0012,
            "usage": {"input_tokens": 12, "output_tokens": 34, "cache_read_input_tokens": 500, "cache_creation_input_tokens": 100}
        });
        if is_error {
            r["result"] = json!("");
            r["errors"] = json!([text]);
        }
        out(&r);
    }
}

// ---------------------------------------------------------------- MCP over HTTP, by hand

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

struct Response {
    session: Option<String>,
    message: Option<Value>,
}

/// POST one JSON-RPC message; for a request (`want_id`), read the reply (JSON or an SSE
/// stream, chunked or not) until the response with that id arrives.
fn post(
    url: &str,
    auth: &str,
    session: Option<&str>,
    protocol: Option<&str>,
    body: &str,
    want_id: Option<u64>,
) -> Result<Response, String> {
    let rest = url.strip_prefix("http://").ok_or("not an http url")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let mut s = TcpStream::connect(host).map_err(|e| format!("connect: {e}"))?;
    let mut req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(id) = session {
        req.push_str(&format!("Mcp-Session-Id: {id}\r\n"));
    }
    if let Some(v) = protocol {
        req.push_str(&format!("MCP-Protocol-Version: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes())
        .map_err(|e| format!("write: {e}"))?;

    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = find(&raw, b"\r\n\r\n") {
            break i;
        }
        let n = s.read(&mut buf).map_err(|e| format!("read: {e}"))?;
        if n == 0 {
            return Err("closed before the headers".into());
        }
        raw.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    raw.drain(..head_end + 4);
    let mut lines = head.lines();
    let status = lines.next().unwrap_or_default().to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    if !status.contains(" 200") && !status.contains(" 202") {
        return Err(format!("HTTP status {status}"));
    }
    let session = header("mcp-session-id");
    let Some(want) = want_id else {
        return Ok(Response {
            session,
            message: None,
        });
    };
    let sse = header("content-type").is_some_and(|c| c.contains("text/event-stream"));
    let chunked = header("transfer-encoding").is_some_and(|t| t.contains("chunked"));
    let length: Option<usize> = header("content-length").and_then(|l| l.parse().ok());

    let mut body: Vec<u8> = Vec::new();
    let mut done = false;
    let mut read_more = |raw: &mut Vec<u8>| -> bool {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                true
            }
        }
    };
    loop {
        // Decode what has arrived.
        if chunked {
            while let Some(pos) = find(&raw, b"\r\n") {
                let size_text = String::from_utf8_lossy(&raw[..pos]).into_owned();
                let size =
                    usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
                        .map_err(|_| "bad chunk size".to_string())?;
                if size == 0 {
                    done = true;
                    break;
                }
                let need = pos + 2 + size + 2;
                if raw.len() < need {
                    break;
                }
                body.extend_from_slice(&raw[pos + 2..pos + 2 + size]);
                raw.drain(..need);
            }
        } else {
            body.append(&mut raw);
            if length.is_some_and(|l| body.len() >= l) {
                done = true;
            }
        }
        // Look for the response.
        let text = String::from_utf8_lossy(&body).replace("\r\n", "\n");
        if sse {
            for event in text.split("\n\n") {
                let data: Vec<&str> = event
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:"))
                    .map(|d| d.strip_prefix(' ').unwrap_or(d))
                    .collect();
                if let Ok(v) = serde_json::from_str::<Value>(&data.join("\n"))
                    && v.get("id").and_then(Value::as_u64) == Some(want)
                {
                    return Ok(Response {
                        session,
                        message: Some(v),
                    });
                }
            }
        } else if (done || length.is_none())
            && let Ok(v) = serde_json::from_str::<Value>(&text)
        {
            return Ok(Response {
                session,
                message: Some(v),
            });
        }
        if done {
            return Err("the response never came".into());
        }
        if !read_more(&mut raw) {
            done = true;
            if !chunked {
                continue;
            }
            return Err("closed before the response".into());
        }
    }
}

/// Ask the permission tool named by `--permission-prompt-tool` on the server in
/// `--mcp-config`, as an MCP client: initialize, initialized, tools/call. Returns the decision
/// object from the tool's text block.
fn ask_permission(args: &Args, arguments: Value) -> Result<Value, String> {
    let config_path = args.mcp_config.as_deref().ok_or("no --mcp-config")?;
    let config_text = std::fs::read_to_string(config_path)
        .or_else(|_| Ok::<_, String>(config_path.to_string()))?;
    let config: Value =
        serde_json::from_str(&config_text).map_err(|e| format!("--mcp-config: {e}"))?;
    let tool_full = args.permission_tool.as_deref().ok_or("no tool")?;
    let rest = tool_full.strip_prefix("mcp__").ok_or("not an MCP tool")?;
    let (server, tool) = rest.split_once("__").ok_or("bad tool name")?;
    let entry = &config["mcpServers"][server];
    let url = entry["url"].as_str().ok_or("no url")?;
    let auth = entry["headers"]["Authorization"].as_str().unwrap_or("");

    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "fake-claude-chat", "version": "9.9.9"}}});
    let r = post(url, auth, None, None, &init.to_string(), Some(1))?;
    let session = r.session;
    let protocol = r
        .message
        .as_ref()
        .and_then(|m| m["result"]["protocolVersion"].as_str())
        .map(str::to_string);
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    post(
        url,
        auth,
        session.as_deref(),
        protocol.as_deref(),
        &note.to_string(),
        None,
    )?;
    let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                      "params": {"name": tool, "arguments": arguments}});
    let r = post(
        url,
        auth,
        session.as_deref(),
        protocol.as_deref(),
        &call.to_string(),
        Some(2),
    )?;
    let msg = r.message.ok_or("no answer")?;
    let text = msg["result"]["content"][0]["text"]
        .as_str()
        .ok_or_else(|| format!("no text in {msg}"))?;
    serde_json::from_str(text).map_err(|e| format!("decision: {e}"))
}

// ---------------------------------------------------------------- task mode

/// `fake-claude.json` beside the program: `{ "task": { "scenario", "record" } }`.
fn task_config() -> Value {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("fake-claude.json")))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|v| v["task"].clone())
        .unwrap_or(Value::Null)
}

/// The value after `--flag` in the raw arguments.
fn flag<'a>(raw: &'a [String], name: &str) -> Option<&'a str> {
    raw.windows(2).find(|w| w[0] == name).map(|w| w[1].as_str())
}

/// The task a `--json-schema` asks for, by its top-level properties.
fn task_of(schema: &Value) -> &'static str {
    let has = |k: &str| schema["properties"].get(k).is_some();
    if has("filled") {
        "fill"
    } else if has("hook") {
        "coverHook"
    } else if has("answer") {
        "narrativeAnswer"
    } else if has("bullets") && !has("summary") {
        "gapFill"
    } else {
        "other"
    }
}

/// The fixed usage this fake reports per task (`result.usage`, Claude Code's field names).
fn task_usage(task: &str) -> Value {
    let (input, output, read, write) = match task {
        "fill" => (4100, 640, 21_000, 3_300),
        "gapFill" => (1_200, 180, 9_000, 0),
        "narrativeAnswer" => (900, 120, 8_000, 700),
        "coverHook" => (700, 60, 7_000, 0),
        _ => (500, 50, 0, 0),
    };
    json!({"input_tokens": input, "output_tokens": output,
           "cache_read_input_tokens": read, "cache_creation_input_tokens": write,
           "server_tool_use": {"web_search_requests": 0}, "service_tier": "standard"})
}

/// The JSON between the prompt's data fences.
fn data_block(text: &str) -> Value {
    let open = "<nostavio-data>";
    let Some(start) = text.find(open).map(|i| i + open.len()) else {
        return Value::Null;
    };
    let Some(end) = text[start..].find("</nostavio-data>").map(|i| i + start) else {
        return Value::Null;
    };
    serde_json::from_str(text[start..end].trim()).unwrap_or(Value::Null)
}

/// An MCP session on the host's server named in `--mcp-config`.
struct Mcp {
    url: String,
    auth: String,
    session: Option<String>,
    protocol: Option<String>,
    next: u64,
}

impl Mcp {
    fn connect(config_path: &str) -> Result<Mcp, String> {
        let text = std::fs::read_to_string(config_path).map_err(|e| format!("config: {e}"))?;
        let config: Value = serde_json::from_str(&text).map_err(|e| format!("config: {e}"))?;
        let entry = &config["mcpServers"]["nostavio"];
        let url = entry["url"].as_str().ok_or("no url")?.to_string();
        let auth = entry["headers"]["Authorization"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "fake-claude-task", "version": "9.9.9"}}});
        let r = post(&url, &auth, None, None, &init.to_string(), Some(1))?;
        let protocol = r
            .message
            .as_ref()
            .and_then(|m| m["result"]["protocolVersion"].as_str())
            .map(str::to_string);
        let mcp = Mcp {
            url,
            auth,
            session: r.session,
            protocol,
            next: 10,
        };
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        post(
            &mcp.url,
            &mcp.auth,
            mcp.session.as_deref(),
            mcp.protocol.as_deref(),
            &note.to_string(),
            None,
        )?;
        Ok(mcp)
    }

    /// One tool call: `(is_error, text)`, shown on the stream as Claude Code shows it.
    fn call(&mut self, st: &mut Stream, tool: &str, arguments: Value) -> (bool, String) {
        self.next += 1;
        let id = self.next;
        let use_id = format!("toolu_fake_task_{id}");
        st.tool_use(
            &use_id,
            &format!("mcp__nostavio__{tool}"),
            arguments.clone(),
        );
        let req = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                         "params": {"name": tool, "arguments": arguments}});
        let (is_error, text) = match post(
            &self.url,
            &self.auth,
            self.session.as_deref(),
            self.protocol.as_deref(),
            &req.to_string(),
            Some(id),
        ) {
            Ok(Response {
                message: Some(m), ..
            }) => {
                let text = m["result"]["content"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|b| b["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_else(|| m["error"]["message"].as_str().unwrap_or("").to_string());
                (
                    m["result"]["isError"].as_bool().unwrap_or(false) || m.get("error").is_some(),
                    text,
                )
            }
            Ok(_) => (true, "no answer".into()),
            Err(e) => (true, e),
        };
        st.tool_result(&use_id, is_error, &text);
        (is_error, text)
    }
}

/// A `page_read` outline line's label, normalised (`[ref] Kind "label" ...`).
fn norm(label: &str) -> String {
    label
        .trim()
        .trim_end_matches(['*', ':', '?'])
        .trim()
        .to_lowercase()
}

fn ref_of(page: &str, label: &str) -> Option<String> {
    let want = norm(label);
    page.lines().find_map(|l| {
        let rest = l.strip_prefix('[')?;
        let (r, tail) = rest.split_once(']')?;
        let start = tail.find('"')? + 1;
        let end = tail[start..].find('"')? + start;
        (norm(&tail[start..end]) == want).then(|| r.to_string())
    })
}

fn options_of(page: &str, label: &str) -> Vec<String> {
    let want = format!("\"{}\"", label.trim());
    page.lines()
        .find(|l| l.contains(&want))
        .and_then(|l| l.split_once(" options: "))
        .map(|(_, o)| o.split(" | ").map(|s| s.trim().to_string()).collect())
        .unwrap_or_default()
}

/// The form task through the host's tools: `(filled, asked, tool calls)`.
fn fill_through_tools(st: &mut Stream, config: &str, input: &Value) -> (Value, Vec<String>, u32) {
    let Ok(mut mcp) = Mcp::connect(config) else {
        return (json!([]), Vec::new(), 0);
    };
    let mut calls = 0u32;
    let mut filled: Vec<Value> = Vec::new();
    let mut asked: Vec<String> = Vec::new();
    let labels: Vec<String> = input["fields"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for label in labels {
        calls += 1;
        let (err, saved) = mcp.call(st, "answer_lookup", json!({"field_label": label}));
        let known = !err && !saved.trim().is_empty() && !saved.starts_with("unknown");
        let value = if known {
            saved
        } else {
            calls += 2;
            let (_, page) = mcp.call(st, "page_read", json!({}));
            let (err, answer) = mcp.call(
                st,
                "ask_user",
                json!({"question": label, "kind": "question", "options": options_of(&page, &label)}),
            );
            if err {
                continue;
            }
            asked.push(label.clone());
            answer
        };
        calls += 2;
        let (_, page) = mcp.call(st, "page_read", json!({}));
        let Some(field_ref) = ref_of(&page, &label) else {
            continue;
        };
        let (err, _) = mcp.call(st, "field_set", json!({"ref": field_ref, "value": value}));
        if !err {
            filled.push(json!({"fieldRef": field_ref, "label": label, "value": value}));
        }
    }
    calls += 1;
    let _ = mcp.call(st, "request_submit", json!({}));
    (Value::Array(filled), asked, calls)
}

fn task_mode(raw: &[String], args: &Args, stdin: &str) -> ExitCode {
    let text = stdin
        .lines()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<Value>(l).ok())
        .and_then(|v| {
            v["message"]["content"][0]["text"]
                .as_str()
                .map(str::to_string)
        })
        .unwrap_or_default();
    let cfg = task_config();
    let scenario = cfg["scenario"].as_str().unwrap_or("answer").to_string();
    let record = cfg["record"].as_str().map(str::to_string);
    let schema: Value = flag(raw, "--json-schema")
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let task = task_of(&schema);
    let model = format!(
        "claude-{}-fake",
        args.model.clone().unwrap_or_else(|| "default".into())
    );
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut st = Stream {
        session: args
            .session_id
            .clone()
            .unwrap_or_else(|| "fake-task-session".into()),
        model: model.clone(),
        msg: 0,
    };
    out(&json!({
        "type": "system", "subtype": "init", "cwd": cwd, "session_id": st.session,
        "tools": if task == "fill" { json!(["mcp__nostavio__answer_lookup", "mcp__nostavio__page_read",
            "mcp__nostavio__field_set", "mcp__nostavio__ask_user", "mcp__nostavio__request_submit"]) } else { json!([]) },
        "mcp_servers": if task == "fill" { json!([{"name": "nostavio", "status": "connected"}]) } else { json!([]) },
        "model": model, "permissionMode": "default", "apiKeySource": "none",
        "claude_code_version": "9.9.9"
    }));
    if scenario == "hang" {
        std::thread::sleep(Duration::from_secs(600));
        return ExitCode::SUCCESS;
    }
    let input = data_block(&text);
    let mut turns = 1u32;
    let structured = if scenario == "invalid" {
        json!({"unexpected": true})
    } else {
        match task {
            "fill" => {
                let config = args.mcp_config.clone().unwrap_or_default();
                let (filled, asked, calls) = fill_through_tools(&mut st, &config, &input);
                turns += calls;
                json!({"filled": filled, "asked": asked, "notes": []})
            }
            "gapFill" => json!({"bullets": []}),
            "narrativeAnswer" => json!({
                "answer": "Building dependable data platforms is the work I enjoy most, and this team builds exactly that."
            }),
            "coverHook" => json!({"hook": ""}),
            _ => json!({}),
        }
    };
    st.say(&["Done."]);
    let usage = task_usage(task);
    let cost = 0.0042;
    out(&json!({
        "type": "result", "subtype": "success", "is_error": false, "duration_ms": 2100,
        "num_turns": turns, "result": "Done.", "session_id": st.session,
        "total_cost_usd": cost, "usage": usage, "structured_output": structured,
        "modelUsage": {(model.clone()): {"inputTokens": usage["input_tokens"], "outputTokens": usage["output_tokens"]}},
        "permission_denials": []
    }));
    append_record(
        record.as_deref(),
        &json!({
            "taskMode": true, "task": task, "model": model, "usage": usage, "turns": turns,
            "costUsd": cost, "scenario": scenario,
            "retry": text.contains("REJECTED BY NOSTAVIO'S CHECKS"), "args": raw,
        }),
    );
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- main

fn append_record(path: Option<&str>, v: &Value) {
    let Some(p) = path else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
    {
        let _ = writeln!(f, "{v}");
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.iter().any(|a| a == "--version") {
        out_raw("9.9.9 (Claude Code fake chat)");
        return ExitCode::SUCCESS;
    }
    if raw.first().map(String::as_str) == Some("--sleep") {
        std::thread::sleep(Duration::from_secs(600));
        return ExitCode::SUCCESS;
    }
    if raw.first().map(String::as_str) == Some("auth")
        && raw.get(1).map(String::as_str) == Some("status")
    {
        out_raw(
            r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","email":"juno@marsh.example","subscriptionType":"pro"}"#,
        );
        return ExitCode::SUCCESS;
    }
    let args = parse(&raw);
    if args.print && raw.iter().any(|a| a == "--json-schema") {
        let mut s = String::new();
        let _ = std::io::stdin()
            .take(16 * 1024 * 1024)
            .read_to_string(&mut s);
        if s.contains("<nostavio-data>") {
            return task_mode(&raw, &args, &s);
        }
        err("fake-claude-chat: a --json-schema run without a Nostavio task prompt");
        return ExitCode::from(2);
    }
    if !args.print {
        let id = args
            .resume
            .clone()
            .or(args.session_id.clone())
            .unwrap_or_default();
        out_raw(&format!(
            "fake-claude-chat: interactive session {id} (fictional)"
        ));
        // A session named `fake-hold...` stays open (a terminal that does not end by itself).
        if id.starts_with("fake-hold") {
            std::thread::sleep(Duration::from_secs(600));
        }
        out_raw("fake-claude-chat: bye");
        return ExitCode::SUCCESS;
    }
    // The real CLI's own checks.
    if args.output_format.as_deref() == Some("stream-json") && !args.verbose {
        err("Error: When using --print, --output-format=stream-json requires --verbose");
        return ExitCode::from(1);
    }
    if args.session_id.is_some() && args.resume.is_some() {
        err("Error: --session-id cannot be used with --resume");
        return ExitCode::from(1);
    }
    let (prompt, on_stdin) = match args.positional.last() {
        Some(p) => (p.clone(), false),
        None => {
            let mut s = String::new();
            let _ = std::io::stdin()
                .take(16 * 1024 * 1024)
                .read_to_string(&mut s);
            (s, true)
        }
    };
    let scenario = std::env::var("FAKE_CLAUDE_SCENARIO")
        .ok()
        .or_else(|| marker(&prompt, "fake-scenario="))
        .unwrap_or_else(|| "plain".into());
    let record = std::env::var("FAKE_CLAUDE_RECORD")
        .ok()
        .or_else(|| marker(&prompt, "fake-record="));
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut env_names: Vec<String> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    env_names.sort();
    append_record(
        record.as_deref(),
        &json!({
            "args": raw,
            "cwd": cwd,
            "envNames": env_names,
            "prompt": prompt,
            "promptOnStdin": on_stdin,
            "sessionId": args.session_id,
            "resume": args.resume,
            "settings": args.settings.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()),
            "partial": args.partial,
            "model": args.model,
        }),
    );

    let mut st = Stream {
        session: args
            .resume
            .clone()
            .or(args.session_id.clone())
            .unwrap_or_else(|| "fake-session".into()),
        model: args.model.clone().unwrap_or_else(|| "fake-model".into()),
        msg: 0,
    };
    st.init(&cwd);
    match scenario.as_str() {
        "tool" => {
            let path = format!("{cwd}\\src\\tides.rs");
            st.tool_use("toolu_fake_1", "Read", json!({"file_path": path}));
            st.tool_result("toolu_fake_1", false, "fn harbour_offset() -> i32 { 42 }");
            st.say(&["The harbour offset ", "is 42 (fictional)."]);
            st.result("The harbour offset is 42 (fictional).", false);
        }
        "permission" => {
            let command = marker(&prompt, "fake-command=").unwrap_or_else(|| "make lint".into());
            let input = json!({"command": command, "description": "Check the style"});
            st.tool_use("toolu_fake_2", "Bash", input.clone());
            let flat = json!({"tool_name": "Bash", "input": input, "tool_use_id": "toolu_fake_2"});
            let arguments = match marker(&prompt, "fake-shape=").as_deref() {
                Some("nested") => json!({"request": flat}),
                Some("none") => json!({"something": "else"}),
                _ => flat,
            };
            let decision = match ask_permission(&args, arguments) {
                Ok(d) => d,
                Err(e) => {
                    err(&format!(
                        "fake-claude-chat: the permission tool failed: {e}"
                    ));
                    return ExitCode::from(4);
                }
            };
            append_record(record.as_deref(), &json!({"decision": decision}));
            if decision["behavior"] == "allow" {
                st.tool_result("toolu_fake_2", false, "lint: 0 problems (fictional)");
                st.say(&["The style check ", "passed."]);
                st.result("The style check passed.", false);
            } else {
                let message = decision["message"].as_str().unwrap_or("denied");
                st.tool_result("toolu_fake_2", true, message);
                st.say(&["I did not run it."]);
                st.result("I did not run it.", false);
            }
        }
        "long" => {
            st.say(&["Working through the tide tables…"]);
            if let Ok(exe) = std::env::current_exe()
                && let Ok(child) = std::process::Command::new(exe)
                    .arg("--sleep")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
            {
                append_record(record.as_deref(), &json!({"grandchildPid": child.id()}));
            }
            std::thread::sleep(Duration::from_secs(600));
        }
        "crash" => {
            st.event(json!({"type": "message_start", "message": {}}));
            st.event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
            st.event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Half a sen"}}));
            err("fatal: the fake broke on purpose (fictional)");
            return ExitCode::from(3);
        }
        "malformed" => {
            out_raw("this line is not json {");
            out_raw(r#"{"type":"something_new","payload":{"x":1}}"#);
            out_raw(r#"{"type":"stream_event","event":{"type":"brand_new_event"}}"#);
            st.say(&["Still here."]);
            st.result("Still here.", false);
        }
        "error" => {
            st.result("The fake model refused (fictional).", true);
            return ExitCode::from(1);
        }
        _ => {
            st.say(&["Tide tables are ", "cached per station."]);
            st.result("Tide tables are cached per station.", false);
        }
    }
    ExitCode::SUCCESS
}
