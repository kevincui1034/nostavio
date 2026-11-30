//! Terminals on real ConPTY shells: output, attach without gaps or duplicates, resize, close
//! killing the process tree, sessions outliving clients and the host. Every shell started here
//! is checked to be gone at the end.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

mod periphery_util;

use std::time::Duration;
// Only the PowerShell tests (Windows) use these.
#[cfg(windows)]
use std::time::Instant;

use futures::StreamExt;
use nv_proto::*;
use periphery_util::*;
#[cfg(windows)]
use serde_json::json;

fn open_params() -> TermOpenParams {
    TermOpenParams {
        cols: 100,
        rows: 30,
        shell: None,
        cwd: None,
        title: None,
    }
}

async fn type_line(c: &Client, id: &str, line: &str) {
    c.call::<methods::TermInput>(TermInputParams {
        session_id: id.into(),
        data: Bytes(format!("{line}\r").into_bytes()),
    })
    .await
    .unwrap();
}

/// Collect a session's output from a client's stream until `needle` appears.
async fn read_until(events: &mut EventStream, id: &str, buf: &mut Vec<u8>, needle: &str) {
    tokio::time::timeout(Duration::from_secs(40), async {
        while !String::from_utf8_lossy(buf).contains(needle) {
            match events.next().await {
                Some(StreamItem::Event(EventEnvelope {
                    event:
                        Event::TermOutput {
                            session_id, data, ..
                        },
                    ..
                })) if session_id == id => buf.extend_from_slice(data.as_slice()),
                Some(_) => {}
                None => panic!("stream ended"),
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {needle:?} in the output"));
}

/// Drain whatever output arrives within `quiet` of silence.
async fn drain(events: &mut EventStream, id: &str, buf: &mut Vec<u8>, quiet: Duration) {
    while let Ok(Some(item)) = tokio::time::timeout(quiet, events.next()).await {
        if let StreamItem::Event(EventEnvelope {
            event: Event::TermOutput {
                session_id, data, ..
            },
            ..
        }) = item
            && session_id == id
        {
            buf.extend_from_slice(data.as_slice());
        }
    }
}

fn number_after(text: &str, tag: &str) -> Option<u32> {
    let i = text.find(tag)? + tag.len();
    let digits: String = text[i..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

// PowerShell lines: Windows only (the Unix variant is below).
#[cfg(windows)]
#[tokio::test]
async fn output_resize_and_close_kills_the_tree() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (c, mut ev) = local(&host).await;
    let s = c.call::<methods::TermOpen>(open_params()).await.unwrap();
    assert!(s.alive);
    let shell_pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
    let mut out = Vec::new();
    // The echo of the command never contains the joined marker.
    type_line(&c, &s.id, "Write-Output ('NV' + 'MARK1')").await;
    read_until(&mut ev, &s.id, &mut out, "NVMARK1").await;

    c.call::<methods::TermResize>(TermResizeParams {
        session_id: s.id.clone(),
        cols: 120,
        rows: 40,
    })
    .await
    .unwrap();
    let listed = c.call::<methods::TermList>(Empty {}).await.unwrap();
    let me = listed.iter().find(|t| t.id == s.id).unwrap();
    assert_eq!((me.cols, me.rows, me.alive), (120, 40, true));
    type_line(
        &c,
        &s.id,
        "Write-Output ('W' + '=' + $Host.UI.RawUI.WindowSize.Width)",
    )
    .await;
    read_until(&mut ev, &s.id, &mut out, "W=120").await;

    // A grandchild process: closing the session must kill it too.
    type_line(
        &c,
        &s.id,
        "$p = Start-Process -PassThru -NoNewWindow ping -ArgumentList '-n','300','127.0.0.1'; Write-Output ('CH' + 'ILD=' + $p.Id)",
    )
    .await;
    read_until(&mut ev, &s.id, &mut out, "CHILD=").await;
    // Wait for the digits to arrive.
    let child_pid = tokio::time::timeout(WAIT, async {
        loop {
            let text = String::from_utf8_lossy(&out).to_string();
            if let Some(i) = text.find("CHILD=") {
                let rest = &text[i + 6..];
                if rest.chars().take_while(|c| c.is_ascii_digit()).count() > 0
                    && rest.chars().any(|c| !c.is_ascii_digit())
                {
                    return number_after(&text, "CHILD=").unwrap();
                }
            }
            drain(&mut ev, &s.id, &mut out, Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    assert!(process_alive(shell_pid));
    assert!(process_alive(child_pid), "ping should be running");

    c.call::<methods::TermClose>(TermIdParams {
        session_id: s.id.clone(),
    })
    .await
    .unwrap();
    assert!(wait_gone(shell_pid).await, "the shell survived term.close");
    assert!(
        wait_gone(child_pid).await,
        "the shell's child survived term.close"
    );
    let listed = c.call::<methods::TermList>(Empty {}).await.unwrap();
    assert!(
        listed.iter().all(|t| t.id != s.id),
        "closed sessions are forgotten"
    );
    // Errors for a session that is gone.
    let err = c
        .call::<methods::TermInput>(TermInputParams {
            session_id: s.id.clone(),
            data: Bytes(b"x".to_vec()),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));
    let err = c
        .call::<methods::TermOpen>(TermOpenParams {
            shell: Some("C:\\Windows\\notepad.exe".into()),
            ..open_params()
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::BadRequest));
    c.close();
    host.shutdown().await;
}

/// Reconstruct a session's bytes from a raw socket in socket order: drop its output before
/// the attach response, take the scrollback, then append.
// PowerShell lines: Windows only (the Unix variant is below).
#[cfg(windows)]
#[tokio::test]
async fn attach_mid_stream_has_no_gap_and_no_duplicate() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (c, mut ev) = local(&host).await;
    let s = c.call::<methods::TermOpen>(open_params()).await.unwrap();
    let shell_pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
    let mut full = Vec::new();
    type_line(&c, &s.id, "Write-Output ('RE' + 'ADY')").await;
    read_until(&mut ev, &s.id, &mut full, "READY").await;
    type_line(
        &c,
        &s.id,
        "1..300 | ForEach-Object { 'line ' + $_ + ' ' + ('x' * 40); Start-Sleep -Milliseconds 4 }; Write-Output ('NV' + 'DONE')",
    )
    .await;
    // Mid-stream: wait for some of the loop's output.
    read_until(&mut ev, &s.id, &mut full, "line 40 ").await;

    let mut ws = raw_local(&host).await;
    raw_send(
        &mut ws,
        10,
        "term.attach",
        json!({ "sessionId": s.id.clone() }),
    )
    .await;
    let mut rebuilt: Option<Vec<u8>> = None;
    let mut dropped_before = 0usize;
    // The offsets say the same thing as the socket order: the attach result ends where the
    // next chunk starts, and the chunks are contiguous.
    let mut next_offset: u64 = 0;
    let started = Instant::now();
    loop {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "attach stream timed out"
        );
        let Some(frame) = raw_next(&mut ws).await else {
            panic!("socket closed")
        };
        match frame {
            Frame::Res {
                id: 10, ok, result, ..
            } => {
                assert!(ok);
                let r: TermAttachResult = serde_json::from_value(result.unwrap()).unwrap();
                assert!(r.session.alive);
                let text = String::from_utf8_lossy(&r.scrollback.0).to_string();
                assert!(text.contains("line 40 "), "the scrollback has the start");
                assert!(
                    !text.contains("NVDONE"),
                    "attached mid-stream, before the end"
                );
                // The whole output so far fits the in-memory buffer: it starts at 0.
                assert_eq!(r.offset, r.scrollback.0.len() as u64);
                next_offset = r.offset;
                rebuilt = Some(r.scrollback.0);
            }
            Frame::Evt {
                event:
                    Event::TermOutput {
                        session_id,
                        data,
                        offset,
                    },
                ..
            } if session_id == s.id => match rebuilt.as_mut() {
                None => dropped_before += 1,
                Some(b) => {
                    assert_eq!(offset, next_offset, "a gap or an overlap after attach");
                    next_offset += data.0.len() as u64;
                    b.extend_from_slice(data.as_slice());
                    if String::from_utf8_lossy(b).contains("NVDONE") {
                        break;
                    }
                }
            },
            _ => {}
        }
    }
    // `dropped_before` may be zero or more: the scrollback covers them either way.
    let _ = dropped_before;
    read_until(&mut ev, &s.id, &mut full, "NVDONE").await;
    // Let both settle (the prompt redraw), then compare byte for byte.
    let mut rebuilt = rebuilt.unwrap();
    let mut extra = Vec::new();
    drain(&mut ev, &s.id, &mut extra, Duration::from_millis(800)).await;
    full.extend_from_slice(&extra);
    while let Ok(Some(frame)) =
        tokio::time::timeout(Duration::from_millis(800), raw_next(&mut ws)).await
    {
        if let Frame::Evt {
            event:
                Event::TermOutput {
                    session_id,
                    data,
                    offset,
                },
            ..
        } = frame
            && session_id == s.id
        {
            assert_eq!(offset, next_offset, "a gap or an overlap after attach");
            next_offset += data.0.len() as u64;
            rebuilt.extend_from_slice(data.as_slice());
        }
    }
    assert_eq!(
        next_offset,
        full.len() as u64,
        "the offsets count every byte"
    );
    assert_eq!(
        rebuilt.len(),
        full.len(),
        "attach + stream must equal the live stream from the start"
    );
    assert!(rebuilt == full, "the bytes differ");

    c.call::<methods::TermClose>(TermIdParams { session_id: s.id })
        .await
        .unwrap();
    assert!(wait_gone(shell_pid).await);
    c.close();
    host.shutdown().await;
}

// PowerShell lines: Windows only (the Unix variant is below).
#[cfg(windows)]
#[tokio::test]
async fn sessions_outlive_clients_and_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let host1 = host_on(dir.path(), loopback_overrides(), false).await;
    let (a, mut aev) = local(&host1).await;
    let s = a
        .call::<methods::TermOpen>(TermOpenParams {
            title: Some("Build".into()),
            ..open_params()
        })
        .await
        .unwrap();
    assert_eq!(s.title, "Build");
    let pid = host1.ctx.services.terminals.pid_of(&s.id).unwrap();
    let mut out = Vec::new();
    type_line(&a, &s.id, "Write-Output ('FIR' + 'ST')").await;
    read_until(&mut aev, &s.id, &mut out, "FIRST").await;
    // The client goes away; the session keeps running.
    a.close();
    drop(aev);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (b, mut bev) = local(&host1).await;
    let listed = b.call::<methods::TermList>(Empty {}).await.unwrap();
    assert!(listed.iter().any(|t| t.id == s.id && t.alive));
    assert!(process_alive(pid));
    let att = b
        .call::<methods::TermAttach>(TermIdParams {
            session_id: s.id.clone(),
        })
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(att.scrollback.as_slice()).contains("FIRST"));
    let mut out_b = Vec::new();
    type_line(&b, &s.id, "Write-Output ('SEC' + 'OND')").await;
    read_until(&mut bev, &s.id, &mut out_b, "SECOND").await;
    b.close();

    // Host exit kills the shell; after a restart the session is listed as ended and its
    // scrollback can still be read.
    host1.shutdown().await;
    assert!(wait_gone(pid).await, "the shell survived the host");
    let host2 = host_on(dir.path(), loopback_overrides(), false).await;
    let (c, _cev) = local(&host2).await;
    let listed = c.call::<methods::TermList>(Empty {}).await.unwrap();
    let me = listed
        .iter()
        .find(|t| t.id == s.id)
        .expect("listed after restart");
    assert!(!me.alive);
    assert_eq!(me.title, "Build");
    // Killed at host exit: no exit code is claimed for it.
    assert_eq!(me.exit_code, None);
    let att = c
        .call::<methods::TermAttach>(TermIdParams {
            session_id: s.id.clone(),
        })
        .await
        .unwrap();
    assert!(!att.session.alive);
    let text = String::from_utf8_lossy(att.scrollback.as_slice()).to_string();
    assert!(text.contains("FIRST") && text.contains("SECOND"));
    let err = c
        .call::<methods::TermInput>(TermInputParams {
            session_id: s.id.clone(),
            data: Bytes(b"x".to_vec()),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound));
    // Closing an ended session forgets it.
    c.call::<methods::TermClose>(TermIdParams {
        session_id: s.id.clone(),
    })
    .await
    .unwrap();
    assert!(
        c.call::<methods::TermList>(Empty {})
            .await
            .unwrap()
            .iter()
            .all(|t| t.id != s.id)
    );
    c.close();
    host2.shutdown().await;
}

#[tokio::test]
async fn an_exiting_shell_reports_its_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let host = host_on(dir.path(), loopback_overrides(), false).await;
    let (c, mut ev) = local(&host).await;
    let s = c.call::<methods::TermOpen>(open_params()).await.unwrap();
    let pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
    type_line(&c, &s.id, "exit 7").await;
    let closed = next_event(
        &mut ev,
        |e| matches!(e, Event::TermClosed { session_id, .. } if *session_id == s.id),
    )
    .await;
    assert!(closed.seq > 0, "term.closed is durable");
    let Event::TermClosed { exit_code, .. } = closed.event else {
        unreachable!()
    };
    assert_eq!(exit_code, Some(7));
    let listed = c.call::<methods::TermList>(Empty {}).await.unwrap();
    let me = listed
        .iter()
        .find(|t| t.id == s.id)
        .expect("listed as ended");
    assert!(!me.alive);
    assert_eq!(me.exit_code, Some(7));
    assert!(wait_gone(pid).await);
    c.close();
    host.shutdown().await;

    // After a restart the session is still listed as ended, with the code it recorded.
    let host2 = host_on(dir.path(), loopback_overrides(), false).await;
    let (c2, _ev2) = local(&host2).await;
    let listed = c2.call::<methods::TermList>(Empty {}).await.unwrap();
    let me = listed
        .iter()
        .find(|t| t.id == s.id)
        .expect("listed after restart");
    assert_eq!((me.alive, me.exit_code), (false, Some(7)));
    let att = c2
        .call::<methods::TermAttach>(TermIdParams {
            session_id: s.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(att.session.exit_code, Some(7));
    c2.close();
    host2.shutdown().await;
}

/// Unix (the macOS port): the login shell's output, and `term.close` killing the shell and a
/// background job (an interactive shell gives each job a process group of its own; the job is
/// reached through the process table).
#[cfg(unix)]
#[tokio::test]
async fn close_kills_the_login_shell_and_its_jobs() {
    let (_dir, host) = host(loopback_overrides()).await;
    let (c, mut ev) = local(&host).await;
    let s = c.call::<methods::TermOpen>(open_params()).await.unwrap();
    assert!(s.alive);
    let shell_pid = host.ctx.services.terminals.pid_of(&s.id).unwrap();
    let mut out = Vec::new();
    // The echo of the command never contains the joined marker.
    type_line(&c, &s.id, "printf 'NV%s\n' MARK1").await;
    read_until(&mut ev, &s.id, &mut out, "NVMARK1").await;
    type_line(&c, &s.id, "sleep 300 & printf 'CH%s=%s;\n' ILD $!").await;
    read_until(&mut ev, &s.id, &mut out, "CHILD=").await;
    let child_pid = tokio::time::timeout(WAIT, async {
        loop {
            let text = String::from_utf8_lossy(&out).to_string();
            if let Some(i) = text.find("CHILD=")
                && text[i + 6..].contains(';')
            {
                return number_after(&text, "CHILD=").unwrap();
            }
            drain(&mut ev, &s.id, &mut out, Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    assert!(process_alive(shell_pid));
    assert!(process_alive(child_pid), "sleep should be running");
    c.call::<methods::TermClose>(TermIdParams {
        session_id: s.id.clone(),
    })
    .await
    .unwrap();
    assert!(wait_gone(shell_pid).await, "the shell survived term.close");
    assert!(
        wait_gone(child_pid).await,
        "the shell's job survived term.close"
    );
    c.close();
    host.shutdown().await;
}
