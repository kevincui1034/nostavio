//! One chat turn's process, for every agent: spawned without a console window in the chat's
//! folder with [`super::child_env`] (as an argument array to the real program, never through a
//! shell when the prompt is on the command line), the prompt written to stdin when it goes
//! there, read line by line through the agent's [`LineParser`] into [`ChatEvent`]s until it
//! exits, stopped by killing the whole process tree (the automation runner's `kill_tree`).
//! Claude Code's turns have no deadline (a turn may wait on a permission card for as long as
//! the user takes); the other agents' turns have [`AGENT_LIMITS`].

use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};

use super::parse::{ChatEvent, ClaudeLines, LineParser};
use super::{AgentTurnSpec, ChatTurnSpec, child_env};
use crate::{AgentError, Result};

/// Longest stdout line accepted.
const MAX_LINE: usize = 8 * 1024 * 1024;
/// How much of stderr is kept.
const STDERR_TAIL: usize = 4096;
/// After the result, how long the process may take to exit by itself.
const EXIT_GRACE: Duration = Duration::from_secs(15);
/// The longest "last message" a failed turn carries.
pub const MAX_LAST_MESSAGE: usize = 600;

/// How the process ended.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TurnExit {
    /// [`ChatRun::stop`] (or a dropped run) killed it.
    pub stopped: bool,
    /// The exit code, when it exited by itself.
    pub code: Option<i32>,
    /// A `result` event arrived.
    pub got_result: bool,
    /// The CLI's own last words (the end of stderr, else its last line that was not
    /// stream-json), capped at [`MAX_LAST_MESSAGE`]. Shown on a failed turn; never logged.
    pub last_message: String,
    /// Lines that could not be read (skipped).
    pub skipped: u32,
    /// A [`TurnLimits`] limit was reached; the process tree was killed.
    pub timed_out: bool,
}

/// What a running turn sends: events, then exactly one `Exit`.
#[derive(Debug, Clone, PartialEq)]
pub enum TurnOutput {
    Event(ChatEvent),
    Exit(TurnExit),
}

/// A running turn.
pub struct ChatRun {
    pub output: mpsc::UnboundedReceiver<TurnOutput>,
    /// The CLI's process id.
    pub pid: Option<u32>,
    stop: Option<oneshot::Sender<()>>,
}

impl std::fmt::Debug for ChatRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatRun")
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

impl ChatRun {
    /// Kill the process tree; the run then sends `Exit { stopped: true }`. Dropping the run does
    /// the same.
    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

/// The last `max` characters of the last non-empty lines of `text`, trimmed.
fn tail_words(text: &str, max: usize) -> String {
    let t = text.trim();
    let n = t.chars().count();
    if n <= max {
        return t.to_string();
    }
    let s: String = t.chars().skip(n - max).collect();
    format!("…{}", s.trim_start())
}

/// Limits on a turn's process. Claude Code's turns have none (a turn may wait on a permission
/// card for as long as the user takes); the other agents' turns have both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TurnLimits {
    /// Stop the turn when no line arrived for this long.
    pub idle: Option<Duration>,
    /// Stop the turn after this long in all.
    pub total: Option<Duration>,
}

/// The limits of a turn on an agent without permission cards: silent for 30 minutes, or 4
/// hours in all.
pub const AGENT_LIMITS: TurnLimits = TurnLimits {
    idle: Some(Duration::from_secs(30 * 60)),
    total: Some(Duration::from_secs(4 * 3600)),
};

/// One turn's process, ready to start: the real program (never a shell script when the prompt
/// is on the command line), its argument array, folder, stdin text, environment and stream
/// reader.
pub struct Launch {
    pub program: std::path::PathBuf,
    pub args: Vec<String>,
    pub cwd: std::path::PathBuf,
    /// Written to stdin and closed; `None`: stdin is empty.
    pub stdin: Option<String>,
    /// The whole environment (already cleaned).
    pub env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    pub parser: Box<dyn LineParser>,
    pub limits: TurnLimits,
}

/// Start one Claude Code turn. Must be called inside a tokio runtime.
///
/// Its argument list is [`ChatTurnSpec::args`]; when the CLI found is a shell script (an npm
/// shim that could not be resolved to its program; on Unix a script whose first line names a
/// shell), the prompt goes on stdin instead, so the user's message never passes through
/// `cmd.exe` or a shell.
pub fn start_turn(spec: &ChatTurnSpec) -> Result<ChatRun> {
    let through_shell = crate::chat::launch::runs_through_shell(&spec.cli);
    let on_stdin = spec.prompt_on_stdin() || through_shell;
    let mut args = spec.args();
    if on_stdin && !spec.prompt_on_stdin() {
        // The prompt is the last argument when it is on the command line.
        args.pop();
    }
    start_launch(Launch {
        program: spec.cli.clone(),
        args,
        cwd: spec.cwd.clone(),
        stdin: on_stdin.then(|| spec.prompt.clone()),
        env: child_env(std::env::vars_os(), &spec.secrets),
        parser: Box::new(ClaudeLines),
        limits: TurnLimits::default(),
    })
}

/// Start one turn of an agent whose prompt goes on stdin ([`AgentTurnSpec`]). Refuses a
/// launcher that would go through a shell, a model id outside [`valid_model_id`] and a session
/// id outside [`valid_session_id`].
pub fn start_agent_turn(spec: &AgentTurnSpec) -> Result<ChatRun> {
    let adapter = crate::chat::agents::adapter(spec.kind);
    if !spec.launcher.is_safe() {
        return Err(AgentError::Spawn(format!(
            "{} cannot be started without a shell here; reinstall it, then refresh the agents",
            spec.kind.display_name()
        )));
    }
    let args = spec.args().ok_or_else(|| {
        AgentError::Spawn(
            "that model or session id cannot be passed to the agent; choose another model".into(),
        )
    })?;
    let mut env = child_env(std::env::vars_os(), &spec.secrets);
    for (k, v) in adapter.turn_env(&spec.cwd) {
        env.retain(|(name, _)| {
            !name
                .to_string_lossy()
                .eq_ignore_ascii_case(&k.to_string_lossy())
        });
        env.push((k, v));
    }
    start_launch(Launch {
        program: spec.launcher.program.clone(),
        args,
        cwd: spec.cwd.clone(),
        stdin: Some(spec.prompt.clone()),
        env,
        parser: adapter.parser_in(&spec.cwd.to_string_lossy(), spec.preset),
        limits: AGENT_LIMITS,
    })
}

/// Start a turn's process. Must be called inside a tokio runtime.
pub fn start_launch(launch: Launch) -> Result<ChatRun> {
    let Launch {
        program,
        args,
        cwd,
        stdin: stdin_text,
        env,
        mut parser,
        limits,
    } = launch;
    let rt = tokio::runtime::Handle::try_current()
        .map_err(|_| AgentError::Spawn("no tokio runtime".into()))?;
    if !cwd.is_dir() {
        return Err(AgentError::Spawn(
            "the chat's folder does not exist any more".into(),
        ));
    }
    let on_stdin = stdin_text.is_some();
    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .current_dir(&cwd)
        .env_clear()
        .envs(env)
        .stdin(if on_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(crate::cli::CREATE_NO_WINDOW);
    crate::proc_group::own_group(&mut cmd);

    let _guard = rt.enter();
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AgentError::NotFound,
        _ => AgentError::Spawn(e.to_string()),
    })?;
    let pid = child.id();
    let (Some(stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(AgentError::Spawn("missing stdio pipes".into()));
    };
    let stdin = child.stdin.take();
    let prompt = stdin_text.unwrap_or_default();
    let (tx, rx) = mpsc::unbounded();
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
    tracing::info!("chat turn started");

    rt.spawn(async move {
        // Plain text on stdin only when the prompt cannot go on the command line.
        let writer = tokio::spawn(async move {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(prompt.as_bytes()).await;
                let _ = stdin.flush().await;
                drop(stdin);
            }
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
        let mut grace: Option<Pin<Box<tokio::time::Sleep>>> = None;
        let mut exit = TurnExit::default();
        let mut last_plain = String::new();
        let mut killed = false;
        let far = Duration::from_secs(100 * 365 * 24 * 3600);
        let total = tokio::time::sleep(limits.total.unwrap_or(far));
        tokio::pin!(total);
        let idle = tokio::time::sleep(limits.idle.unwrap_or(far));
        tokio::pin!(idle);
        loop {
            let grace_fut = async {
                match grace.as_mut() {
                    Some(g) => g.as_mut().await,
                    None => futures::future::pending::<()>().await,
                }
            };
            tokio::select! {
                biased;
                _ = &mut stop_rx => {
                    exit.stopped = true;
                    break;
                }
                _ = grace_fut => break,
                _ = &mut total, if limits.total.is_some() => {
                    exit.timed_out = true;
                    break;
                }
                _ = &mut idle, if limits.idle.is_some() => {
                    exit.timed_out = true;
                    break;
                }
                line = lines.next() => match line {
                    None => break,
                    Some(Ok(l)) => {
                        if let Some(d) = limits.idle {
                            idle.as_mut().reset(tokio::time::Instant::now() + d);
                        }
                        match parser.parse(&l) {
                        Ok(events) => {
                            for ev in events {
                                if matches!(ev, ChatEvent::Result { .. }) && !exit.got_result {
                                    exit.got_result = true;
                                    grace = Some(Box::pin(tokio::time::sleep(EXIT_GRACE)));
                                }
                                let _ = tx.unbounded_send(TurnOutput::Event(ev));
                            }
                        }
                        Err(_) => {
                            exit.skipped += 1;
                            if !l.trim().is_empty() {
                                last_plain = l.trim().chars().take(MAX_LAST_MESSAGE * 2).collect();
                            }
                        }
                        }
                    }
                    Some(Err(LinesCodecError::MaxLineLengthExceeded)) => exit.skipped += 1,
                    Some(Err(LinesCodecError::Io(_))) => break,
                },
            }
        }
        if exit.stopped || exit.timed_out {
            crate::runner::kill_tree(&mut child).await;
            killed = true;
            // What the process wrote before it was killed is still in the pipe: keep it. (A
            // stop that won the race against lines already written would otherwise drop them.)
            // The tree is dead, so the pipe ends at once; the deadline covers a survivor.
            let drain = async {
                while let Some(line) = lines.next().await {
                    let Ok(l) = line else { continue };
                    match parser.parse(&l) {
                        Ok(events) => {
                            for ev in events {
                                let _ = tx.unbounded_send(TurnOutput::Event(ev));
                            }
                        }
                        Err(_) => exit.skipped += 1,
                    }
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(2), drain).await;
        } else {
            match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
                Ok(Ok(st)) => exit.code = st.code(),
                _ => {
                    crate::runner::kill_tree(&mut child).await;
                    killed = true;
                }
            }
        }
        writer.abort();
        let stderr_tail = match tokio::time::timeout(Duration::from_secs(2), stderr_task).await {
            Ok(Ok(s)) => s,
            _ => String::new(),
        };
        exit.last_message = if stderr_tail.trim().is_empty() {
            tail_words(&last_plain, MAX_LAST_MESSAGE)
        } else {
            tail_words(&stderr_tail, MAX_LAST_MESSAGE)
        };
        if exit.skipped > 0 {
            tracing::debug!(
                skipped = exit.skipped,
                "unreadable chat stream lines skipped"
            );
        }
        tracing::info!(
            code = ?exit.code,
            stopped = exit.stopped,
            killed,
            result = exit.got_result,
            "chat turn ended"
        );
        let _ = tx.unbounded_send(TurnOutput::Exit(exit));
    });

    Ok(ChatRun {
        output: rx,
        pid,
        stop: Some(stop_tx),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_words_are_the_end() {
        assert_eq!(tail_words("  fatal: broke \n", 100), "fatal: broke");
        let long = format!("{}END", "a".repeat(700));
        let t = tail_words(&long, 10);
        assert!(t.ends_with("END") && t.starts_with('…'));
        assert_eq!(t.chars().count(), 11);
    }
}
