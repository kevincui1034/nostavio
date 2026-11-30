//! OpenCode 2 (`opencode run --format json`; the shapes are its `run/noninteractive.ts`, read
//! defensively: OpenCode does not document them as a schema).
//!
//! ```text
//! opencode run --standalone --format json [-m <provider/model>] [--session <id>] [--auto]
//! ```
//! In the chat's folder (OpenCode takes `PWD` before the process folder, so `PWD` is set to
//! it), the prompt on stdin (read in full when no message argument is given). `--standalone`
//! gives the run a private server that ends with it. `Everything` adds `--auto`; `Ask` and
//! `Usual` pass no permission flag: OpenCode's own policy applies, and in a run anything it
//! would ask about is rejected.
//!
//! Lines carry `type`, `timestamp`, `sessionID`: `step_start`, `text` (a whole text part; a
//! later line for the same part carries only what was added), `reasoning` (not shown),
//! `tool_use` (one event when the tool ended: tool, input, output or error, status),
//! `step_finish` (tokens, cost), `retry`, `error`, `background_wait`. There is no final
//! event: the turn ends when the process exits (non-zero: failed).

use std::ffi::OsString;
use std::path::Path;

use nv_core::{AgentKind, StepUsage, ToolStatus};
use serde_json::Value;

use super::{AgentAdapter, AgentTurnArgs, TaskArgs, error_end, start_event, str_of, u64_of};
use crate::Result;
use crate::chat::parse::{ChatEvent, LineParser, json_line};

pub struct OpencodeAdapter;

/// The major version in `opencode --version` output (`2.4.1` -> 2).
pub fn opencode_major(version: &str) -> Option<u32> {
    version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .next()?
        .parse()
        .ok()
}

impl AgentAdapter for OpencodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Opencode
    }

    fn turn_args(&self, t: &AgentTurnArgs<'_>) -> Option<Vec<String>> {
        let mut a: Vec<String> = vec![
            "run".into(),
            "--standalone".into(),
            "--format".into(),
            "json".into(),
        ];
        if let Some(m) = t.model {
            a.push("-m".into());
            a.push(m.to_string());
        }
        if let Some(id) = t.resume {
            a.push("--session".into());
            a.push(id.to_string());
        }
        a.extend(self.preset_flags(t.preset));
        Some(a)
    }

    fn parser(&self, cwd: &str) -> Box<dyn LineParser> {
        Box::new(OpencodeLines::new(cwd))
    }

    fn terminal_args(&self, session: &str) -> Vec<String> {
        vec!["-s".into(), session.into()]
    }

    fn turn_env(&self, cwd: &Path) -> Vec<(OsString, OsString)> {
        vec![("PWD".into(), cwd.as_os_str().to_os_string())]
    }

    fn ends_at_exit(&self) -> bool {
        true
    }

    fn npm_package(&self) -> Option<(&'static str, &'static str)> {
        Some(("@opencode/cli", "opencode"))
    }

    /// Round 6, task mode (from its docs, NOT VERIFIED on a real install): `opencode run
    /// --standalone --format json [-m <provider/model>]` in the empty folder (`PWD` too), the
    /// prompt on stdin, no `--auto` (anything its policy would ask about is rejected in a run).
    /// OpenCode has no sandbox of its own and no documented per-run tool server, so no form
    /// task is built for it.
    fn task_args(&self, t: &TaskArgs<'_>) -> Option<Vec<String>> {
        if t.mcp.is_some() {
            return None;
        }
        let mut a: Vec<String> = vec![
            "run".into(),
            "--standalone".into(),
            "--format".into(),
            "json".into(),
        ];
        if let Some(m) = t.model {
            a.push("-m".into());
            a.push(m.to_string());
        }
        Some(a)
    }
}

/// OpenCode's JSON lines, one turn.
pub struct OpencodeLines {
    cwd: String,
    session: Option<String>,
}

impl OpencodeLines {
    pub fn new(cwd: &str) -> OpencodeLines {
        OpencodeLines {
            cwd: cwd.to_string(),
            session: None,
        }
    }
}

/// `step_finish.part.tokens`: `{ input, output, reasoning, cache: { read, write } }` (each
/// read when present).
fn tokens(t: &Value) -> StepUsage {
    let cache = t.get("cache").cloned().unwrap_or(Value::Null);
    StepUsage {
        input: u64_of(t, &["input"]),
        output: u64_of(t, &["output"]) + u64_of(t, &["reasoning"]),
        cache_read: u64_of(&cache, &["read"]),
        cache_write: u64_of(&cache, &["write"]),
        turns: 1,
    }
}

impl LineParser for OpencodeLines {
    fn parse(&mut self, line: &str) -> Result<Vec<ChatEvent>> {
        let Some(v) = json_line(line)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let session = str_of(&v, &["sessionID"]);
        if !session.is_empty() && self.session.as_deref() != Some(session) {
            self.session = Some(session.to_string());
            out.push(ChatEvent::Init {
                session_id: session.to_string(),
                model: String::new(),
            });
        }
        let part = v.get("part").cloned().unwrap_or(Value::Null);
        match str_of(&v, &["type"]) {
            "step_start" => out.push(ChatEvent::MessageStart),
            "text" => {
                let text = str_of(&part, &["text"]);
                let id = str_of(&part, &["id"]);
                if !text.is_empty() {
                    let id = if id.is_empty() {
                        format!("text-{}", u64_of(&v, &["timestamp"]))
                    } else {
                        id.to_string()
                    };
                    out.push(ChatEvent::TextPart {
                        id,
                        text: text.to_string(),
                    });
                }
            }
            "tool_use" => {
                let id = str_of(&part, &["id", "partID"]).to_string();
                let tool = str_of(&part, &["tool"]);
                let state = part.get("state").cloned().unwrap_or(Value::Null);
                if !id.is_empty() {
                    let input = state.get("input").cloned().unwrap_or(Value::Null);
                    out.push(start_event(
                        &id,
                        if tool.is_empty() { "tool" } else { tool },
                        &input,
                        &self.cwd,
                    ));
                    let time = state.get("time").cloned().unwrap_or(Value::Null);
                    let ms = match (
                        time.get("start").and_then(Value::as_u64),
                        time.get("end").and_then(Value::as_u64),
                    ) {
                        (Some(s), Some(e)) => Some(e.saturating_sub(s)),
                        _ => None,
                    };
                    match str_of(&state, &["status"]) {
                        "completed" => out.push(ChatEvent::ToolEnd {
                            id,
                            status: ToolStatus::Done,
                            output: str_of(&state, &["output"]).to_string(),
                            ms,
                        }),
                        _ => {
                            let error = match state.get("error") {
                                Some(Value::String(s)) => s.clone(),
                                Some(e) => str_of(e, &["message"]).to_string(),
                                None => String::new(),
                            };
                            out.push(error_end(AgentKind::Opencode, &id, &error, ms));
                        }
                    }
                }
            }
            "step_finish" => {
                if let Some(t) = part.get("tokens") {
                    out.push(ChatEvent::Usage {
                        usage: tokens(t),
                        cost_usd: part.get("cost").and_then(Value::as_f64),
                    });
                }
            }
            "error" => {
                let message = v
                    .get("error")
                    .map(|e| str_of(e, &["message"]))
                    .unwrap_or("");
                out.push(ChatEvent::ApiError {
                    message: if message.is_empty() {
                        "OpenCode reported an error.".into()
                    } else {
                        message.to_string()
                    },
                });
            }
            // reasoning, retry, background_wait and anything new.
            _ => {}
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nv_core::PermPreset;

    const CWD: &str = "C:\\Users\\demo\\code\\tidewatch";

    #[test]
    fn argv_per_preset() {
        let a = OpencodeAdapter;
        let cwd = Path::new(CWD);
        let first = a
            .turn_args(&AgentTurnArgs {
                cwd,
                resume: None,
                model: Some("demo-provider/tidewatch-large"),
                preset: PermPreset::Usual,
            })
            .unwrap();
        assert_eq!(
            first,
            [
                "run",
                "--standalone",
                "--format",
                "json",
                "-m",
                "demo-provider/tidewatch-large"
            ]
        );
        let later = a
            .turn_args(&AgentTurnArgs {
                cwd,
                resume: Some("ses_4f2a9c"),
                model: None,
                preset: PermPreset::Everything,
            })
            .unwrap();
        assert_eq!(
            later,
            [
                "run",
                "--standalone",
                "--format",
                "json",
                "--session",
                "ses_4f2a9c",
                "--auto"
            ]
        );
        assert!(a.preset_flags(PermPreset::Ask).is_empty());
        assert_eq!(a.terminal_args("ses_1"), ["-s", "ses_1"]);
        assert_eq!(
            a.turn_env(cwd),
            [(OsString::from("PWD"), OsString::from(CWD))]
        );
        assert!(a.ends_at_exit());
        assert_eq!(opencode_major("2.4.1"), Some(2));
        assert_eq!(opencode_major("1.0.180"), Some(1));
        assert_eq!(opencode_major("??"), None);
    }

    #[test]
    fn a_turn_as_lines() {
        let mut p = OpencodeLines::new(CWD);
        let mut ev = Vec::new();
        for l in [
            r#"{"type":"step_start","timestamp":1,"sessionID":"ses_4f2a9c","part":{"id":"prt_1","sessionID":"ses_4f2a9c","messageID":"msg_1","type":"step-start"}}"#,
            r#"{"type":"tool_use","timestamp":2,"sessionID":"ses_4f2a9c","part":{"partID":"prt_2","sessionID":"ses_4f2a9c","messageID":"msg_1","type":"tool","id":"call_1","tool":"read","state":{"status":"completed","input":{"filePath":"C:\\Users\\demo\\code\\tidewatch\\src\\tides.rs"},"output":"fn harbour_offset() -> i32 { 42 }","title":"read","metadata":{},"time":{"start":1000,"end":1250}}}}"#,
            r#"{"type":"tool_use","timestamp":3,"sessionID":"ses_4f2a9c","part":{"partID":"prt_3","type":"tool","id":"call_2","tool":"read","state":{"status":"error","input":{"filePath":".env"},"error":"This non-interactive run cannot ask the user for permission, so the request was rejected. Continue without this action.","metadata":{},"time":{"start":1300,"end":1301}}}}"#,
            r#"{"type":"tool_use","timestamp":4,"sessionID":"ses_4f2a9c","part":{"type":"tool","id":"call_3","tool":"bash","state":{"status":"error","input":{"command":"make lint"},"error":"make: no such target (fictional)"}}}"#,
            r#"{"type":"text","timestamp":5,"sessionID":"ses_4f2a9c","part":{"id":"prt_4","sessionID":"ses_4f2a9c","messageID":"msg_1","type":"text","text":"The offset is 42","time":{"start":4,"end":5}}}"#,
            r#"{"type":"text","timestamp":6,"sessionID":"ses_4f2a9c","part":{"id":"prt_4","type":"text","text":" (fictional)."}}"#,
            r#"{"type":"reasoning","timestamp":6,"sessionID":"ses_4f2a9c","part":{"id":"prt_5","type":"reasoning","text":"hmm"}}"#,
            r#"{"type":"retry","timestamp":7,"sessionID":"ses_4f2a9c","messageID":"msg_1","attempt":1,"error":{"message":"overloaded"}}"#,
            r#"{"type":"step_finish","timestamp":8,"sessionID":"ses_4f2a9c","part":{"id":"prt_6","type":"step-finish","reason":"stop","cost":0.002,"tokens":{"input":100,"output":20,"reasoning":5,"cache":{"read":300,"write":10}}}}"#,
            r#"{"type":"brand_new","timestamp":9,"sessionID":"ses_4f2a9c"}"#,
        ] {
            ev.extend(p.parse(l).unwrap());
        }
        assert!(matches!(&ev[0], ChatEvent::Init { session_id, .. } if session_id == "ses_4f2a9c"));
        assert!(matches!(&ev[1], ChatEvent::MessageStart));
        assert!(
            matches!(&ev[2], ChatEvent::ToolStart { summary, .. } if summary == "src/tides.rs")
        );
        assert!(matches!(
            &ev[3],
            ChatEvent::ToolEnd {
                status: ToolStatus::Done,
                ms: Some(250),
                ..
            }
        ));
        assert!(
            matches!(&ev[5], ChatEvent::ToolEnd { status: ToolStatus::Denied, output, .. } if output.starts_with("OPENCODE DID NOT RUN THIS"))
        );
        assert!(matches!(
            &ev[7],
            ChatEvent::ToolEnd {
                status: ToolStatus::Failed,
                ..
            }
        ));
        assert!(
            matches!(&ev[8], ChatEvent::TextPart { id, text } if id == "prt_4" && text == "The offset is 42")
        );
        assert!(matches!(&ev[9], ChatEvent::TextPart { text, .. } if text == " (fictional)."));
        match &ev[10] {
            ChatEvent::Usage { usage, cost_usd } => {
                assert_eq!(usage.total_tokens(), 435);
                assert_eq!(*cost_usd, Some(0.002));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            ev.len(),
            11,
            "one Init only; reasoning, retry and unknown types skipped"
        );
        let err = p
            .parse(r#"{"type":"error","timestamp":10,"sessionID":"ses_4f2a9c","error":{"type":"unknown","message":"Model not found (fictional)"}}"#)
            .unwrap();
        assert!(
            matches!(&err[0], ChatEvent::ApiError { message } if message.contains("Model not found"))
        );
        assert!(p.parse("{ not json").is_err());
    }
}
