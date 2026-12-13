//! Acceptance owns the fixture expectations and inspects the wire peer's trace.
use super::*;
use crate::native::wire::random_hex;
use std::{fs, path::PathBuf};

const ARCHITECT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spikes/lmstudio-readonly/tests/fixtures/architect-sdk-native.json"
));
const DEVELOPER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spikes/lmstudio-readonly/tests/fixtures/developer-sdk-native.json"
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
fn pre_unload_and_reuse_require_same_idle_identity_and_all_fields() {
    let a = profile(ARCHITECT, 524288);
    let d = profile(DEVELOPER, 65536);
    for fault in [
        "foreign",
        "reference",
        "device",
        "multiple",
        "busy",
        "queued",
        "drift",
        "prediction",
    ] {
        for next in [&a, &d] {
            let lab = Lab::new();
            let mut s = lab.session();
            s.select(&a).unwrap();
            lab.peer.fault(fault);
            assert!(s.select(next).is_err(), "{fault}");
            assert_blocked(&mut s);
            assert!(lab.peer.resident());
            assert_eq!(lab.mutations(), ["loadModel"]);
        }
    }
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
