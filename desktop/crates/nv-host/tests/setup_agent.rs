//! First run's `Install Claude Code` and `Sign in` (`services::setup`): who may call them, that a
//! test host runs neither for real, and (on real ConPTY terminals, with stand-ins for the
//! installer and for Claude Code) that the installer's output is the terminal's, the terminal
//! ends with it, one install runs at a time and the host looks for agents again afterwards.
//!
//! The real installer and the real Claude Code are never started here: a host under test
//! refuses both, and the stand-ins are `cmd.exe` printing a marker.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use nv_host::ctx::Principal;
use nv_host::rpc::{BRIDGE_ONLY_EXTRA, authorize, dispatch};
use nv_host::server::peer::{BridgeCheck, set_bridge_check};
use nv_host::services::net::TestOverrides;
use nv_proto::*;
use periphery_util::*;
use serde_json::json;

#[test]
fn only_the_window_on_the_host_pc_may_install_or_open_the_sign_in() {
    let device = Principal::Device("dev-1".into());
    for m in ["setup.install_claude", "setup.sign_in_claude"] {
        assert!(METHOD_NAMES.contains(&m), "{m}");
        let e = authorize(Some(&device), m, &json!({})).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{m}");
        assert_eq!(
            authorize(None, m, &json!({})).unwrap_err().code,
            ErrorCode::Unauthorized,
            "{m}"
        );
        assert!(
            authorize(Some(&Principal::Local), m, &json!({})).is_ok(),
            "{m}"
        );
    }
    // The install also takes the real window: a program that only read the local token is not
    // the user's click.
    assert!(BRIDGE_ONLY_EXTRA.contains(&"setup.install_claude"));
    let e = authorize(
        Some(&Principal::BareLocal),
        "setup.install_claude",
        &json!({}),
    )
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    // Neither call takes anything from the caller: params that try to name a command are
    // refused for a device like any other, and ignored for the window (the wire type is empty).
    let smuggled = json!({ "command": "calc.exe", "shell": "cmd", "args": ["/c", "calc.exe"] });
    assert_eq!(
        authorize(Some(&device), "setup.install_claude", &smuggled)
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        serde_json::to_value(parse_params::<methods::SetupInstallClaude>(smuggled).unwrap())
            .unwrap(),
        json!({})
    );
}

/// A paired device over its own listener: both calls are refused there, with a stand-in ready to
/// run (so a refusal is the router's, not the test host's), and nothing starts.
#[tokio::test]
async fn a_paired_device_is_refused_and_nothing_runs() {
    let (_dir, host) = host(loopback_overrides()).await;
    use_stand_ins(&host, "exit /b 0");
    let (local_client, mut local_events) = local(&host).await;
    let (device, _device_events, _id, _key) =
        pair_device(&host, &local_client, &mut local_events, "Phone").await;

    let before = local_client
        .call::<methods::TermList>(Empty {})
        .await
        .unwrap()
        .len();
    let err = device
        .call::<methods::SetupInstallClaude>(Empty {})
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Forbidden), "{err}");
    assert!(err.to_string().contains("only available on the host PC"));
    let err = device
        .call::<methods::SetupSignInClaude>(Empty {})
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Forbidden), "{err}");
    let after = local_client
        .call::<methods::TermList>(Empty {})
        .await
        .unwrap();
    assert_eq!(after.len(), before, "a refused call opens no terminal");
    assert!(host.ctx.services.terminals.shell_pids().is_empty());

    device.close();
    local_client.close();
    host.shutdown().await;
}

/// A local-token connection that is not the window (a script that read `host.json`) cannot
/// start the install either.
#[tokio::test]
async fn a_bare_local_token_connection_cannot_install() {
    let dir = tempfile::tempdir().unwrap();
    set_bridge_check(dir.path(), BridgeCheck::TrustNone);
    let host = host_on(dir.path(), loopback_overrides(), false).await;
    use_stand_ins(&host, "exit /b 0");
    let (c, _events) = local(&host).await;
    let err = c
        .call::<methods::SetupInstallClaude>(Empty {})
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Forbidden), "{err}");
    assert!(host.ctx.services.terminals.shell_pids().is_empty());
    c.close();
    host.shutdown().await;
}

/// A host under test (as the demo and the sandbox) has no installer and no Claude Code to sign
/// in to: both calls answer `unavailable`, the status offers no in-app install, and no
/// terminal opens.
#[tokio::test]
async fn a_test_host_never_runs_the_real_installer_or_claude() {
    let (_dir, host) = host(TestOverrides::default()).await;
    assert!(!host.outside.claude_setup);
    for m in ["setup.install_claude", "setup.sign_in_claude"] {
        let e = dispatch(&host.ctx, &Principal::Local, m, json!({}))
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable, "{m}: {e}");
    }
    let status = dispatch(&host.ctx, &Principal::Local, "sys.status", json!({}))
        .await
        .unwrap();
    assert!(status["claudeInstallCommand"].is_null(), "{status}");
    assert!(host.ctx.services.terminals.shell_pids().is_empty());
    host.shutdown().await;
}

/// Stand-ins for the installer (`cmd /c <script>`) and for Claude Code (a `.cmd` file that
/// prints a marker), in a host that would refuse both.
#[cfg(windows)]
fn use_stand_ins(host: &nv_host::RunningHost, installer_script: &str) -> std::path::PathBuf {
    use nv_host::services::setup::{Program, StandIn};
    let claude = host.ctx.data.root.join("stand-in claude.cmd");
    std::fs::write(&claude, "@echo NV-STAND-IN-%1SIGN-IN\r\n").unwrap();
    let cmd = std::env::var_os("ComSpec")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "cmd.exe".into());
    host.ctx.services.setup.use_stand_in(StandIn {
        installer: Some(Program {
            program: cmd,
            args: vec!["/d".into(), "/c".into(), installer_script.into()],
        }),
        claude: Some(claude.clone()),
    });
    claude
}

#[cfg(not(windows))]
fn use_stand_ins(host: &nv_host::RunningHost, installer_script: &str) -> std::path::PathBuf {
    use nv_host::services::setup::{Program, StandIn};
    let claude = host.ctx.data.root.join("stand-in-claude");
    host.ctx.services.setup.use_stand_in(StandIn {
        installer: Some(Program {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), installer_script.into()],
        }),
        claude: Some(claude.clone()),
    });
    claude
}

#[cfg(windows)]
mod on_a_real_terminal {
    use super::*;
    use futures::StreamExt;
    use std::time::Duration;

    /// The session's output and exit code, read until the host has looked for agents again
    /// (`agents.updated` after the session's `term.closed`).
    async fn until_looked_again(events: &mut EventStream, id: &str) -> (String, Option<i32>) {
        let mut out = Vec::new();
        let mut closed: Option<Option<i32>> = None;
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                match events.next().await {
                    Some(StreamItem::Event(env)) => match env.event {
                        Event::TermOutput {
                            session_id, data, ..
                        } if session_id == id => out.extend_from_slice(data.as_slice()),
                        Event::TermClosed {
                            session_id,
                            exit_code,
                        } if session_id == id => closed = Some(exit_code),
                        // The host looked for agents again, after the terminal ended.
                        Event::AgentsUpdated(_) if closed.is_some() => break,
                        _ => {}
                    },
                    Some(_) => {}
                    None => panic!("the event stream ended"),
                }
            }
        })
        .await
        .expect("the terminal did not end, or the host did not look for agents again");
        (String::from_utf8_lossy(&out).into_owned(), closed.flatten())
    }

    #[tokio::test]
    async fn the_installer_runs_in_a_terminal_and_the_host_looks_again() {
        let (_dir, host) = host(loopback_overrides()).await;
        // Prints a marker the command line itself never shows whole, waits long enough for a
        // second click, and ends with a code of its own.
        use_stand_ins(
            &host,
            "echo NV-STAND-IN-%OS:~0,0%INSTALLER & ping -n 3 127.0.0.1 >nul & exit /b 3",
        );
        let (c, mut events) = local(&host).await;
        let s = c
            .call::<methods::SetupInstallClaude>(Empty {})
            .await
            .unwrap();
        assert_eq!(s.title, "Install Claude Code");
        assert!(s.alive);
        let pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
        // One install at a time: a second click gets the same terminal, and nothing new starts.
        let again = c
            .call::<methods::SetupInstallClaude>(Empty {})
            .await
            .unwrap();
        assert_eq!(again.id, s.id);
        assert_eq!(host.ctx.services.terminals.shell_pids(), vec![pid]);
        // Listed like any terminal: the Terminals tab shows it.
        let listed = c.call::<methods::TermList>(Empty {}).await.unwrap();
        assert!(listed.iter().any(|t| t.id == s.id && t.alive));

        let (out, exit) = until_looked_again(&mut events, &s.id).await;
        assert!(out.contains("NV-STAND-IN-INSTALLER"), "{out:?}");
        assert_eq!(exit, Some(3), "the installer's own exit code");
        assert!(wait_gone(pid).await);
        // Ended, still listed with what it printed (the user reads it afterwards).
        let listed = c.call::<methods::TermList>(Empty {}).await.unwrap();
        let me = listed.iter().find(|t| t.id == s.id).expect("still listed");
        assert_eq!((me.alive, me.exit_code), (false, Some(3)));
        let att = c
            .call::<methods::TermAttach>(TermIdParams {
                session_id: s.id.clone(),
            })
            .await
            .unwrap();
        assert!(
            String::from_utf8_lossy(att.scrollback.as_slice()).contains("NV-STAND-IN-INSTALLER")
        );
        // Once it has ended, the next click starts a new one.
        let next = c
            .call::<methods::SetupInstallClaude>(Empty {})
            .await
            .unwrap();
        assert_ne!(next.id, s.id);
        let next_pid = host.ctx.services.terminals.pid_of(&next.id).unwrap();
        until_looked_again(&mut events, &next.id).await;
        assert!(wait_gone(next_pid).await);
        c.close();
        host.shutdown().await;
    }

    /// The installer's own shape, with a harmless line in place of the documented one: the
    /// same PowerShell, the same arguments around the line, a pipe inside it. The line reaches
    /// PowerShell as one command, and the terminal ends with the line's exit code.
    #[tokio::test]
    async fn a_piped_line_reaches_powershell_whole() {
        use nv_host::services::setup::{Program, StandIn, installer_shell, one_command_args};
        let (_dir, host) = host(loopback_overrides()).await;
        host.ctx.services.setup.use_stand_in(StandIn {
            installer: Some(Program {
                program: installer_shell().unwrap(),
                args: one_command_args("'NV-STAND-IN' | ForEach-Object { $_ + '-PIPED' }; exit 5"),
            }),
            claude: None,
        });
        let (c, mut events) = local(&host).await;
        let s = c
            .call::<methods::SetupInstallClaude>(Empty {})
            .await
            .unwrap();
        let pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
        let (out, exit) = until_looked_again(&mut events, &s.id).await;
        assert!(out.contains("NV-STAND-IN-PIPED"), "{out:?}");
        assert_eq!(exit, Some(5));
        assert!(wait_gone(pid).await);
        c.close();
        host.shutdown().await;
    }

    #[tokio::test]
    async fn sign_in_runs_the_found_claude_code_by_its_path_and_the_host_looks_again() {
        let (_dir, host) = host(loopback_overrides()).await;
        // A path with a space, as a user's profile folder may have.
        let claude = use_stand_ins(&host, "exit /b 0");
        assert!(claude.to_string_lossy().contains(' '));
        let (c, mut events) = local(&host).await;
        let s = c
            .call::<methods::SetupSignInClaude>(Empty {})
            .await
            .unwrap();
        assert_eq!(s.title, "Claude Code sign-in");
        let pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
        // The stand-in prints its marker and ends; the shell then exits, as after a real
        // sign-in the user leaves Claude Code.
        let (out, _exit) = until_looked_again(&mut events, &s.id).await;
        assert!(out.contains("NV-STAND-IN-SIGN-IN"), "{out:?}");
        assert!(wait_gone(pid).await);
        c.close();
        host.shutdown().await;
    }
}
