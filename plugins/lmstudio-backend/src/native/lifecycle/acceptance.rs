//! Acceptance owns the fixture expectations and inspects the wire peer's trace.
use super::*;
use crate::native::wire::random_hex;
use serde_json::json;
use std::{fs, path::PathBuf};

const ARCHITECT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/fixtures/architect-sdk-native.json"
));
const DEVELOPER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/fixtures/developer-sdk-native.json"
));

fn profile(native: &str, context: u32) -> Profile {
    let mut load: Value = serde_json::from_str(native).unwrap();
    let fields = load["fields"].as_array_mut().unwrap();
    assert_eq!(fields.len(), 39);
    fields.push(json!({"key":"llm.load.llama.cpuThreadPoolSize","value":8}));
    let prediction: Vec<_> = (0..9)
        .map(|i| json!({"key":format!("prediction.{i}"),"value":i}))
        .collect();
    let profile = Profile::parse(
        &json!({"model":"synthetic/model","context":context,
 "settings":{"load":load,"prediction":{"fields":prediction}}})
        .to_string(),
    )
    .unwrap();
    assert_eq!((profile.load.len(), profile.prediction.len()), (40, 9));
    profile
}

struct Lab {
    peer: Peer,
    path: PathBuf,
}
impl Lab {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local");
        fs::create_dir_all(&root).unwrap();
        let path = root.join(format!("test-lifecycle-{}.log", random_hex()));
        let mut file = File::create_new(&path).unwrap();
        file.write_all(b"start\n").unwrap();
        file.sync_all().unwrap();
        Self {
            peer: Peer::new(),
            path,
        }
    }
    fn session(&self) -> Controller<'_> {
        Controller::open(&self.peer, &self.path).unwrap()
    }
    fn mutations(&self) -> Vec<String> {
        self.peer
            .calls()
            .into_iter()
            .filter(|s| matches!(s.as_str(), "loadModel" | "unloadModel"))
            .collect()
    }
    fn records(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        fs::remove_file(&self.path).unwrap()
    }
}

fn assert_blocked(s: &mut Controller<'_>) {
    assert!(matches!(s.state, State::Blocked));
    assert!(s.unload().is_err());
}

#[test]
fn exact_profiles_switch_and_reuse_then_clean_reconnect() {
    let a = profile(ARCHITECT, 524288);
    let d = profile(DEVELOPER, 65536);
    let lab = Lab::new();
    let mut s = lab.session();
    assert_eq!(s.select(&a), Ok(Change::Loaded));
    assert!(lab.peer.resident());
    let State::Owned(first) = &s.state else {
        panic!()
    };
    let first_reference = first.identity.reference.clone();
    assert_eq!(s.select(&a), Ok(Change::Reused));
    assert_eq!(s.select(&d), Ok(Change::Switched));
    assert_eq!(s.select(&d), Ok(Change::Reused));
    assert_eq!(s.select(&a), Ok(Change::Switched));
    let State::Owned(last) = &s.state else {
        panic!()
    };
    assert_ne!(first_reference, last.identity.reference);
    s.unload().unwrap();
    assert!(!lab.peer.resident());
    drop(s);
    assert_eq!(lab.mutations(), ["loadModel", "unloadModel"].repeat(3));
    assert_eq!(
        lab.records(),
        format!("start\n{}", "load\nverified\nunload\nempty\n".repeat(3))
    );
    let s = lab.session();
    assert!(matches!(s.state, State::Empty));
    assert!(s.observed.is_none());
}

#[test]
fn wait_idle_polls_until_settled_and_enforces_pre_start_confirmation_dwell() {
    let d = profile(DEVELOPER, 65536);
    let lab = Lab::new();
    let mut s = lab.session();
    assert_eq!(s.select(&d), Ok(Change::Loaded));

    // 1. Streaming cancel: generating -> generating -> idle settles on poll 3.
    lab.peer
        .set_processing_sequence([("generating", 0), ("generating", 0), ("idle", 0)]);
    let (_ms, polls) = s.wait_idle(5_000, 1, 0).unwrap();
    assert_eq!(polls, 3);
    assert!(matches!(s.state, State::Owned(_)));

    // 2. Pre-start race: transient idle -> processingPrompt -> idle -> idle
    // requires two consecutive idle checks separated by dwell_ms.
    lab.peer.set_processing_sequence([
        ("idle", 0),
        ("processingPrompt", 0),
        ("idle", 0),
        ("idle", 0),
    ]);
    let (ms, polls) = s.wait_idle(5_000, 2, 50).unwrap();
    assert_eq!(polls, 4);
    assert!(ms >= 50);
    assert!(matches!(s.state, State::Owned(_)));

    // 3. Still cleans up normally afterwards.
    s.unload().unwrap();
    assert!(!lab.peer.resident());
}

#[test]
fn wait_idle_fails_closed_on_timeout_and_config_drift() {
    let d = profile(DEVELOPER, 65536);
    // Timeout while backend stays generating -> fails closed with sanitized detail.
    let lab = Lab::new();
    let mut s = lab.session();
    assert_eq!(s.select(&d), Ok(Change::Loaded));
    lab.peer.fault("busy");
    let err = s.wait_idle(250, 1, 0).unwrap_err().unwrap();
    assert!(
        err.contains("cancel settle timed out") && err.contains("status=generating"),
        "unexpected timeout detail: {err}"
    );
    assert_blocked(&mut s);

    // Load config drift during cancel settle -> fails closed with key-only drift detail.
    let lab = Lab::new();
    let mut s = lab.session();
    assert_eq!(s.select(&d), Ok(Change::Loaded));
    lab.peer.fault("drift");
    let err = s.wait_idle(2_000, 1, 0).unwrap_err().unwrap();
    assert!(
        err.contains("load config drift") && err.contains("llm.load.contextLength"),
        "unexpected drift detail: {err}"
    );
    assert_blocked(&mut s);
}

#[test]
fn pre_unload_and_reuse_require_same_idle_identity_and_all_fields() {
    let a = profile(ARCHITECT, 524288);
    let d = profile(DEVELOPER, 65536);
    for (fault, expected_fragment, forbidden) in [
        ("foreign", "resident identifier changed", "other-"),
        ("reference", "resident instance changed", "replacement"),
        ("device", "resident device changed", "other-device"),
        ("multiple", "multiple residents loaded (2)", "ref-"),
        (
            "busy",
            "backend not idle (status=generating, queued=0)",
            "ref-",
        ),
        ("queued", "backend not idle (status=idle, queued=1)", "ref-"),
        (
            "drift",
            "load config drift (40 vs 40 fields): changed llm.load.contextLength",
            "524289",
        ),
        (
            "prediction",
            "prediction config drift (9 vs 9 fields): changed prediction.0",
            "99",
        ),
    ] {
        for next in [&a, &d] {
            let lab = Lab::new();
            let mut s = lab.session();
            s.select(&a).unwrap();
            lab.peer.fault(fault);
            let err = s.select(next).expect_err(fault);
            let detail = err.expect("expected content-free detail");
            assert!(
                detail.contains(expected_fragment),
                "{fault}: expected {expected_fragment:?} in {detail:?}"
            );
            assert!(
                !detail.contains(forbidden),
                "{fault}: leaked {forbidden:?} in {detail:?}"
            );
            assert_blocked(&mut s);
            assert!(lab.peer.resident());
            assert_eq!(lab.mutations(), ["loadModel"]);
        }
    }
}

#[test]
fn config_drift_diff_reports_sanitized_keys_without_values() {
    let mut expected = BTreeMap::new();
    for i in 0..9 {
        expected.insert(format!("prediction.{i}"), json!(i));
    }
    let mut actual = expected.clone();
    actual.insert(
        "llm.prediction.repeatPenalty".into(),
        json!({"checked": true, "value": 1.1, "secret": "NEVER_LEAK"}),
    );
    let msg = describe_config_drift("prediction", &actual, &expected);
    assert_eq!(
        msg,
        "prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
    );
    assert!(!msg.contains("NEVER_LEAK"));
    assert!(!msg.contains("1.1"));

    let empty = BTreeMap::new();
    let missing = describe_config_drift("prediction", &empty, &expected);
    assert_eq!(
        missing,
        "prediction config drift (0 vs 9 fields): missing prediction.0, prediction.1, prediction.2 (+6 more)"
    );

    let mut dirty = expected.clone();
    dirty.insert("bad key\nwith\x1bcontrol".into(), json!("SECRET_VAL"));
    dirty.insert("prediction.0".into(), json!("ANOTHER_SECRET"));
    dirty.remove("prediction.8");
    let combined = describe_config_drift("prediction", &dirty, &expected);
    assert!(combined.contains("extra <invalid-key>"));
    assert!(combined.contains("missing prediction.8"));
    assert!(combined.contains("changed prediction.0"));
    assert!(!combined.contains("SECRET_VAL"));
    assert!(!combined.contains("ANOTHER_SECRET"));
    assert!(combined.len() <= MAX_DETAIL_LEN);
}

#[test]
fn framing_reply_rejected_omits_detail_when_none() {
    let mut buf = Vec::new();
    crate::framing::reply_rejected(&mut buf, 3, None).unwrap();
    let n = u32::from_be_bytes(buf[..4].try_into().unwrap()) as usize;
    let body: Value = serde_json::from_slice(&buf[4..4 + n]).unwrap();
    assert_eq!(body, json!({"id": 3, "error": "rejected"}));

    buf.clear();
    crate::framing::reply_rejected(&mut buf, 4, Some("prediction config drift")).unwrap();
    let n = u32::from_be_bytes(buf[..4].try_into().unwrap()) as usize;
    let body: Value = serde_json::from_slice(&buf[4..4 + n]).unwrap();
    assert_eq!(
        body,
        json!({"id": 4, "error": "rejected", "detail": "prediction config drift"})
    );
}

#[test]
fn failed_load_never_creates_a_receipt_or_replays() {
    let a = profile(ARCHITECT, 524288);
    for fault in [
        "lost-load",
        "lost-close",
        "duplicate-success",
        "wrong-model",
        "wrong-success",
        "early-close",
        "bad-progress",
        "wrong-id",
        "drift",
        "prediction",
        "multiple",
        "device",
        "busy",
        "reference",
    ] {
        let lab = Lab::new();
        lab.peer.fault(fault);
        let mut s = lab.session();
        assert!(s.select(&a).is_err(), "{fault}");
        assert_blocked(&mut s);
        drop(s);
        assert!(lab.peer.resident());
        assert_eq!(lab.records(), "start\nload\n");
        lab.peer.fault("");
        let mut restarted = lab.session();
        assert!(restarted.observed.is_some());
        assert_blocked(&mut restarted);
        assert!(restarted.select(&a).is_err());
        assert_eq!(lab.mutations(), ["loadModel"]);
    }
}

#[test]
fn ambiguous_unload_stays_blocked_even_if_later_empty() {
    let a = profile(ARCHITECT, 524288);
    let d = profile(DEVELOPER, 65536);
    for mode in ["lost-unload", "bad-ack", "stuck"] {
        let lab = Lab::new();
        let mut s = lab.session();
        s.select(&a).unwrap();
        lab.peer.fault(mode);
        assert!(s.select(&d).is_err());
        assert_blocked(&mut s);
        drop(s);
        assert_eq!(lab.records(), "start\nload\nverified\nunload\n");
        lab.peer.fault("");
        let mut restarted = lab.session();
        assert_eq!(restarted.observed.is_some(), mode == "stuck");
        assert_blocked(&mut restarted);
        assert!(restarted.select(&d).is_err());
        assert_eq!(lab.mutations(), ["loadModel", "unloadModel"]);
    }
}

#[test]
fn matching_resident_does_not_restore_connection_scoped_ownership() {
    let d = profile(DEVELOPER, 65536);
    let lab = Lab::new();
    let mut s = lab.session();
    s.select(&d).unwrap();
    assert!(Controller::open(&lab.peer, &lab.path).is_err());
    drop(s);
    let before = lab.peer.calls().len();
    let mut restarted = lab.session();
    assert_eq!(
        &lab.peer.calls()[before..],
        [
            "listLoaded",
            "getLoadConfig",
            "getBasePredictionConfig",
            "listLoaded"
        ]
    );
    assert!(restarted.select(&d).is_err());
    assert_blocked(&mut restarted);
    assert_eq!(lab.mutations(), ["loadModel"]);
}

#[test]
fn torn_or_invalid_history_cannot_enable_loading() {
    let a = profile(ARCHITECT, 524288);
    for suffix in [
        "lo",
        "load\nverified\nunload\nempt",
        "empty\n",
        "load\nempty\n",
    ] {
        let lab = Lab::new();
        fs::write(&lab.path, format!("start\n{suffix}")).unwrap();
        let mut s = lab.session();
        assert!(s.select(&a).is_err());
        assert_blocked(&mut s);
        assert!(lab.mutations().is_empty());
    }
}

#[test]
fn failed_intent_write_stops_before_the_wire() {
    let a = profile(ARCHITECT, 524288);
    for releasing in [false, true] {
        let lab = Lab::new();
        let mut session = lab.session();
        if releasing {
            session.select(&a).unwrap();
        }
        let before = lab.mutations();
        // Keep the original exclusive lock. Force writes to a read-only handle.
        let original = std::mem::replace(&mut session.journal.0, File::open(&lab.path).unwrap());
        if releasing {
            assert!(session.unload().is_err());
        } else {
            assert!(session.select(&a).is_err());
        }
        assert_blocked(&mut session);
        assert_eq!(lab.mutations(), before);
        assert_eq!(lab.peer.resident(), releasing);
        drop(original);
    }
}

#[test]
fn backend_reset_cannot_turn_a_stale_receipt_into_an_automatic_reload() {
    let d = profile(DEVELOPER, 65536);
    let lab = Lab::new();
    let mut session = lab.session();
    session.select(&d).unwrap();
    lab.peer.reset_backend();
    assert!(session.select(&d).is_err());
    assert_blocked(&mut session);
    drop(session);
    let mut restarted = lab.session();
    assert!(restarted.observed.is_none());
    assert!(restarted.select(&d).is_err());
    assert_blocked(&mut restarted);
    assert_eq!(lab.mutations(), ["loadModel"]);
}

#[test]
fn missing_or_mismatched_model_load_reports_actionable_content_free_detail() {
    let a = profile(ARCHITECT, 524288);
    for (fault, expected, forbidden) in [
        (
            "wrong-model",
            "configured model not found as expected in LM Studio (resolved model key mismatch; check LM Studio and relay.json)",
            "other",
        ),
        (
            "load-error",
            "configured model not found or could not be loaded in LM Studio (check LM Studio and relay.json)",
            "secret-backend-error",
        ),
    ] {
        let lab = Lab::new();
        let mut s = lab.session();
        lab.peer.fault(fault);
        let err = s.select(&a).unwrap_err();
        let msg = err.as_deref().unwrap_or("");
        assert_eq!(msg, expected, "fault={fault}");
        assert!(!msg.contains(forbidden), "fault={fault} leaked {forbidden}");
        assert!(
            !msg.contains("synthetic/model"),
            "fault={fault} leaked configured model key"
        );
        assert_blocked(&mut s);
    }
}
