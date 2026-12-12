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
const TOOL: &str = "Call fixture_echo exactly once with value fixture. Do not call another function. After receiving the fixture result, reply with the single word fixture and nothing else.";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExperimentMode {
    FullFive,
    ToolFollowup,
    ProxyFour,
}
impl ExperimentMode {
    fn name(self) -> &'static str {
        match self {
            Self::FullFive => "full-five",
            Self::ToolFollowup => "tool-followup",
            Self::ProxyFour => "proxy-four",
        }
    }
    fn parse(value: &Value) -> Result<Self, Error> {
        match value.as_str() {
            Some("full-five") => Ok(Self::FullFive),
            Some("tool-followup") => Ok(Self::ToolFollowup),
            Some("proxy-four") => Ok(Self::ProxyFour),
            _ => Err(Error::State),
        }
    }
    fn count(self) -> usize {
        match self {
            Self::FullFive => 5,
            Self::ToolFollowup => 2,
            Self::ProxyFour => 4,
        }
    }
}
pub(crate) fn requests() -> Value {
    let simple = json!({"model":ROUTE,"messages":[{"role":"user","content":LITERAL}],"max_tokens":256,"reasoning_effort":"high","stream":false});
    let mut sse = simple.clone();
    sse["stream"] = json!(true);
    sse["stream_options"] = json!({"include_usage":true});
    let tool = json!({"model":ROUTE,"messages":[{"role":"user","content":TOOL}],"max_tokens":512,"reasoning_effort":"high","stream":false,"tools":[{"type":"function","function":{"name":"fixture_echo","description":"Synthetic fixture; never executed.","parameters":{"type":"object","properties":{"value":{"type":"string","enum":["fixture"]}},"required":["value"],"additionalProperties":false}}}],"tool_choice":"required"});
    json!({"direct_baseline":simple,"proxy_nonstream":simple,"proxy_sse":sse,"proxy_tool":tool,"proxy_followup":{"model":ROUTE,"max_tokens":256,"reasoning_effort":"high","stream":false,"messages":"exact tool request user message, unchanged observed assistant tool call with validated fixture arguments, fixture tool result mapped to observed ID","fixture_result":"fixture"}})
}
pub fn plan(run: &str, model: &str, expires: u64, observation: &Value) -> Result<Value, Error> {
    plan_for_mode(run, model, expires, observation, ExperimentMode::FullFive)
}
pub fn plan_for_mode(
    run: &str,
    model: &str,
    expires: u64,
    observation: &Value,
    mode: ExperimentMode,
) -> Result<Value, Error> {
    let r02 = lifecycle::plan(run, model, expires, observation)?;
    let mut definitions = requests();
    if mode == ExperimentMode::ToolFollowup {
        definitions
            .as_object_mut()
            .ok_or(Error::State)?
            .retain(|key, _| matches!(key.as_str(), "proxy_tool" | "proxy_followup"));
    }

    if mode == ExperimentMode::ProxyFour {
        definitions
            .as_object_mut()
            .ok_or(Error::State)?
            .remove("direct_baseline");
    }
    let mut profile = r02["profiles"][1].clone();
    profile["temporary_identifier"] = json!(format!("modelrelay-r03-developer-{run}"));
    Ok(
        json!({"schema":"modelrelay-r03-bounded-v4","experiment_mode":mode.name(),"evidence_schema":"safe-diagnostics-v2","compatibility_contract":"lmstudio-required-single-fixture-explicit-final-v2","run_uuid":run,"model_key":model,"expires_unix":expires,"observer":observation,"profile":profile,"backend_native":"ws://127.0.0.1:1234/llm","backend_http":"127.0.0.1:1234","proxy":"127.0.0.1:1237","route":ROUTE,"requests":definitions,"limits":{"total_seconds":TOTAL,"max_requests":mode.count(),"context_allocation":65536,"max_output_tokens":512,"max_request_bytes":16384,"max_response_bytes":MAX_BYTES,"header_seconds":90,"body_seconds":90,"connection_seconds":190,"admission":1,"retries":0},"experimental_operator_idle_policy":true,"risk":"operator exclusive-use isolated window; no native lease/generation; idle snapshot and identifier-only unload TOCTOU remain","saved_defaults":"unchanged; saved reasoning budget8192; no numeric reasoning-budget override","recovery":"on any transport/control error stop; leave backend running; no next inference or unload; ignored local journal grants no later authority","scope":format!("one Developer startup load, exact40 including8threads, SDK observation, {} synthetic requests maximum ({}), normal verified-idle cleanup only; no cancellations, transitions, agent runtime, arbitrary tool execution or application configuration",mode.count(),mode.name())}),
    )
}
pub fn authorize(manifest: &[u8], receipt: &[u8], token: &str, now: u64) -> Result<Value, Error> {
    let m = lifecycle::parse(manifest)?;
    let expires = m["expires_unix"].as_u64().ok_or(Error::State)?;
    if expires <= now || expires - now < TOTAL || expires - now > 3600 {
        return Err(Error::Expired);
    }
    if m != plan_for_mode(
        m["run_uuid"].as_str().ok_or(Error::State)?,
        m["model_key"].as_str().ok_or(Error::State)?,
        expires,
        &m["observer"],
        ExperimentMode::parse(&m["experiment_mode"])?,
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
pub(crate) async fn request(address: SocketAddr, value: Value) -> Result<(u16, Vec<u8>), Error> {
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
pub(crate) struct Adapter<'a, 'b> {
    pub(crate) run: &'a mut lifecycle::Run<'b>,
    pub(crate) identity: &'a Value,
    pub(crate) profile: &'a ValidatedProfile,
    pub(crate) binding: Binding,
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
pub(crate) fn shape(bytes: &[u8], streaming: bool, cap: u64, tool_scenario: bool) -> bool {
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
                            && no_actual_tool_calls(&v["choices"][0]["message"])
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

// Diagnostic output contains only fixed categories, booleans and bounded counts.
fn tool_calls_shape(message: &Value) -> (&'static str, Option<usize>) {
    if !message.is_object() {
        return ("invalid", None);
    }
    match message.get("tool_calls") {
        None => ("absent", Some(0)),
        Some(Value::Null) => ("null", Some(0)),
        Some(Value::Array(a)) if a.is_empty() => ("empty_array", Some(0)),
        Some(Value::Array(a)) => ("nonempty_array", Some(a.len().min(2))),
        Some(_) => ("invalid", None),
    }
}

fn no_actual_tool_calls(message: &Value) -> bool {
    matches!(
        tool_calls_shape(message).0,
        "absent" | "null" | "empty_array"
    )
}

pub(crate) fn diagnostics(
    bytes: &[u8],
    streaming: bool,
    cap: u64,
    tool: bool,
    status: u16,
) -> Value {
    let parsed = serde_json::from_slice::<Value>(bytes).ok();
    if status != 200 {
        let class = match parsed.as_ref().and_then(|v| {
            v["error"]["code"]
                .as_str()
                .or_else(|| v["error"]["type"].as_str())
        }) {
            Some("unsupported_tool_choice") => "unsupported_tool_choice",
            Some("invalid_request") | Some("invalid_request_error") => "invalid_request",
            Some("model_not_found") => "model_not_found",
            _ if parsed.is_some() => "unrecognized_json_error",
            _ => "invalid_json_error",
        };
        let message = parsed
            .as_ref()
            .and_then(|v| {
                v["error"]
                    .as_str()
                    .or_else(|| v["error"]["message"].as_str())
            })
            .unwrap_or("");
        return json!({"version":"safe-diagnostics-v2","accepted":false,"reasons":["http_error"],"http_error_class":class,"message_hints_only":{"references_tool_choice":message.contains("tool_choice"),"references_tools":message.contains("tools"),"references_max_tokens":message.contains("max_tokens"),"references_quoted_none":message.contains("\"none\"") || message.contains("'none'"),"references_quoted_auto":message.contains("\"auto\"") || message.contains("'auto'"),"references_quoted_required":message.contains("\"required\"") || message.contains("'required'")}});
    }
    let mut reasons = Vec::<&str>::new();
    let mut stop = false;
    let mut usage = false;
    let mut reasoning = false;
    let mut done = false;
    let mut finish = "missing_or_invalid";
    let mut tokens = None;
    let mut valid = true;
    let values: Vec<Value> = if streaming {
        match std::str::from_utf8(bytes) {
            Ok(text) => text
                .lines()
                .filter_map(|line| {
                    let data = line.strip_prefix("data: ")?;
                    if data == "[DONE]" {
                        done = true;
                        return None;
                    }
                    match serde_json::from_str(data) {
                        Ok(v) => Some(v),
                        Err(_) => {
                            valid = false;
                            None
                        }
                    }
                })
                .collect(),
            Err(_) => {
                valid = false;
                Vec::new()
            }
        }
    } else {
        if parsed.is_none() {
            valid = false;
        }
        parsed.clone().into_iter().collect()
    };
    for v in &values {
        if let Some(n) = v["usage"]["completion_tokens"].as_u64() {
            usage |= n <= cap;
            tokens = Some(n.min(cap.saturating_add(1)));
        }
        if let Some(f) = v["choices"][0]["finish_reason"].as_str() {
            finish = match f {
                "stop" => "stop",
                "length" => "length",
                "tool_calls" => "tool_calls",
                "content_filter" => "content_filter",
                _ => "other",
            };
            stop |= f == "stop";
        }
        let d = &v["choices"][0]["delta"];
        reasoning |= ["reasoning_content", "reasoning"]
            .iter()
            .any(|k| d[k].as_str().is_some_and(|s| !s.is_empty()));
    }
    if !valid {
        reasons.push("invalid_json_or_utf8");
    }
    if tokens.is_none() {
        reasons.push("usage_missing_or_invalid");
    } else if !usage {
        reasons.push("usage_over_cap");
    }
    let mut out = json!({"version":"safe-diagnostics-v2","accepted":shape(bytes,streaming,cap,tool),"finish_reason":finish,"completion_tokens_capped":tokens,"usage_within_cap":usage,"json_valid":valid});
    if streaming {
        if !stop {
            reasons.push("stop_finish_missing");
        }
        if !done {
            reasons.push("done_missing");
        }
        if !reasoning {
            reasons.push("reasoning_nonempty_missing");
        }
        out["done"] = json!(done);
        out["reasoning_nonempty"] = json!(reasoning);
    } else {
        let v = parsed.as_ref().unwrap_or(&Value::Null);
        let m = &v["choices"][0]["message"];
        let (calls_shape, count) = tool_calls_shape(m);
        out["tool_calls_shape"] = json!(calls_shape);
        out["tools_absent"] = json!(m.is_object() && m.get("tool_calls").is_none());
        out["tool_calls_count_capped"] = json!(count);
        out["no_actual_tool_calls"] = json!(no_actual_tool_calls(m));
        if !m.is_object() {
            reasons.push("message_missing_or_invalid");
        }
        let checks: Vec<(&str, bool)> = if tool {
            let c = &m["tool_calls"][0];
            let args = c["function"]["arguments"].as_str();
            let a = args.and_then(|s| serde_json::from_str::<Value>(s).ok());
            vec![
                (
                    "tool_count_one",
                    m["tool_calls"].as_array().is_some_and(|a| a.len() == 1),
                ),
                (
                    "tool_finish_matches",
                    v["choices"][0]["finish_reason"] == "tool_calls",
                ),
                (
                    "tool_id_valid",
                    c["id"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty() && s.len() <= 256),
                ),
                ("tool_type_matches", c["type"] == "function"),
                ("tool_name_matches", c["function"]["name"] == "fixture_echo"),
                ("args_json_valid", a.is_some()),
                (
                    "args_unique",
                    args.is_some_and(|a| lifecycle::parse(a.as_bytes()).is_ok()),
                ),
                ("args_matches", a == Some(json!({"value":"fixture"}))),
                ("tool_fixture_mapping", followup(bytes).is_some()),
            ]
        } else {
            vec![
                ("stop_finish_matches", stop),
                (
                    "content_exact_match",
                    m["content"].as_str().is_some_and(|s| s.trim() == "fixture"),
                ),
                ("no_actual_tool_calls", no_actual_tool_calls(m)),
            ]
        };
        for (k, b) in checks {
            out[k] = json!(b);
            if !b {
                reasons.push(k);
            }
        }
    }
    out["reasons"] = json!(reasons);
    out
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
pub(crate) async fn exchange(
    sessions: &Sessions,
    value: Value,
) -> Result<(Completion, u16, Vec<u8>), Error> {
    let (completion, status, body, equal) = exchange_observation(sessions, value).await?;
    if !equal {
        return Err(Error::InvalidResult);
    }
    Ok((completion, status, body))
}
pub(crate) async fn exchange_observation(
    sessions: &Sessions,
    value: Value,
) -> Result<(Completion, u16, Vec<u8>, bool), Error> {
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
    let equal = completion
        .transient_upstream_bytes()
        .map_err(|_| Error::State)?
        == body;
    Ok((completion, status, body, equal))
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
                ExperimentMode::parse(&m["experiment_mode"])?,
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
    mode: ExperimentMode,
) -> Result<Value, Error> {
    infer_shared(
        run,
        identity,
        profile,
        std::sync::Arc::new(listener),
        backend,
        runtime,
        mode,
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn infer_shared(
    run: &mut lifecycle::Run<'_>,
    identity: &Value,
    profile: &ValidatedProfile,
    listener: std::sync::Arc<TcpListener>,
    backend: SocketAddr,
    runtime: &tokio::runtime::Runtime,
    mode: ExperimentMode,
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
    let transport = if mode == ExperimentMode::ProxyFour {
        transport.with_event_sink(run.event_sink("developer_normal"))
    } else {
        transport
    };
    let sessions = Sessions::new_shared(
        listener,
        transport,
        1,
        BTreeMap::from([(ROUTE.into(), binding.clone())]),
    )
    .map_err(|_| Error::State)?;
    let duration = run.remaining();
    runtime.block_on(async {
        let work = async {
            let mut passed = 0;
            let mut sent = 0;
            run.inspect_owned_idle(identity, profile)?;
            if mode == ExperimentMode::FullFive {
            run.safe_event(json!({"event":"inference_intent","scenario":"direct_baseline","request":1}))?;
            let mut baseline = requests()["direct_baseline"].clone();
            baseline["model"] = identity["identifier"].clone();
            let (status, body) = request(backend, baseline).await?;
            run.inspect_owned_idle(identity, profile)?;
            let valid_baseline = shape(&body, false, 256, false);
            run.safe_event(json!({"event":"scenario_verdict","scenario":"direct_baseline","request":1,"status":status,"bytes":body.len(),"schema":valid_baseline,"diagnostics":diagnostics(&body,false,256,false,status),"comparison":"independent generation; no exact byte claim"}))?;
            if status != 200 {
                return Err(Error::InvalidResult);
            }
            passed = usize::from(valid_baseline);
            sent = 1;
            }
            let mut next = None;
            let scenarios = ["proxy_nonstream", "proxy_sse", "proxy_tool", "proxy_followup"];
            let scenarios = if mode == ExperimentMode::ToolFollowup { &scenarios[2..] } else { &scenarios[..] };
            for name in scenarios {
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
                run.safe_event(json!({"event":"inference_intent","scenario":name,"request":sent+1}))?;
                sent += 1;
                let (completion, status, body) = exchange(&sessions, value).await?;
                let cap = if *name == "proxy_tool" { 512 } else { 256 };
                let semantic = shape(&body, *name == "proxy_sse", cap, *name == "proxy_tool");
                if *name == "proxy_tool" {
                    next = if semantic { followup(&body) } else { None };
                }
                let semantic = semantic && (*name != "proxy_tool" || next.is_some());
                completion.experimental_operator_verify(&mut Adapter {
                    run, identity, profile, binding: binding.clone(),
                }).map_err(|_| Error::State)?;
                run.safe_event(json!({"event":"scenario_verdict","scenario":name,"request":sent,"status":status,"bytes":body.len(),"same_exchange_entity_equal":true,"schema":semantic,"diagnostics":diagnostics(&body,*name=="proxy_sse",cap,*name=="proxy_tool",status),"tool_fixture_mapping":if *name=="proxy_tool" {Some(next.is_some())}else{None},"verdict":if status==200 && semantic {"PASS"}else{"PARTIAL"}}))?;
                if status != 200 || (mode == ExperimentMode::ProxyFour && !semantic) {
                    return Err(Error::InvalidResult);
                }
                passed += usize::from(semantic);
            }
            let verdict = if sent == mode.count() && passed == mode.count() {
                "PASS under experimental operator policy"
            } else {
                "PARTIAL"
            };
            let summary = json!({"verdict":verdict,"requests_sent":sent,"scenarios_passed":passed,"scenarios_planned":mode.count(),"experiment_mode":mode.name(),"binding_provenance":"fresh run-local nonce; uninterrupted owned native session under operator exclusivity, not observed backend generation"});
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
    fn reviewed_no_actual_calls_contract_and_safe_shape() {
        let base = json!({"choices":[{"finish_reason":"stop","message":{"content":"fixture"}}],"usage":{"completion_tokens":8}});
        for (field, expected, count, accepted) in [
            (None, "absent", Some(0), true),
            (Some(Value::Null), "null", Some(0), true),
            (Some(json!([])), "empty_array", Some(0), true),
            (
                Some(
                    json!([{"id":"fixture-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]),
                ),
                "nonempty_array",
                Some(1),
                false,
            ),
            (
                Some(
                    json!([{"id":"PRIVATE_SENTINEL","function":{"arguments":"PRIVATE_SENTINEL"}}]),
                ),
                "nonempty_array",
                Some(1),
                false,
            ),
            (
                Some(json!([null, null, null])),
                "nonempty_array",
                Some(2),
                false,
            ),
            (
                Some(json!({"PRIVATE_SENTINEL":true})),
                "invalid",
                None,
                false,
            ),
            (Some(json!("PRIVATE_SENTINEL")), "invalid", None, false),
            (Some(json!(false)), "invalid", None, false),
            (Some(json!(1)), "invalid", None, false),
        ] {
            let mut v = base.clone();
            if let Some(field) = field {
                v["choices"][0]["message"]["tool_calls"] = field;
            }
            let bytes = serde_json::to_vec(&v).unwrap();
            assert_eq!(shape(&bytes, false, 256, false), accepted);
            let d = diagnostics(&bytes, false, 256, false, 200);
            assert_eq!(d["tool_calls_shape"], expected);
            assert_eq!(d["tool_calls_count_capped"], json!(count));
            assert_eq!(d["no_actual_tool_calls"], accepted);
            assert_eq!(d["tools_absent"], expected == "absent");
            assert_eq!(d["accepted"], accepted);
            assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
            // Neutral representation cannot bypass literal, finish or usage.
            for pointer in [
                "/choices/0/message/content",
                "/choices/0/finish_reason",
                "/usage/completion_tokens",
            ] {
                let mut invalid = v.clone();
                *invalid.pointer_mut(pointer).unwrap() = Value::Null;
                assert!(!shape(
                    &serde_json::to_vec(&invalid).unwrap(),
                    false,
                    256,
                    false
                ));
            }
        }
        assert_eq!(tool_calls_shape(&Value::Null), ("invalid", None));
        let m = manifest();
        assert_eq!(m["schema"], "modelrelay-r03-bounded-v4");
        assert_eq!(m["requests"]["proxy_tool"]["tool_choice"], "required");
        let mut old = m.clone();
        old["schema"] = json!("modelrelay-r03-bounded-v2");
        assert!(
            authorize(
                &serde_json::to_vec(&old).unwrap(),
                &serde_json::to_vec(&consent(&old)).unwrap(),
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
    }

    #[test]
    fn safe_diagnostic_failure_branches() {
        let base = json!({"choices":[{"finish_reason":"stop","message":{"content":"fixture"}}],"usage":{"completion_tokens":8}});
        for (field, value, reason) in [
            ("finish_reason", json!("length"), "stop_finish_matches"),
            ("content", json!("PRIVATE_SENTINEL"), "content_exact_match"),
        ] {
            let mut v = base.clone();
            if field == "content" {
                v["choices"][0]["message"][field] = value;
            } else {
                v["choices"][0][field] = value;
            }
            let d = diagnostics(&serde_json::to_vec(&v).unwrap(), false, 256, false, 200);
            assert!(d["reasons"].as_array().unwrap().contains(&json!(reason)));
            assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
            assert_eq!(d["accepted"], false);
        }
        for (usage, reason) in [
            (Value::Null, "usage_missing_or_invalid"),
            (json!({"completion_tokens":999999}), "usage_over_cap"),
        ] {
            let mut v = base.clone();
            v["usage"] = usage;
            let d = diagnostics(&serde_json::to_vec(&v).unwrap(), false, 256, false, 200);
            assert!(d["reasons"].as_array().unwrap().contains(&json!(reason)));
        }
        let d=diagnostics(b"data: {\"choices\":[{\"finish_reason\":\"length\",\"delta\":{\"reasoning\":null}}]}\n\n",true,256,false,200);
        for reason in [
            "stop_finish_missing",
            "done_missing",
            "reasoning_nonempty_missing",
            "usage_missing_or_invalid",
        ] {
            assert!(d["reasons"].as_array().unwrap().contains(&json!(reason)));
        }
        for (body, class) in [
            (b"PRIVATE_SENTINEL".as_slice(), "invalid_json_error"),
            (
                br#"{"error":{"code":"PRIVATE_SENTINEL","message":"PRIVATE_SENTINEL"}}"#,
                "unrecognized_json_error",
            ),
            (
                br#"{"error":{"code":"unsupported_tool_choice","message":"PRIVATE_SENTINEL"}}"#,
                "unsupported_tool_choice",
            ),
        ] {
            let d = diagnostics(body, false, 512, true, 400);
            assert_eq!(d["http_error_class"], class);
            assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
        }
        for body in [br#"{"error":"PRIVATE_SENTINEL tool_choice tools max_tokens"}"#.as_slice(), br#"{"error":{"type":"invalid_request_error","message":"PRIVATE_SENTINEL tool_choice"}}"#] {
            let d=diagnostics(body,false,512,true,400);
            assert_eq!(d["message_hints_only"]["references_tool_choice"],true);
            assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
        }
        let d = diagnostics(br#"{"error":"PRIVATE_SENTINEL tool_choice: expected \"none\", \"auto\", or \"required\""}"#, false, 512, true, 400);
        for key in [
            "references_quoted_none",
            "references_quoted_auto",
            "references_quoted_required",
        ] {
            assert_eq!(d["message_hints_only"][key], true);
        }
        assert_eq!(d["http_error_class"], "unrecognized_json_error");
        assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
        let mut v = base;
        v["choices"][0]["message"]["tool_calls"] = json!([{"id":"PRIVATE_SENTINEL","type":"PRIVATE_SENTINEL","function":{"name":"PRIVATE_SENTINEL","arguments":"PRIVATE_SENTINEL"}}]);
        let bytes = serde_json::to_vec(&v).unwrap();
        let d = diagnostics(&bytes, false, 512, true, 200);
        assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
        for k in [
            "tool_finish_matches",
            "tool_type_matches",
            "tool_name_matches",
            "args_json_valid",
            "args_unique",
            "args_matches",
            "tool_fixture_mapping",
        ] {
            assert_eq!(d[k], false);
        }
        let fixture = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[{"id":"fixture-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]}}],"usage":{"completion_tokens":8}});
        for (pointer, value, key) in [
            ("/choices/0/message/tool_calls", json!([]), "tool_count_one"),
            (
                "/choices/0/message/tool_calls/0/id",
                json!(""),
                "tool_id_valid",
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                json!("{\"value\":\"wrong\",\"value\":\"fixture\"}"),
                "args_unique",
            ),
            (
                "/choices/0/message/tool_calls/0/function/arguments",
                json!("{\"value\":\"PRIVATE_SENTINEL\"}"),
                "args_matches",
            ),
        ] {
            let mut v = fixture.clone();
            *v.pointer_mut(pointer).unwrap() = value;
            let d = diagnostics(&serde_json::to_vec(&v).unwrap(), false, 512, true, 200);
            assert_eq!(d[key], false);
            assert_eq!(d["accepted"], false);
            assert!(!d.to_string().contains("PRIVATE_SENTINEL"));
        }
        let d = diagnostics(&bytes, false, 256, false, 200);
        assert_eq!(d["no_actual_tool_calls"], false);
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
    fn focused_plan_exact_scope_and_versioned_consent() {
        let original = manifest();
        let m = plan_for_mode(
            UUID,
            original["model_key"].as_str().unwrap(),
            original["expires_unix"].as_u64().unwrap(),
            &original["observer"],
            ExperimentMode::ToolFollowup,
        )
        .unwrap();
        let c = serde_json::to_vec(&consent(&m)).unwrap();
        assert!(
            authorize(
                &serde_json::to_vec(&m).unwrap(),
                &c,
                "reviewed-operator-token",
                1000
            )
            .is_ok()
        );
        assert_eq!(m["limits"]["max_requests"], 2);
        assert_eq!(m["requests"].as_object().unwrap().len(), 2);
        assert_eq!(m["requests"]["proxy_tool"]["messages"][0]["content"], TOOL);
        assert_eq!(m["requests"]["proxy_tool"]["max_tokens"], 512);
        assert_eq!(m["requests"]["proxy_followup"]["max_tokens"], 256);
        assert!(
            authorize(
                &serde_json::to_vec(&m).unwrap(),
                &serde_json::to_vec(&consent(&original)).unwrap(),
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
        for path in [
            "schema",
            "compatibility_contract",
            "experiment_mode",
            "scope",
            "requests",
            "limits",
            "observer",
            "profile",
        ] {
            let mut altered = m.clone();
            altered[path] = json!("old-or-unknown");
            let self_asserted = serde_json::to_vec(&consent(&altered)).unwrap();
            assert!(
                authorize(
                    &serde_json::to_vec(&altered).unwrap(),
                    &self_asserted,
                    "reviewed-operator-token",
                    1000
                )
                .is_err(),
                "{path}"
            );
        }
        let mut old = m.clone();
        old["schema"] = json!("modelrelay-r03-bounded-v3");
        old["compatibility_contract"] =
            json!("lmstudio-required-single-fixture-no-actual-tools-v1");
        assert!(
            authorize(
                &serde_json::to_vec(&old).unwrap(),
                &serde_json::to_vec(&consent(&old)).unwrap(),
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
        assert!(
            authorize(
                &serde_json::to_vec(&m).unwrap(),
                b"{}",
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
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
