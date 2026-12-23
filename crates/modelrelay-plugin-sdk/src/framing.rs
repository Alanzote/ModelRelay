//! Length-prefixed JSON stdio wire framing shared across host and plugins.
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::io::{self, Read, Write};

pub const DEFAULT_MAX_FRAME: usize = 2 * 1024 * 1024;
pub const COMPACT_MAX_FRAME: usize = 65_536;

/// Outgoing host-to-plugin JSON-RPC-like request envelope.
#[derive(Serialize)]
pub struct OutgoingRequest<'a, P: Serialize> {
    pub id: u64,
    pub method: &'a str,
    pub params: P,
}

/// Incoming plugin-side request envelope with raw params for typed method dispatch.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomingRequest {
    pub id: u64,
    pub method: String,
    pub params: Box<RawValue>,
}

/// Outgoing plugin-to-host typed success reply envelope.
#[derive(Serialize)]
pub struct SuccessReply<T: Serialize> {
    pub id: u64,
    pub result: T,
}

/// Outgoing plugin-to-host content-free rejection envelope (`detail` omitted when `None`).
#[derive(Serialize)]
pub struct ErrorReply<'a> {
    pub id: u64,
    pub error: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<&'a str>,
}

/// Outgoing plugin-to-host bounded load progress envelope (`0..=100`).
#[derive(Serialize)]
pub struct ProgressFrame {
    pub id: u64,
    pub progress: u8,
}

/// Incoming host-side reply envelope supporting typed result or optional detail error.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomingReply {
    pub id: u64,
    pub result: Option<Box<RawValue>>,
    pub error: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

pub fn read_request(
    input: &mut impl Read,
    previous: u64,
    max_frame: usize,
) -> io::Result<IncomingRequest> {
    let mut header = [0u8; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if size == 0 || size > max_frame {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame size"));
    }
    let mut body = vec![0u8; size];
    input.read_exact(&mut body)?;
    let req: IncomingRequest = serde_json::from_slice(&body)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "json"))?;
    if req.id <= previous {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "sequence"));
    }
    Ok(req)
}

pub fn write_frame<T: Serialize>(output: &mut impl Write, payload: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec(payload)?;
    let size = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame overflow"))?;
    output.write_all(&size.to_be_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

pub fn write_result<T: Serialize>(output: &mut impl Write, id: u64, result: T) -> io::Result<()> {
    write_frame(output, &SuccessReply { id, result })
}

pub fn write_rejected(output: &mut impl Write, id: u64, detail: Option<&str>) -> io::Result<()> {
    write_frame(
        output,
        &ErrorReply {
            id,
            error: "rejected",
            detail,
        },
    )
}

pub fn write_progress(output: &mut impl Write, id: u64, progress: u8) -> io::Result<()> {
    write_frame(output, &ProgressFrame { id, progress })
}
