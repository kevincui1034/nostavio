//! Pairing and device auth over the user's Tailscale network.
//!
//! - `pair.start` (host PC only) makes a one-time code: 8 digits, 10 minutes, single use, voided
//!   after 5 wrong tries. It also starts the device listener; without Tailscale it fails with
//!   `Unavailable` and says so.
//! - A new device sends `pair.begin { code, device_name, kind, public_key }` (pre-auth). The code
//!   is compared in constant time and consumed; the host window gets an ephemeral
//!   `pair.requested`; the device waits for `pair.confirm` (at most [`CONFIRM_TIMEOUT`]). On
//!   accept the device (name, kind, Ed25519 public key) is stored, `device.updated` is
//!   published and the device is welcomed with its new id; on decline or timeout it gets
//!   `PairRejected`.
//! - Later connections: `hello { device_id }` -> a fresh 32-byte nonce (single use, expires after
//!   [`NONCE_TTL`]) -> `prove`, checked with `nv_proto::auth::verify_challenge`. `last_seen` is
//!   updated on every authentication and on disconnect.
//! - `devices.revoke` (host PC only) marks the device revoked durably (`synchronous = FULL`),
//!   closes each of its sockets at once (they get `ErrorCode::Revoked` first), and stops the
//!   device listener when no paired device is left. A revoked or unknown key never
//!   authenticates, and a revoked key cannot pair again.
//!
//! Codes, keys and nonces are never logged.
//!
//! Owner: nv-host.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use nv_core::{Device, DeviceKind};
use nv_proto::auth::{new_nonce, tokens_match, verify_challenge};
use nv_proto::{
    Bytes, DeviceIdParams, ErrorCode, Event, PROTO_VERSION, PairBeginParams, PairCode,
    PairConfirmParams, PairConfirmResult, ProtoError, Welcome,
};
use tokio::sync::oneshot;

use crate::ctx::{HostCtx, store_err};
use crate::services::net::test_overrides;

/// Digits in a pairing code.
pub const CODE_DIGITS: usize = 8;
/// How long a code is valid.
pub const CODE_TTL: Duration = Duration::from_secs(600);
/// Wrong codes before the code is voided.
pub const MAX_CODE_ATTEMPTS: u32 = 5;
/// How long a device waits for the host user's answer (the client waits up to 300 s).
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(240);
/// How long a `hello` challenge may wait for its `prove`.
pub const NONCE_TTL: Duration = Duration::from_secs(30);
/// Pairings waiting for an answer at once.
pub const MAX_PENDING: usize = 4;
/// Longest device name kept (characters).
pub const MAX_DEVICE_NAME: usize = 64;
const MAX_NONCES: usize = 1024;
/// The device listener stays up this long after a code expires, so a late device is told the
/// code expired instead of finding nothing listening.
pub const EXPIRED_GRACE: Duration = Duration::from_secs(60);

/// An authentication failure; `strike` counts it against the peer's address (the device
/// listener's backoff).
#[derive(Debug)]
pub struct AuthFail {
    pub error: ProtoError,
    pub strike: bool,
}

impl AuthFail {
    pub fn strike(error: ProtoError) -> AuthFail {
        AuthFail {
            error,
            strike: true,
        }
    }
}

impl From<ProtoError> for AuthFail {
    fn from(error: ProtoError) -> AuthFail {
        AuthFail {
            error,
            strike: false,
        }
    }
}

struct CodeState {
    code: String,
    expires: Instant,
    attempts_left: u32,
}

struct PendingPair {
    device_name: String,
    kind: DeviceKind,
    public_key: String,
    reply: oneshot::Sender<Result<Device, ProtoError>>,
}

struct NonceState {
    device_id: String,
    nonce: Vec<u8>,
    expires: Instant,
}

#[derive(Default)]
pub struct Pairing {
    code: Mutex<Option<CodeState>>,
    pending: Mutex<HashMap<String, PendingPair>>,
    /// Outstanding challenges, by nonce.
    nonces: Mutex<Vec<NonceState>>,
    /// Revoked during this run (a fast check on every request; the store is the truth).
    revoked: Mutex<HashSet<String>>,
}

/// Removes a pending pairing when its `pair.begin` ends for any reason (answered, timed out,
/// or the connection dropped and the task was aborted).
struct PendingGuard<'a> {
    pairing: &'a Pairing,
    id: String,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut p) = self.pairing.pending.lock() {
            p.remove(&self.id);
        }
    }
}

fn rejected(msg: &str) -> ProtoError {
    ProtoError::new(ErrorCode::PairRejected, msg)
}

/// A fresh code of [`CODE_DIGITS`] digits.
fn new_code() -> String {
    // 10^8 divides 2^64 unevenly by a bias below 10^-10: negligible.
    let n = rand::random::<u64>() % 10u64.pow(CODE_DIGITS as u32);
    format!("{n:0width$}", width = CODE_DIGITS)
}

/// The digits of a typed code (`1234 5678`, `1234-5678`).
fn normalize_code(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

/// A device name fit to show: control characters removed, trimmed, bounded.
fn clean_name(s: &str) -> Option<String> {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_DEVICE_NAME)
        .collect();
    let t = cleaned.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// A base64 Ed25519 public key that decodes to a valid point.
fn valid_public_key(pk: &str) -> bool {
    let Ok(raw) = STANDARD.decode(pk) else {
        return false;
    };
    let Ok(raw) = <[u8; 32]>::try_from(raw.as_slice()) else {
        return false;
    };
    ed25519_dalek::VerifyingKey::from_bytes(&raw).is_ok()
}

impl Pairing {
    /// Pairing is enabled: a code (live, or expired less than [`EXPIRED_GRACE`] ago), a pairing
    /// waiting for an answer, or (outside the demo, whose devices are fictional) at least one
    /// paired device.
    pub fn enabled(&self, ctx: &HostCtx) -> bool {
        let code = self
            .code
            .lock()
            .map(|c| {
                c.as_ref()
                    .is_some_and(|c| c.expires + EXPIRED_GRACE > Instant::now())
            })
            .unwrap_or(false);
        let pending = self.pending.lock().map(|p| !p.is_empty()).unwrap_or(false);
        if code || pending {
            return true;
        }
        if ctx.demo {
            return false;
        }
        match ctx.store() {
            Ok(s) => s
                .devices()
                .map(|d| d.iter().any(|d| !d.revoked))
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    /// Revoked during this run.
    pub fn is_revoked(&self, device_id: &str) -> bool {
        self.revoked
            .lock()
            .map(|r| r.contains(device_id))
            .unwrap_or(true)
    }

    fn code_ttl(ctx: &HostCtx) -> Duration {
        test_overrides(&ctx.data.root)
            .pair_code_ttl
            .unwrap_or(CODE_TTL)
    }

    fn confirm_timeout(ctx: &HostCtx) -> Duration {
        test_overrides(&ctx.data.root)
            .pair_confirm_timeout
            .unwrap_or(CONFIRM_TIMEOUT)
    }

    /// `pair.start` (host PC only): a new one-time code. Replaces any earlier code.
    pub async fn start(&self, ctx: &Arc<HostCtx>) -> Result<PairCode, ProtoError> {
        ctx.services.net.ensure_device_listener(ctx).await?;
        let ttl = Self::code_ttl(ctx);
        let code = new_code();
        let expires = ctx
            .now()
            .add_secs(i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX));
        if let Ok(mut c) = self.code.lock() {
            *c = Some(CodeState {
                code: code.clone(),
                expires: Instant::now() + ttl,
                attempts_left: MAX_CODE_ATTEMPTS,
            });
        } else {
            return Err(ProtoError::internal("pairing state poisoned"));
        }
        tracing::info!("pairing code issued");
        Ok(PairCode { code, expires })
    }

    /// Check and consume the code (constant-time comparison).
    fn take_code(&self, typed: &str) -> Result<(), AuthFail> {
        let typed = normalize_code(typed);
        let mut guard = self
            .code
            .lock()
            .map_err(|_| ProtoError::internal("pairing state poisoned"))?;
        let Some(state) = guard.as_mut() else {
            return Err(AuthFail::strike(rejected(
                "no pairing code is active; show a new code on the host",
            )));
        };
        if state.expires <= Instant::now() {
            *guard = None;
            return Err(AuthFail::strike(rejected(
                "the code expired; show a new code on the host",
            )));
        }
        if tokens_match(&typed, &state.code) {
            *guard = None;
            return Ok(());
        }
        state.attempts_left = state.attempts_left.saturating_sub(1);
        if state.attempts_left == 0 {
            *guard = None;
            tracing::warn!("pairing code voided after too many wrong attempts");
            return Err(AuthFail::strike(rejected(
                "wrong code; the code was voided, show a new code on the host",
            )));
        }
        Err(AuthFail::strike(rejected("wrong code")))
    }

    /// `pair.begin`: check the code, ask the host user, wait for the answer.
    pub async fn begin(&self, ctx: &Arc<HostCtx>, p: PairBeginParams) -> Result<Welcome, AuthFail> {
        if p.proto != PROTO_VERSION {
            return Err(ProtoError::new(
                ErrorCode::ProtoMismatch,
                format!("host speaks protocol {PROTO_VERSION}, client {}", p.proto),
            )
            .into());
        }
        if !valid_public_key(&p.public_key) {
            return Err(AuthFail::strike(ProtoError::bad_request(
                "the public key is not an Ed25519 key",
            )));
        }
        let Some(device_name) = clean_name(&p.device_name) else {
            return Err(ProtoError::bad_request("the device needs a name").into());
        };
        let known = ctx
            .store()?
            .device_by_key(&p.public_key)
            .map_err(store_err)?;
        if let Some(d) = known {
            return Err(if d.revoked {
                AuthFail::strike(rejected("this device key was revoked; pair with a new key"))
            } else {
                rejected("this device is already paired").into()
            });
        }
        let pending_full = self
            .pending
            .lock()
            .map(|p| p.len() >= MAX_PENDING)
            .unwrap_or(true);
        if pending_full {
            return Err(ProtoError::new(
                ErrorCode::RateLimited,
                "too many pairings are waiting for the host",
            )
            .into());
        }
        self.take_code(&p.code)?;

        let pairing_id = format!("pair-{}", uuid::Uuid::new_v4().simple());
        let (tx, rx) = oneshot::channel();
        if let Ok(mut pending) = self.pending.lock() {
            pending.insert(
                pairing_id.clone(),
                PendingPair {
                    device_name: device_name.clone(),
                    kind: p.kind,
                    public_key: p.public_key.clone(),
                    reply: tx,
                },
            );
        }
        let _guard = PendingGuard {
            pairing: self,
            id: pairing_id.clone(),
        };
        if let Err(e) = ctx.bus.publish(
            Event::PairRequested {
                pairing_id: pairing_id.clone(),
                device_name,
                kind: p.kind,
            },
            ctx.now(),
        ) {
            tracing::warn!("cannot publish pair.requested: {e}");
        }
        tracing::info!("pairing waiting for the host user");
        match tokio::time::timeout(Self::confirm_timeout(ctx), rx).await {
            Ok(Ok(Ok(device))) => {
                let w = crate::server::welcome(ctx, Some(device.id.clone()))?;
                Ok(w)
            }
            Ok(Ok(Err(e))) => Err(e.into()),
            Ok(Err(_)) => Err(rejected("the pairing was cancelled").into()),
            Err(_) => Err(rejected("the host did not confirm in time").into()),
        }
    }

    /// `pair.confirm` (host PC only): accept or decline a waiting device.
    pub async fn confirm(
        &self,
        ctx: &Arc<HostCtx>,
        p: PairConfirmParams,
    ) -> Result<PairConfirmResult, ProtoError> {
        let pending = self
            .pending
            .lock()
            .map_err(|_| ProtoError::internal("pairing state poisoned"))?
            .remove(&p.pairing_id);
        let Some(pending) = pending else {
            return Err(ProtoError::not_found(
                "that pairing request is no longer waiting",
            ));
        };
        if !p.accept {
            let _ = pending
                .reply
                .send(Err(rejected("the host declined the pairing")));
            tracing::info!("pairing declined");
            return Ok(PairConfirmResult { device: None });
        }
        if pending.reply.is_closed() {
            return Err(ProtoError::not_found("the device stopped waiting"));
        }
        let now = ctx.now();
        let device = Device {
            id: format!("dev-{}", uuid::Uuid::new_v4().simple()),
            name: pending.device_name,
            kind: pending.kind,
            public_key: pending.public_key,
            paired_at: now,
            last_seen: Some(now),
            revoked: false,
        };
        ctx.store()?.upsert_device(&device).map_err(store_err)?;
        if pending.reply.send(Ok(device.clone())).is_err() {
            // The device left between the check and the answer: do not leave a usable key.
            let d = ctx.store()?.revoke_device(&device.id).map_err(store_err)?;
            self.publish_device(ctx, d);
            return Err(ProtoError::not_found("the device stopped waiting"));
        }
        self.publish_device(ctx, device.clone());
        tracing::info!(device = %device.id, "device paired");
        Ok(PairConfirmResult {
            device: Some(device),
        })
    }

    fn publish_device(&self, ctx: &HostCtx, d: Device) {
        if let Err(e) = ctx.bus.publish(Event::DeviceUpdated(d), ctx.now()) {
            tracing::warn!("cannot publish device.updated: {e}");
        }
    }

    /// `hello { device_id }`: the nonce to sign, or an error for an unknown or revoked device.
    pub async fn challenge(&self, ctx: &Arc<HostCtx>, device_id: &str) -> Result<Bytes, AuthFail> {
        let device = ctx.store()?.device(device_id).map_err(store_err)?;
        match device {
            None => {
                return Err(AuthFail::strike(ProtoError::unauthorized(
                    "unknown device; pair it again",
                )));
            }
            Some(d) if d.revoked => {
                return Err(AuthFail::strike(ProtoError::new(
                    ErrorCode::Revoked,
                    "this device was revoked on the host",
                )));
            }
            Some(_) => {}
        }
        let nonce = new_nonce();
        let now = Instant::now();
        let mut nonces = self
            .nonces
            .lock()
            .map_err(|_| ProtoError::internal("pairing state poisoned"))?;
        nonces.retain(|n| n.expires > now);
        if nonces.len() >= MAX_NONCES {
            return Err(ProtoError::new(ErrorCode::RateLimited, "too many open challenges").into());
        }
        nonces.push(NonceState {
            device_id: device_id.to_string(),
            nonce: nonce.0.clone(),
            expires: now + NONCE_TTL,
        });
        Ok(nonce)
    }

    /// `prove`: check the signature over the nonce issued to this connection. The nonce is
    /// used up whatever the outcome.
    pub async fn prove(
        &self,
        ctx: &Arc<HostCtx>,
        device_id: &str,
        nonce: &Bytes,
        signature: &Bytes,
    ) -> Result<Welcome, AuthFail> {
        let now = Instant::now();
        let issued = {
            let mut nonces = self
                .nonces
                .lock()
                .map_err(|_| ProtoError::internal("pairing state poisoned"))?;
            let i = nonces
                .iter()
                .position(|n| n.device_id == device_id && n.nonce == nonce.0);
            i.map(|i| nonces.swap_remove(i))
        };
        let Some(issued) = issued.filter(|n| n.expires > now) else {
            return Err(AuthFail::strike(ProtoError::unauthorized(
                "the challenge expired; connect again",
            )));
        };
        let device = ctx.store()?.device(device_id).map_err(store_err)?;
        let Some(device) = device else {
            return Err(AuthFail::strike(ProtoError::unauthorized("unknown device")));
        };
        if device.revoked || self.is_revoked(device_id) {
            return Err(AuthFail::strike(ProtoError::new(
                ErrorCode::Revoked,
                "this device was revoked on the host",
            )));
        }
        if !verify_challenge(&device.public_key, &issued.nonce, signature.as_slice()) {
            return Err(AuthFail::strike(ProtoError::unauthorized(
                "the signature does not match this device",
            )));
        }
        self.touch(ctx, device_id);
        tracing::info!(device = %device_id, "device authenticated");
        Ok(crate::server::welcome(ctx, Some(device_id.to_string()))?)
    }

    fn touch(&self, ctx: &HostCtx, device_id: &str) {
        let Ok(store) = ctx.store() else { return };
        if store.touch_device(device_id, ctx.now()).is_ok()
            && let Ok(Some(d)) = store.device(device_id)
        {
            drop(store);
            self.publish_device(ctx, d);
        }
    }

    /// A device's connection closed: remember when it was last seen.
    pub fn on_disconnect(&self, ctx: &HostCtx, device_id: &str) {
        if !self.is_revoked(device_id) {
            self.touch(ctx, device_id);
        }
    }

    /// `devices.revoke` (host PC only).
    pub async fn revoke(
        &self,
        ctx: &Arc<HostCtx>,
        p: DeviceIdParams,
    ) -> Result<Device, ProtoError> {
        let device = ctx
            .store()?
            .revoke_device(&p.device_id)
            .map_err(store_err)?;
        if let Ok(mut r) = self.revoked.lock() {
            r.insert(device.id.clone());
        }
        if let Ok(mut n) = self.nonces.lock() {
            n.retain(|n| n.device_id != device.id);
        }
        let closed = ctx.conns.close_device(&device.id);
        tracing::info!(device = %device.id, closed, "device revoked");
        self.publish_device(ctx, device.clone());
        if !self.enabled(ctx) {
            ctx.services.net.stop_device_listener(ctx).await;
        }
        Ok(device)
    }

    /// A code was issued and is neither used, voided nor cleared after expiry.
    pub fn has_code(&self) -> bool {
        self.code.lock().map(|c| c.is_some()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_eight_digits() {
        for _ in 0..200 {
            let c = new_code();
            assert_eq!(c.len(), CODE_DIGITS);
            assert!(c.chars().all(|ch| ch.is_ascii_digit()));
        }
        assert_eq!(normalize_code(" 1234-5678 "), "12345678");
    }

    #[test]
    fn names_and_keys_are_checked() {
        assert_eq!(
            clean_name("  Juno's\u{7} phone "),
            Some("Juno's phone".into())
        );
        assert_eq!(clean_name(" \n "), None);
        assert_eq!(clean_name(&"x".repeat(200)).map(|n| n.len()), Some(64));
        let key = nv_proto::auth::generate_device_key();
        assert!(valid_public_key(&nv_proto::auth::public_key_b64(&key)));
        assert!(!valid_public_key("not base64"));
        assert!(!valid_public_key(&STANDARD.encode([1u8; 16])));
    }

    #[test]
    fn code_attempts_void_the_code() {
        let p = Pairing::default();
        if let Ok(mut c) = p.code.lock() {
            *c = Some(CodeState {
                code: "12345678".into(),
                expires: Instant::now() + Duration::from_secs(60),
                attempts_left: MAX_CODE_ATTEMPTS,
            });
        }
        for _ in 0..MAX_CODE_ATTEMPTS {
            let e = p.take_code("00000000").err().map(|f| f.error.code);
            assert_eq!(e, Some(ErrorCode::PairRejected));
        }
        assert!(!p.has_code(), "voided");
        assert!(p.take_code("12345678").is_err(), "even the right code");
    }
}
