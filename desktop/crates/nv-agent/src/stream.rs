//! Parsing `claude -p --output-format stream-json --verbose` output into [`AgentEvent`]s.
//!
//! Shapes recorded from Claude Code 2.1.322 (`tests/fixtures/real-*.jsonl`):
//!
//! - `{"type":"system","subtype":"init","session_id","model","tools":[..],"mcp_servers":[..],..}`
//! - `{"type":"assistant","message":{"content":[{"type":"text"|"thinking"|"tool_use",..}],..}}`,
//!   one content block per line in practice (several lines share one `message.id`).
//! - `{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id","content",
//!   "is_error"?}]}}` for tool results.
//! - `{"type":"result","subtype":"success"|"error_*","is_error","result","num_turns",
//!   "total_cost_usd","usage":{"input_tokens","output_tokens","cache_read_input_tokens",
//!   "cache_creation_input_tokens",..},"structured_output"?,"permission_denials":[..]}`.
//! - Ignored: `system/session_state_changed`, `system/api_retry`, `system/status`,
//!   `rate_limit_event`, `stream_event`, hook events, and any type not listed here.
//!
//! A line that is not JSON is an error for that line only; the runner skips it. Error messages
//! never quote the line, because it may carry prompt or page text.

use nv_core::StepUsage;
use serde_json::Value;

use crate::{AgentError, AgentEvent, Result};

/// Every event in one stream-json line (an assistant line can carry several content blocks).
/// `Ok(vec![])` for event types Nostavio ignores.
pub fn parse_stream_events(line: &str) -> Result<Vec<AgentEvent>> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(line).map_err(|e| {
        AgentError::Parse(format!(
            "line is not JSON ({:?} at column {})",
            e.classify(),
            e.column()
        ))
    })?;
    let Some(kind) = v.get("type").and_then(Value::as_str) else {
        return Err(AgentError::Parse("event without a type".into()));
    };
    Ok(match kind {
        "system" => parse_system(&v).into_iter().collect(),
        "assistant" => parse_assistant(&v),
        "user" => parse_user(&v),
        "result" => vec![parse_result(&v)],
        "control_request" => parse_control_request(&v).into_iter().collect(),
        _ => Vec::new(),
    })
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn u64_of(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn parse_system(v: &Value) -> Option<AgentEvent> {
    match v.get("subtype").and_then(Value::as_str) {
        Some("init") => Some(AgentEvent::Init {
            session_id: str_of(v, "session_id"),
            model: str_of(v, "model"),
            tools: v
                .get("tools")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }),
        _ => None,
    }
}

fn content_blocks(v: &Value) -> &[Value] {
    v.get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn parse_assistant(v: &Value) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    for block in content_blocks(v) {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = str_of(block, "text");
                if !text.is_empty() {
                    out.push(AgentEvent::Text { text });
                }
            }
            Some("tool_use") => out.push(AgentEvent::ToolUse {
                id: str_of(block, "id"),
                name: str_of(block, "name"),
                input: block.get("input").cloned().unwrap_or(Value::Null),
            }),
            // thinking, redacted_thinking, server tool blocks: not shown.
            _ => {}
        }
    }
    // An API-level failure is reported on the assistant message itself (`error`).
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        out.push(AgentEvent::Error {
            message: format!("Claude Code reported {err}"),
        });
    }
    out
}

/// Tool result content is a string or a list of `{type: "text", text}` blocks.
fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|i| match i.get("type").and_then(Value::as_str) {
                Some("text") => i.get("text").and_then(Value::as_str).map(str::to_string),
                Some(other) => Some(format!("[{other}]")),
                None => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn parse_user(v: &Value) -> Vec<AgentEvent> {
    content_blocks(v)
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
        .map(|b| AgentEvent::ToolResult {
            id: str_of(b, "tool_use_id"),
            is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
            content: result_text(b.get("content")),
        })
        .collect()
}

fn parse_result(v: &Value) -> AgentEvent {
    let subtype = str_of(v, "subtype");
    let is_error =
        v.get("is_error").and_then(Value::as_bool).unwrap_or(false) || subtype.starts_with("error");
    let usage = v.get("usage").cloned().unwrap_or(Value::Null);
    let turns = v
        .get("num_turns")
        .and_then(Value::as_u64)
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
        .unwrap_or(0);
    let mut text = match v.get("result") {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    if text.is_empty() && is_error {
        let errors: Vec<String> = v
            .get("errors")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        text = if errors.is_empty() {
            subtype.clone()
        } else {
            errors.join("; ")
        };
    }
    AgentEvent::Result {
        usage: StepUsage {
            input: u64_of(&usage, "input_tokens"),
            output: u64_of(&usage, "output_tokens"),
            cache_read: u64_of(&usage, "cache_read_input_tokens"),
            cache_write: u64_of(&usage, "cache_creation_input_tokens"),
            turns,
        },
        cost_usd: v.get("total_cost_usd").and_then(Value::as_f64),
        structured: v.get("structured_output").filter(|s| !s.is_null()).cloned(),
        is_error,
        text,
    }
}

/// The SDK control protocol's permission ask (`--permission-prompt-tool stdio`). Nostavio routes
/// permission prompts to its MCP tool instead, but the event is mapped if it ever appears.
fn parse_control_request(v: &Value) -> Option<AgentEvent> {
    let req = v.get("request")?;
    if req.get("subtype").and_then(Value::as_str) != Some("can_use_tool") {
        return None;
    }
    Some(AgentEvent::PermissionAsked {
        tool: str_of(req, "tool_name"),
        input: req.get("input").cloned().unwrap_or(Value::Null),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_is_an_error_without_quoting_the_line() {
        let err = parse_stream_events("secret prompt text {").unwrap_err();
        assert!(!err.to_string().contains("secret"));
    }

    #[test]
    fn unknown_types_are_skipped() {
        assert!(
            parse_stream_events(r#"{"type":"rate_limit_event"}"#)
                .unwrap()
                .is_empty()
        );
        assert!(
            parse_stream_events(r#"{"type":"something_new","x":1}"#)
                .unwrap()
                .is_empty()
        );
        assert!(
            parse_stream_events(r#"{"type":"system","subtype":"api_retry","attempt":1}"#)
                .unwrap()
                .is_empty()
        );
        assert!(parse_stream_events("   ").unwrap().is_empty());
        assert!(parse_stream_events(r#"{"no_type":1}"#).is_err());
    }

    #[test]
    fn several_blocks_on_one_line() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":""},{"type":"text","text":"a"},{"type":"tool_use","id":"t1","name":"mcp__nostavio__page_read","input":{}}]}}"#;
        let ev = parse_stream_events(line).unwrap();
        assert_eq!(ev.len(), 2);
        assert!(matches!(&ev[0], AgentEvent::Text { text } if text == "a"));
        assert!(
            matches!(&ev[1], AgentEvent::ToolUse { name, .. } if name == "mcp__nostavio__page_read")
        );
    }

    #[test]
    fn error_result_without_text_uses_errors() {
        let line = r#"{"type":"result","subtype":"error_max_turns","is_error":false,"errors":["Reached maximum number of turns (4)"],"num_turns":4,"usage":{}}"#;
        match parse_stream_events(line).unwrap().pop() {
            Some(AgentEvent::Result {
                is_error,
                text,
                usage,
                ..
            }) => {
                assert!(is_error);
                assert!(text.contains("maximum number of turns"));
                assert_eq!(usage.turns, 4);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn control_request_permission() {
        let line = r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"dir"}}}"#;
        assert!(matches!(
            parse_stream_events(line).unwrap().as_slice(),
            [AgentEvent::PermissionAsked { tool, .. }] if tool == "Bash"
        ));
    }
}
