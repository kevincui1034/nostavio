//! Gemini CLI (headless mode, `--output-format stream-json`; the shapes are its
//! `output/types.ts`).
//!
//! ```text
//! gemini --output-format stream-json --skip-trust [-m <model>] [--resume <id>]
//!        --approval-mode <default|auto_edit|yolo> -p ""
//! ```
//! In the chat's folder, the prompt on stdin: headless mode reads piped stdin, and `-p` (which
//! forces headless mode) is appended to it, so `-p ""` adds nothing to the message.
//! `--skip-trust` trusts the folder for this run only.
//!
//! Events: `init` (session id, model), `message` (role, content, `delta`), `tool_use`
//! (tool name, id, parameters), `tool_result` (id, status, output or error), `error`
//! (severity, message), `result` (status, error, stats). Anything else is skipped.

use nv_core::{AgentKind, StepUsage, ToolStatus};
use serde_json::Value;

use super::{AgentAdapter, AgentTurnArgs, TaskArgs, error_end, start_event, str_of, u64_of};
use crate::Result;
use crate::chat::parse::{ChatEvent, LineParser, json_line};

pub struct GeminiAdapter;

impl AgentAdapter for GeminiAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Gemini
    }

    fn turn_args(&self, t: &AgentTurnArgs<'_>) -> Option<Vec<String>> {
        let mut a: Vec<String> = vec![
            "--output-format".into(),
            "stream-json".into(),
            "--skip-trust".into(),
        ];
        if let Some(m) = t.model {
            a.push("-m".into());
            a.push(m.to_string());
        }
        if let Some(id) = t.resume {
            a.push("--resume".into());
            a.push(id.to_string());
        }
        a.extend(self.preset_flags(t.preset));
        a.push("-p".into());
        a.push(String::new());
        Some(a)
    }

    fn parser(&self, cwd: &str) -> Box<dyn LineParser> {
        Box::new(GeminiLines::new(cwd))
    }

    fn terminal_args(&self, session: &str) -> Vec<String> {
        vec!["--resume".into(), session.into()]
    }

    fn npm_package(&self) -> Option<(&'static str, &'static str)> {
        Some(("@google/gemini-cli", "gemini"))
    }

    /// Round 6, task mode (from its docs, NOT VERIFIED on a real install): `gemini
    /// --output-format stream-json --skip-trust --approval-mode default [-m <model>] -p ""` in
    /// the empty folder, the prompt on stdin. Under `default` a tool that would ask for
    /// confirmation is denied in headless mode. Its MCP servers come from settings files only,
    /// so no form task is built for it.
    fn task_args(&self, t: &TaskArgs<'_>) -> Option<Vec<String>> {
        if t.mcp.is_some() {
            return None;
        }
        let mut a: Vec<String> = vec![
            "--output-format".into(),
            "stream-json".into(),
            "--skip-trust".into(),
            "--approval-mode".into(),
            "default".into(),
        ];
        if let Some(m) = t.model {
            a.push("-m".into());
            a.push(m.to_string());
        }
        a.push("-p".into());
        a.push(String::new());
        Some(a)
    }
}

/// Gemini CLI's stream-json, one turn.
pub struct GeminiLines {
    cwd: String,
}

impl GeminiLines {
    pub fn new(cwd: &str) -> GeminiLines {
        GeminiLines {
            cwd: cwd.to_string(),
        }
    }
}

/// `result.stats`: `input_tokens` is `cached` + `input`.
fn stats_usage(s: &Value) -> StepUsage {
    let cached = u64_of(s, &["cached"]);
    let input = match s.get("input").and_then(Value::as_u64) {
        Some(i) => i,
        None => u64_of(s, &["input_tokens"]).saturating_sub(cached),
    };
    StepUsage {
        input,
        output: u64_of(s, &["output_tokens"]),
        cache_read: cached,
        cache_write: 0,
        turns: 1,
    }
}

fn error_message(v: &Value) -> String {
    match v.get("error") {
        Some(Value::String(s)) => s.clone(),
        Some(e) => {
            let m = str_of(e, &["message"]);
            let t = str_of(e, &["type"]);
            match (m.is_empty(), t.is_empty()) {
                (false, _) => m.to_string(),
                (true, false) => t.to_string(),
                _ => String::new(),
            }
        }
        None => String::new(),
    }
}

impl LineParser for GeminiLines {
    fn parse(&mut self, line: &str) -> Result<Vec<ChatEvent>> {
        let Some(v) = json_line(line)? else {
            return Ok(Vec::new());
        };
        Ok(match str_of(&v, &["type"]) {
            "init" => vec![ChatEvent::Init {
                session_id: str_of(&v, &["session_id"]).to_string(),
                model: str_of(&v, &["model"]).to_string(),
            }],
            "message" => {
                if str_of(&v, &["role"]) != "assistant" {
                    return Ok(Vec::new());
                }
                let text = str_of(&v, &["content"]).to_string();
                if text.is_empty() {
                    Vec::new()
                } else if v.get("delta").and_then(Value::as_bool).unwrap_or(false) {
                    vec![ChatEvent::TextDelta { text }]
                } else {
                    vec![ChatEvent::AssistantText { text }]
                }
            }
            "tool_use" => {
                let id = str_of(&v, &["tool_id"]);
                if id.is_empty() {
                    return Ok(Vec::new());
                }
                let params = v.get("parameters").cloned().unwrap_or(Value::Null);
                vec![start_event(
                    id,
                    str_of(&v, &["tool_name"]),
                    &params,
                    &self.cwd,
                )]
            }
            "tool_result" => {
                let id = str_of(&v, &["tool_id"]);
                if id.is_empty() {
                    return Ok(Vec::new());
                }
                if str_of(&v, &["status"]) == "success" {
                    vec![ChatEvent::ToolEnd {
                        id: id.to_string(),
                        status: ToolStatus::Done,
                        output: str_of(&v, &["output"]).to_string(),
                        ms: None,
                    }]
                } else {
                    let mut said = error_message(&v);
                    let kind = v
                        .get("error")
                        .map(|e| str_of(e, &["type"]).to_string())
                        .unwrap_or_default();
                    if !kind.is_empty() && !said.contains(&kind) {
                        said = format!("{said} ({kind})");
                    }
                    vec![error_end(AgentKind::Gemini, id, said.trim(), None)]
                }
            }
            "error" => {
                // Warnings are not shown; an error is kept for a failed turn's message.
                if str_of(&v, &["severity"]) == "warning" {
                    Vec::new()
                } else {
                    let m = str_of(&v, &["message"]);
                    if m.is_empty() {
                        Vec::new()
                    } else {
                        vec![ChatEvent::ApiError {
                            message: m.to_string(),
                        }]
                    }
                }
            }
            "result" => {
                let stats = v.get("stats").cloned().unwrap_or(Value::Null);
                let is_error = str_of(&v, &["status"]) == "error";
                let msg = error_message(&v);
                vec![ChatEvent::Result {
                    session_id: String::new(),
                    usage: stats_usage(&stats),
                    cost_usd: None,
                    is_error,
                    text: if is_error && msg.is_empty() {
                        "Gemini CLI reported an error.".into()
                    } else {
                        msg
                    },
                    duration_ms: stats.get("duration_ms").and_then(Value::as_u64),
                }]
            }
            _ => Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nv_core::{PermPreset, ToolVerb};
    use std::path::Path;

    const CWD: &str = "C:\\Users\\demo\\code\\tidewatch";

    #[test]
    fn argv_per_preset() {
        let a = GeminiAdapter;
        let cwd = Path::new(CWD);
        let first = a
            .turn_args(&AgentTurnArgs {
                cwd,
                resume: None,
                model: Some("flash"),
                preset: PermPreset::Ask,
            })
            .unwrap();
        assert_eq!(
            first,
            [
                "--output-format",
                "stream-json",
                "--skip-trust",
                "-m",
                "flash",
                "--approval-mode",
                "default",
                "-p",
                "",
            ]
        );
        let later = a
            .turn_args(&AgentTurnArgs {
                cwd,
                resume: Some("a1b2c3d4-e5f6-7890-abcd-ef1234567890"),
                model: None,
                preset: PermPreset::Usual,
            })
            .unwrap();
        assert_eq!(
            later,
            [
                "--output-format",
                "stream-json",
                "--skip-trust",
                "--resume",
                "a1b2c3d4-e5f6-7890-abcd-ef1234567890",
                "--approval-mode",
                "auto_edit",
                "-p",
                "",
            ]
        );
        assert_eq!(
            a.preset_flags(PermPreset::Everything),
            ["--approval-mode", "yolo"]
        );
        assert_eq!(a.terminal_args("s-1"), ["--resume", "s-1"]);
    }

    #[test]
    fn deltas_tools_and_the_result() {
        let mut p = GeminiLines::new(CWD);
        let mut ev = Vec::new();
        for l in [
            r#"{"type":"init","timestamp":"2026-11-25T09:00:00Z","session_id":"a1b2c3d4-e5f6-7890-abcd-ef1234567890","model":"gemini-2.5-flash"}"#,
            r#"{"type":"message","timestamp":"t","role":"user","content":"What changed?"}"#,
            r#"{"type":"message","timestamp":"t","role":"assistant","content":"Tide ","delta":true}"#,
            r#"{"type":"message","timestamp":"t","role":"assistant","content":"tables.","delta":true}"#,
            r#"{"type":"tool_use","timestamp":"t","tool_name":"run_shell_command","tool_id":"tc-1","parameters":{"command":"git log -3"}}"#,
            r#"{"type":"tool_result","timestamp":"t","tool_id":"tc-1","status":"error","error":{"type":"tool_execution_denied","message":"Tool execution denied by policy."}}"#,
            r#"{"type":"tool_use","timestamp":"t","tool_name":"read_file","tool_id":"tc-2","parameters":{"absolute_path":"C:\\Users\\demo\\code\\tidewatch\\README.md"}}"#,
            r#"{"type":"tool_result","timestamp":"t","tool_id":"tc-2","status":"success","output":"Tidewatch README (fictional)"}"#,
            r#"{"type":"error","timestamp":"t","severity":"warning","message":"Loop detected, continuing"}"#,
            r#"{"type":"result","timestamp":"t","status":"success","stats":{"total_tokens":1450,"input_tokens":1200,"output_tokens":250,"cached":1000,"input":200,"duration_ms":3200,"tool_calls":2,"models":{}}}"#,
            r#"{"type":"something_new","timestamp":"t"}"#,
        ] {
            ev.extend(p.parse(l).unwrap());
        }
        assert!(
            matches!(&ev[0], ChatEvent::Init { session_id, model } if session_id.starts_with("a1b2") && model == "gemini-2.5-flash")
        );
        assert!(matches!(&ev[1], ChatEvent::TextDelta { text } if text == "Tide "));
        assert!(matches!(&ev[2], ChatEvent::TextDelta { text } if text == "tables."));
        assert!(
            matches!(&ev[3], ChatEvent::ToolStart { verb: ToolVerb::Ran, summary, .. } if summary == "git log -3")
        );
        assert!(
            matches!(&ev[4], ChatEvent::ToolEnd { status: ToolStatus::Denied, output, .. } if output.starts_with("GEMINI DID NOT RUN THIS"))
        );
        assert!(
            matches!(&ev[5], ChatEvent::ToolStart { verb: ToolVerb::Read, summary, .. } if summary == "README.md")
        );
        assert!(matches!(
            &ev[6],
            ChatEvent::ToolEnd {
                status: ToolStatus::Done,
                ..
            }
        ));
        match &ev[7] {
            ChatEvent::Result {
                usage,
                is_error,
                duration_ms,
                ..
            } => {
                assert!(!is_error);
                assert_eq!(
                    (usage.input, usage.cache_read, usage.output),
                    (200, 1000, 250)
                );
                assert_eq!(*duration_ms, Some(3200));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(ev.len(), 8);
        let failed = p
            .parse(r#"{"type":"result","timestamp":"t","status":"error","error":{"type":"FatalAuthenticationError","message":"Sign in again (fictional)"}}"#)
            .unwrap();
        assert!(
            matches!(&failed[0], ChatEvent::Result { is_error: true, text, .. } if text.contains("Sign in again"))
        );
        assert!(p.parse("nope {").is_err());
    }
}
