//! Errors carried in `Res` frames.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Machine-readable error code. Stable on the wire (snake_case).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed frame or params that do not fit the method.
    BadRequest,
    /// Unknown method name.
    UnknownMethod,
    /// No valid `hello` / `prove` yet, or a bad token or signature.
    Unauthorized,
    /// The device was revoked. The host closes the socket after sending this.
    Revoked,
    /// Authenticated, but this client may not do that (e.g. a remote client confirming pairing).
    Forbidden,
    NotFound,
    /// The request conflicts with the current state (e.g. approving a submitted application).
    Conflict,
    /// The method exists but the host does not implement it yet.
    NotImplemented,
    /// Client and host speak different `PROTO_VERSION`s.
    ProtoMismatch,
    /// Pacing, backoff, or a usage budget said no.
    RateLimited,
    /// The pairing code was wrong or expired, or the host user declined.
    PairRejected,
    /// A dependency is missing or down (Claude Code, Chrome, the feed).
    Unavailable,
    /// The request timed out (client side).
    Timeout,
    /// Something the request needs is held by someone else (e.g. the tab is taken over from
    /// another device). `data` says by whom, e.g. `{ "device": "Juno's iPhone" }`.
    InUse,
    Internal,
}

/// An error result. `message` is for people and logs; never contains personal data.
/// `data`: optional structured detail for the client to show (e.g. which device holds the tab).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[error("{code}: {message}")]
pub struct ProtoError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| format!("{self:?}"));
        f.write_str(&s)
    }
}

impl ProtoError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ProtoError {
        ProtoError {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The same error with structured detail attached.
    pub fn with_data(mut self, data: serde_json::Value) -> ProtoError {
        self.data = Some(data);
        self
    }

    /// Held by someone else (`ErrorCode::InUse`).
    pub fn in_use(message: impl Into<String>) -> ProtoError {
        ProtoError::new(ErrorCode::InUse, message)
    }

    pub fn bad_request(message: impl Into<String>) -> ProtoError {
        ProtoError::new(ErrorCode::BadRequest, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> ProtoError {
        ProtoError::new(ErrorCode::Unauthorized, message)
    }

    pub fn not_found(message: impl Into<String>) -> ProtoError {
        ProtoError::new(ErrorCode::NotFound, message)
    }

    pub fn conflict(message: impl Into<String>) -> ProtoError {
        ProtoError::new(ErrorCode::Conflict, message)
    }

    pub fn internal(message: impl Into<String>) -> ProtoError {
        ProtoError::new(ErrorCode::Internal, message)
    }

    /// `method` is not implemented yet (the host skeleton returns this for every stub).
    pub fn not_implemented(method: &str) -> ProtoError {
        ProtoError::new(
            ErrorCode::NotImplemented,
            format!("{method} is not implemented yet"),
        )
    }
}
