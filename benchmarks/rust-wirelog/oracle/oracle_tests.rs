use wirelog::compactor::{
    AllFilters, AttrFilter, FrameFilter, StreamFilter, TimeRangeFilter, compact_log,
};
use wirelog::crc32::crc32_ieee;
use wirelog::error::WireError;
use wirelog::frame::{FLAG_TOMBSTONE, FRAME_VERSION, FrameHeader, HEADER_LEN, encode_frame};
use wirelog::merge::{merge_logs, validate_shards};
use wirelog::parser::{RecoveryMode, parse_frame, parse_stream};
use wirelog::tlv::{AttrView, decode_varint, encode_attrs, encode_varint, iter_attrs};

fn make_frame(stream_id: u16, timestamp_ns: u64, seq: u32, flags: u8, payload: &[u8]) -> Vec<u8> {
    let hdr = FrameHeader {
        flags,
        version: FRAME_VERSION,
        stream_id,
        timestamp_ns,
        seq,
        payload_len: payload.len() as u32,
    };
    encode_frame(&hdr, payload)
}

#[test]
fn varint_roundtrip_and_overflow_rejection() {
    for &v in &[0u64, 1, 127, 128, 16_383, 16_384, u32::MAX as u64, u64::MAX] {
        let mut buf = Vec::new();
        encode_varint(v, &mut buf);
        let (decoded, used) = decode_varint(&buf, 100).expect("valid varint");
        assert_eq!(decoded, v);
        assert_eq!(used, buf.len());
    }

    assert_eq!(
        decode_varint(&[], 42),
        Err(WireError::Truncated { offset: 42 })
    );

    // 11 continuation bytes -> overflow
    let runaway = [0x80u8; 11];
    assert_eq!(
        decode_varint(&runaway, 7),
        Err(WireError::InvalidVarint { offset: 7 })
    );

    // 10th byte = 0x02 overflows u64 (max valid 10th byte is 0x01)
    let mut overflow10 = [0x80u8; 10];
    overflow10[9] = 0x02;
    assert_eq!(
        decode_varint(&overflow10, 9),
        Err(WireError::InvalidVarint { offset: 9 })
    );
}

#[test]
fn tlv_zero_copy_and_error_fusion() {
    let payload = encode_attrs([
        ("key", b"sensor-a".as_slice()),
        ("empty", b"".as_slice()),
        ("val", b"42.5".as_slice()),
    ]);
    let collected: Vec<AttrView<'_>> = iter_attrs(&payload, 0)
        .collect::<Result<Vec<_>, _>>()
        .expect("valid TLV");
    assert_eq!(collected.len(), 3);
    assert_eq!(collected[0], AttrView { key: "key", value: b"sensor-a" });
    assert_eq!(collected[1], AttrView { key: "empty", value: b"" });
    assert_eq!(collected[2], AttrView { key: "val", value: b"42.5" });

    // Confirm zero-copy slices borrow directly from `payload`
    let base = payload.as_ptr() as usize;
    let end = base + payload.len();
    let kptr = collected[0].key.as_ptr() as usize;
    assert!(kptr >= base && kptr < end);

    // Invalid UTF-8 key must error once and then fuse to None
    let mut bad_utf8 = Vec::new();
    encode_varint(2, &mut bad_utf8);
    encode_varint(1, &mut bad_utf8);
    bad_utf8.extend_from_slice(&[0xFF, 0xFE]);
    bad_utf8.push(b'x');
    let mut it = iter_attrs(&bad_utf8, 10);
    assert!(matches!(it.next(), Some(Err(WireError::InvalidUtf8 { .. }))));
    assert!(it.next().is_none(), "AttrIter must fuse after returning Err");

    // Overflow key_len = u64::MAX must not panic
    let mut huge = Vec::new();
    encode_varint(u64::MAX, &mut huge);
    encode_varint(0, &mut huge);
    let mut it_huge = iter_attrs(&huge, 0);
    assert!(matches!(it_huge.next(), Some(Err(WireError::Truncated { .. }))));
    assert!(it_huge.next().is_none());
}

#[test]
fn parse_frame_strict_errors_and_overflow_safety() {
    let mut bad_magic = make_frame(1, 100, 1, 0, b"abc");
    bad_magic[0] = b'X';
    assert_eq!(
        parse_frame(&bad_magic, 0),
        Err(WireError::InvalidMagic { offset: 0 })
    );

    let mut bad_ver = make_frame(1, 100, 1, 0, b"abc");
    bad_ver[5] = 2;
    assert_eq!(
        parse_frame(&bad_ver, 0),
        Err(WireError::InvalidMagic { offset: 0 })
    );

    // Huge payload_len = u32::MAX must return Truncated, never panic/wrap
    let mut huge_len = make_frame(1, 100, 1, 0, b"abc");
    huge_len[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        parse_frame(&huge_len, 12),
        Err(WireError::Truncated { offset: 12 })
    );

    // Bit-flip CRC mismatch reports exact expected/actual
    let mut bad_crc = make_frame(1, 100, 1, 0, b"abc");
    let expected = crc32_ieee(&bad_crc[..HEADER_LEN + 3]);
    let actual_flipped = expected ^ 0x0000_0001;
    let tail = bad_crc.len() - 4;
    bad_crc[tail..].copy_from_slice(&actual_flipped.to_le_bytes());
    assert_eq!(
        parse_frame(&bad_crc, 5),
        Err(WireError::ChecksumMismatch {
            offset: 5,
            expected,
            actual: actual_flipped,
        })
    );
}

#[test]
fn parse_stream_salvage_recovers_between_corrupt_regions() {
    let f1 = make_frame(1, 10, 1, 0, b"one");
    let mut bad_mid = make_frame(1, 20, 2, 0, b"bad");
    bad_mid[HEADER_LEN] ^= 0xFF; // break CRC
    let f2 = make_frame(2, 30, 3, 0, b"two");

    let mut stream = Vec::new();
    stream.extend_from_slice(b"JUNK123"); // 7 bytes prefix garbage
    stream.extend_from_slice(&f1);
    stream.extend_from_slice(&bad_mid); // corrupt middle frame
    stream.extend_from_slice(&f2);
    stream.extend_from_slice(b"TAIL!"); // 5 bytes truncated tail

    assert!(parse_stream(&stream, RecoveryMode::Strict).is_err());

    let rep = parse_stream(&stream, RecoveryMode::Salvage).expect("salvage succeeds");
    assert_eq!(rep.frames.len(), 2);
    assert_eq!(rep.frames[0].payload, b"one");
    assert_eq!(rep.frames[1].payload, b"two");
    assert_eq!(rep.corrupt_frames, 3);
    assert_eq!(rep.skipped_bytes, 7 + bad_mid.len() + 5);
}

#[test]
fn compactor_dedup_tombstones_and_trait_filters() {
    let p_a1 = encode_attrs([("key", b"k1".as_slice()), ("v", b"old".as_slice())]);
    let p_a2 = encode_attrs([("key", b"k1".as_slice()), ("v", b"new".as_slice())]);
    let p_a3 = encode_attrs([("key", b"k1".as_slice()), ("v", b"tie-later".as_slice())]);
    let p_s2 = encode_attrs([("key", b"k1".as_slice()), ("v", b"other-stream".as_slice())]);
    let p_dead = encode_attrs([("key", b"k2".as_slice()), ("v", b"alive".as_slice())]);
    let p_tomb = encode_attrs([("key", b"k2".as_slice())]);
    let p_resurrect_tomb = encode_attrs([("key", b"k3".as_slice())]);
    let p_resurrect_live = encode_attrs([("key", b"k3".as_slice()), ("v", b"reborn".as_slice())]);

    let mut raw = Vec::new();
    raw.extend_from_slice(&make_frame(1, 200, 1, 0, &p_a2));
    raw.extend_from_slice(&make_frame(1, 100, 1, 0, &p_a1)); // older -> deduped
    raw.extend_from_slice(&make_frame(1, 200, 1, 0, &p_a3)); // exact tie -> wins over p_a2
    raw.extend_from_slice(&make_frame(2, 150, 1, 0, &p_s2)); // same key on stream 2 -> kept
    raw.extend_from_slice(&make_frame(1, 110, 1, 0, &p_dead)); // superseded by tombstone
    raw.extend_from_slice(&make_frame(1, 120, 1, FLAG_TOMBSTONE, &p_tomb)); // tombstones k2
    raw.extend_from_slice(&make_frame(1, 50, 1, FLAG_TOMBSTONE, &p_resurrect_tomb)); // older tomb
    raw.extend_from_slice(&make_frame(1, 60, 1, 0, &p_resurrect_live)); // newer live -> survives
    raw.extend_from_slice(&make_frame(1, 300, 1, 0, b"unkeyed-raw")); // unkeyed -> survives

    let (compacted, stats) = compact_log(&raw, RecoveryMode::Strict, None).expect("compact ok");
    assert_eq!(stats.input_frames, 9);
    assert_eq!(stats.output_frames, 4);
    assert_eq!(stats.deduped, 4);
    assert_eq!(stats.tombstoned, 1);
    assert_eq!(stats.dropped_corrupt, 0);

    let parsed = parse_stream(&compacted, RecoveryMode::Strict).expect("re-parse compacted");
    let order: Vec<(u64, u16)> = parsed
        .frames
        .iter()
        .map(|f| (f.header.timestamp_ns, f.header.stream_id))
        .collect();
    assert_eq!(order, vec![(60, 1), (150, 2), (200, 1), (300, 1)]);
    assert_eq!(parsed.frames[2].payload, p_a3.as_slice());

    // Composable trait filters
    let all = AllFilters {
        filters: vec![
            Box::new(StreamFilter { stream_id: 1 }),
            Box::new(TimeRangeFilter {
                min_ts: Some(100),
                max_ts: Some(250),
            }),
            Box::new(AttrFilter {
                key: "v".to_owned(),
                value: Some(b"tie-later".to_vec()),
            }),
        ],
    };
    let matches: Vec<_> = parsed
        .frames
        .iter()
        .filter(|f| all.matches(f))
        .collect();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].header.timestamp_ns, 200);
}

#[test]
fn parallel_validate_shards_and_kway_merge() {
    let s0 = [
        make_frame(1, 10, 1, 0, b"s0-a"),
        make_frame(1, 30, 1, 0, b"s0-b"),
    ]
    .concat();
    let s1 = [
        make_frame(1, 10, 1, 0, b"s1-tie"),
        make_frame(2, 20, 1, 0, b"s1-mid"),
    ]
    .concat();
    let mut s2_bad = make_frame(3, 15, 1, 0, b"broken");
    s2_bad[0] = b'Z';

    let statuses_strict = validate_shards(&[&s0, &s1, &s2_bad], RecoveryMode::Strict);
    assert_eq!(statuses_strict.len(), 3);
    assert_eq!(statuses_strict[0].shard_index, 0);
    assert_eq!(statuses_strict[0].valid_frames, 2);
    assert!(statuses_strict[0].error.is_none());
    assert_eq!(statuses_strict[1].shard_index, 1);
    assert_eq!(statuses_strict[1].valid_frames, 2);
    assert!(statuses_strict[2].error.is_some());

    let statuses_salvage = validate_shards(&[&s0, &s1, &s2_bad], RecoveryMode::Salvage);
    assert!(statuses_salvage[2].error.is_none());
    assert_eq!(statuses_salvage[2].valid_frames, 0);
    assert_eq!(statuses_salvage[2].corrupt_frames, 1);

    let merged = merge_logs(&[&s0, &s1], RecoveryMode::Strict).expect("merge ok");
    let rep = parse_stream(&merged, RecoveryMode::Strict).expect("parse merged");
    let payloads: Vec<&[u8]> = rep.frames.iter().map(|f| f.payload).collect();
    assert_eq!(
        payloads,
        vec![
            b"s0-a".as_slice(),
            b"s1-tie".as_slice(),
            b"s1-mid".as_slice(),
            b"s0-b".as_slice(),
        ]
    );
}
