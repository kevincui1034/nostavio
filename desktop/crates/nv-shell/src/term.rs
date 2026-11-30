//! Terminal output to the page: `term_attach` opens a channel per session, and every byte
//! reaches it once and in order, whatever order the `term.attach` reply and the `term.output`
//! events arrive in ([`OutputStream`], ported from the GPUI window's `term/stream.rs`).
//!
//! Channel messages are raw bytes (an `ArrayBuffer` in the page). The first byte says what the
//! rest is:
//!
//! | First byte | Rest |
//! |---|---|
//! | `0` | output to write to the screen |
//! | `1` | reset: clear the screen; the session's whole scrollback follows as `0` messages |
//!
//! A reset comes with every (re-)attach: the first one, after a gap in the offsets, and after
//! the connection comes back. Owned by the Terminals area (`terminals/*`, `nv-shell/src/term*.rs`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use nv_proto::TermAttachResult;
use serde_json::json;
use tauri::ipc::{Channel, InvokeResponseBody};

use crate::state::{BridgeError, Shell};

/// First byte of a channel message.
pub const MSG_DATA: u8 = 0;
pub const MSG_RESET: u8 = 1;

/// Held chunks are dropped past this many bytes (a gap then makes the screen re-attach).
const MAX_HELD: usize = 4 << 20;

/// What to do with a chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placed {
    /// Feed these bytes to the screen.
    Apply(Vec<u8>),
    /// Nothing new (already applied, or not attached).
    Nothing,
    /// Bytes are missing before this chunk: attach again.
    Gap,
}

/// Where a session's output stands on the page, by byte offset.
#[derive(Debug, Default)]
pub struct OutputStream {
    /// The offset just past the last byte applied; `None` until an attach lands.
    applied: Option<u64>,
    attaching: bool,
    /// Chunks that arrived during the attach, as `(offset, bytes)`.
    held: Vec<(u64, Vec<u8>)>,
    held_bytes: usize,
}

impl OutputStream {
    /// An attach was sent: hold output until it answers.
    pub fn begin_attach(&mut self) {
        self.attaching = true;
        self.held.clear();
        self.held_bytes = 0;
    }

    /// The attach failed, or the connection dropped: nothing applies until the next one.
    pub fn detach(&mut self) {
        self.attaching = false;
        self.applied = None;
        self.held.clear();
        self.held_bytes = 0;
    }

    #[cfg(test)]
    pub fn is_attaching(&self) -> bool {
        self.attaching
    }

    /// The offset just past the last byte applied.
    #[cfg(test)]
    pub fn applied(&self) -> Option<u64> {
        self.applied
    }

    /// The attach answered: its scrollback (applied by the caller) ends at `offset`. Returns the
    /// held output past it, in order, and whether a gap follows (attach again).
    pub fn attached(&mut self, offset: u64) -> (Vec<u8>, bool) {
        self.attaching = false;
        self.applied = Some(offset);
        let mut held = std::mem::take(&mut self.held);
        self.held_bytes = 0;
        held.sort_by_key(|(o, _)| *o);
        let mut out = Vec::new();
        for (o, data) in held {
            match self.place(o, &data) {
                Placed::Apply(bytes) => out.extend_from_slice(&bytes),
                Placed::Nothing => {}
                Placed::Gap => return (out, true),
            }
        }
        (out, false)
    }

    /// A `term.output` chunk.
    pub fn chunk(&mut self, offset: u64, data: &[u8]) -> Placed {
        if self.attaching {
            if self.held_bytes + data.len() <= MAX_HELD {
                self.held_bytes += data.len();
                self.held.push((offset, data.to_vec()));
            }
            return Placed::Nothing;
        }
        if self.applied.is_none() {
            // Not attached: the next attach's scrollback covers it.
            return Placed::Nothing;
        }
        self.place(offset, data)
    }

    fn place(&mut self, offset: u64, data: &[u8]) -> Placed {
        let Some(applied) = self.applied else {
            return Placed::Nothing;
        };
        let end = offset.saturating_add(data.len() as u64);
        if offset > applied {
            self.applied = None;
            return Placed::Gap;
        }
        if end <= applied {
            return Placed::Nothing;
        }
        let skip = (applied - offset) as usize;
        self.applied = Some(end);
        Placed::Apply(data[skip..].to_vec())
    }
}

struct Pipe {
    stream: OutputStream,
    channel: Channel<InvokeResponseBody>,
    /// Bumped on every attach, so a stale reply is ignored.
    attach_seq: u64,
}

/// The sessions the page shows, by session id.
#[derive(Default)]
pub struct Terms {
    pipes: Mutex<HashMap<String, Pipe>>,
}

fn send(channel: &Channel<InvokeResponseBody>, kind: u8, bytes: &[u8]) -> bool {
    let mut msg = Vec::with_capacity(bytes.len() + 1);
    msg.push(kind);
    msg.extend_from_slice(bytes);
    channel.send(InvokeResponseBody::Raw(msg)).is_ok()
}

impl Terms {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Pipe>> {
        self.pipes.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `term_attach`: route this session to `channel` (replacing an earlier one) and attach.
    pub async fn attach(
        &self,
        shell: &Arc<Shell>,
        session_id: String,
        channel: Channel<InvokeResponseBody>,
    ) -> Result<TermAttachResult, BridgeError> {
        self.lock().insert(
            session_id.clone(),
            Pipe {
                stream: OutputStream::default(),
                channel,
                attach_seq: 0,
            },
        );
        self.run_attach(shell, &session_id).await
    }

    /// Stop sending a session to the page.
    pub fn detach(&self, session_id: &str) {
        self.lock().remove(session_id);
    }

    /// The connection dropped: every screen re-attaches once it is back.
    pub fn detach_all(&self) {
        for pipe in self.lock().values_mut() {
            pipe.stream.detach();
        }
    }

    /// The connection is back: attach every open screen again.
    pub fn reattach_all(&self, shell: &Arc<Shell>) {
        let ids: Vec<String> = self.lock().keys().cloned().collect();
        for id in ids {
            self.spawn_attach(shell, id);
        }
    }

    fn spawn_attach(&self, shell: &Arc<Shell>, session_id: String) {
        let shell2 = shell.clone();
        shell.rt.spawn(async move {
            if let Err(e) = shell2.terms.run_attach(&shell2, &session_id).await {
                tracing::warn!("term.attach failed: {}", e.message);
            }
        });
    }

    async fn run_attach(
        &self,
        shell: &Arc<Shell>,
        session_id: &str,
    ) -> Result<TermAttachResult, BridgeError> {
        let seq = {
            let mut pipes = self.lock();
            let Some(pipe) = pipes.get_mut(session_id) else {
                return Err(BridgeError::new(
                    nv_proto::ErrorCode::NotFound,
                    "not attached",
                ));
            };
            pipe.attach_seq += 1;
            pipe.stream.begin_attach();
            pipe.attach_seq
        };
        let reply = shell
            .call("term.attach", json!({ "sessionId": session_id }))
            .await
            .and_then(|v| {
                serde_json::from_value::<TermAttachResult>(v).map_err(|e| {
                    BridgeError::new(
                        nv_proto::ErrorCode::Internal,
                        format!("term.attach result: {e}"),
                    )
                })
            });
        let gap = {
            let mut pipes = self.lock();
            let Some(pipe) = pipes.get_mut(session_id) else {
                return reply;
            };
            if pipe.attach_seq != seq {
                return reply; // a newer attach owns the screen
            }
            match &reply {
                Ok(r) => {
                    let mut ok = send(&pipe.channel, MSG_RESET, &[]);
                    if !r.scrollback.0.is_empty() {
                        ok &= send(&pipe.channel, MSG_DATA, r.scrollback.as_slice());
                    }
                    let (tail, gap) = pipe.stream.attached(r.offset);
                    if !tail.is_empty() {
                        ok &= send(&pipe.channel, MSG_DATA, &tail);
                    }
                    if !ok {
                        pipes.remove(session_id); // the page is gone
                        false
                    } else {
                        gap
                    }
                }
                Err(_) => {
                    pipe.stream.detach();
                    false
                }
            }
        };
        if gap {
            self.spawn_attach(shell, session_id.to_string());
        }
        reply.map(|mut r| {
            // The bytes went down the channel; the reply carries the session and offset only.
            r.scrollback = nv_proto::Bytes::default();
            r
        })
    }

    /// A `term.output` event.
    pub fn output(&self, shell: &Arc<Shell>, session_id: &str, offset: u64, data: &[u8]) {
        let gap = {
            let mut pipes = self.lock();
            let Some(pipe) = pipes.get_mut(session_id) else {
                return;
            };
            match pipe.stream.chunk(offset, data) {
                Placed::Apply(bytes) => {
                    if !send(&pipe.channel, MSG_DATA, &bytes) {
                        pipes.remove(session_id);
                    }
                    false
                }
                Placed::Nothing => false,
                Placed::Gap => true,
            }
        };
        if gap {
            self.spawn_attach(shell, session_id.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session's whole output, and its chunks at their offsets.
    const OUT: &[u8] = b"PS C:\\> echo ok\r\nok\r\nPS C:\\> ";

    fn chunk(from: usize, to: usize) -> (u64, &'static [u8]) {
        (from as u64, &OUT[from..to])
    }

    /// Run a delivery and return what the screen got (scrollback first, as the page does).
    fn screen(
        attach_at: usize,
        before_reply: &[(u64, &[u8])],
        after_reply: &[(u64, &[u8])],
    ) -> (Vec<u8>, bool) {
        let mut s = OutputStream::default();
        s.begin_attach();
        for (o, d) in before_reply {
            assert_eq!(s.chunk(*o, d), Placed::Nothing, "held while attaching");
        }
        let mut shown = OUT[..attach_at].to_vec();
        let (tail, mut gap) = s.attached(attach_at as u64);
        shown.extend_from_slice(&tail);
        for (o, d) in after_reply {
            match s.chunk(*o, d) {
                Placed::Apply(b) => shown.extend_from_slice(&b),
                Placed::Nothing => {}
                Placed::Gap => gap = true,
            }
        }
        (shown, gap)
    }

    #[test]
    fn events_before_the_reply_are_neither_lost_nor_repeated() {
        let (shown, gap) = screen(
            10,
            &[chunk(5, 10), chunk(10, 20), chunk(20, OUT.len())],
            &[],
        );
        assert_eq!(shown, OUT);
        assert!(!gap);
    }

    #[test]
    fn events_after_the_reply_continue_from_its_offset() {
        let (shown, gap) = screen(12, &[], &[chunk(12, 18), chunk(18, OUT.len())]);
        assert_eq!(shown, OUT);
        assert!(!gap);
    }

    #[test]
    fn an_overlapping_chunk_gives_only_its_unseen_tail() {
        let (shown, gap) = screen(
            15,
            &[chunk(10, 22)],
            &[chunk(10, 22), chunk(16, 20), chunk(22, OUT.len())],
        );
        assert_eq!(shown, OUT);
        assert!(!gap);
    }

    #[test]
    fn held_chunks_out_of_order_are_placed_in_order() {
        let (shown, gap) = screen(8, &[chunk(20, OUT.len()), chunk(8, 14), chunk(14, 20)], &[]);
        assert_eq!(shown, OUT);
        assert!(!gap);
    }

    #[test]
    fn a_chunk_past_the_applied_offset_is_a_gap() {
        let (shown, gap) = screen(12, &[], &[chunk(18, OUT.len())]);
        assert_eq!(shown, &OUT[..12]);
        assert!(gap);
        let (shown, gap) = screen(6, &[chunk(9, 14)], &[]);
        assert_eq!(shown, &OUT[..6]);
        assert!(gap);
    }

    #[test]
    fn after_a_gap_nothing_applies_until_the_next_attach() {
        let mut s = OutputStream::default();
        s.begin_attach();
        let _ = s.attached(4);
        assert_eq!(s.chunk(9, b"xx"), Placed::Gap);
        assert_eq!(
            s.chunk(4, b"abcde"),
            Placed::Nothing,
            "detached after the gap"
        );
        s.begin_attach();
        let (tail, gap) = s.attached(11);
        assert!(tail.is_empty() && !gap);
        assert_eq!(s.chunk(11, b"z"), Placed::Apply(b"z".to_vec()));
        assert_eq!(s.applied(), Some(12));
    }

    #[test]
    fn output_before_any_attach_is_left_to_the_scrollback() {
        let mut s = OutputStream::default();
        assert_eq!(s.chunk(0, b"hello"), Placed::Nothing);
        assert_eq!(s.applied(), None);
        s.begin_attach();
        s.detach();
        assert_eq!(s.chunk(5, b"x"), Placed::Nothing);
        assert!(!s.is_attaching());
    }
}
