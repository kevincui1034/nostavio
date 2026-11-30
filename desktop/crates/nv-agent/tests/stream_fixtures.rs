//! Stream parsing on the recorded (real, scrubbed) and synthetic transcripts.
#![allow(clippy::unwrap_used)] // test code: helpers fail loudly

use nv_agent::{AgentEvent, parse_stream_events, parse_stream_line};
use serde_json::json;

fn parse(name: &str) -> (Vec<AgentEvent>, usize) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    let text = std::fs::read_to_string(path).unwrap();
    let mut events = Vec::new();
    let mut errors = 0;
    for line in text.lines() {
        match parse_stream_events(line) {
            Ok(mut e) => events.append(&mut e),
            Err(_) => errors += 1,
        }
    }
    (events, errors)
}

#[test]
fn real_plain() {
    let (ev, errors) = parse("real-plain.jsonl");
    assert_eq!(errors, 0);
    assert_eq!(ev.len(), 3, "{ev:?}");
    assert!(
        matches!(&ev[0], AgentEvent::Init { model, tools, session_id } if model == "claude-haiku-5-5" && tools.is_empty() && !session_id.is_empty())
    );
    assert_eq!(ev[1], AgentEvent::Text { text: "ok".into() });
    match &ev[2] {
        AgentEvent::Result {
            usage,
            cost_usd,
            structured,
            is_error,
            text,
        } => {
            assert_eq!(
                (
                    usage.input,
                    usage.output,
                    usage.cache_read,
                    usage.cache_write,
                    usage.turns
                ),
                (2, 4, 649, 2512, 1)
            );
            assert_eq!(*cost_usd, Some(0.00063539));
            assert!(structured.is_none() && !is_error);
            assert_eq!(text, "ok");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn real_structured() {
    let (ev, errors) = parse("real-structured.jsonl");
    assert_eq!(errors, 0);
    assert!(
        matches!(&ev[0], AgentEvent::Init { tools, .. } if tools == &vec!["StructuredOutput".to_string()])
    );
    assert!(
        matches!(&ev[1], AgentEvent::ToolUse { name, input, .. } if name == "StructuredOutput" && input == &json!({"word": "ok"}))
    );
    assert!(matches!(
        &ev[2],
        AgentEvent::ToolResult {
            is_error: false,
            ..
        }
    ));
    assert!(
        matches!(&ev[3], AgentEvent::Result { structured: Some(s), usage, .. } if s == &json!({"word": "ok"}) && usage.turns == 2)
    );
    assert_eq!(ev.len(), 4);
}

#[test]
fn real_mcp_tool_call() {
    let (ev, errors) = parse("real-tool-use.jsonl");
    assert_eq!(errors, 0);
    match &ev[0] {
        AgentEvent::Init { tools, .. } => {
            assert_eq!(tools.len(), 8);
            assert!(tools.iter().all(|t| t.starts_with("mcp__nostavio__")));
            // Claude Code keeps the permission prompt tool out of the model's tool list.
            assert!(!tools.iter().any(|t| t.ends_with("permission_prompt")));
        }
        other => panic!("{other:?}"),
    }
    assert!(
        matches!(&ev[1], AgentEvent::ToolUse { name, .. } if name == "mcp__nostavio__page_read")
    );
    assert!(
        matches!(&ev[2], AgentEvent::ToolResult { content, is_error: false, .. } if content.contains("No form is open"))
    );
    assert_eq!(ev[3], AgentEvent::Text { text: "ok".into() });
    assert!(
        matches!(&ev[4], AgentEvent::Result { is_error: false, usage, .. } if usage.turns == 2 && usage.cache_read == 4504)
    );
}

#[test]
fn synthetic_garbage_and_unknown_types() {
    let (ev, errors) = parse("garbage.jsonl");
    assert_eq!(errors, 3, "non-JSON, truncated, and untyped lines");
    assert_eq!(ev.len(), 3, "{ev:?}");
    assert!(matches!(ev.last(), Some(AgentEvent::Result { .. })));
}

#[test]
fn synthetic_error_result() {
    let (ev, _) = parse("error-result.jsonl");
    assert!(
        matches!(ev.last(), Some(AgentEvent::Result { is_error: true, text, .. }) if text.contains("Not logged in"))
    );
}

#[test]
fn single_line_api() {
    assert_eq!(
        parse_stream_line(r#"{"type":"rate_limit_event"}"#).unwrap(),
        None
    );
    assert!(parse_stream_line("{").is_err());
    assert_eq!(
        parse_stream_line(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#
        )
        .unwrap(),
        Some(AgentEvent::Text { text: "hi".into() })
    );
}
