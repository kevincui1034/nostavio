//! The envelope and its codec. JSON text frames over WebSocket:
//!
//! ```text
//! {"t":"req","id":7,"method":"roles.list","params":{"page":0,"size":25}}
//! {"t":"res","id":7,"ok":true,"result":{...}}
//! {"t":"res","id":7,"ok":false,"error":{"code":"not_found","message":"..."}}
//! {"t":"evt","seq":42,"at":"2026-11-20T09:00:00Z","event":{"type":"app.updated","data":{...}}}
//! ```

use nv_core::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ProtoError;
use crate::event::{Event, EventEnvelope};
use crate::method::Method;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
#[allow(clippy::large_enum_variant)] // messages; boxing would only complicate matching
pub enum Frame {
    Req {
        id: u64,
        method: String,
        #[serde(default)]
        params: Value,
    },
    Res {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<ProtoError>,
    },
    Evt {
        seq: u64,
        at: Timestamp,
        event: Event,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("frame is not valid JSON for the protocol: {0}")]
    Json(#[from] serde_json::Error),
    #[error("binary frames are not used by this protocol")]
    Binary,
}

/// Encode a frame as one WebSocket text message.
pub fn encode(frame: &Frame) -> Result<String, CodecError> {
    Ok(serde_json::to_string(frame)?)
}

/// Decode one WebSocket text message.
pub fn decode(text: &str) -> Result<Frame, CodecError> {
    Ok(serde_json::from_str(text)?)
}

impl Frame {
    /// A typed request.
    pub fn request<M: Method>(id: u64, params: &M::Params) -> Result<Frame, CodecError> {
        Ok(Frame::Req {
            id,
            method: M::NAME.to_string(),
            params: serde_json::to_value(params)?,
        })
    }

    /// A typed success response.
    pub fn ok<M: Method>(id: u64, result: &M::Result) -> Result<Frame, CodecError> {
        Ok(Frame::Res {
            id,
            ok: true,
            result: Some(serde_json::to_value(result)?),
            error: None,
        })
    }

    /// An untyped success response (the host's dispatcher already serialized the result).
    pub fn ok_value(id: u64, result: Value) -> Frame {
        Frame::Res {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, error: ProtoError) -> Frame {
        Frame::Res {
            id,
            ok: false,
            result: None,
            error: Some(error),
        }
    }

    pub fn event(env: EventEnvelope) -> Frame {
        Frame::Evt {
            seq: env.seq,
            at: env.at,
            event: env.event,
        }
    }
}

/// Parse a request's params for method `M`. `null` reads as `{}`.
pub fn parse_params<M: Method>(params: Value) -> Result<M::Params, ProtoError> {
    let params = if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    };
    serde_json::from_value(params).map_err(|e| ProtoError::bad_request(format!("{}: {e}", M::NAME)))
}

/// Parse a response for method `M` into its typed result.
pub fn parse_result<M: Method>(
    ok: bool,
    result: Option<Value>,
    error: Option<ProtoError>,
) -> Result<M::Result, ProtoError> {
    if !ok {
        return Err(error.unwrap_or_else(|| ProtoError::internal("error response without error")));
    }
    serde_json::from_value(result.unwrap_or(Value::Null))
        .map_err(|e| ProtoError::internal(format!("{} result: {e}", M::NAME)))
}
