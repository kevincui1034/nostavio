//! The data contract (build spec section 4), shared by every crate and the wire.
//!
//! Ported one for one from `types.ts` (names kept; `Blocker` is now `PostingFlag`), plus the
//! Nostavio additions. Wire form: serde, camelCase field names, camelCase enum variants
//! unless noted. Time: [`Timestamp`] (RFC 3339 UTC string on the wire). Ids: `String`
//! (the host makes UUIDs; nv-core never generates ids).

mod application;
mod bank;
mod chat;
mod import;
mod job;
mod portal;
mod posting;
mod profile;
mod resume;
mod rules;
mod settings;
mod time;
mod tracking;

pub use application::*;
pub use bank::*;
// Round 5 (`nostavio-round5-build.md` §2): the import, the rules, the chat.
pub use chat::*;
pub use import::*;
pub use job::*;
pub use portal::*;
pub use posting::*;
pub use profile::*;
pub use resume::*;
pub use rules::*;
pub use settings::*;
pub use time::{Timestamp, TimestampError};
pub use tracking::*;
