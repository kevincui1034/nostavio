//! nv-proto: the wire protocol between `nostavio-host` and its clients (build spec section 10).
//!
//! JSON text frames over WebSocket ([`Frame`]: `req` / `res` / `evt`), one marker type per
//! method ([`methods`], typed by the [`Method`] trait), host events ([`Event`]), auth for the
//! local window (token file) and paired devices (Ed25519 challenge), and an async [`Client`]
//! that reconnects and resumes with `subscribe { since }`.
//!
//! Complete (foundation). Changes here are cross-crate changes: raise them, do not make them
//! locally.

pub mod auth;
pub mod bytes;
pub mod client;
pub mod error;
pub mod event;
pub mod frame;
pub mod method;
pub mod wire;

/// Bumped on any incompatible wire change.
pub const PROTO_VERSION: u32 = 1;

/// The port of the host's Tailscale-facing listener. The loopback listener's port is picked by
/// the OS and written to the endpoint file.
pub const DEFAULT_PORT: u16 = 7420;

pub use auth::{Auth, LOCAL_ENDPOINT_FILE, LocalEndpoint};
pub use bytes::Bytes;
pub use client::{Client, ClientError, ClientOptions, ConnState, EventStream, StreamItem};
pub use error::{ErrorCode, ProtoError};
pub use event::{Event, EventEnvelope};
pub use frame::{CodecError, Frame, decode, encode, parse_params, parse_result};
pub use method::{METHOD_NAMES, Method, is_pre_auth, methods, timeout_of};
pub use wire::*;
