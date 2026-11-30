//! A chat turn's stream-json (`--output-format stream-json --verbose
//! --include-partial-messages`) as [`ChatEvent`]s.
//!
//! The documented event types: `system` (`init` first), `stream_event` (the API's own stream
//! events: `message_start`, `content_block_start`, `content_block_delta` with `text_delta`,
//! `content_block_stop`, ...), `assistant` and `user` messages with `text`, `tool_use` and
//! `tool_result` blocks, and `result` (final; `session_id`, usage, `duration_ms`). The
//! `assistant`, `user`, `system` and `result` shapes are read by the automation runner's parser
//! ([`crate::stream`]); this adds `stream_event` and the result's session.
//!
//! Tolerant: an unknown event type, an unknown block or delta, a missing field: skipped, never
//! fatal. Messages of a subagent (`parent_tool_use_id` set) are not shown. A line that is not
//! JSON is an error for that line only (the runner skips it); errors never quote the line.

use nv_core::{StepUsage, ToolStatus, ToolVerb};
use serde_json::Value;

use crate::{AgentError, AgentEvent, Result};

/// What one line of a chat turn says.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEvent {
    /// `system/init`: the session the CLI runs (it exists from here on).
    Init { session_id: String, model: String },
    /// `stream_event/message_start`: a new API message (closes any open text).
    MessageStart,
    /// `stream_event/content_block_start` of a text block.
    TextStart,
    /// `stream_event/content_block_delta` `text_delta`: text grows.
    TextDelta { text: String },
    /// `stream_event/content_block_stop`.
    BlockStop,
    /// An `assistant` message's whole text block.
    AssistantText { text: String },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        is_error: bool,
        content: String,
    },
    /// The final event.
    Result {
        session_id: String,
        usage: StepUsage,
        cost_usd: Option<f64>,
        is_error: bool,
        text: String,
        duration_ms: Option<u64>,
    },
    /// An API-level failure reported on an assistant message.
    ApiError { message: String },

    // ---- addendum (§9): agents whose tools are not Claude Code's render their own cards
    /// A tool card the agent's adapter rendered (verb, one-line summary, exact input).
    ToolStart {
        id: String,
        tool: String,
        verb: ToolVerb,
        summary: String,
        input: String,
    },
    /// A running tool's output so far (and its summary, when that changed).
    ToolProgress {
        id: String,
        summary: Option<String>,
        output: String,
    },
    /// A tool ended: done, failed, or declined by the agent itself (`denied`).
    ToolEnd {
        id: String,
        status: ToolStatus,
        output: String,
        /// How long it ran, when the agent says.
        ms: Option<u64>,
    },
    /// A whole text part by the agent's own id; a later event with the same id carries only
    /// the text added since (OpenCode).
    TextPart { id: String, text: String },
    /// Tokens of one step, added to the turn's total (OpenCode's `step_finish`).
    Usage {
        usage: StepUsage,
        cost_usd: Option<f64>,
    },
}

/// One agent's stream, line by line, into [`ChatEvent`]s. Stateful (a parser may remember
/// what it has seen in this turn); one per turn. Unknown event types and fields are skipped,
/// never fatal; a line that is not JSON is an error for that line only (never quoted).
pub trait LineParser: Send {
    fn parse(&mut self, line: &str) -> Result<Vec<ChatEvent>>;
}

/// Claude Code's stream-json ([`parse_chat_line`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct ClaudeLines;

impl LineParser for ClaudeLines {
    fn parse(&mut self, line: &str) -> Result<Vec<ChatEvent>> {
        parse_chat_line(line)
    }
}

/// One line as JSON: `Ok(None)` for a blank line, an error (that never quotes the line) when
/// it is not JSON.
pub fn json_line(line: &str) -> Result<Option<Value>> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(line).map(Some).map_err(|e| {
        AgentError::Parse(format!(
            "line is not JSON ({:?} at column {})",
            e.classify(),
            e.column()
        ))
    })
}

fn str_at(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn stream_event(v: &Value) -> Vec<ChatEvent> {
    let Some(ev) = v.get("event") else {
        return Vec::new();
    };
    match ev.get("type").and_then(Value::as_str) {
        Some("message_start") => vec![ChatEvent::MessageStart],
        Some("content_block_start") => {
            let block = ev.get("content_block");
            if block.and_then(|b| b.get("type")).and_then(Value::as_str) != Some("text") {
                return Vec::new();
            }
            let mut out = vec![ChatEvent::TextStart];
            let text = block.map(|b| str_at(b, "text")).unwrap_or_default();
            if !text.is_empty() {
                out.push(ChatEvent::TextDelta { text });
            }
            out
        }
        Some("content_block_delta") => {
            let delta = ev.get("delta");
            match delta.and_then(|d| d.get("type")).and_then(Value::as_str) {
                Some("text_delta") => {
                    let text = delta.map(|d| str_at(d, "text")).unwrap_or_default();
                    if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![ChatEvent::TextDelta { text }]
                    }
                }
                // input_json_delta, thinking_delta, signature_delta, ...: not shown.
                _ => Vec::new(),
            }
        }
        Some("content_block_stop") => vec![ChatEvent::BlockStop],
        _ => Vec::new(),
    }
}

/// Every event in one line. `Ok(vec![])` for what a chat does not show.
pub fn parse_chat_line(line: &str) -> Result<Vec<ChatEvent>> {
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
        return Ok(Vec::new());
    };
    let from_subagent = v
        .get("parent_tool_use_id")
        .is_some_and(|p| p.as_str().is_some_and(|s| !s.is_empty()));
    if from_subagent && matches!(kind, "assistant" | "user" | "stream_event") {
        return Ok(Vec::new());
    }
    if kind == "stream_event" {
        return Ok(stream_event(&v));
    }
    let events = match crate::stream::parse_stream_events(line) {
        Ok(e) => e,
        Err(_) => return Ok(Vec::new()),
    };
    Ok(events
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::Init {
                session_id, model, ..
            } => Some(ChatEvent::Init { session_id, model }),
            AgentEvent::Text { text } => Some(ChatEvent::AssistantText { text }),
            AgentEvent::ToolUse { id, name, input } => Some(ChatEvent::ToolUse { id, name, input }),
            AgentEvent::ToolResult {
                id,
                is_error,
                content,
            } => Some(ChatEvent::ToolResult {
                id,
                is_error,
                content,
            }),
            AgentEvent::Result {
                usage,
                cost_usd,
                is_error,
                text,
                ..
            } => Some(ChatEvent::Result {
                session_id: str_at(&v, "session_id"),
                usage,
                cost_usd,
                is_error,
                text,
                duration_ms: v.get("duration_ms").and_then(Value::as_u64),
            }),
            AgentEvent::Error { message } => Some(ChatEvent::ApiError { message }),
            AgentEvent::PermissionAsked { .. } => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn deltas_and_blocks() {
        let start = r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"session_id":"s"}"#;
        assert_eq!(parse_chat_line(start).unwrap(), [ChatEvent::TextStart]);
        let d = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Tide "}}}"#;
        assert_eq!(
            parse_chat_line(d).unwrap(),
            [ChatEvent::TextDelta {
                text: "Tide ".into()
            }]
        );
        let j = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"a"}}}"#;
        assert!(parse_chat_line(j).unwrap().is_empty());
        let tool_start = r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t","name":"Read","input":{}}}}"#;
        assert!(parse_chat_line(tool_start).unwrap().is_empty());
        let stop = r#"{"type":"stream_event","event":{"type":"content_block_stop","index":0}}"#;
        assert_eq!(parse_chat_line(stop).unwrap(), [ChatEvent::BlockStop]);
        let ms = r#"{"type":"stream_event","event":{"type":"message_start","message":{}}}"#;
        assert_eq!(parse_chat_line(ms).unwrap(), [ChatEvent::MessageStart]);
    }

    #[test]
    fn unknown_things_are_skipped() {
        for line in [
            r#"{"type":"something_new","x":1}"#,
            r#"{"type":"stream_event","event":{"type":"ping"}}"#,
            r#"{"type":"stream_event"}"#,
            r#"{"type":"system","subtype":"status"}"#,
            r#"{"no_type":true}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"brand_new_block"}]}}"#,
            r#"{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"content":[{"type":"text","text":"inner"}]}}"#,
            "   ",
        ] {
            assert!(parse_chat_line(line).unwrap().is_empty(), "{line}");
        }
        let err = parse_chat_line("secret words {").unwrap_err();
        assert!(!err.to_string().contains("secret"));
    }

    #[test]
    fn the_result_carries_the_session() {
        let r = r#"{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"sess-9","duration_ms":4200,"num_turns":2,"total_cost_usd":0.01,"usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":100,"cache_creation_input_tokens":20}}"#;
        match parse_chat_line(r).unwrap().as_slice() {
            [
                ChatEvent::Result {
                    session_id,
                    usage,
                    is_error,
                    duration_ms,
                    ..
                },
            ] => {
                assert_eq!(session_id, "sess-9");
                assert_eq!(usage.total_tokens(), 135);
                assert!(!is_error);
                assert_eq!(*duration_ms, Some(4200));
            }
            other => panic!("{other:?}"),
        }
    }
}
