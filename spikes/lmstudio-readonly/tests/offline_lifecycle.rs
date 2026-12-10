use modelrelay_lmstudio_readonly_protocol_spike::{offline_lifecycle::*, profile};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const ARCHITECT: &[u8] = include_bytes!("../../../reference/lmstudio/qwen4-q6-512k.load.json");
const DEVELOPER: &[u8] = include_bytes!("../../../reference/lmstudio/qwen4-q6-64k.load.json");
fn config() -> Value {
    validated().native().clone()
}
fn validated() -> profile::ValidatedProfile {
    profile::ValidatedProfile::with_supplement(DEVELOPER, profile::LoadSupplement::EightCpuThreads)
        .unwrap()
}
fn identity() -> Identity {
    Identity {
        model_key: "synthetic/alternate-model".into(),
        identifier: "temporary-test".into(),
        instance_reference: "opaque-instance-27".into(),
    }
}
fn info() -> Value {
    let i = identity();
    json!({"type":"llm","modelKey":i.model_key,"identifier":i.identifier,"instanceReference":i.instance_reference,"deviceIdentifier":null})
}
fn observation(now: Instant, loaded: bool) -> Observation {
    Observation {
        generation: "backend-epoch-7".into(),
        observed_at: now,
        residents: if loaded {
            vec![(identity(), config())]
        } else {
            vec![]
        },
        exclusive_use: true,
        residency_known: true,
    }
}
fn experiment() -> Experiment {
    Experiment::new("backend-epoch-7".into(), vec!["temporary-test".into()])
}
fn send(e: &mut Experiment, v: Value, now: Instant) -> Result<(), Failure> {
    e.receive(&serde_json::to_vec(&v).unwrap(), now)
}
fn started(now: Instant) -> Experiment {
    let mut e = experiment();
    let request = e
        .draft_load(
            &identity().model_key,
            &identity().identifier,
            &validated(),
            &observation(now, false),
            now,
        )
        .unwrap();
    assert_eq!(
        request,
        json!({"type":"channelCreate","endpoint":"loadModel","channelId":0,"creationParameter":{"modelKey":"synthetic/alternate-model","identifier":"temporary-test","loadConfigStack":{"layers":[{"layerName":"apiOverride","config":config()}]}}})
    );
    e
}
fn succeeded(now: Instant) -> Experiment {
    let mut e = started(now);
    send(&mut e,json!({"type":"channelSend","channelId":0,"message":{"type":"resolved","info":{"modelKey":identity().model_key}}}),now).unwrap();
    send(
        &mut e,
        json!({"type":"channelSend","channelId":0,"message":{"type":"progress","progress":0.5}}),
        now,
    )
    .unwrap();
    send(
        &mut e,
        json!({"type":"channelSend","channelId":0,"message":{"type":"success","info":info()}}),
        now,
    )
    .unwrap();
    assert_eq!(e.status(), Status::Loading);
    send(&mut e, json!({"type":"channelClose","channelId":0}), now).unwrap();
    assert_eq!(e.status(), Status::VerifyLoad);
    e
}
fn owned(now: Instant) -> Experiment {
    let mut e = succeeded(now);
    e.verify(&observation(now, true), now).unwrap();
    assert_eq!(e.status(), Status::Owned);
    e
}
fn idle(now: Instant) -> Activity {
    Activity::ProvenIdle {
        generation: "backend-epoch-7".into(),
        instance_reference: identity().instance_reference,
        observed_at: now,
    }
}

#[test]
fn complete_profiles_match_independent_stored_sdk_oracle() {
    for (input, golden) in [
        (
            ARCHITECT,
            include_bytes!("fixtures/architect-sdk-native.json").as_slice(),
        ),
        (
            DEVELOPER,
            include_bytes!("fixtures/developer-sdk-native.json").as_slice(),
        ),
    ] {
        let native = profile::convert(input).unwrap();
        let golden: Value = serde_json::from_slice(golden).unwrap();
        assert!(profile::compare(&golden, &native).unwrap().exact());
        assert_eq!(native["fields"].as_array().unwrap().len(), 39);
        assert!(
            !profile::native_map(&native)
                .unwrap()
                .contains_key("llm.load.llama.cpuThreadPoolSize")
        );
        let public: Value = serde_json::from_slice(input).unwrap();
        assert_eq!(
            profile::native_map(&native).unwrap()["llm.load.promptTemplate"],
            public["promptTemplate"]
        );
        assert_eq!(
            profile::native_map(&native).unwrap()["llm.load.llama.argumentsOverride"],
            public["llamaCppArgumentsOverride"]
        );
    }
}

#[test]
fn invalid_profile_types_ranges_and_unknown_nested_options_fail() {
    let base: Value = serde_json::from_slice(DEVELOPER).unwrap();
    for (key, value) in [
        ("autoFit", json!(true)),
        ("contextLength", json!(0)),
        ("contextLength", json!(1.5)),
        ("physicalBatchSize", json!("2560")),
        ("maxParallelPredictions", json!(-1)),
        ("contextCheckpoints", json!(-1)),
        ("flashAttention", json!(null)),
        ("seed", json!(true)),
        ("llamaKCacheQuantizationType", json!("unknown")),
        ("speculativeDraftMtp", json!(true)),
        ("speculativeDraftMinContinueProbability", json!(1.1)),
        ("futureHardwareOption", json!(true)),
    ] {
        let mut p = base.clone();
        p[key] = value;
        assert!(
            profile::convert(&serde_json::to_vec(&p).unwrap()).is_err(),
            "{key}"
        );
    }
    for (pointer, value) in [
        ("/gpu/ratio", json!(1.1)),
        ("/gpu/numCpuExpertLayersRatio", json!(-0.1)),
        ("/gpu/disabledGpus", json!([0])),
        ("/gpu/splitStrategy", json!(7)),
        ("/promptTemplate/jinjaPromptTemplate/template", json!(false)),
        (
            "/llamaCppArgumentsOverride/overrideParameters/0/value",
            json!(0),
        ),
    ] {
        let mut p = base.clone();
        *p.pointer_mut(pointer).unwrap() = value;
        assert!(
            profile::convert(&serde_json::to_vec(&p).unwrap()).is_err(),
            "{pointer}"
        );
    }
    for parent in ["gpu", "promptTemplate", "llamaCppArgumentsOverride"] {
        let mut p = base.clone();
        p[parent]["unknown"] = json!(1);
        assert!(profile::convert(&serde_json::to_vec(&p).unwrap()).is_err());
    }
    let mut duplicate = String::from_utf8(DEVELOPER.to_vec()).unwrap();
    duplicate = duplicate.replacen('{', "{\"autoFit\":false,", 1);
    assert!(profile::convert(duplicate.as_bytes()).is_err());
}

#[test]
fn native_comparison_is_unordered_exact_and_discloses_additional_fields() {
    let native = config();
    let mut actual = native.clone();
    actual["fields"].as_array_mut().unwrap().reverse();
    assert!(profile::compare(&native, &actual).unwrap().exact());
    actual["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key":"new.hardware","value":{"checked":true,"value":8}}));
    let comparison = profile::compare(&native, &actual).unwrap();
    assert!(!comparison.exact());
    assert_eq!(
        comparison.additional_backend_unclassified["new.hardware"],
        json!({"checked":true,"value":8})
    );
    let mut duplicated = native.clone();
    duplicated["fields"]
        .as_array_mut()
        .unwrap()
        .push(native["fields"][0].clone());
    assert!(profile::compare(&native, &duplicated).is_err());
    let mut changed = native.clone();
    changed["fields"][0]["value"] = json!("different");
    assert_eq!(
        profile::compare(&native, &changed).unwrap().different.len(),
        1
    );
    let mut missing = native.clone();
    missing["fields"].as_array_mut().unwrap().pop();
    assert_eq!(
        profile::compare(&native, &missing).unwrap().missing.len(),
        1
    );
}

#[test]
fn alternate_model_load_requires_success_close_and_complete_verification() {
    let now = Instant::now();
    let mut e = owned(now);
    let request = e
        .draft_unload(&observation(now, true), &idle(now), now)
        .unwrap();
    assert_eq!(
        request,
        json!({"type":"rpcCall","endpoint":"unloadModel","callId":1,"parameter":{"identifier":"temporary-test"}})
    );
    send(&mut e, json!({"type":"rpcResult","callId":1}), now).unwrap();
    assert_eq!(e.status(), Status::VerifyEmpty);
    e.verify(&observation(now, false), now).unwrap();
    assert_eq!(e.status(), Status::Empty);
}

#[test]
fn success_is_not_ownership_and_mismatched_verification_blocks() {
    let now = Instant::now();
    let mut e = succeeded(now);
    assert_eq!(
        e.draft_unload(&observation(now, true), &idle(now), now),
        Err(Failure::State)
    );
    for mode in 0..6 {
        let mut e = succeeded(now);
        let mut o = observation(now, true);
        match mode {
            0 => o.residents.clear(),
            1 => o.residents.push((identity(), config())),
            2 => o.residents[0].0.instance_reference = "different".into(),
            3 => o.residents[0].1["fields"][0]["value"] = json!("different"),
            4 => o.residents[0].1["fields"]
                .as_array_mut()
                .unwrap()
                .push(json!({"key":"additional.backend.hardware","value":8})),
            _ => o.observed_at = now - Duration::from_millis(1),
        };
        assert!(e.verify(&o, now).is_err());
        assert_eq!(e.status(), Status::Blocked);
    }
}

#[test]
fn unknown_residency_friendly_identifier_and_stale_receipt_never_authorize_unload() {
    let now = Instant::now();
    let mut fresh = experiment();
    assert_eq!(
        fresh.draft_unload(&observation(now, true), &idle(now), now),
        Err(Failure::State)
    );
    for mode in 0..8 {
        let mut e = owned(now);
        let mut o = observation(now, true);
        match mode {
            0 => o.generation = "restarted-backend".into(),
            1 => o.residency_known = false,
            2 => o.residents.push((identity(), config())),
            3 => o.residents[0].0.instance_reference = "stale-reference".into(),
            4 => o.residents[0].0.model_key = "other-model".into(),
            5 => o.exclusive_use = false,
            6 => o.observed_at = now - Duration::from_secs(2),
            _ => o.residents[0].1["fields"][0]["value"] = json!(false),
        };
        assert!(e.draft_unload(&o, &idle(now), now).is_err(), "mode {mode}");
        assert_eq!(e.status(), Status::Blocked);
    }
}

#[test]
fn active_unknown_and_unbound_idle_proofs_block() {
    let now = Instant::now();
    for a in [
        Activity::Active,
        Activity::Unknown,
        Activity::ProvenIdle {
            generation: "old".into(),
            instance_reference: identity().instance_reference,
            observed_at: now,
        },
        Activity::ProvenIdle {
            generation: "backend-epoch-7".into(),
            instance_reference: "other".into(),
            observed_at: now,
        },
        Activity::ProvenIdle {
            generation: "backend-epoch-7".into(),
            instance_reference: identity().instance_reference,
            observed_at: now - Duration::from_millis(1),
        },
    ] {
        let mut e = owned(now);
        assert_eq!(
            e.draft_unload(&observation(now, true), &a, now),
            Err(Failure::Idle)
        );
        assert_eq!(e.status(), Status::Blocked);
    }
}

#[test]
fn malformed_correlation_channel_error_and_ambiguous_resolution_are_terminal() {
    let now = Instant::now();
    let faults = vec![
        json!({"type":"channelSend","channelId":3,"message":{"type":"progress","progress":0.1}}),
        json!({"type":"channelError","channelId":0,"error":{"secret":"must not escape"}}),
        json!({"type":"channelClose","channelId":0}),
        json!({"type":"channelSend","channelId":0,"message":{"type":"resolved","info":{"modelKey":identity().model_key},"ambiguous":["other"]}}),
        json!({"type":"channelSend","channelId":0,"message":{"type":"progress","progress":2}}),
        json!({"type":"channelAck","channelId":0,"ackId":1}),
        json!({"type":"channelSend","channelId":0,"message":{"type":"success","info":info()}}),
        json!({"type":"rpcResult","callId":0}),
    ];
    for f in faults {
        let mut e = started(now);
        assert!(send(&mut e, f, now).is_err());
        assert_eq!(e.status(), Status::Blocked);
        assert!(
            e.draft_load(
                "another",
                "temporary-test",
                &validated(),
                &observation(now, false),
                now
            )
            .is_err()
        );
    }
    for bytes in [
        b"not JSON".as_slice(),
        br#"{"type":"channelClose","channelId":0,"channelId":0}"#,
    ] {
        let mut e = started(now);
        assert!(e.receive(bytes, now).is_err());
        assert_eq!(e.status(), Status::Blocked);
    }
}

#[test]
fn cancellation_timeout_disconnect_and_parallel_action_never_replay() {
    let now = Instant::now();
    let mut e = started(now);
    assert_eq!(
        e.draft_cancel(now).unwrap(),
        json!({"type":"channelSend","channelId":0,"message":{"type":"cancel"}})
    );
    assert_eq!(e.status(), Status::Blocked);
    assert!(e.draft_cancel(now).is_err());
    assert!(send(&mut e, json!({"type":"channelClose","channelId":0}), now).is_err());
    let mut e = started(now);
    assert_eq!(e.tick(now + Duration::from_secs(10)), Err(Failure::Timeout));
    assert_eq!(e.status(), Status::Blocked);
    let mut e = started(now);
    assert_eq!(e.disconnected(), Failure::Disconnected);
    assert!(e.tick(now).is_err());
    let mut e = started(now);
    assert_eq!(
        e.draft_load(
            "another",
            "temporary-test",
            &validated(),
            &observation(now, false),
            now
        ),
        Err(Failure::State)
    );
}

#[test]
fn unload_requires_void_ack_then_empty_observation_and_errors_never_retry() {
    let now = Instant::now();
    for response in [
        json!({"type":"rpcError","callId":1,"error":{"message":"suppressed"}}),
        json!({"type":"rpcResult","callId":2}),
        json!({"type":"rpcResult","callId":1,"result":null}),
    ] {
        let mut e = owned(now);
        e.draft_unload(&observation(now, true), &idle(now), now)
            .unwrap();
        assert!(send(&mut e, response, now).is_err());
        assert_eq!(e.status(), Status::Blocked);
        assert!(
            e.draft_unload(&observation(now, true), &idle(now), now)
                .is_err()
        );
    }
    let mut e = owned(now);
    e.draft_unload(&observation(now, true), &idle(now), now)
        .unwrap();
    send(&mut e, json!({"type":"rpcResult","callId":1}), now).unwrap();
    assert!(e.verify(&observation(now, true), now).is_err());
}

#[test]
fn initial_unknown_nonempty_stale_and_nonexclusive_observations_block_load() {
    let now = Instant::now();
    for mode in 0..5 {
        let mut e = experiment();
        let mut o = observation(now, false);
        match mode {
            0 => o.residency_known = false,
            1 => o.residents.push((identity(), config())),
            2 => o.exclusive_use = false,
            3 => o.generation = "another-backend".into(),
            _ => o.observed_at = now + Duration::from_millis(1),
        }
        assert!(
            e.draft_load("synthetic/model", "temporary-test", &validated(), &o, now)
                .is_err()
        );
        assert_eq!(e.status(), Status::Blocked);
    }
    let mut e = experiment();
    assert_eq!(
        e.draft_load(
            "synthetic/model",
            "not-authorized",
            &validated(),
            &observation(now, false),
            now
        ),
        Err(Failure::Identity)
    );
}

#[test]
fn success_identity_and_device_drift_error_after_success_and_oversize_block() {
    let now = Instant::now();
    for field in [
        "modelKey",
        "identifier",
        "instanceReference",
        "deviceIdentifier",
    ] {
        let mut e = started(now);
        send(&mut e, json!({"type":"channelSend","channelId":0,"message":{"type":"resolved","info":{"modelKey":identity().model_key}}}), now).unwrap();
        let mut altered = info();
        altered[field] = if field == "instanceReference" {
            json!("")
        } else {
            json!("other")
        };
        assert!(send(&mut e, json!({"type":"channelSend","channelId":0,"message":{"type":"success","info":altered}}), now).is_err());
        assert_eq!(e.status(), Status::Blocked);
    }
    let mut e = started(now);
    assert_eq!(
        e.receive(&vec![b' '; 1024 * 1024 + 1], now),
        Err(Failure::Protocol)
    );
    let mut e = succeeded(now);
    assert!(
        send(
            &mut e,
            json!({"type":"channelError","channelId":0,"error":{}}),
            now
        )
        .is_err()
    );
    let mut e = owned(now);
    e.draft_unload(&observation(now, true), &idle(now), now)
        .unwrap();
    assert_eq!(e.tick(now + Duration::from_secs(10)), Err(Failure::Timeout));
    assert_eq!(e.status(), Status::Blocked);
}

#[test]
fn explicit_eight_thread_supplement_preserves_full_profile_and_requires_exact_map() {
    const KEY: &str = "llm.load.llama.cpuThreadPoolSize";
    for input in [ARCHITECT, DEVELOPER] {
        let base = profile::convert(input).unwrap();
        let qualified = profile::ValidatedProfile::with_supplement(
            input,
            profile::LoadSupplement::EightCpuThreads,
        )
        .unwrap();
        let expected = qualified.native();
        let mut map = profile::native_map(expected).unwrap();
        assert_eq!(map.len(), 40);
        assert_eq!(map.remove(KEY), Some(json!(8)));
        assert_eq!(map, profile::native_map(&base).unwrap());
        assert!(profile::compare(expected, expected).unwrap().exact());
        assert_eq!(profile::compare(expected, &base).unwrap().missing, [KEY]);
        for value in [json!(4), json!("8"), json!(8.5), json!(null), json!(true)] {
            let mut actual = expected.clone();
            actual["fields"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|f| f["key"] == KEY)
                .unwrap()["value"] = value;
            assert!(!profile::compare(expected, &actual).unwrap().exact());
        }
        let mut actual = expected.clone();
        actual["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"key":"unknown.hardware","value":8}));
        assert!(!profile::compare(expected, &actual).unwrap().exact());
        let mut duplicate = expected.clone();
        duplicate["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"key":KEY,"value":8}));
        assert!(profile::compare(expected, &duplicate).is_err());
        let mut missing = expected.clone();
        missing["fields"].as_array_mut().unwrap().remove(0);
        assert!(!profile::compare(expected, &missing).unwrap().exact());
    }
    assert!(
        profile::ValidatedProfile::with_supplement(b"{}", profile::LoadSupplement::EightCpuThreads)
            .is_err()
    );
}
