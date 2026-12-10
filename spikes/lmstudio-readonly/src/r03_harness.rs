//! Developer-only R03. Synthetic requests, no tools executed, no content persisted.
use crate::{
    Error, profile::ValidatedProfile, r02_executor as lifecycle, r02_observer as observer,
};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::Request;
use hyper_util::rt::TokioIo;
use modelrelay_http_transport_spike::{
    Binding, Completion, ExperimentalIdleAdapter, Sessions, Transport,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, net::SocketAddr, path::Path, time::Duration};
use tokio::net::{TcpListener, TcpStream};
const ROUTE: &str = "modelrelay-r03-developer";
const MAX_BYTES: usize = 1024 * 1024;
const TOTAL: u64 = 600;
const LITERAL: &str = "Reply with the single word fixture.";
const TOOL: &str =
    "Call fixture_echo exactly once with value fixture. Do not call another function.";
fn requests() -> Value {
    let simple = json!({"model":ROUTE,"messages":[{"role":"user","content":LITERAL}],"max_tokens":256,"reasoning_effort":"high","stream":false});
    let mut sse = simple.clone();
    sse["stream"] = json!(true);
    sse["stream_options"] = json!({"include_usage":true});
    let tool = json!({"model":ROUTE,"messages":[{"role":"user","content":TOOL}],"max_tokens":512,"reasoning_effort":"high","stream":false,"tools":[{"type":"function","function":{"name":"fixture_echo","description":"Synthetic fixture; never executed.","parameters":{"type":"object","properties":{"value":{"type":"string","enum":["fixture"]}},"required":["value"],"additionalProperties":false}}}],"tool_choice":{"type":"function","function":{"name":"fixture_echo"}}});
    json!({"direct_baseline":simple,"proxy_nonstream":simple,"proxy_sse":sse,"proxy_tool":tool,"proxy_followup":{"model":ROUTE,"max_tokens":256,"reasoning_effort":"high","stream":false,"messages":"exact tool request user message, unchanged observed assistant tool call with validated fixture arguments, fixture tool result mapped to observed ID","fixture_result":"fixture"}})
}
pub fn plan(run: &str, model: &str, expires: u64, observation: &Value) -> Result<Value, Error> {
    let r02 = lifecycle::plan(run, model, expires, observation)?;
    let mut profile = r02["profiles"][1].clone();
    profile["temporary_identifier"] = json!(format!("modelrelay-r03-developer-{run}"));
    Ok(
        json!({"schema":"modelrelay-r03-bounded-v1","run_uuid":run,"model_key":model,"expires_unix":expires,"observer":observation,"profile":profile,"backend_native":"ws://127.0.0.1:1234/llm","backend_http":"127.0.0.1:1234","proxy":"127.0.0.1:1237","route":ROUTE,"requests":requests(),"limits":{"total_seconds":TOTAL,"max_requests":5,"context_allocation":65536,"max_output_tokens":512,"max_request_bytes":16384,"max_response_bytes":MAX_BYTES,"header_seconds":90,"body_seconds":90,"connection_seconds":190,"admission":1,"retries":0},"experimental_operator_idle_policy":true,"risk":"operator exclusive-use isolated window; no native lease/generation; idle snapshot and identifier-only unload TOCTOU remain","saved_defaults":"unchanged; saved reasoning budget8192; no numeric reasoning-budget override","recovery":"on any transport/control error stop; leave backend running; no next inference or unload; ignored local journal grants no later authority","scope":"one Developer startup load, exact40 including8threads, SDK observation, five synthetic requests maximum, normal verified-idle cleanup only; no cancellations, transitions, agent runtime, arbitrary tool execution or application configuration"}),
    )
}
pub fn authorize(manifest: &[u8], receipt: &[u8], token: &str, now: u64) -> Result<Value, Error> {
    let m = lifecycle::parse(manifest)?;
    let expires = m["expires_unix"].as_u64().ok_or(Error::State)?;
    if expires <= now || expires - now < TOTAL || expires - now > 3600 {
        return Err(Error::Expired);
    }
    if m != plan(
        m["run_uuid"].as_str().ok_or(Error::State)?,
        m["model_key"].as_str().ok_or(Error::State)?,
        expires,
        &m["observer"],
    )? {
        return Err(Error::InvalidResult);
    }
    if !(16..=128).contains(&token.len())
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(Error::State);
    }
    let consent = lifecycle::parse(receipt)?;
    if consent
        != json!({"schema":"modelrelay-r03-operator-consent-v1","reviewed_manifest":m,"approval_token":token,"operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_identifier_unload_toctou":true,"experimental_operator_idle_policy":true,"sdk_source_rechecked":"2.1.0 d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66"})
    {
        return Err(Error::State);
    }
    Ok(m)
}
struct Driver(tokio::task::JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}
async fn request(address: SocketAddr, value: Value) -> Result<(u16, Vec<u8>), Error> {
    let bytes = serde_json::to_vec(&value).map_err(|_| Error::Malformed)?;
    if bytes.len() > 16384 {
        return Err(Error::TooLarge);
    }
    let stream = TcpStream::connect(address)
        .await
        .map_err(|_| Error::State)?;
    let (mut sender, conn) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(16384)
        .max_headers(64)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|_| Error::State)?;
    let _driver = Driver(tokio::spawn(async move {
        let _ = conn.await;
    }));
    let request = Request::post("/v1/chat/completions")
        .header("host", address.to_string())
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(Bytes::from(bytes)))
        .map_err(|_| Error::State)?;
    let response = tokio::time::timeout(Duration::from_secs(90), sender.send_request(request))
        .await
        .map_err(|_| Error::Expired)?
        .map_err(|_| Error::State)?;
    let status = response.status().as_u16();
    let body = tokio::time::timeout(
        Duration::from_secs(90),
        Limited::new(response.into_body(), MAX_BYTES).collect(),
    )
    .await
    .map_err(|_| Error::Expired)?
    .map_err(|_| Error::State)?
    .to_bytes()
    .to_vec();
    Ok((status, body))
}
struct Adapter<'a, 'b> {
    run: &'a mut lifecycle::Run<'b>,
    identity: &'a Value,
    profile: &'a ValidatedProfile,
    binding: Binding,
}
impl ExperimentalIdleAdapter for Adapter<'_, '_> {
    fn inspect_same_owned_idle(
        &mut self,
    ) -> Result<Binding, modelrelay_http_transport_spike::Error> {
        self.run
            .inspect_owned_idle(self.identity, self.profile)
            .map_err(|_| std::io::Error::other("backend verification rejected"))?;
        Ok(self.binding.clone())
    }
}
fn shape(bytes: &[u8], streaming: bool, cap: u64, tool_scenario: bool) -> bool {
    if !streaming {
        return serde_json::from_slice::<Value>(bytes)
            .ok()
            .is_some_and(|v| {
                v["choices"][0]["message"].is_object()
                    && v["usage"]["completion_tokens"]
                        .as_u64()
                        .is_some_and(|n| n <= cap)
                    && if tool_scenario {
                        followup(bytes).is_some()
                    } else {
                        v["choices"][0]["finish_reason"] == "stop"
                            && v["choices"][0]["message"].get("tool_calls").is_none()
                            && v["choices"][0]["message"]["content"]
                                .as_str()
                                .is_some_and(|s| s.trim() == "fixture")
                    }
            });
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut done = false;
    let mut finish = false;
    let mut usage = false;
    let mut reasoning = false;
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if data == "[DONE]" {
            done = true;
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return false;
        };
        finish |= v["choices"][0]["finish_reason"] == "stop";
        usage |= v["usage"]["completion_tokens"]
            .as_u64()
            .is_some_and(|n| n <= cap);
        reasoning |= v["choices"][0]["delta"]["reasoning_content"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            || v["choices"][0]["delta"]["reasoning"]
                .as_str()
                .is_some_and(|s| !s.is_empty());
    }
    done && finish && usage && reasoning
}
fn followup(bytes: &[u8]) -> Option<Value> {
    let v = lifecycle::parse(bytes).ok()?;
    let message = &v["choices"][0]["message"];
    let calls = message["tool_calls"].as_array()?;
    if calls.len() != 1 || v["choices"][0]["finish_reason"] != "tool_calls" {
        return None;
    }
    let call = &calls[0];
    let id = call["id"].as_str()?;
    if id.is_empty()
        || id.len() > 256
        || call["type"] != "function"
        || call["function"]["name"] != "fixture_echo"
    {
        return None;
    }
    let args = lifecycle::parse(call["function"]["arguments"].as_str()?.as_bytes()).ok()?;
    if args != json!({"value":"fixture"}) {
        return None;
    }
    Some(
        json!({"model":ROUTE,"max_tokens":256,"reasoning_effort":"high","stream":false,"messages":[{"role":"user","content":TOOL},message,{"role":"tool","tool_call_id":id,"content":"fixture"}]}),
    )
}
async fn exchange(sessions: &Sessions, value: Value) -> Result<(Completion, u16, Vec<u8>), Error> {
    sessions
        .expect_fixed_request(value.clone())
        .map_err(|_| Error::State)?;
    let address = sessions.local_addr().map_err(|_| Error::State)?;
    let client = tokio::spawn(request(address, value));
    struct ClientTask(tokio::task::JoinHandle<Result<(u16, Vec<u8>), Error>>);
    impl Drop for ClientTask {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let mut client = ClientTask(client);
    let completion = sessions
        .accept_and_serve()
        .await
        .map_err(|_| Error::State)?;
    let (status, body) = (&mut client.0).await.map_err(|_| Error::State)??;
    if completion
        .transient_upstream_bytes()
        .map_err(|_| Error::State)?
        != body
    {
        return Err(Error::InvalidResult);
    }
    Ok((completion, status, body))
}
fn bind_before_backend<T>(
    address: SocketAddr,
    work: impl FnOnce(std::net::TcpListener) -> Result<T, Error>,
) -> Result<T, Error> {
    let listener = std::net::TcpListener::bind(address).map_err(|_| Error::State)?;
    listener.set_nonblocking(true).map_err(|_| Error::State)?;
    work(listener)
}
pub fn execute(manifest: &[u8], receipt: &[u8], token: &str, root: &Path) -> Result<Value, Error> {
    let m = authorize(manifest, receipt, token, lifecycle::epoch()?)?;
    observer::validate(&m["observer"])?;
    // Exclusive bind before any backend connection/load. Collision never stops a listener.
    bind_before_backend("127.0.0.1:1237".parse().expect("constant"), |listener| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| Error::State)?;
        let listener = {
            let _entered = runtime.enter();
            TcpListener::from_std(listener).map_err(|_| Error::State)?
        };
        let mut listener = Some(listener);
        let mut summary = Value::Null;
        let mut result = lifecycle::developer_scope(&m, root, &mut |run, identity, profile| {
            summary = infer(
                run,
                identity,
                profile,
                listener.take().ok_or(Error::State)?,
                "127.0.0.1:1234".parse().expect("constant"),
                &runtime,
            )?;
            Ok(())
        })?;
        result["inference"] = summary;
        Ok(result)
    })
}

pub(crate) fn infer(
    run: &mut lifecycle::Run<'_>,
    identity: &Value,
    profile: &ValidatedProfile,
    listener: TcpListener,
    backend: SocketAddr,
    runtime: &tokio::runtime::Runtime,
) -> Result<Value, Error> {
    let binding = Binding {
        profile_fingerprint: crate::profile::fingerprint(profile.native())
            .map_err(|_| Error::State)?,
        backend_generation: rand::random::<u64>(),
    };
    let transport = Transport::new(
        backend,
        BTreeMap::from([(
            ROUTE.into(),
            identity["identifier"].as_str().ok_or(Error::State)?.into(),
        )]),
        1,
    )
    .map_err(|_| Error::State)?
    .bounded_experiment();
    let sessions = Sessions::new(
        listener,
        transport,
        1,
        BTreeMap::from([(ROUTE.into(), binding.clone())]),
    )
    .map_err(|_| Error::State)?;
    let duration = run.remaining();
    runtime.block_on(async {
        let work = async {
            run.inspect_owned_idle(identity, profile)?;
            run.safe_event(json!({"event":"inference_intent","scenario":"direct_baseline","request":1}))?;
            let mut baseline = requests()["direct_baseline"].clone();
            baseline["model"] = identity["identifier"].clone();
            let (status, body) = request(backend, baseline).await?;
            run.inspect_owned_idle(identity, profile)?;
            let valid_baseline = shape(&body, false, 256, false);
            run.safe_event(json!({"event":"scenario_verdict","scenario":"direct_baseline","request":1,"status":status,"bytes":body.len(),"schema":valid_baseline,"comparison":"independent generation; no exact byte claim"}))?;
            if status != 200 {
                return Err(Error::InvalidResult);
            }
            let mut passed = usize::from(valid_baseline);
            let mut sent = 1;
            let mut next = None;
            let scenarios = ["proxy_nonstream", "proxy_sse", "proxy_tool", "proxy_followup"];
            for (index, name) in scenarios.iter().enumerate() {
                let value = if *name == "proxy_followup" {
                    match next.take() {
                        Some(value) => value,
                        None => {
                            run.safe_event(json!({"event":"scenario_verdict","scenario":name,"verdict":"PARTIAL; desired tool call absent; followup not sent"}))?;
                            break;
                        }
                    }
                } else {
                    requests()[*name].clone()
                };
                run.safe_event(json!({"event":"inference_intent","scenario":name,"request":index+2}))?;
                sent += 1;
                let (completion, status, body) = exchange(&sessions, value).await?;
                let cap = if *name == "proxy_tool" { 512 } else { 256 };
                let semantic = shape(&body, *name == "proxy_sse", cap, *name == "proxy_tool");
                if *name == "proxy_tool" {
                    next = followup(&body);
                }
                let semantic = semantic && (*name != "proxy_tool" || next.is_some());
                completion.experimental_operator_verify(&mut Adapter {
                    run, identity, profile, binding: binding.clone(),
                }).map_err(|_| Error::State)?;
                run.safe_event(json!({"event":"scenario_verdict","scenario":name,"request":index+2,"status":status,"bytes":body.len(),"same_exchange_entity_equal":true,"schema":semantic,"tool_fixture_mapping":if *name=="proxy_tool" {Some(next.is_some())}else{None},"verdict":if status==200 && semantic {"PASS"}else{"PARTIAL"}}))?;
                if status != 200 {
                    return Err(Error::InvalidResult);
                }
                passed += usize::from(semantic);
            }
            let verdict = if sent == 5 && passed == 5 {
                "PASS under experimental operator policy"
            } else {
                "PARTIAL"
            };
            let summary = json!({"verdict":verdict,"requests_sent":sent,"scenarios_passed":passed,"scenarios_planned":5,"binding_provenance":"fresh run-local nonce; uninterrupted owned native session under operator exclusivity, not observed backend generation"});
            run.safe_event(json!({"event":"inference_summary","summary":summary}))?;
            Ok(summary)
        };
        tokio::time::timeout(duration, work).await.map_err(|_| Error::Expired)?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const UUID: &str = "12345678-1234-4234-8234-123456789abc";
    fn manifest() -> Value {
        plan(
            UUID,
            "synthetic/model",
            2000,
            &observer::configuration(
                std::env::current_exe().unwrap().to_str().unwrap(),
                std::env::current_exe().unwrap().to_str().unwrap(),
                &"a".repeat(64),
                "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66",
            )
            .unwrap(),
        )
        .unwrap()
    }
    fn consent(m: &Value) -> Value {
        json!({"schema":"modelrelay-r03-operator-consent-v1","reviewed_manifest":m,"approval_token":"reviewed-operator-token","operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_identifier_unload_toctou":true,"experimental_operator_idle_policy":true,"sdk_source_rechecked":"2.1.0 d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66"})
    }
    #[test]
    fn exact_five_request_plan_and_separate_consent_fail_closed() {
        let m = manifest();
        let b = serde_json::to_vec(&m).unwrap();
        let c = serde_json::to_vec(&consent(&m)).unwrap();
        assert!(authorize(&b, &c, "reviewed-operator-token", 1000).is_ok());
        assert!(authorize(&b, &c, "wrong", 1000).is_err());
        assert!(authorize(&b, &c, "reviewed-operator-token", 1500).is_err());
        assert!(authorize(&b, b"{}", "reviewed-operator-token", 1000).is_err());
        for (field, value) in [
            ("limits", json!({})),
            ("requests", json!({})),
            ("experimental_operator_idle_policy", json!(false)),
            ("extra", json!(true)),
        ] {
            let mut changed = m.clone();
            changed[field] = value;
            assert!(
                authorize(
                    &serde_json::to_vec(&changed).unwrap(),
                    &c,
                    "reviewed-operator-token",
                    1000
                )
                .is_err()
            );
        }
        assert_eq!(
            m["profile"]["native_40_fields"]["fields"]
                .as_array()
                .unwrap()
                .len(),
            40
        );
        assert_eq!(m["limits"]["max_requests"], 5);
    }
    #[test]
    fn port_collision_fails_before_backend_work() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut called = false;
        let result = bind_before_backend(listener.local_addr().unwrap(), |_| {
            called = true;
            Ok(())
        });
        assert!(result.is_err());
        assert!(!called);
    }
    #[test]
    fn missing_shape_never_coerces_pass_and_duplicate_tool_arguments_reject() {
        assert!(!shape(b"{}", false, 256, false));
        let unsolicited = json!({"choices":[{"finish_reason":"tool_calls","message":{"content":"fixture","tool_calls":[{"id":"fixture-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]}}],"usage":{"completion_tokens":8}});
        let bytes = serde_json::to_vec(&unsolicited).unwrap();
        assert!(!shape(&bytes, false, 256, false));
        assert!(shape(&bytes, false, 512, true));
        let mut disguised = unsolicited.clone();
        disguised["choices"][0]["finish_reason"] = json!("stop");
        assert!(!shape(
            &serde_json::to_vec(&disguised).unwrap(),
            false,
            256,
            false
        ));
        let literal = json!({"choices":[{"finish_reason":"stop","message":{"content":"fixture"}}],"usage":{"completion_tokens":8}});
        assert!(shape(
            &serde_json::to_vec(&literal).unwrap(),
            false,
            256,
            false
        ));
        assert!(!shape(b"data: [DONE]\n\n", true, 256, false));
        let response = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[{"id":"fixture-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"wrong\",\"value\":\"fixture\"}"}}]}}]});
        assert!(followup(&serde_json::to_vec(&response).unwrap()).is_none());
    }
    #[test]
    fn unique_parser_retains_full_precision_and_nested_unknowns() {
        let bytes=br#"{"x":0.4146341463414634,"nested":{"huge":123456789012345678901234567890,"unknown":[true,null]}}"#;
        let v = lifecycle::parse(bytes).unwrap();
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            serde_json::from_slice::<Value>(bytes).unwrap()
        );
        assert_eq!(
            v["nested"]["huge"].to_string(),
            "123456789012345678901234567890"
        );
        assert!(lifecycle::parse(br#"{"a":{"b":1,"b":2}}"#).is_err());
    }
}
