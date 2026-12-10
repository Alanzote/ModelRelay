use modelrelay_lmstudio_readonly_protocol_spike::{
    Error, MAX_MESSAGE_BYTES, SESSION_TIMEOUT, Session,
};
use serde_json::json;
use std::time::Instant;
fn ready(now: Instant) -> Session {
    let mut s = Session::new(now);
    assert_eq!(s.receive(br#"{"success":true}"#, now), Ok(None));
    s
}
fn residents(s: &mut Session, now: Instant) {
    assert_eq!(
        s.list_loaded(now).unwrap(),
        json!({"type":"rpcCall","callId":0,"endpoint":"listLoaded"})
    );
    s.receive(include_bytes!("fixtures/residents.json"), now)
        .unwrap();
}
#[test]
fn reads_only_observed_reference_and_preserves_all_kv() {
    let now = Instant::now();
    let mut s = ready(now);
    residents(&mut s, now);
    assert_eq!(
        s.load_config("fixture-ref", now).unwrap(),
        json!({"type":"rpcCall","callId":1,"endpoint":"getLoadConfig","parameter":{"specifier":{"type":"instanceReference","instanceReference":"fixture-ref"}}})
    );
    let value = s
        .receive(include_bytes!("fixtures/config.json"), now)
        .unwrap()
        .unwrap();
    assert_eq!(
        value["fields"][1]["value"],
        json!({"checked":true,"value":[1,false,null]})
    );
    assert_eq!(
        s.prediction_config("fixture-ref", now).unwrap()["endpoint"],
        "getBasePredictionConfig"
    );
}
#[test]
fn auth_state_and_unknown_reference_fail_closed() {
    let now = Instant::now();
    let mut s = Session::new(now);
    assert_eq!(s.list_loaded(now), Err(Error::State));
    assert_eq!(s.receive(br#"{"success":true}"#, now), Err(Error::Closed));
    let mut s = ready(now);
    assert_eq!(s.load_config("unobserved", now), Err(Error::State));
}
#[test]
fn malformed_oversize_and_expiry_poison_session() {
    let now = Instant::now();
    for (bytes, error) in [
        (b"{".to_vec(), Error::Malformed),
        (vec![b' '; MAX_MESSAGE_BYTES + 1], Error::TooLarge),
    ] {
        let mut s = Session::new(now);
        assert_eq!(s.receive(&bytes, now), Err(error));
        assert_eq!(s.receive(br#"{"success":true}"#, now), Err(Error::Closed));
    }
    let mut s = ready(now);
    assert_eq!(s.list_loaded(now + SESSION_TIMEOUT), Err(Error::Expired));
}
#[test]
fn wrong_correlation_remote_error_and_unexpected_messages_fail() {
    let now = Instant::now();
    for (message, error) in [
        (
            json!({"type":"rpcResult","callId":99,"result":[]}),
            Error::Correlation,
        ),
        (
            json!({"type":"rpcError","callId":0,"error":{"message":"sensitive detail"}}),
            Error::Remote,
        ),
        (
            json!({"type":"channelSend","callId":0,"message":{}}),
            Error::Unexpected,
        ),
    ] {
        let mut s = ready(now);
        s.list_loaded(now).unwrap();
        assert_eq!(
            s.receive(&serde_json::to_vec(&message).unwrap(), now),
            Err(error)
        );
        assert_eq!(s.list_loaded(now), Err(Error::Closed));
    }
}
#[test]
fn invalid_residents_and_duplicate_kv_rejected() {
    let now = Instant::now();
    for result in [
        json!({}),
        json!([{"type":"llm"}]),
        json!([{"type":"embedding","identifier":"x","modelKey":"x","instanceReference":"x"}]),
    ] {
        let mut s = ready(now);
        s.list_loaded(now).unwrap();
        assert_eq!(
            s.receive(
                &serde_json::to_vec(&json!({"type":"rpcResult","callId":0,"result":result}))
                    .unwrap(),
                now
            ),
            Err(Error::InvalidResult)
        );
    }
    let mut s = ready(now);
    residents(&mut s, now);
    s.load_config("fixture-ref", now).unwrap();
    assert_eq!(s.receive(br#"{"type":"rpcResult","callId":1,"result":{"fields":[{"key":"a","value":1},{"key":"a","value":2}]}}"#, now), Err(Error::InvalidResult));
}
#[test]
fn no_parallel_call_or_unsolicited_response_or_replay() {
    let now = Instant::now();
    let mut s = ready(now);
    s.list_loaded(now).unwrap();
    assert_eq!(s.list_loaded(now), Err(Error::State));
    let mut s = ready(now);
    residents(&mut s, now);
    assert_eq!(
        s.receive(include_bytes!("fixtures/residents.json"), now),
        Err(Error::State)
    );
}

#[test]
fn duplicate_json_members_references_and_invalid_auth_rejected() {
    let now = Instant::now();
    for message in [
        br#"{"success":true,"success":true}"#.as_slice(),
        br#"{"success":"true"}"#,
        br#"{"success":false,"error":"suppressed"}"#,
    ] {
        let mut s = Session::new(now);
        assert!(s.receive(message, now).is_err());
        assert_eq!(s.list_loaded(now), Err(Error::Closed));
    }
    let mut s = ready(now);
    s.list_loaded(now).unwrap();
    assert_eq!(
        s.receive(
            br#"{"type":"rpcResult","callId":0,"result":[],"result":[]}"#,
            now
        ),
        Err(Error::Malformed)
    );
    let mut s = ready(now);
    s.list_loaded(now).unwrap();
    let r = json!({"type":"llm","identifier":"fixture","modelKey":"fixture","instanceReference":"same"});
    assert_eq!(
        s.receive(
            &serde_json::to_vec(&json!({"type":"rpcResult","callId":0,"result":[r,r]})).unwrap(),
            now
        ),
        Err(Error::InvalidResult)
    );
    let mut s = ready(now);
    residents(&mut s, now);
    s.load_config("fixture-ref", now).unwrap();
    assert_eq!(s.receive(br#"{"type":"rpcResult","callId":1,"result":{"fields":[{"key":"a","value":{"x":1,"x":2}}]}}"#, now), Err(Error::Malformed));
}
#[test]
fn deadline_during_response_poison_and_no_mutation_request_surface() {
    let now = Instant::now();
    let mut s = ready(now);
    s.list_loaded(now).unwrap();
    assert_eq!(
        s.receive(
            include_bytes!("fixtures/residents.json"),
            now + SESSION_TIMEOUT
        ),
        Err(Error::Expired)
    );
    assert_eq!(s.list_loaded(now), Err(Error::Closed));
    let mut s = ready(now);
    residents(&mut s, now);
    // Endpoint is an internal enum, never derived from caller reference text.
    let mutating_reference = "unloadModel";
    assert_eq!(s.load_config(mutating_reference, now), Err(Error::State));
}
