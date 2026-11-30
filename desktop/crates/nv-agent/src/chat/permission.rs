//! The chat's `--permission-prompt-tool`: `decide` on a per-turn MCP server (`nostavio` in the
//! turn's `--mcp-config`, so `mcp__nostavio__decide`), loopback only, with a per-server bearer
//! secret, the same way as the automation runs' server ([`crate::mcp`]).
//!
//! Documented: the tool answers with one text block holding `{"behavior":"allow"}`,
//! `{"behavior":"allow","updatedInput":{…}}` or `{"behavior":"deny","message":"…"}`.
//! NOT documented: the input the tool receives. So [`find_request`] accepts any JSON object and
//! looks for the tool's name, its input and the tool-use id under the usual key names, at the
//! top level or one level down; when no tool name is found the request is denied with a plain
//! message and no card is raised. Whether `updatedInput` must echo the input is not documented
//! either: [`ECHO_UPDATED_INPUT`] (on by default, as the automation server does) switches it.

use std::net::SocketAddr;
use std::sync::Arc;

use futures::future::BoxFuture;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::PERMISSION_TOOL;
use crate::McpEndpoint;
use crate::mcp::{SERVER_NAME, Served, serve_loopback};

/// Allow answers echo the request's input as `updatedInput` (the automation server does the
/// same; whether the CLI needs it is for the real-CLI test to confirm).
pub const ECHO_UPDATED_INPUT: bool = true;

/// Key names tried for the tool's name, its input and the tool-use id, in order.
const NAME_KEYS: &[&str] = &["tool_name", "toolName", "tool", "name"];
const INPUT_KEYS: &[&str] = &[
    "input",
    "tool_input",
    "toolInput",
    "arguments",
    "args",
    "params",
    "parameters",
];
const ID_KEYS: &[&str] = &[
    "tool_use_id",
    "toolUseId",
    "toolUseID",
    "tool_call_id",
    "id",
];

/// What [`find_request`] found in a request.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundRequest {
    pub tool: String,
    /// The tool's input (`{}` when none was found).
    pub input: Value,
    pub tool_use_id: Option<String>,
}

fn found_in(obj: &Map<String, Value>) -> Option<FoundRequest> {
    let tool = NAME_KEYS.iter().find_map(|k| {
        obj.get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })?;
    let input = INPUT_KEYS
        .iter()
        .find_map(|k| obj.get(*k).filter(|v| !v.is_null()).cloned())
        .unwrap_or_else(|| json!({}));
    let tool_use_id = ID_KEYS.iter().find_map(|k| {
        obj.get(*k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });
    Some(FoundRequest {
        tool: tool.chars().take(200).collect(),
        input,
        tool_use_id,
    })
}

/// The tool name, input and tool-use id in a permission request of unknown shape: the top
/// level first, then each object one level down. `None` when no tool name is found.
pub fn find_request(raw: &Value) -> Option<FoundRequest> {
    let obj = raw.as_object()?;
    if let Some(f) = found_in(obj) {
        return Some(f);
    }
    obj.values().filter_map(Value::as_object).find_map(found_in)
}

/// One permission request the CLI raised.
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    pub tool: String,
    pub input: Value,
    pub tool_use_id: Option<String>,
    /// The request as received (for the real-CLI recording).
    pub raw: Value,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionAnswer {
    Allow,
    Deny { message: String },
}

/// Whoever answers (the chat service raises a card and waits for `chat.decide`).
pub trait PermissionAsk: Send + Sync {
    /// Wait for the answer. No timeout here: the asker decides (a stopped turn denies).
    fn ask(&self, request: PermissionRequest) -> BoxFuture<'static, PermissionAnswer>;

    /// A request in which no tool name could be found (it is denied without asking).
    fn unreadable(&self, _raw: &Value) {}
}

/// The tool's reply text for `answer` to a request whose input was `input`.
pub fn answer_json(answer: &PermissionAnswer, input: &Value, echo_updated_input: bool) -> String {
    match answer {
        PermissionAnswer::Allow if echo_updated_input && input.is_object() => {
            json!({"behavior": "allow", "updatedInput": input}).to_string()
        }
        PermissionAnswer::Allow => json!({"behavior": "allow"}).to_string(),
        PermissionAnswer::Deny { message } => {
            json!({"behavior": "deny", "message": message}).to_string()
        }
    }
}

/// The message a request without a readable tool name gets.
pub const UNREADABLE_MESSAGE: &str = "Nostavio could not tell which tool this permission request \
     is for, so it was denied. Try again, or ask the user to allow the tool in Settings.";

#[derive(Clone)]
struct Decide {
    asker: Arc<dyn PermissionAsk>,
    echo: bool,
}

fn tools() -> Vec<Tool> {
    let schema = json!({
        "type": "object",
        "properties": {
            "tool_name": {"type": "string"},
            "input": {"type": "object"},
            "tool_use_id": {"type": "string"}
        },
        "additionalProperties": true
    });
    let schema = match schema {
        Value::Object(m) => Arc::new(m),
        _ => Arc::new(Map::new()),
    };
    vec![Tool::new(
        PERMISSION_TOOL,
        "Used by Claude Code for permission prompts; not for the model. Returns a JSON decision.",
        schema,
    )]
}

impl ServerHandler for Decide {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(SERVER_NAME, env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Nostavio's permission prompt for this chat. The user answers each request.",
            )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        if request.name.as_ref() != PERMISSION_TOOL {
            return Ok(CallToolResult::error(vec![ContentBlock::text("unknown tool")]).into());
        }
        let raw = Value::Object(request.arguments.unwrap_or_default());
        let text = match find_request(&raw) {
            Some(found) => {
                let input = found.input.clone();
                let answer = self
                    .asker
                    .ask(PermissionRequest {
                        tool: found.tool,
                        input: found.input,
                        tool_use_id: found.tool_use_id,
                        raw,
                    })
                    .await;
                answer_json(&answer, &input, self.echo)
            }
            None => {
                self.asker.unreadable(&raw);
                answer_json(
                    &PermissionAnswer::Deny {
                        message: UNREADABLE_MESSAGE.into(),
                    },
                    &Value::Null,
                    self.echo,
                )
            }
        };
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}

/// The permission tool served for one turn. Dropping it stops the server.
pub struct PermissionServer {
    pub endpoint: McpEndpoint,
    stop: CancellationToken,
    addr: SocketAddr,
}

impl std::fmt::Debug for PermissionServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PermissionServer")
            .field("url", &self.endpoint.url)
            .finish_non_exhaustive()
    }
}

impl PermissionServer {
    /// Serve `decide` on loopback; `asker` answers each request.
    pub async fn start(
        asker: Arc<dyn PermissionAsk>,
        echo_updated_input: bool,
    ) -> crate::Result<PermissionServer> {
        let Served {
            endpoint,
            stop,
            addr,
        } = serve_loopback(Decide {
            asker,
            echo: echo_updated_input,
        })
        .await?;
        Ok(PermissionServer {
            endpoint,
            stop,
            addr,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop(&self) {
        self.stop.cancel();
    }
}

impl Drop for PermissionServer {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn finds_the_tool_in_shapes_seen_and_guessed() {
        let shapes = [
            json!({"tool_name": "Bash", "input": {"command": "make lint"}, "tool_use_id": "toolu_1"}),
            json!({"toolName": "Bash", "toolInput": {"command": "make lint"}, "toolUseId": "toolu_1"}),
            json!({"request": {"tool_name": "Bash", "input": {"command": "make lint"}, "tool_use_id": "toolu_1"}}),
            json!({"tool": {"name": "Bash", "arguments": {"command": "make lint"}, "id": "toolu_1"}}),
        ];
        for raw in &shapes {
            let f = find_request(raw).unwrap();
            assert_eq!(f.tool, "Bash", "{raw}");
            assert_eq!(f.input, json!({"command": "make lint"}), "{raw}");
            assert_eq!(f.tool_use_id.as_deref(), Some("toolu_1"), "{raw}");
        }
        let no_input = find_request(&json!({"tool_name": "WebSearch"})).unwrap();
        assert_eq!(no_input.input, json!({}));
        assert_eq!(no_input.tool_use_id, None);
        for raw in [
            json!({}),
            json!({"input": {"command": "x"}}),
            json!({"tool_name": ""}),
            json!({"tool_name": 7}),
            json!([1, 2]),
            json!({"a": {"b": {"tool_name": "Bash"}}}),
        ] {
            assert_eq!(find_request(&raw), None, "{raw}");
        }
    }

    #[test]
    fn answers_in_the_documented_form() {
        let input = json!({"command": "make lint"});
        let allow: Value =
            serde_json::from_str(&answer_json(&PermissionAnswer::Allow, &input, true)).unwrap();
        assert_eq!(allow, json!({"behavior": "allow", "updatedInput": input}));
        let bare: Value =
            serde_json::from_str(&answer_json(&PermissionAnswer::Allow, &input, false)).unwrap();
        assert_eq!(bare, json!({"behavior": "allow"}));
        let deny: Value = serde_json::from_str(&answer_json(
            &PermissionAnswer::Deny {
                message: "No.".into(),
            },
            &input,
            true,
        ))
        .unwrap();
        assert_eq!(deny, json!({"behavior": "deny", "message": "No."}));
    }
}
