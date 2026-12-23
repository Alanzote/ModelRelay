//! Length-prefixed JSON framing backed by `modelrelay-plugin-sdk`.
pub use modelrelay_plugin_sdk::framing::IncomingRequest as Request;
use modelrelay_plugin_sdk::framing::{self, COMPACT_MAX_FRAME};
use serde::Serialize;
use std::io::{self, Read, Write};

pub fn read(input: &mut impl Read, previous: u64) -> io::Result<Request> {
    framing::read_request(input, previous, COMPACT_MAX_FRAME)
}

pub fn reply_ok<T: Serialize>(output: &mut impl Write, id: u64, value: T) -> io::Result<()> {
    framing::write_result(output, id, value)
}

pub fn reply_rejected(output: &mut impl Write, id: u64, detail: Option<&str>) -> io::Result<()> {
    framing::write_rejected(output, id, detail)
}

pub fn progress(output: &mut impl Write, id: u64, pct: u8) -> io::Result<()> {
    framing::write_progress(output, id, pct)
}
