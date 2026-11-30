//! A turn's rendered items, built from its [`ChatEvent`]s by plain rules. Pure: the host gives
//! each item its id, sequence and time, stores it and sends it.
//!
//! - Assistant text grows by `text_delta`s; the `assistant` message's whole text block then
//!   confirms it (replacing what the deltas built, `done: true`). Without deltas the block
//!   becomes an item at once.
//! - A `tool_use` opens a card (`running`) with a one-line summary ([`tool_card`]); its
//!   `tool_result` closes it: `done`, `failed`, or `denied` (the user or the host said no), its
//!   duration, and its output capped at [`MAX_OUTPUT_CHARS`] (an edit shows a short
//!   before/after instead).
//! - [`TurnItems::finish`] closes what is still open and adds the footer.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use nv_core::{ChatItemBody, ToolStatus, ToolVerb, TurnStatus};
use serde_json::Value;

use super::parse::ChatEvent;

/// Longest tool output kept on a card.
pub const MAX_OUTPUT_CHARS: usize = 8_000;
/// Longest before/after kept for an edit.
pub const MAX_EDIT_CHARS: usize = 2_000;
/// Longest one-line summary.
pub(crate) const MAX_SUMMARY: usize = 80;
/// Longest JSON shown for a tool the rules do not know.
const MAX_DETAIL: usize = 600;

/// `s` cut to `max` characters, with a plain note of what was left out.
pub fn cap_text(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str(&format!("\n… ({} more characters)", n - max));
    out
}

/// The first non-empty line of `s`, cut to `max` characters (`…` when more follows).
pub(crate) fn one_line(s: &str, max: usize) -> String {
    let first = s
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let more = s.lines().filter(|l| !l.trim().is_empty()).count() > 1;
    let n = first.chars().count();
    if n > max {
        let mut out: String = first.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    } else if more {
        format!("{first} …")
    } else {
        first.to_string()
    }
}

fn s<'a>(input: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .unwrap_or("")
}

fn norm(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}

/// A path shown relative to the chat's folder when it is inside it.
pub(crate) fn shown_path(path: &str, cwd: &str) -> String {
    let p = norm(path);
    let c = norm(cwd);
    if !c.is_empty() && p.len() > c.len() + 1 && p[..c.len()].eq_ignore_ascii_case(&c) {
        let rest = &p[c.len()..];
        if let Some(rel) = rest.strip_prefix('/') {
            return rel.to_string();
        }
    }
    p
}

pub(crate) fn compact(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Object(m) if m.is_empty() => String::new(),
        other => cap_text(&other.to_string(), MAX_DETAIL),
    }
}

/// `mcp__server__tool` -> (`server`, `tool`).
fn mcp_parts(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    Some((server, tool))
}

/// The card's verb, one-line summary and exact input for a tool call: `READ src/app.ts`,
/// `RAN npm test`, `EDITED src/app.ts`, `SEARCHED "tide tables"`, `SEARCHED THE WEB "…"`,
/// `FETCHED example.com/page`; any other tool is named plainly (`server · tool` for an MCP
/// tool).
pub fn tool_card(name: &str, input: &Value, cwd: &str) -> (ToolVerb, String, String) {
    match name {
        "Bash" | "PowerShell" => {
            let cmd = s(input, &["command"]);
            (ToolVerb::Ran, one_line(cmd, MAX_SUMMARY), cmd.to_string())
        }
        "Read" | "NotebookRead" => {
            let path = s(input, &["file_path", "notebook_path", "path"]);
            (
                ToolVerb::Read,
                one_line(&shown_path(path, cwd), MAX_SUMMARY),
                path.to_string(),
            )
        }
        "Edit" | "MultiEdit" | "NotebookEdit" => {
            let path = s(input, &["file_path", "notebook_path", "path"]);
            (
                ToolVerb::Edited,
                one_line(&shown_path(path, cwd), MAX_SUMMARY),
                path.to_string(),
            )
        }
        "Write" => {
            let path = s(input, &["file_path", "path"]);
            (
                ToolVerb::Wrote,
                one_line(&shown_path(path, cwd), MAX_SUMMARY),
                path.to_string(),
            )
        }
        "Glob" | "Grep" | "LS" => {
            let pattern = s(input, &["pattern", "path"]);
            let place = s(input, &["path"]);
            let exact = if place.is_empty() || place == pattern {
                pattern.to_string()
            } else {
                format!("{pattern}  in {place}")
            };
            (
                ToolVerb::Searched,
                format!("\"{}\"", one_line(pattern, MAX_SUMMARY - 2)),
                exact,
            )
        }
        "WebSearch" => {
            let q = s(input, &["query"]);
            (
                ToolVerb::SearchedWeb,
                format!("\"{}\"", one_line(q, MAX_SUMMARY - 2)),
                q.to_string(),
            )
        }
        "WebFetch" => {
            let url = s(input, &["url"]);
            let shown = url
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            (
                ToolVerb::Fetched,
                one_line(shown, MAX_SUMMARY),
                url.to_string(),
            )
        }
        _ => {
            let summary = match mcp_parts(name) {
                Some((server, tool)) => format!("{server} · {tool}"),
                None => name.to_string(),
            };
            (
                ToolVerb::Other,
                one_line(&summary, MAX_SUMMARY),
                compact(input),
            )
        }
    }
}

/// What a permission card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionCard {
    /// What Claude wants to do, in plain words.
    pub summary: String,
    /// The exact command, path or input (mono).
    pub detail: String,
    /// What `Always allow` would add (shell commands only).
    pub prefix: Option<String>,
}

/// The card for a permission request: plain words, the exact command or path, and the prefix
/// `Always allow` would add (a `Bash` command only, the rule is [`super::command_prefix`]; the
/// allowed commands become `Bash(...)` rules, so other tools never offer it).
pub fn permission_card(tool: &str, input: &Value, cwd: &str, data_dir: &str) -> PermissionCard {
    let path = || shown_path(s(input, &["file_path", "notebook_path", "path"]), cwd);
    let (summary, detail, prefix) = match tool {
        "Bash" => {
            let cmd = s(input, &["command"]);
            let why = one_line(s(input, &["description"]), MAX_SUMMARY);
            (
                if why.is_empty() {
                    "Run a command".to_string()
                } else {
                    why
                },
                cmd.to_string(),
                super::command_prefix(cmd, data_dir),
            )
        }
        "PowerShell" => {
            let why = one_line(s(input, &["description"]), MAX_SUMMARY);
            (
                if why.is_empty() {
                    "Run a PowerShell command".to_string()
                } else {
                    why
                },
                s(input, &["command"]).to_string(),
                None,
            )
        }
        "Edit" | "MultiEdit" | "NotebookEdit" => (format!("Edit {}", path()), path(), None),
        "Write" => (format!("Write {}", path()), path(), None),
        "Read" | "NotebookRead" => (format!("Read {}", path()), path(), None),
        "Glob" | "Grep" | "LS" => (
            "Search the files".to_string(),
            s(input, &["pattern", "path"]).to_string(),
            None,
        ),
        "WebSearch" => (
            "Search the web".to_string(),
            s(input, &["query"]).to_string(),
            None,
        ),
        "WebFetch" => (
            "Open a web page".to_string(),
            s(input, &["url"]).to_string(),
            None,
        ),
        _ => {
            let summary = match mcp_parts(tool) {
                Some((server, t)) => format!("Use {t} from {server}"),
                None if tool.is_empty() => "Use a tool".to_string(),
                None => format!("Use {tool}"),
            };
            (summary, compact(input), None)
        }
    };
    PermissionCard {
        summary: one_line(&summary, MAX_SUMMARY),
        detail: cap_text(&detail, MAX_DETAIL * 4),
        prefix,
    }
}

/// The before/after of an edit, from its input.
fn edit_output(name: &str, input: &Value) -> Option<String> {
    let pair = |e: &Value| {
        let old = s(e, &["old_string"]);
        let new = s(e, &["new_string"]);
        let minus: Vec<String> = old.lines().map(|l| format!("- {l}")).collect();
        let plus: Vec<String> = new.lines().map(|l| format!("+ {l}")).collect();
        [minus, plus].concat().join("\n")
    };
    let text = match name {
        "Edit" => pair(input),
        "MultiEdit" => input
            .get("edits")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(pair).collect::<Vec<_>>().join("\n…\n"))
            .unwrap_or_default(),
        "Write" => s(input, &["content"])
            .lines()
            .map(|l| format!("+ {l}"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    (!text.is_empty()).then(|| cap_text(&text, MAX_EDIT_CHARS))
}

struct OpenTool {
    index: usize,
    started_ms: u64,
    name: String,
    input: Value,
}

/// The items of one turn, in order, and which changed since the last [`TurnItems::take_dirty`].
pub struct TurnItems {
    items: Vec<ChatItemBody>,
    dirty: BTreeSet<usize>,
    /// The assistant item text deltas grow now.
    open_text: Option<usize>,
    /// Items built from deltas, waiting for their `assistant` text block, oldest first.
    unconfirmed: VecDeque<usize>,
    tools: HashMap<String, OpenTool>,
    denied_ids: HashSet<String>,
    denied_calls: Vec<(String, Value)>,
    cwd: String,
    session: Option<String>,
    api_error: Option<String>,
    /// Whole text parts by the agent's own id ([`ChatEvent::TextPart`]).
    text_parts: HashMap<String, usize>,
    agent_name: String,
}

impl TurnItems {
    /// A new turn in the chat folder `cwd` (paths on cards are shown relative to it).
    pub fn new(cwd: &str) -> TurnItems {
        TurnItems {
            items: Vec::new(),
            dirty: BTreeSet::new(),
            open_text: None,
            unconfirmed: VecDeque::new(),
            tools: HashMap::new(),
            denied_ids: HashSet::new(),
            denied_calls: Vec::new(),
            cwd: cwd.to_string(),
            session: None,
            api_error: None,
            text_parts: HashMap::new(),
            agent_name: "Claude Code".to_string(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&ChatItemBody> {
        self.items.get(index)
    }

    /// Add an item (a permission card); returns its index.
    pub fn push(&mut self, body: ChatItemBody) -> usize {
        self.items.push(body);
        let i = self.items.len() - 1;
        self.dirty.insert(i);
        i
    }

    /// Replace an item (a card's decision).
    pub fn set(&mut self, index: usize, body: ChatItemBody) {
        if let Some(slot) = self.items.get_mut(index) {
            *slot = body;
            self.dirty.insert(index);
        }
    }

    /// Items changed since the last call, in order.
    pub fn take_dirty(&mut self) -> Vec<(usize, ChatItemBody)> {
        let dirty = std::mem::take(&mut self.dirty);
        dirty
            .into_iter()
            .filter_map(|i| self.items.get(i).map(|b| (i, b.clone())))
            .collect()
    }

    pub fn has_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// The session the CLI reported (`init` or `result`), once it has.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// An API failure the CLI reported on a message.
    pub fn api_error(&self) -> Option<&str> {
        self.api_error.as_deref()
    }

    /// The user or the host refused this call: its card closes as `denied`.
    pub fn mark_denied(&mut self, tool_use_id: Option<&str>, tool: &str, input: &Value) {
        if let Some(id) = tool_use_id.filter(|i| !i.is_empty()) {
            self.denied_ids.insert(id.to_string());
        }
        self.denied_calls.push((tool.to_string(), input.clone()));
    }

    fn was_denied(&self, id: &str, name: &str, input: &Value) -> bool {
        self.denied_ids.contains(id)
            || self
                .denied_calls
                .iter()
                .any(|(t, i)| t == name && i == input)
    }

    fn grow_text(&mut self, text: &str) {
        let i = match self.open_text {
            Some(i) => i,
            None => {
                let i = self.push(ChatItemBody::Assistant {
                    text: String::new(),
                    done: false,
                });
                self.open_text = Some(i);
                self.unconfirmed.push_back(i);
                i
            }
        };
        if let Some(ChatItemBody::Assistant { text: t, .. }) = self.items.get_mut(i) {
            t.push_str(text);
            self.dirty.insert(i);
        }
    }

    fn whole_text(&mut self, text: &str) {
        match self.unconfirmed.pop_front() {
            Some(i) => {
                if self.open_text == Some(i) {
                    self.open_text = None;
                }
                self.set(
                    i,
                    ChatItemBody::Assistant {
                        text: text.to_string(),
                        done: true,
                    },
                );
            }
            None => {
                self.push(ChatItemBody::Assistant {
                    text: text.to_string(),
                    done: true,
                });
            }
        }
    }

    /// Apply one event at `now_ms` (any monotonic clock, for tool durations).
    pub fn apply(&mut self, ev: &ChatEvent, now_ms: u64) {
        match ev {
            ChatEvent::Init { session_id, .. } => {
                if !session_id.is_empty() {
                    self.session = Some(session_id.clone());
                }
            }
            ChatEvent::MessageStart | ChatEvent::TextStart | ChatEvent::BlockStop => {
                self.open_text = None;
            }
            ChatEvent::TextDelta { text } => self.grow_text(text),
            ChatEvent::AssistantText { text } => self.whole_text(text),
            ChatEvent::ToolUse { id, name, input } => {
                self.open_text = None;
                let (verb, summary, exact) = tool_card(name, input, &self.cwd);
                let index = self.push(ChatItemBody::Tool {
                    tool: name.clone(),
                    verb,
                    status: ToolStatus::Running,
                    summary,
                    input: exact,
                    output: String::new(),
                    ms: None,
                });
                self.tools.insert(
                    id.clone(),
                    OpenTool {
                        index,
                        started_ms: now_ms,
                        name: name.clone(),
                        input: input.clone(),
                    },
                );
            }
            ChatEvent::ToolResult {
                id,
                is_error,
                content,
            } => {
                let Some(open) = self.tools.remove(id) else {
                    return;
                };
                let denied = *is_error && self.was_denied(id, &open.name, &open.input);
                let status = if denied {
                    ToolStatus::Denied
                } else if *is_error {
                    ToolStatus::Failed
                } else {
                    ToolStatus::Done
                };
                let output = match (status, edit_output(&open.name, &open.input)) {
                    (ToolStatus::Done, Some(diff)) => diff,
                    _ => cap_text(content, MAX_OUTPUT_CHARS),
                };
                if let Some(ChatItemBody::Tool {
                    status: st,
                    output: out,
                    ms,
                    ..
                }) = self.items.get_mut(open.index)
                {
                    *st = status;
                    *out = output;
                    *ms = Some(now_ms.saturating_sub(open.started_ms));
                    self.dirty.insert(open.index);
                }
            }
            ChatEvent::Result {
                session_id,
                is_error,
                text,
                ..
            } => {
                if !session_id.is_empty() {
                    self.session = Some(session_id.clone());
                }
                if *is_error && self.api_error.is_none() && !text.is_empty() {
                    self.api_error = Some(text.clone());
                }
            }
            ChatEvent::ApiError { message } => {
                self.api_error = Some(message.clone());
            }
            ChatEvent::ToolStart {
                id,
                tool,
                verb,
                summary,
                input,
            } => {
                self.open_text = None;
                if self.tools.contains_key(id) {
                    // Started twice (an update before the start was seen): keep the card.
                    return;
                }
                let index = self.push(ChatItemBody::Tool {
                    tool: tool.clone(),
                    verb: *verb,
                    status: ToolStatus::Running,
                    summary: one_line(summary, MAX_SUMMARY),
                    input: cap_text(input, MAX_OUTPUT_CHARS),
                    output: String::new(),
                    ms: None,
                });
                self.tools.insert(
                    id.clone(),
                    OpenTool {
                        index,
                        started_ms: now_ms,
                        name: tool.clone(),
                        input: Value::Null,
                    },
                );
            }
            ChatEvent::ToolProgress {
                id,
                summary,
                output,
            } => {
                let Some(open) = self.tools.get(id) else {
                    return;
                };
                let index = open.index;
                if let Some(ChatItemBody::Tool {
                    summary: s,
                    output: out,
                    ..
                }) = self.items.get_mut(index)
                {
                    if let Some(new) = summary {
                        *s = one_line(new, MAX_SUMMARY);
                    }
                    *out = cap_text(output, MAX_OUTPUT_CHARS);
                    self.dirty.insert(index);
                }
            }
            ChatEvent::ToolEnd {
                id,
                status,
                output,
                ms,
            } => {
                let Some(open) = self.tools.remove(id) else {
                    return;
                };
                if let Some(ChatItemBody::Tool {
                    status: st,
                    output: out,
                    ms: m,
                    ..
                }) = self.items.get_mut(open.index)
                {
                    *st = *status;
                    *out = cap_text(output, MAX_OUTPUT_CHARS);
                    *m = Some(ms.unwrap_or_else(|| now_ms.saturating_sub(open.started_ms)));
                    self.dirty.insert(open.index);
                }
            }
            ChatEvent::TextPart { id, text } => {
                self.open_text = None;
                match self.text_parts.get(id).copied() {
                    Some(i) => {
                        if let Some(ChatItemBody::Assistant { text: t, .. }) = self.items.get_mut(i)
                        {
                            t.push_str(text);
                            self.dirty.insert(i);
                        }
                    }
                    None => {
                        let i = self.push(ChatItemBody::Assistant {
                            text: text.clone(),
                            done: true,
                        });
                        self.text_parts.insert(id.clone(), i);
                    }
                }
            }
            ChatEvent::Usage { .. } => {}
        }
    }

    /// The agent's name in what the items say (`Codex CLI ended before this finished.`);
    /// Claude Code unless set.
    pub fn set_agent_name(&mut self, name: &str) {
        self.agent_name = name.to_string();
    }

    /// Close the turn: open text is done, a tool still running ends `failed` (it was cut off),
    /// and the footer is added. Returns the footer's index.
    pub fn finish(
        &mut self,
        status: TurnStatus,
        ms: u64,
        tokens: u64,
        message: Option<String>,
        now_ms: u64,
    ) -> usize {
        self.finish_with_cached(status, ms, tokens, None, message, now_ms)
    }

    /// [`TurnItems::finish`], with the cached input of `tokens` shown apart on the footer
    /// (`cached` is part of `tokens`, never added to it).
    pub fn finish_with_cached(
        &mut self,
        status: TurnStatus,
        ms: u64,
        tokens: u64,
        cached: Option<u64>,
        message: Option<String>,
        now_ms: u64,
    ) -> usize {
        self.open_text = None;
        for i in 0..self.items.len() {
            if let Some(ChatItemBody::Assistant { done, .. }) = self.items.get_mut(i)
                && !*done
            {
                *done = true;
                self.dirty.insert(i);
            }
        }
        let open: Vec<OpenTool> = self.tools.drain().map(|(_, t)| t).collect();
        for t in open {
            if let Some(ChatItemBody::Tool {
                status: st,
                ms: m,
                output,
                ..
            }) = self.items.get_mut(t.index)
            {
                *st = ToolStatus::Failed;
                *m = Some(now_ms.saturating_sub(t.started_ms));
                if output.is_empty() {
                    *output = match status {
                        TurnStatus::Stopped => "Stopped before it finished.".into(),
                        _ => format!("{} ended before this finished.", self.agent_name),
                    };
                }
                self.dirty.insert(t.index);
            }
        }
        self.push(ChatItemBody::TurnEnd {
            status,
            ms,
            tokens,
            message,
            cached: cached.filter(|c| *c > 0),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use serde_json::json;

    const CWD: &str = "C:\\Users\\demo\\code\\tidewatch";

    #[test]
    fn card_lines() {
        let read = tool_card(
            "Read",
            &json!({"file_path": "C:\\Users\\demo\\code\\tidewatch\\src\\tides.rs"}),
            CWD,
        );
        assert_eq!(read.0, ToolVerb::Read);
        assert_eq!(read.1, "src/tides.rs");
        let ran = tool_card(
            "Bash",
            &json!({"command": "cargo test --quiet\necho done"}),
            CWD,
        );
        assert_eq!(
            (ran.0, ran.1.as_str()),
            (ToolVerb::Ran, "cargo test --quiet …")
        );
        assert_eq!(ran.2, "cargo test --quiet\necho done");
        let web = tool_card("WebSearch", &json!({"query": "harbour tide tables"}), CWD);
        assert_eq!(
            (web.0, web.1.as_str()),
            (ToolVerb::SearchedWeb, "\"harbour tide tables\"")
        );
        let edit = tool_card("Edit", &json!({"file_path": "D:/other/x.rs"}), CWD);
        assert_eq!(
            (edit.0, edit.1.as_str()),
            (ToolVerb::Edited, "D:/other/x.rs")
        );
        let mcp = tool_card("mcp__tides__lookup", &json!({"station": "Harbour"}), CWD);
        assert_eq!(
            (mcp.0, mcp.1.as_str(), mcp.2.as_str()),
            (
                ToolVerb::Other,
                "tides · lookup",
                r#"{"station":"Harbour"}"#
            )
        );
        let odd = tool_card("SomethingNew", &Value::Null, CWD);
        assert_eq!((odd.0, odd.1.as_str()), (ToolVerb::Other, "SomethingNew"));
    }

    #[test]
    fn deltas_grow_then_the_block_confirms() {
        let mut t = TurnItems::new(CWD);
        t.apply(&ChatEvent::MessageStart, 0);
        t.apply(&ChatEvent::TextStart, 0);
        t.apply(
            &ChatEvent::TextDelta {
                text: "Tides ".into(),
            },
            1,
        );
        t.apply(
            &ChatEvent::TextDelta {
                text: "are cached.".into(),
            },
            2,
        );
        let d = t.take_dirty();
        assert_eq!(
            d,
            [(
                0,
                ChatItemBody::Assistant {
                    text: "Tides are cached.".into(),
                    done: false
                }
            )]
        );
        t.apply(&ChatEvent::BlockStop, 3);
        t.apply(
            &ChatEvent::AssistantText {
                text: "Tides are cached.".into(),
            },
            3,
        );
        assert_eq!(t.len(), 1);
        assert_eq!(
            t.get(0),
            Some(&ChatItemBody::Assistant {
                text: "Tides are cached.".into(),
                done: true
            })
        );
        // A block that had no deltas becomes an item of its own.
        t.apply(
            &ChatEvent::AssistantText {
                text: "Second.".into(),
            },
            4,
        );
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn a_tool_opens_and_closes_its_card() {
        let mut t = TurnItems::new(CWD);
        let input = json!({"command": "make lint"});
        t.apply(
            &ChatEvent::ToolUse {
                id: "toolu_1".into(),
                name: "Bash".into(),
                input: input.clone(),
            },
            100,
        );
        t.apply(
            &ChatEvent::ToolResult {
                id: "toolu_1".into(),
                is_error: false,
                content: "x".repeat(MAX_OUTPUT_CHARS + 10),
            },
            1_300,
        );
        match t.get(0).unwrap() {
            ChatItemBody::Tool {
                status, ms, output, ..
            } => {
                assert_eq!(*status, ToolStatus::Done);
                assert_eq!(*ms, Some(1_200));
                assert!(output.ends_with("(10 more characters)"));
            }
            other => panic!("{other:?}"),
        }
        // Denied: the card says so.
        t.mark_denied(None, "Bash", &json!({"command": "rm -rf build"}));
        t.apply(
            &ChatEvent::ToolUse {
                id: "toolu_2".into(),
                name: "Bash".into(),
                input: json!({"command": "rm -rf build"}),
            },
            0,
        );
        t.apply(
            &ChatEvent::ToolResult {
                id: "toolu_2".into(),
                is_error: true,
                content: "The user said no.".into(),
            },
            5,
        );
        assert!(matches!(
            t.get(1),
            Some(ChatItemBody::Tool {
                status: ToolStatus::Denied,
                ..
            })
        ));
        // A tool cut off by a stop is closed as failed, and the footer follows.
        t.apply(
            &ChatEvent::ToolUse {
                id: "toolu_3".into(),
                name: "Read".into(),
                input: json!({}),
            },
            10,
        );
        let footer = t.finish(TurnStatus::Stopped, 900, 0, None, 50);
        assert!(matches!(
            t.get(2),
            Some(ChatItemBody::Tool {
                status: ToolStatus::Failed,
                ..
            })
        ));
        assert!(matches!(
            t.get(footer),
            Some(ChatItemBody::TurnEnd {
                status: TurnStatus::Stopped,
                ..
            })
        ));
    }

    /// The footer carries every token once and the cached input apart (round 5 correction):
    /// `cached` is part of `tokens`, absent when there was none.
    #[test]
    fn the_footer_shows_cached_input_apart() {
        let mut t = TurnItems::new(CWD);
        let f = t.finish_with_cached(TurnStatus::Done, 900, 62_152, Some(48_128), None, 900);
        assert_eq!(
            t.get(f),
            Some(&ChatItemBody::TurnEnd {
                status: TurnStatus::Done,
                ms: 900,
                tokens: 62_152,
                message: None,
                cached: Some(48_128),
            })
        );
        let mut t = TurnItems::new(CWD);
        let f = t.finish_with_cached(TurnStatus::Done, 5, 40, Some(0), None, 5);
        assert!(matches!(
            t.get(f),
            Some(ChatItemBody::TurnEnd { cached: None, .. })
        ));
        let v = serde_json::to_value(t.get(f).unwrap()).unwrap();
        assert!(v.get("cached").is_none(), "absent on the wire: {v}");
    }

    #[test]
    fn an_edit_shows_before_and_after() {
        let mut t = TurnItems::new(CWD);
        t.apply(
            &ChatEvent::ToolUse {
                id: "e".into(),
                name: "Edit".into(),
                input: json!({"file_path": "C:/Users/demo/code/tidewatch/src/a.rs", "old_string": "let a = 1;", "new_string": "let a = 2;"}),
            },
            0,
        );
        t.apply(
            &ChatEvent::ToolResult {
                id: "e".into(),
                is_error: false,
                content: "The file was updated.".into(),
            },
            1,
        );
        match t.get(0).unwrap() {
            ChatItemBody::Tool {
                summary, output, ..
            } => {
                assert_eq!(summary, "src/a.rs");
                assert_eq!(output, "- let a = 1;\n+ let a = 2;");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn permission_cards_in_plain_words() {
        let data = "C:\\Users\\demo\\AppData\\Local\\Nostavio";
        let bash = permission_card(
            "Bash",
            &json!({"command": "make lint", "description": "Check the style"}),
            CWD,
            data,
        );
        assert_eq!(bash.summary, "Check the style");
        assert_eq!(bash.detail, "make lint");
        assert_eq!(bash.prefix.as_deref(), Some("make lint"));
        let ps = permission_card("PowerShell", &json!({"command": "Get-Date"}), CWD, data);
        assert_eq!(ps.prefix, None, "only Bash rules exist");
        let edit = permission_card(
            "Edit",
            &json!({"file_path": "C:\\Users\\demo\\code\\tidewatch\\README.md"}),
            CWD,
            data,
        );
        assert_eq!(edit.summary, "Edit README.md");
        let mcp = permission_card("mcp__tides__lookup", &json!({"a": 1}), CWD, data);
        assert_eq!(mcp.summary, "Use lookup from tides");
        assert_eq!(mcp.detail, r#"{"a":1}"#);
    }
}
