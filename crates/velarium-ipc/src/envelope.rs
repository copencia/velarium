use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::error::ErrorCode;

/// The IPC protocol version this crate speaks. A request with any other
/// version is rejected with [`ErrorCode::UnsupportedVersion`].
pub const PROTOCOL_VERSION: u32 = 1;

/// Largest request id: JavaScript's `Number.MAX_SAFE_INTEGER`, so ids survive
/// a round trip through the SDK without precision loss.
pub const MAX_SAFE_ID: u64 = (1 << 53) - 1;

/// Request envelope, decoded straight from bytes so duplicate and unknown
/// fields are errors.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request<'a> {
    pub v: u32,
    pub id: u64,
    #[serde(borrow)]
    pub session: &'a str,
    #[serde(borrow)]
    pub cmd: &'a str,
    #[serde(borrow)]
    pub payload: &'a RawValue,
}

/// Used only to recover an id from a request that failed strict decoding,
/// so the client can match the error to its pending call.
#[derive(Deserialize)]
pub(crate) struct IdOnly {
    pub id: Option<u64>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'static str,
    message: &'a str,
}

#[derive(Serialize)]
struct OkResponse<'a> {
    v: u32,
    id: u64,
    ok: &'a RawValue,
}

#[derive(Serialize)]
struct ErrResponse<'a> {
    v: u32,
    id: Option<u64>,
    error: ErrorBody<'a>,
}

pub(crate) fn ok(id: u64, payload: &RawValue) -> Vec<u8> {
    serde_json::to_vec(&OkResponse {
        v: PROTOCOL_VERSION,
        id,
        ok: payload,
    })
    .expect("serializing a response cannot fail")
}

pub(crate) fn err(id: Option<u64>, code: ErrorCode, message: &str) -> Vec<u8> {
    serde_json::to_vec(&ErrResponse {
        v: PROTOCOL_VERSION,
        id,
        error: ErrorBody {
            code: code.as_str(),
            message,
        },
    })
    .expect("serializing a response cannot fail")
}
