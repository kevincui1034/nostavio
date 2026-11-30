//! Running one `claude -p` process: spawn without a console window, send the prompt on stdin as
//! one stream-json user message, parse stdout into events, keep only the tail of stderr, and kill
//! the whole process tree on cancel, timeout, or a dropped handle.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};

use crate::{AgentError, AgentEvent, ClaudeCli, Result, RunHandle, RunSpec, stream};

/// Longest stdout line accepted (a large structured result is ~100 KB).
const MAX_LINE: usize = 8 * 1024 * 1024;
/// How much of stderr is kept.
const STDERR_TAIL: usize = 4096;
/// After the result event, how long the process may take to exit by itself.
const EXIT_GRACE: Duration = Duration::from_secs(15);

/// Environment for every run. Neither variable touches authentication: they stop the user's
/// personal and auto memory (CLAUDE.md files) from entering a run (env-vars reference:
/// `CLAUDE_CODE_DISABLE_CLAUDE_MDS`, `CLAUDE_CODE_DISABLE_AUTO_MEMORY`).
pub const RUN_ENV: &[(&str, &str)] = &[
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
];

/// A file kept beside the run folder (never inside it, so the folder stays empty):
/// `runs/<id>` -> `runs/<id>.<name>`.
pub fn sidecar_path(cwd: &Path, name: &str) -> PathBuf {
    match (cwd.parent(), cwd.file_name()) {
        (Some(parent), Some(file)) => {
            let mut f = file.to_os_string();
            f.push(".");
            f.push(name);
            parent.join(f)
        }
        _ => cwd.join(name),
    }
}

/// The stdin line: one stream-json user message.
pub fn stdin_message(text: &str) -> String {
    let msg = serde_json::json!({
        "type": "user",
        "message": { "role": "user", "content": [ { "type": "text", "text": text } ] }
    });
    format!("{msg}\n")
}

/// What goes on stdin: the prompt without its task prefix when the prefix travels in
/// `--append-system-prompt-file`.
pub fn stdin_body(spec: &RunSpec) -> &str {
    let prefix = spec.task.prefix_of(&spec.prompt);
    match spec.prompt.strip_prefix(prefix) {
        Some(rest) if !prefix.is_empty() => rest,
        _ => &spec.prompt,
    }
}

struct Sidecars(Vec<PathBuf>);

impl Drop for Sidecars {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn write_sidecars(spec: &RunSpec) -> Result<Sidecars> {
    let mut written = Sidecars(Vec::new());
    if spec.task.uses_tools()
        && let Some(mcp) = &spec.mcp
    {
        let p = sidecar_path(&spec.cwd, crate::MCP_CONFIG_SIDECAR);
        std::fs::write(&p, mcp.config_json.as_bytes())?;
        written.0.push(p);
    }
    let prefix = spec.task.prefix_of(&spec.prompt);
    if !prefix.is_empty() && spec.prompt.starts_with(prefix) {
        let p = sidecar_path(&spec.cwd, crate::PREFIX_SIDECAR);
        std::fs::write(&p, prefix.as_bytes())?;
        written.0.push(p);
    }
    Ok(written)
}

/// Kill the process and everything it started. On Windows `taskkill /T` walks the tree (the
/// `.cmd` shim's `cmd.exe`, `claude.exe`, and anything under it); on Unix the child's own
/// process group and its descendants ([`crate::proc_group::kill_tree`]; the child was started
/// with [`crate::proc_group::own_group`]).
pub(crate) async fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(crate::cli::CREATE_NO_WINDOW);
        if let Ok(mut k) = c.spawn() {
            let _ = tokio::time::timeout(Duration::from_secs(10), k.wait()).await;
        }
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::task::spawn_blocking(move || crate::proc_group::kill_tree(pid)),
        )
        .await;
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
}

enum End {
    Eof,
    Cancelled,
    TimedOut,
    ReadFailed,
}

pub(crate) fn start(cli: &ClaudeCli, spec: RunSpec, timeout: Duration) -> Result<RunHandle> {
    let rt = tokio::runtime::Handle::try_current()
        .map_err(|_| AgentError::Spawn("no tokio runtime".into()))?;
    std::fs::create_dir_all(&spec.cwd)?;
    let sidecars = write_sidecars(&spec)?;
    let args = spec.args();

    let mut cmd = Command::new(&cli.path);
    cmd.args(&args)
        .current_dir(&spec.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in RUN_ENV {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    cmd.creation_flags(crate::cli::CREATE_NO_WINDOW);
    crate::proc_group::own_group(&mut cmd);

    let _guard = rt.enter();
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AgentError::NotFound,
        _ => AgentError::Spawn(e.to_string()),
    })?;
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(AgentError::Spawn("missing stdio pipes".into()));
    };

    let task = spec.task;
    let message = stdin_message(stdin_body(&spec));
    let (tx, rx) = mpsc::unbounded();
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    tracing::info!(task = task.name(), "claude run started");

    rt.spawn(async move {
        let _sidecars = sidecars;
        // The prompt goes on stdin, never on the command line. Closing stdin ends the input.
        let writer = tokio::spawn(async move {
            let _ = stdin.write_all(message.as_bytes()).await;
            let _ = stdin.flush().await;
            drop(stdin);
        });
        let stderr_task = tokio::spawn(async move {
            let mut tail: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stderr.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        tail.extend_from_slice(&buf[..n]);
                        if tail.len() > STDERR_TAIL {
                            let cut = tail.len() - STDERR_TAIL;
                            tail.drain(..cut);
                        }
                    }
                }
            }
            String::from_utf8_lossy(&tail).into_owned()
        });

        let mut lines = FramedRead::new(stdout, LinesCodec::new_with_max_length(MAX_LINE));
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        let mut grace: Option<Pin<Box<tokio::time::Sleep>>> = None;
        let mut got_final = false;
        let mut skipped = 0u32;

        let end = loop {
            let grace_fut = async {
                match grace.as_mut() {
                    Some(g) => g.as_mut().await,
                    None => futures::future::pending::<()>().await,
                }
            };
            tokio::select! {
                biased;
                _ = &mut cancel_rx => break End::Cancelled,
                _ = &mut deadline => break End::TimedOut,
                _ = grace_fut => break End::Eof,
                line = lines.next() => match line {
                    None => break End::Eof,
                    Some(Ok(l)) => match stream::parse_stream_events(&l) {
                        Ok(events) => {
                            for ev in events {
                                if matches!(ev, AgentEvent::Result { .. }) && !got_final {
                                    got_final = true;
                                    grace = Some(Box::pin(tokio::time::sleep(EXIT_GRACE)));
                                }
                                let _ = tx.unbounded_send(ev);
                            }
                        }
                        Err(_) => skipped += 1,
                    },
                    Some(Err(LinesCodecError::MaxLineLengthExceeded)) => skipped += 1,
                    Some(Err(LinesCodecError::Io(_))) => break End::ReadFailed,
                },
            }
        };

        let code = match end {
            End::Eof => match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
                Ok(Ok(st)) => st.code(),
                _ => {
                    kill_tree(&mut child).await;
                    None
                }
            },
            End::Cancelled | End::TimedOut | End::ReadFailed => {
                kill_tree(&mut child).await;
                None
            }
        };
        writer.abort();
        let stderr_tail = match tokio::time::timeout(Duration::from_secs(2), stderr_task).await {
            Ok(Ok(s)) => s,
            _ => String::new(),
        };
        if skipped > 0 {
            tracing::debug!(
                task = task.name(),
                skipped,
                "unreadable stream lines skipped"
            );
        }
        match end {
            End::Cancelled => {
                let _ = tx.unbounded_send(AgentEvent::Error {
                    message: AgentError::Cancelled.to_string(),
                });
            }
            End::TimedOut => {
                let _ = tx.unbounded_send(AgentEvent::Error {
                    message: format!("the run timed out after {}s", timeout.as_secs()),
                });
            }
            End::ReadFailed if !got_final => {
                let _ = tx.unbounded_send(AgentEvent::Error {
                    message: AgentError::Parse("stdout could not be read".into()).to_string(),
                });
            }
            End::Eof if !got_final => {
                // The tail goes to the event (the host decides what to show); it is never logged.
                let _ = tx.unbounded_send(AgentEvent::Error {
                    message: AgentError::Exit {
                        code,
                        stderr_tail: stderr_tail.trim().to_string(),
                    }
                    .to_string(),
                });
            }
            _ => {}
        }
        tracing::info!(task = task.name(), code = ?code, finished = got_final, "claude run ended");
    });

    Ok(RunHandle::new(rx, cancel_tx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecars_sit_beside_the_run_folder() {
        let cwd = Path::new("C:/data/runs/abc");
        assert_eq!(
            sidecar_path(cwd, "mcp.json"),
            Path::new("C:/data/runs/abc.mcp.json")
        );
    }

    #[test]
    fn stdin_line_is_one_user_message() {
        let line = stdin_message("hello \"there\"\nsecond line");
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1);
        let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["role"], "user");
        assert_eq!(
            v["message"]["content"][0]["text"],
            "hello \"there\"\nsecond line"
        );
    }
}
