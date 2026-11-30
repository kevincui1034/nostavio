//! Helpers for the chat tests: an offline host on a temp data folder whose chats run the
//! `fake-claude-chat-host` test double (never the real CLI), a chat folder of its own, calls,
//! waiting for a turn, reading the fake's records. Fictional content only.

#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)] // test helpers

use std::path::{Path, PathBuf};
use std::time::Duration;

use nv_core::{Chat, ChatItem, ChatItemBody, ChatState, TurnStatus};
use nv_host::ctx::Principal;
use nv_host::services::net::{TestOverrides, set_test_overrides};
use nv_host::{HostConfig, RunningHost, start};
use nv_proto::{ChatView, ProtoError};
use serde_json::{Value, json};

pub const WAIT: Duration = Duration::from_secs(30);

pub fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-claude-chat-host"))
}

pub struct ChatHost {
    pub host: RunningHost,
    pub data: tempfile::TempDir,
    pub folder: tempfile::TempDir,
}

impl ChatHost {
    pub fn record(&self) -> PathBuf {
        self.folder.path().join("record.jsonl")
    }

    pub fn records(&self) -> Vec<Value> {
        records(&self.record())
    }

    /// The chat folder as the host stores it.
    pub fn cwd(&self) -> String {
        let c = std::fs::canonicalize(self.folder.path()).unwrap();
        let s = c.to_string_lossy().into_owned();
        s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
    }

    pub fn data_dir(&self) -> String {
        std::path::absolute(self.data.path())
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    pub async fn call(
        &self,
        who: &Principal,
        method: &str,
        params: Value,
    ) -> Result<Value, ProtoError> {
        nv_host::rpc::dispatch(&self.host.ctx, who, method, params).await
    }

    pub async fn local(&self, method: &str, params: Value) -> Value {
        match self.call(&Principal::Local, method, params).await {
            Ok(v) => v,
            Err(e) => panic!("{method}: {e}"),
        }
    }

    pub async fn new_chat(&self) -> Chat {
        let v = self
            .local("chat.new", json!({ "cwd": self.cwd(), "model": "sonnet" }))
            .await;
        serde_json::from_value(v).unwrap()
    }

    /// A message that makes the fake play `scenario` and record to this host's file.
    pub fn prompt(&self, scenario: &str, extra: &str) -> String {
        format!(
            "Tell me about the tides. fake-scenario={scenario} fake-record={}; {extra}",
            self.record().to_string_lossy().replace('\\', "/")
        )
    }

    pub async fn send(&self, chat: &str, scenario: &str, extra: &str) -> Chat {
        let v = self
            .local(
                "chat.send",
                json!({ "id": chat, "text": self.prompt(scenario, extra) }),
            )
            .await;
        serde_json::from_value(v).unwrap()
    }

    pub async fn view(&self, chat: &str) -> ChatView {
        serde_json::from_value(self.local("chat.get", json!({ "id": chat })).await).unwrap()
    }

    /// Wait until the chat is idle after `turns` turns.
    pub async fn wait_idle(&self, chat: &str, turns: u32) -> ChatView {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let v = self.view(chat).await;
            if v.chat.state == ChatState::Idle
                && v.chat.turns == turns
                && v.items.iter().any(|i| i.turn == turns && is_footer(i))
            {
                return v;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the turn did not end: {v:#?}"
            );
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    /// Wait for a waiting permission card.
    pub async fn wait_card(&self, chat: &str) -> ChatItem {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let v = self.view(chat).await;
            if let Some(i) = v.items.iter().find(|i| i.is_waiting_permission()) {
                return i.clone();
            }
            assert!(tokio::time::Instant::now() < deadline, "no card: {v:#?}");
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }

    pub async fn shutdown(self) -> (tempfile::TempDir, tempfile::TempDir) {
        self.host.shutdown().await;
        (self.data, self.folder)
    }
}

pub fn is_footer(i: &ChatItem) -> bool {
    matches!(i.body, ChatItemBody::TurnEnd { .. })
}

/// The last turn's footer: status, message, tokens.
pub fn footer(v: &ChatView) -> (TurnStatus, Option<String>, u64) {
    v.items
        .iter()
        .rev()
        .find_map(|i| match &i.body {
            ChatItemBody::TurnEnd {
                status,
                message,
                tokens,
                ..
            } => Some((*status, message.clone(), *tokens)),
            _ => None,
        })
        .expect("a footer")
}

pub fn records(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// The invocation records (not the decision and grandchild lines).
pub fn runs(records: &[Value]) -> Vec<Value> {
    records
        .iter()
        .filter(|r| r.get("args").is_some())
        .cloned()
        .collect()
}

pub fn arg_after(run: &Value, flag: &str) -> Option<String> {
    let args = run["args"].as_array()?;
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1)?.as_str().map(str::to_string)
}

pub async fn host_on(data: tempfile::TempDir, folder: tempfile::TempDir) -> ChatHost {
    set_test_overrides(data.path(), TestOverrides::default());
    let host = start(HostConfig {
        data_dir: Some(data.path().to_path_buf()),
        port: 0,
        ..HostConfig::default()
    })
    .await
    .unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    host.ctx.services.chat.use_cli(fake());
    ChatHost { host, data, folder }
}

pub async fn chat_host() -> ChatHost {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join("src")).unwrap();
    std::fs::write(
        folder.path().join("src").join("tides.rs"),
        "fn harbour_offset() -> i32 { 42 }\n",
    )
    .unwrap();
    host_on(data, folder).await
}

#[cfg(windows)]
pub fn alive(pid: u64) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

/// Unix (the macOS port): `ps -o stat= -p <pid>` prints nothing once it is gone; a zombie
/// (`Z`) has ended too.
#[cfg(unix)]
pub fn alive(pid: u64) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

pub async fn wait_dead(pid: u64) -> bool {
    for _ in 0..100 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}
