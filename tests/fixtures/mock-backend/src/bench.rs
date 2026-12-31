//! Offline deterministic backend fixture for `modelrelay benchmark` acceptance suites.
//! Implements both standard backend lifecycle (`operator_begin`/`snapshot`/`qualify_load`/
//! `qualify_unload`/`qualify_wait_idle`) and `raw_engine_benchmark` (`raw_engine_discover`/
//! `raw_engine_start`/`raw_engine_stop`) with an in-process synthetic loopback HTTP server
//! supporting `/health`, `/tokenize`, `/completion` SSE, and `/v1/chat/completions` SSE.
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct BenchServerState {
    resident: Value,
    runtime_id: String,
    api_key: Option<String>,
    slots: u64,
    in_flight: u64,
    mtp: bool,
    lanes: u64,
}

struct ActiveHttp {
    stop: Arc<AtomicBool>,
    addr: SocketAddr,
    state: Arc<Mutex<BenchServerState>>,
}

impl Drop for ActiveHttp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
    }
}

fn spawn_http(addr: SocketAddr, initial: BenchServerState) -> io::Result<ActiveHttp> {
    let listener = TcpListener::bind(addr)?;
    let bound = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(initial));
    let stop_bg = stop.clone();
    let state_bg = state.clone();
    thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = stream.set_nonblocking(false);
                    let st = state_bg.clone();
                    thread::spawn(move || {
                        let _ = handle_http(&mut stream, &st);
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    Ok(ActiveHttp {
        stop,
        addr: bound,
        state,
    })
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Option<String>, Vec<u8>)> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).ok()? == 0 {
        return None;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut content_len: usize = 0;
    let mut auth: Option<String> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().ok()?;
            } else if k.eq_ignore_ascii_case("authorization") {
                auth = Some(v.trim().to_owned());
            }
        }
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some((method, path, auth, body))
}

fn handle_http(stream: &mut TcpStream, state: &Arc<Mutex<BenchServerState>>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let Some((method, path, auth, body)) = read_http_request(stream) else {
        return stream.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };

    let (expected_key, runtime_id, mtp, lanes) = {
        let st = state.lock().unwrap();
        (st.api_key.clone(), st.runtime_id.clone(), st.mtp, st.lanes)
    };
    if let Some(key) = expected_key {
        let expected_hdr = format!("Bearer {key}");
        if auth.as_deref() != Some(expected_hdr.as_str()) {
            return stream.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }

    if method == "GET" && path == "/health" {
        let payload = br#"{"status":"ok"}"#;
        return write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        )
        .and_then(|()| stream.write_all(payload));
    }

    let req_json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

    if method == "POST" && path == "/tokenize" {
        let content = req_json["content"].as_str().unwrap_or("");
        // Deterministic ~3 chars per token synthetic tokenizer.
        let mut tokens = Vec::with_capacity(content.len() / 3 + 16);
        let mut hash: u32 = 17;
        for (idx, chunk) in content.as_bytes().chunks(3).enumerate() {
            for &b in chunk {
                hash = hash.wrapping_mul(31).wrapping_add(u32::from(b));
            }
            tokens.push(((hash ^ (idx as u32)) % 30_000) + 10);
        }
        let payload = serde_json::to_vec(&json!({ "tokens": tokens }))?;
        return write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        )
        .and_then(|()| stream.write_all(&payload));
    }

    // Synthetic speed curve driven deterministically by runtime_id, mtp, and lanes.
    let base_prompt_tps = if runtime_id.contains("slow") {
        1800.0
    } else {
        3200.0
    } + (lanes as f64) * 50.0;
    let base_decode_tps = (if runtime_id.contains("slow") {
        55.0
    } else {
        80.0
    }) * (if mtp { 1.45 } else { 1.0 });

    if method == "POST" && path == "/completion" {
        let prompt_len = req_json["prompt"].as_array().map_or(128usize, Vec::len);
        let n_predict = req_json["n_predict"].as_u64().unwrap_or(32).max(1);
        let cache_prompt = req_json["cache_prompt"].as_bool().unwrap_or(false);
        let cache_n = if cache_prompt {
            prompt_len.saturating_sub(16)
        } else {
            0
        };
        let prompt_n = prompt_len.saturating_sub(cache_n).max(1);
        let prompt_ms = (prompt_n as f64 / base_prompt_tps) * 1000.0;
        let predicted_ms = (n_predict as f64 / base_decode_tps) * 1000.0;
        thread::sleep(Duration::from_millis(5));

        stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        )?;
        stream.write_all(b"data: {\"content\":\"ok\",\"stop\":false}\n\n")?;
        let final_ev = json!({
            "content": "",
            "stop": true,
            "truncated": false,
            "timings": {
                "cache_n": cache_n,
                "prompt_n": prompt_n,
                "prompt_ms": prompt_ms,
                "prompt_per_second": base_prompt_tps,
                "predicted_n": n_predict,
                "predicted_ms": predicted_ms,
                "predicted_per_second": base_decode_tps
            }
        });
        writeln!(stream, "data: {final_ev}\n")?;
        stream.write_all(b"data: [DONE]\n\n")?;
        return Ok(());
    }

    if method == "POST" && path == "/v1/chat/completions" {
        {
            let mut st = state.lock().unwrap();
            if st.slots > 0 && st.in_flight >= st.slots {
                return stream.write_all(
                    b"HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
            st.in_flight += 1;
        }
        let max_tokens = req_json["max_tokens"].as_u64().unwrap_or(32).max(1);
        let msg_bytes: usize = req_json["messages"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["content"].as_str())
                    .map(str::len)
                    .sum()
            })
            .unwrap_or(256);
        let prompt_tokens = (msg_bytes / 3).max(16) as u64;
        thread::sleep(Duration::from_millis(8));

        stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        )?;
        let c1 = json!({
            "id": "chatcmpl-bench",
            "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": {"role": "assistant", "content": "ok "}, "finish_reason": null}]
        });
        writeln!(stream, "data: {c1}\n")?;
        thread::sleep(Duration::from_millis(5));
        let c2 = json!({
            "id": "chatcmpl-bench",
            "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": {"content": "done"}, "finish_reason": "stop"}],
            "usage": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": max_tokens,
                "total_tokens": prompt_tokens + max_tokens
            },
            "timings": {
                "prompt_per_second": base_prompt_tps,
                "predicted_per_second": base_decode_tps
            }
        });
        writeln!(stream, "data: {c2}\n")?;
        stream.write_all(b"data: [DONE]\n\n")?;
        let mut st = state.lock().unwrap();
        st.in_flight = st.in_flight.saturating_sub(1);
        return Ok(());
    }

    stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

fn valid_settings(settings: &Value, slots: u64, unified: bool) -> bool {
    let Some(obj) = settings.as_object() else {
        return false;
    };
    if let Some(lanes) = obj.get("lanes")
        && !matches!(lanes.as_u64(), Some(1..=64))
    {
        return false;
    }
    if let Some(mtp) = obj.get("mtp")
        && !mtp.is_boolean()
    {
        return false;
    }
    if slots > 1 && !unified {
        return false;
    }
    if let Some(u) = obj.get("useUnifiedKvCache").and_then(Value::as_bool)
        && slots > 1
        && !u
    {
        return false;
    }
    true
}

fn validate_profile(params: &Value) -> bool {
    let Some(model) = params["model"].as_str().filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    let _ = model;
    let Some(context) = params["context"]
        .as_u64()
        .filter(|&c| (512..=2_097_152).contains(&c))
    else {
        return false;
    };
    let _ = context;
    let slots = params
        .get("max_parallel")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    let unified = params
        .get("unified_kv_cache")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    (1..=4).contains(&slots) && valid_settings(&params["settings"], slots, unified)
}

fn write_frame(output: &mut impl Write, val: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(val)?;
    output.write_all(&(body.len() as u32).to_be_bytes())?;
    output.write_all(&body)?;
    output.flush()
}

fn fault_mode() -> String {
    if let Ok(s) = fs::read_to_string("fault.txt") {
        return s.trim().to_owned();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Ok(s) = fs::read_to_string(dir.join("fault.txt"))
    {
        return s.trim().to_owned();
    }
    String::new()
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut last = 0u64;
    let mut profiles: Vec<Value> = Vec::new();
    let mut lifecycle_http: Option<ActiveHttp> = None;
    let mut raw_http: Option<(String, ActiveHttp)> = None;
    let run_id = format!("benchrun{}", std::process::id());
    let mut next_raw = 0u64;

    loop {
        let mut prefix = [0u8; 4];
        if input.read_exact(&mut prefix).is_err() {
            return Ok(());
        }
        let len = u32::from_be_bytes(prefix) as usize;
        if !(1..=262_144).contains(&len) {
            return Ok(());
        }
        let mut bytes = vec![0u8; len];
        input.read_exact(&mut bytes)?;
        let req: Value = serde_json::from_slice(&bytes)?;
        let Some(id) = req["id"].as_u64().filter(|n| *n > last) else {
            return Ok(());
        };
        last = id;
        let Some(method) = req["method"].as_str() else {
            return Ok(());
        };
        let params = &req["params"];
        let fault = fault_mode();

        let reply: Result<Value, Option<String>> = (|| match method {
            "hello" if params == &json!({"min": 1, "max": 1}) => Ok(json!({
                "plugin": "mock-bench",
                "version": 1,
                "capabilities": [
                    "validate",
                    "inspect",
                    "lifecycle",
                    "settings_schema",
                    "discover_models",
                    "http_cancel",
                    "raw_engine_benchmark",
                    "profile_calibration"
                ]
            })),
            "settings_schema" => Ok(json!({
                "default_endpoint": "127.0.0.1:18080",
                "supports_local_desktop": false,
                "sections": [{
                    "id": "load",
                    "title": "Mock load settings",
                    "fields": [
                        {
                            "key": "lanes",
                            "label": "Compute lanes",
                            "help": "Synthetic lane count",
                            "advanced": false,
                            "required": false,
                            "kind": {"type": "integer", "min": 1, "max": 64, "step": 1}
                        },
                        {
                            "key": "mtp",
                            "label": "Synthetic MTP",
                            "help": "Synthetic decode multiplier",
                            "advanced": false,
                            "required": false,
                            "kind": {"type": "boolean"}
                        }
                    ]
                }]
            })),
            "discover_models" => Ok(json!({
                "models": [{
                    "key": "mock/model-7b",
                    "display_name": "Mock 7B",
                    "kind": "llm",
                    "size_bytes": 4_294_967_296u64
                }]
            })),
            "validate" if validate_profile(params) => {
                profiles.push(params.clone());
                Ok(json!({"valid": true}))
            }
            "inspect" => Ok(json!({
                "state": if fault == "foreign" { "unknown" } else { "empty" },
                "endpoint": "127.0.0.1:18080"
            })),
            "operator_begin" => {
                let ep_str = params["endpoint"]
                    .as_str()
                    .ok_or_else(|| Some("missing endpoint".into()))?;
                let ep: SocketAddr = ep_str
                    .parse()
                    .map_err(|_| Some("invalid endpoint".into()))?;
                if !ep.ip().is_loopback() {
                    return Err(Some("non-loopback endpoint rejected".into()));
                }
                let http = spawn_http(
                    ep,
                    BenchServerState {
                        resident: Value::Null,
                        runtime_id: "mock-lifecycle".into(),
                        api_key: None,
                        slots: 4,
                        in_flight: 0,
                        mtp: false,
                        lanes: 2,
                    },
                )
                .map_err(|_| Some("failed to bind lifecycle mock server".into()))?;
                let actual_ep = http.addr;
                lifecycle_http = Some(http);
                Ok(json!({"endpoint": actual_ep, "run": run_id}))
            }
            "snapshot" => {
                let http = lifecycle_http
                    .as_ref()
                    .ok_or_else(|| Some("not in lifecycle session".into()))?;
                if fault == "foreign" {
                    Ok(json!({
                        "epoch": 1,
                        "idle": true,
                        "resident": {
                            "instance": "foreign-unowned",
                            "profile": "foreign",
                            "model": "other/model",
                            "context": 8192,
                            "settings": {"lanes": 1}
                        }
                    }))
                } else {
                    let st = http.state.lock().unwrap();
                    Ok(json!({
                        "epoch": 1,
                        "idle": st.in_flight == 0,
                        "resident": st.resident
                    }))
                }
            }
            "qualify_load" => {
                let http = lifecycle_http
                    .as_ref()
                    .ok_or_else(|| Some("not in lifecycle session".into()))?;
                let _ = write_frame(&mut output, &json!({"id": id, "progress": 50}));
                let res = &params["resident"];
                let mut st = http.state.lock().unwrap();
                st.resident = res.clone();
                st.lanes = res["settings"]["lanes"].as_u64().unwrap_or(2);
                st.mtp = res["settings"]["mtp"].as_bool().unwrap_or(false);
                st.slots = res["settings"]["maxParallelPredictions"]
                    .as_u64()
                    .unwrap_or(4);
                drop(st);
                let _ = write_frame(&mut output, &json!({"id": id, "progress": 100}));
                Ok(json!({"applied": true}))
            }
            "qualify_unload" => {
                let http = lifecycle_http
                    .as_ref()
                    .ok_or_else(|| Some("not in lifecycle session".into()))?;
                http.state.lock().unwrap().resident = Value::Null;
                Ok(json!({"applied": true}))
            }
            "qualify_wait_idle" => {
                let http = lifecycle_http
                    .as_ref()
                    .ok_or_else(|| Some("not in lifecycle session".into()))?;
                let st = http.state.lock().unwrap();
                Ok(json!({
                    "epoch": 1,
                    "resident": st.resident,
                    "idle": true,
                    "settled_ms": 5,
                    "polls": 1
                }))
            }
            "calibrate_profile" => {
                if fault == "foreign" || lifecycle_http.is_some() || raw_http.is_some() {
                    return Err(Some("foreign resident present".into()));
                }
                let model = params["model"].as_str().ok_or(None)?;
                let resolved = match model {
                    "mock/model-7b" | "model-7b" => "mock/model-7b",
                    "mock/model-3b" | "model-3b" => "mock/model-3b",
                    _ => return Err(Some("unknown or ambiguous model".into())),
                };
                if !validate_profile(params) {
                    return Err(Some("invalid calibration profile".into()));
                }
                let mut settings = params["settings"].as_object().ok_or(None)?.clone();
                settings.entry("lanes").or_insert(json!(2));
                settings.entry("mtp").or_insert(json!(false));
                settings.insert(
                    "maxParallelPredictions".into(),
                    params["max_parallel"].clone(),
                );
                settings.insert(
                    "useUnifiedKvCache".into(),
                    params["unified_kv_cache"].clone(),
                );
                Ok(
                    json!({"resolved_model_key":resolved,"context":params["context"],
                    "max_parallel":params["max_parallel"],"unified_kv_cache":params["unified_kv_cache"],
                    "canonical_settings":settings,"load_ms":42}),
                )
            }
            "raw_engine_discover" => Ok(json!({
                "runtimes": [
                    {
                        "id": "mock-rt-fast",
                        "version": "2.90.0",
                        "variant": "cuda11",
                        "build": "mock-llama commit fast001",
                        "exe_sha256": "1".repeat(64),
                        "exact_token_eval": true
                    },
                    {
                        "id": "mock-rt-slow",
                        "version": "2.89.0",
                        "variant": "cuda11",
                        "build": "mock-llama commit slow001",
                        "exe_sha256": "2".repeat(64),
                        "exact_token_eval": true
                    }
                ],
                "models": [{
                    "id": "mock/model-7b",
                    "display_name": "Mock 7B",
                    "primary_path": "mock/model-7b.gguf",
                    "shard_count": 1,
                    "total_bytes": 4_294_967_296u64,
                    "mmproj_path": "mock/mmproj.gguf",
                    "model_sha256_prefix": "abcdef0123456789"
                }],
                "sweepable_keys": ["lanes", "mtp"]
            })),
            "raw_engine_start" => {
                if raw_http.is_some() {
                    return Err(Some("raw engine already active".into()));
                }
                let started = Instant::now();
                let rt_id = params["runtime_id"]
                    .as_str()
                    .unwrap_or("mock-rt-fast")
                    .to_owned();
                let slots = params["max_parallel"].as_u64().unwrap_or(1);
                let mtp = params["settings"]["mtp"].as_bool().unwrap_or(false);
                let lanes = params["settings"]["lanes"].as_u64().unwrap_or(2);
                let _ = write_frame(&mut output, &json!({"id": id, "progress": 50}));
                let api_key = format!("mock-key-{}", next_raw + 1);
                let http = spawn_http(
                    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)),
                    BenchServerState {
                        resident: Value::Null,
                        runtime_id: rt_id,
                        api_key: Some(api_key.clone()),
                        slots,
                        in_flight: 0,
                        mtp,
                        lanes,
                    },
                )
                .map_err(|_| Some("failed to bind raw mock server".into()))?;
                let ep = http.addr;
                next_raw += 1;
                let session_id = format!("raw-mock-{next_raw}");
                raw_http = Some((session_id.clone(), http));
                let _ = write_frame(&mut output, &json!({"id": id, "progress": 100}));
                Ok(json!({
                    "session_id": session_id,
                    "endpoint": ep,
                    "api_key": api_key,
                    "load_ms": started.elapsed().as_millis().max(12) as u64,
                    "exact_token_eval": true,
                    "verified_modules": ["mock-cuda.dll"],
                    "resolved_flags": ["--ctx-size", params["context"].to_string(), "--parallel", slots.to_string()]
                }))
            }
            "raw_engine_stop" => {
                let sid = params["session_id"].as_str().unwrap_or("");
                if raw_http.as_ref().is_some_and(|(s, _)| s == sid) {
                    raw_http = None;
                    Ok(json!({"applied": true}))
                } else {
                    Err(Some("unknown raw session".into()))
                }
            }
            _ => Err(None),
        })();

        let out = match reply {
            Ok(res) => json!({"id": id, "result": res}),
            Err(Some(detail)) => json!({"id": id, "error": "rejected", "detail": detail}),
            Err(None) => json!({"id": id, "error": "rejected"}),
        };
        write_frame(&mut output, &out)?;
    }
}
