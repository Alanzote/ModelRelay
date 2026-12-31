# wirelog

Zero-dependency (`std`-only, `#![forbid(unsafe_code)]`) Rust binary telemetry log engine.

## Binary Frame Format (`WL01`)

Every frame consists of a 24-byte little-endian header, a variable-length payload, and a 4-byte little-endian IEEE CRC-32 (`0xEDB8_8320`) computed over the header and payload:

| Offset | Size | Field | Notes |
| --- | --- | --- | --- |
| `0..4` | 4 | `magic` | ASCII `b"WL01"` |
| `4` | 1 | `flags` | Bit `0x01` = `FLAG_TOMBSTONE` |
| `5` | 1 | `version` | Must be `1` |
| `6..8` | 2 | `stream_id` | `u16` little-endian |
| `8..16` | 8 | `timestamp_ns` | `u64` little-endian |
| `16..20` | 4 | `seq` | `u32` little-endian |
| `20..24` | 4 | `payload_len` | `u32` little-endian |
| `24..24+N` | `N` | `payload` | Raw or LEB128 TLV attributes |
| `24+N..28+N` | 4 | `crc32` | `u32` LE IEEE CRC-32 over `[0..24+N]` |
