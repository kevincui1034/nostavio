//! The host's MCP server, driven by rmcp's own client over streamable HTTP.
#![allow(clippy::unwrap_used)] // test code: helpers fail loudly

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use nv_agent::*;
use nv_core::{NeedKind, Stage};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Map, Value, json};

#[derive(Default)]
struct FakeHost {
    calls: Mutex<Vec<(String, ToolCall)>>,
}

impl HostTools for FakeHost {
    fn call<'a>(
        &'a self,
        application_id: &'a str,
        call: ToolCall,
    ) -> BoxFuture<'a, nv_agent::Result<String>> {
        let reply = match &call {
            ToolCall::AnswerLookup { field_label } if field_label == "Earliest start date?" => {
                Ok("In two weeks".to_string())
            }
            ToolCall::AnswerLookup { field_label } if field_label == "Everything" => {
                Ok("x".repeat(10_000))
            }
            ToolCall::AnswerLookup { .. } => Ok(String::new()),
            ToolCall::AskUser {
                kind: NeedKind::Consent,
                ..
            } => Ok("Allow".to_string()),
            ToolCall::AskUser { .. } => Ok("Monday".to_string()),
            ToolCall::PageRead => Ok("f1 | First name | text | required".to_string()),
            ToolCall::Click { .. } => Err(AgentError::Mcp("no such ref".into())),
            _ => Ok("ok".to_string()),
        };
        if let Ok(mut v) = self.calls.lock() {
            v.push((application_id.to_string(), call));
        }
        Box::pin(async move { reply })
    }
}

fn token_of(config: &str) -> String {
    let v: Value = serde_json::from_str(config).unwrap();
    v["mcpServers"]["nostavio"]["headers"]["Authorization"]
        .as_str()
        .unwrap()
        .trim_start_matches("Bearer ")
        .to_string()
}

fn args(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn text_of(r: &CallToolResult) -> String {
    let v = serde_json::to_value(r).unwrap();
    v["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[tokio::test]
async fn round_trip_with_rmcp_client() {
    let host = Arc::new(FakeHost::default());
    let server = McpServer::start(host.clone(), "app-1".into())
        .await
        .unwrap();

    // The --mcp-config names only this server, over HTTP, with the run's bearer token.
    let cfg: Value = serde_json::from_str(&server.endpoint.config_json).unwrap();
    let servers = cfg["mcpServers"].as_object().unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(cfg["mcpServers"]["nostavio"]["type"], "http");
    assert_eq!(
        cfg["mcpServers"]["nostavio"]["url"],
        server.endpoint.url.as_str()
    );
    assert!(server.endpoint.url.starts_with("http://127.0.0.1:"));
    let token = token_of(&server.endpoint.config_json);
    assert_eq!(token.len(), 64);

    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(server.endpoint.url.clone())
            .auth_header(token.clone()),
    );
    let client = ().serve(transport).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
    names.sort();
    let mut want: Vec<String> = TOOL_NAMES.iter().map(|s| s.to_string()).collect();
    want.push(PERMISSION_TOOL.to_string());
    want.sort();
    assert_eq!(names, want);
    for t in &tools {
        let d = t.description.as_deref().unwrap_or_default();
        assert!(
            d.contains("Returns"),
            "{} does not say what it returns",
            t.name
        );
        assert!(d.len() < 200, "{} description is long", t.name);
        assert!(t.output_schema.is_none());
    }

    let call = |name: &'static str, a: Value| {
        let client = &client;
        async move {
            client
                .call_tool(CallToolRequestParams::new(name).with_arguments(args(a)))
                .await
                .unwrap()
        }
    };

    let r = call(
        "answer_lookup",
        json!({"field_label": "Earliest start date?"}),
    )
    .await;
    assert_eq!(text_of(&r), "In two weeks");
    let r = call("answer_lookup", json!({"field_label": "Favourite colour?"})).await;
    assert_eq!(text_of(&r), "unknown: ask the user");
    // Nothing ever returns a whole profile: an oversized reply is refused.
    let r = call("answer_lookup", json!({"field_label": "Everything"})).await;
    assert_eq!(text_of(&r), "unknown: ask the user");
    let r = call("page_read", json!({})).await;
    assert!(text_of(&r).contains("First name"));
    let r = call(
        "ask_user",
        json!({"question": "Start date?", "kind": "question", "options": ["Monday", "Later"]}),
    )
    .await;
    assert_eq!(text_of(&r), "Monday");
    let r = call(
        "report",
        json!({"stage": "fill", "text": "3 fields filled"}),
    )
    .await;
    assert_eq!(text_of(&r), "ok");
    let r = call("field_set", json!({"ref": "f1", "value": "Jordan"})).await;
    assert_eq!(text_of(&r), "ok");
    let r = call("file_upload", json!({"ref": "f2", "which": "resume"})).await;
    assert_eq!(text_of(&r), "ok");
    let r = call("request_submit", json!({})).await;
    assert_eq!(text_of(&r), "ok");
    let r = call("click", json!({"ref": "f9"})).await;
    assert_eq!(r.is_error, Some(true));
    // The agent cannot raise approvals or budget needs itself.
    let r = call(
        "ask_user",
        json!({"question": "Submit?", "kind": "approveSubmit"}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    let r = call("file_upload", json!({"ref": "f2", "which": "passport"})).await;
    assert_eq!(r.is_error, Some(true));

    // Permission prompts: host tools allowed, everything else denied: Claude in Chrome's tools
    // too, without asking (they act in the user's own Chrome, where the submit gate does not
    // exist; a form run never lets one through).
    let decision = |r: &CallToolResult| -> Value { serde_json::from_str(&text_of(r)).unwrap() };
    let r = call(
        PERMISSION_TOOL,
        json!({"tool_name": "mcp__nostavio__page_read", "input": {}}),
    )
    .await;
    assert_eq!(decision(&r)["behavior"], "allow");
    assert!(r.structured_content.is_none());
    let r = call(
        PERMISSION_TOOL,
        json!({"tool_name": "Bash", "input": {"command": "whoami"}}),
    )
    .await;
    assert_eq!(decision(&r)["behavior"], "deny");
    for tool in [
        "mcp__claude-in-chrome__navigate",
        "mcp__claude-in-chrome__form_input",
        "mcp__claude-in-chrome__read_page",
        "mcp__claude-in-chrome__computer",
        "mcp__claude-in-chrome__tabs_context_mcp",
    ] {
        let r = call(
            PERMISSION_TOOL,
            json!({"tool_name": tool, "input": {"url": "x"}}),
        )
        .await;
        assert_eq!(decision(&r)["behavior"], "deny", "{tool}");
    }

    let calls = host.calls.lock().unwrap().clone();
    assert!(calls.iter().all(|(app, _)| app == "app-1"));
    assert!(calls.contains(&(
        "app-1".to_string(),
        ToolCall::Report {
            stage: Stage::Fill,
            text: "3 fields filled".into()
        }
    )));
    assert!(calls.contains(&(
        "app-1".to_string(),
        ToolCall::FileUpload {
            field_ref: "f2".into(),
            which: UploadWhich::Resume
        }
    )));
    // Nothing was asked of the user for them.
    assert!(!calls.iter().any(|(_, c)| matches!(
        c,
        ToolCall::AskUser {
            kind: NeedKind::Consent,
            ..
        }
    )));
    assert!(!calls.iter().any(|(_, c)| matches!(
        c,
        ToolCall::AskUser {
            kind: NeedKind::ApproveSubmit,
            ..
        }
    )));

    let _ = client.cancel().await;
    let addr = server.local_addr();
    drop(server);
    // Stopped: new connections are refused.
    let mut refused = false;
    for _ in 0..40 {
        if std::net::TcpStream::connect(addr).is_err() {
            refused = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(refused, "server still accepting after drop");
}

fn raw_post(addr: std::net::SocketAddr, auth: Option<&str>) -> String {
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    let auth = auth
        .map(|a| format!("Authorization: {a}\r\n"))
        .unwrap_or_default();
    write!(
        s,
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = String::new();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let _ = s.read_to_string(&mut out);
    out
}

#[tokio::test]
async fn requests_without_the_run_token_are_refused() {
    let server = McpServer::start(Arc::new(FakeHost::default()), "app-2".into())
        .await
        .unwrap();
    let addr = server.local_addr();
    let token = token_of(&server.endpoint.config_json);
    let (none, wrong, right) = tokio::task::spawn_blocking(move || {
        (
            raw_post(addr, None),
            raw_post(addr, Some("Bearer not-the-token")),
            raw_post(addr, Some(&format!("Bearer {token}"))),
        )
    })
    .await
    .unwrap();
    assert!(none.starts_with("HTTP/1.1 401"), "{none}");
    assert!(wrong.starts_with("HTTP/1.1 401"), "{wrong}");
    assert!(right.starts_with("HTTP/1.1 200"), "{right}");

    // A second server gets a different port and token.
    let other = McpServer::start(Arc::new(FakeHost::default()), "app-3".into())
        .await
        .unwrap();
    assert_ne!(other.endpoint.url, server.endpoint.url);
    assert_ne!(
        token_of(&other.endpoint.config_json),
        token_of(&server.endpoint.config_json)
    );
}
