Follow the ModelRelay {{version}} Architect workflow on this project (`{{dest}}`):

1. Load skill `modelrelay-architect`, verify its SHA-256 and `ModelRelay {{version}}` header, and emit `READY Architect {{version}}`.
2. Run preflight (`mr_status`, clean Git baseline check, inspect `Cargo.toml`, `src/`, and `tests/`). Keep `#![forbid(unsafe_code)]` at the crate root and keep `[dependencies]` completely empty (`std`-only, zero external crates).
3. Freeze a multi-task batch `B1` via `mr_plan` (`validate_only: false`) to implement the following modules and CLI features:
   - **Read-only audit (`T1`, `readOnly: true`):** inspect `Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/crc32.rs`, `src/frame.rs`, `src/main.rs`, and `tests/baseline.rs`, run `cargo test --offline`, and report exact integration points and wire format constants.
   - **Zero-copy TLV & stream parser (`src/tlv.rs`, `src/parser.rs`, exported from `src/lib.rs`):**
     - `wirelog::tlv`:
       - `pub fn encode_varint(value: u64, out: &mut Vec<u8>)` (unsigned LEB128).
       - `pub fn decode_varint(input: &[u8], base_offset: usize) -> Result<(u64, usize), WireError>` returning `(value, bytes_consumed)`; reject empty input with `WireError::Truncated { offset: base_offset }` and >10-byte or overflowing 10th-byte (`> 1`) varints with `WireError::InvalidVarint { offset: base_offset }`.
       - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct AttrView<'a> { pub key: &'a str, pub value: &'a [u8] }`
       - `pub fn encode_attrs<'a, I>(attrs: I) -> Vec<u8> where I: IntoIterator<Item = (&'a str, &'a [u8])>` (each entry encoded as `key_len: varint`, `val_len: varint`, `key_bytes`, `val_bytes`).
       - `pub struct AttrIter<'a>` implementing `Iterator<Item = Result<AttrView<'a>, WireError>>` and `pub fn iter_attrs(payload: &[u8], payload_offset: usize) -> AttrIter<'_>`. Use overflow-safe bounds checks (`WireError::Truncated { offset }`), validate UTF-8 keys (`WireError::InvalidUtf8 { offset }`), and fuse on error (return `None` after yielding `Err`).
     - `wirelog::parser`:
       - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum RecoveryMode { Strict, Salvage }`
       - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ParseReport<'a> { pub frames: Vec<FrameView<'a>>, pub skipped_bytes: usize, pub corrupt_frames: usize }`
       - `pub fn parse_frame<'a>(input: &'a [u8], base_offset: usize) -> Result<(FrameView<'a>, usize), WireError>` validating the 24-byte `FrameHeader` (`WL01` magic + version `1` -> else `WireError::InvalidMagic { offset: base_offset }`), overflow-safe payload + 4-byte CRC bounds (`WireError::Truncated { offset: base_offset }`), and IEEE CRC-32 (`WireError::ChecksumMismatch { offset: base_offset, expected, actual }` where `expected` is the computed IEEE CRC-32 over header+payload and `actual` is the trailer CRC-32 read from the wire).
       - `pub fn parse_stream<'a>(input: &'a [u8], mode: RecoveryMode) -> Result<ParseReport<'a>, WireError>`. In `Strict` mode return the first `Err`. In `Salvage` mode, when parsing fails at `pos`, scan forward byte-by-byte starting at `pos + 1` until `parse_frame` succeeds or EOF is reached, adding the exact skipped byte count to `skipped_bytes` and incrementing `corrupt_frames` by `1` for that corrupt gap.
   - **Trait-based filtering & deterministic compactor (`src/compactor.rs`, exported from `src/lib.rs`):**
     - `pub trait FrameFilter { fn matches(&self, frame: &FrameView<'_>) -> bool; }`
     - `pub struct StreamFilter { pub stream_id: u16 }`
     - `pub struct TimeRangeFilter { pub min_ts: Option<u64>, pub max_ts: Option<u64> }` (inclusive bounds)
     - `pub struct AttrFilter { pub key: String, pub value: Option<Vec<u8>> }` (matches iff payload parses cleanly via `iter_attrs` and contains an attribute with `key`, and if `value` is `Some(v)`, matches `attr.value == v.as_slice()`)
     - `pub struct AllFilters { pub filters: Vec<Box<dyn FrameFilter>> }` (matches iff all child filters match)
     - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct CompactionStats { pub input_frames: usize, pub output_frames: usize, pub dropped_corrupt: usize, pub deduped: usize, pub tombstoned: usize, pub skipped_bytes: usize }`
     - `pub fn compact_log(input: &[u8], mode: RecoveryMode, filter: Option<&dyn FrameFilter>) -> Result<(Vec<u8>, CompactionStats), WireError>`:
       - Parse with `parse_stream(input, mode)?` (`dropped_corrupt = report.corrupt_frames`, `skipped_bytes = report.skipped_bytes`).
       - Apply optional `filter`; `input_frames` counts parsed valid frames passing the filter.
       - If a frame's TLV payload parses cleanly and has a `"key"` attribute, deduplicate by `(frame.header.stream_id, key_bytes)` keeping the frame with greatest `(timestamp_ns, seq)` (on equal `(timestamp_ns, seq)`, keep the later frame in input order); each superseded frame increments `deduped`.
       - Any winning frame (or unkeyed frame) with `FLAG_TOMBSTONE` (`0x01`) set is omitted from output and increments `tombstoned`.
       - Sort surviving frames deterministically by `(timestamp_ns, seq, stream_id)` and re-encode with `encode_frame`.
   - **Multi-shard parallel validator & k-way merge (`src/merge.rs`, exported from `src/lib.rs`):**
     - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ShardStatus { pub shard_index: usize, pub valid_frames: usize, pub corrupt_frames: usize, pub skipped_bytes: usize, pub error: Option<String> }`
     - `pub fn validate_shards(shards: &[&[u8]], mode: RecoveryMode) -> Vec<ShardStatus>` using `std::thread::scope` to validate shards concurrently while returning statuses in `0..shards.len()` index order.
     - `pub fn merge_logs(shards: &[&[u8]], mode: RecoveryMode) -> Result<Vec<u8>, WireError>` using `std::collections::BinaryHeap` to perform a deterministic k-way merge ordered by `(timestamp_ns, seq, stream_id, shard_index, frame_index_in_shard)`.
   - **CLI & comprehensive tests (`src/main.rs`, `tests/`):**
     - Implement subcommands:
       - `validate <file> [--salvage] [--json]` (non-zero exit on strict error; `--json` outputs `{"valid_frames":...,"corrupt_frames":...,"skipped_bytes":...}`).
       - `compact <in_file> <out_file> [--salvage] [--stream <u16>] [--json]` (`--json` outputs `CompactionStats` fields).
       - `merge <out_file> <in_file>... [--salvage] [--json]` (`--json` outputs `{"shards":...,"output_frames":...}`).
       - `query <file> [--salvage] [--stream <u16>] [--min-ts <u64>] [--max-ts <u64>] [--attr <key=value>] [--json]` (`--json` outputs a JSON array of objects with `stream_id`, `timestamp_ns`, `seq`, `flags`, `payload_len`).
     - Print concise errors to stderr and exit non-zero cleanly on invalid CLI args, missing files, or strict parse errors.
     - Add thorough unit and integration tests covering TLV/varint overflow, CRC mismatch, salvage recovery, deduplication/tombstones, filters, parallel shard validation, k-way merge, and CLI subcommands. (Put `Run cargo clippy --offline --all-targets -- -D warnings and cargo test --offline` in task `facts`.)
4. Dispatch batch `B1` through one **Implementation Coordinator** (`modelrelay-coordinator` on `modelrelay/developer`) using `permit_dir`: `{{permit_dir}}`.
5. Once the Coordinator returns `DONE`, perform full independent Architect review (`mr_review`, inspect `git diff`, independently run `cargo clippy --offline --all-targets -- -D warnings` and `cargo test --offline`), close batch `B1` via `mr_close` (`action: "accept"` with explicit attestations) BEFORE committing, and commit cleanly on `main`.
