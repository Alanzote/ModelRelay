use wirelog::crc32::crc32_ieee;
use wirelog::frame::{FRAME_MAGIC, FRAME_VERSION, FrameHeader, HEADER_LEN, TRAILER_LEN, encode_frame};

#[test]
fn crc32_standard_vector() {
    assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
}

#[test]
fn encode_frame_layout_and_crc() {
    let hdr = FrameHeader {
        flags: 0,
        version: FRAME_VERSION,
        stream_id: 7,
        timestamp_ns: 1_700_000_000,
        seq: 42,
        payload_len: 5,
    };
    let bytes = encode_frame(&hdr, b"hello");
    assert_eq!(bytes.len(), HEADER_LEN + 5 + TRAILER_LEN);
    assert_eq!(&bytes[0..4], &FRAME_MAGIC);
    let expected_crc = crc32_ieee(&bytes[..HEADER_LEN + 5]);
    let actual_crc = u32::from_le_bytes(bytes[HEADER_LEN + 5..].try_into().unwrap());
    assert_eq!(actual_crc, expected_crc);
}
