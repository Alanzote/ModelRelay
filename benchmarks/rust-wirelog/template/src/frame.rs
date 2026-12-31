use crate::crc32::crc32_ieee;

pub const FRAME_MAGIC: [u8; 4] = *b"WL01";
pub const FRAME_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 24;
pub const TRAILER_LEN: usize = 4;
pub const FLAG_TOMBSTONE: u8 = 0x01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub flags: u8,
    pub version: u8,
    pub stream_id: u16,
    pub timestamp_ns: u64,
    pub seq: u32,
    pub payload_len: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameView<'a> {
    pub offset: usize,
    pub header: FrameHeader,
    pub payload: &'a [u8],
    pub crc32: u32,
}

/// Encode a single `WL01` frame (header + payload + little-endian IEEE CRC-32).
pub fn encode_frame(header: &FrameHeader, payload: &[u8]) -> Vec<u8> {
    let payload_len = u32::try_from(payload.len()).expect("payload exceeds u32::MAX");
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len() + TRAILER_LEN);
    out.extend_from_slice(&FRAME_MAGIC);
    out.push(header.flags);
    out.push(header.version);
    out.extend_from_slice(&header.stream_id.to_le_bytes());
    out.extend_from_slice(&header.timestamp_ns.to_le_bytes());
    out.extend_from_slice(&header.seq.to_le_bytes());
    out.extend_from_slice(&payload_len.to_le_bytes());
    out.extend_from_slice(payload);
    let crc = crc32_ieee(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}
