use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
mod http;
#[path = "../../http_request.rs"]
mod http_request;
mod storage;

#[derive(Default)]
struct State {
    resident: Value,
    predictions: u64,
}
type Shared = Arc<Mutex<State>>;

fn record(method: &str) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open("calls.txt")?
        .write_all(format!("{method}\n").as_bytes())
}

fn parallel(settings: &Value) -> Option<u64> {
    let fields = settings.as_object()?;
    if !matches!(settings["lanes"].as_u64(), Some(1..=16))
        || !fields.keys().all(|key| {
            matches!(
                key.as_str(),
                "lanes" | "maxParallelPredictions" | "useUnifiedKvCache"
            )
        })
        || fields
            .get("useUnifiedKvCache")
            .is_some_and(|flag| !flag.is_boolean())
    {
        return None;
    }
    let slots = fields
        .get("maxParallelPredictions")
        .map_or(Some(1), Value::as_u64)?;
    ((1..=4).contains(&slots) && (slots == 1 || settings["useUnifiedKvCache"] == true))
        .then_some(slots)
}

fn valid_profile(value: &Value) -> bool {
    value["model"]
        .as_str()
        .is_some_and(|m| !m.trim().is_empty())
        && value["context"]
            .as_u64()
            .is_some_and(|n| n > 0 && n <= u64::from(u32::MAX))
        && parallel(&value["settings"]).is_some()
}

fn validate(value: &Value) -> bool {
    let Some(slots) = value.get("max_parallel").map_or(Some(1), Value::as_u64) else {
        return false;
    };
    let Some(unified) = value
        .get("unified_kv_cache")
        .map_or(Some(false), Value::as_bool)
    else {
        return false;
    };
    value.as_object().is_some_and(|obj| {
        obj.keys().all(|key| {
            matches!(
                key.as_str(),
                "model" | "context" | "settings" | "max_parallel" | "unified_kv_cache"
            )
        })
    }) && valid_profile(value)
        && parallel(&value["settings"]) == Some(slots)
        && (slots == 1 || unified)
        && (!unified || value["settings"]["useUnifiedKvCache"] == true)
}

fn valid_resident(value: &Value) -> bool {
    value.as_object().is_some_and(|r| r.len() == 5)
        && ["instance", "profile"]
            .iter()
            .all(|key| value[*key].as_str().is_some_and(|s| !s.is_empty()))
        && valid_profile(value)
}

fn snapshot(resident: &Value, busy: bool, fault: &str) -> Value {
    if fault == "unknown" {
        return Value::Null;
    }
    let mut view = resident.clone();
    if !view.is_null() {
        match fault {
            "foreign" => {
                view["instance"] = json!(format!(
                    "foreign-{}",
                    resident["instance"].as_str().unwrap()
                ))
            }
            "drift" => {
                view["settings"]["lanes"] =
                    json!(resident["settings"]["lanes"].as_u64().unwrap() + 1)
            }
            _ => (),
        }
    }
    json!({"epoch":if fault == "restart" {2} else {1}, "idle":!busy && fault != "busy", "resident":view})
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut last = 0;
    let shared = Shared::default();
    let mut store = None;
    let mut profiles = Vec::new();
    loop {
        let mut prefix = [0; 4];
        if input.read_exact(&mut prefix).is_err() {
            return Ok(());
        }
        let len = u32::from_be_bytes(prefix);
        if !(1..=65536).contains(&len) {
            return Ok(());
        }
        let mut bytes = vec![0; len as usize];
        input.read_exact(&mut bytes)?;
        let request: Value = serde_json::from_slice(&bytes)?;
        let Some(id) = request["id"].as_u64().filter(|n| *n > last) else {
            return Ok(());
        };
        last = id;
        let Some(method) = request["method"].as_str() else {
            return Ok(());
        };
        let params = &request["params"];
        if request.as_object().unwrap().len() != 3
            || !params.is_object()
            || !matches!(
                method,
                "hello"
                    | "validate"
                    | "inspect"
                    | "probe"
                    | "snapshot"
                    | "wait_idle"
                    | "sim_load"
                    | "sim_unload"
                    | "sim_listen"
            )
        {
            return Ok(());
        }
        record(method)?;
        let fault = fs::read_to_string("fault.txt").unwrap_or_default();
        let fault = fault.trim();
        let mut reply_id = id;
        let mut state = shared.lock().unwrap();
        let busy = state.predictions != 0 || fault == "busy";
        let resident = &mut state.resident;
        let result = match method {
            "hello" if params == &json!({"min":1,"max":1}) => {
                let mut info = json!({"plugin":"mock","version":1,"capabilities":["inspect","validate","probe","simulation","http_cancel"]});
                match fault {
                    "incompatible" => info["version"] = json!(2),
                    "wrong-plugin" => info["plugin"] = json!("other"),
                    "missing-capability" => info["capabilities"] = json!(["inspect"]),
                    _ => (),
                }
                info
            }
            "validate" if store.is_none() && profiles.len() < 2048 && validate(params) => {
                profiles.push(params.clone());
                json!({"valid":true})
            }
            "sim_listen" if store.is_none() && params.as_object().unwrap().len() == 1 => {
                if let Some(endpoint) = http::listen(&params["endpoint"], shared.clone()) {
                    let (file, saved) = storage::open()?;
                    *resident = saved;
                    store = Some(file);
                    json!({"endpoint":endpoint})
                } else {
                    Value::Null
                }
            }
            "snapshot" if store.is_some() && params == &json!({}) => {
                snapshot(resident, busy, fault)
            }
            "wait_idle"
                if store.is_some()
                    && params["epoch"] == 1
                    && !resident.is_null()
                    && params["instance"] == resident["instance"]
                    && params["timeout_ms"].as_u64().is_some() =>
            {
                let timeout_ms = params["timeout_ms"].as_u64().unwrap().clamp(100, 120_000);
                let min_checks = params
                    .get("min_idle_checks")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 5) as u32;
                let dwell_ms = params
                    .get("dwell_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .clamp(0, 2_000);
                drop(state);
                let started = Instant::now();
                let deadline = started + Duration::from_millis(timeout_ms);
                let mut polls = 0u32;
                let mut consecutive = 0u32;
                let mut settled = Value::Null;
                loop {
                    let cur_fault = fs::read_to_string("fault.txt").unwrap_or_default();
                    let cur_fault = cur_fault.trim();
                    let cur = shared.lock().unwrap();
                    let snap = snapshot(&cur.resident, cur.predictions != 0, cur_fault);
                    drop(cur);
                    polls += 1;
                    if snap.is_null() || snap["epoch"] != 1 {
                        break;
                    }
                    if snap["idle"] == true {
                        consecutive += 1;
                        if consecutive >= min_checks {
                            settled = json!({
                                "epoch": 1,
                                "resident": snap["resident"],
                                "idle": true,
                                "settled_ms": started.elapsed().as_millis() as u64,
                                "polls": polls,
                            });
                            break;
                        }
                        let rem = deadline.saturating_duration_since(Instant::now());
                        if rem.is_zero() {
                            break;
                        }
                        if dwell_ms > 0 {
                            std::thread::sleep(Duration::from_millis(dwell_ms).min(rem));
                        }
                    } else {
                        consecutive = 0;
                        let rem = deadline.saturating_duration_since(Instant::now());
                        if rem.is_zero() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50).min(rem));
                    }
                }
                state = shared.lock().unwrap();
                settled
            }
            "sim_load"
                if store.is_some()
                    && params.as_object().unwrap().len() == 2
                    && params["epoch"] == 1
                    && !busy
                    && resident.is_null()
                    && valid_resident(&params["resident"])
                    && profiles.iter().any(|profile| {
                        ["model", "context", "settings"]
                            .iter()
                            .all(|key| profile[*key] == params["resident"][*key])
                    })
                    && fault != "load-fail" =>
            {
                *resident = params["resident"].clone();
                if fault == "wrong-loaded" {
                    resident["context"] = json!(resident["context"].as_u64().unwrap() + 1);
                }
                storage::save(store.as_mut().unwrap(), resident)?;
                if fault == "pause-load" {
                    storage::pause(method)?;
                }
                if fault == "lost-load" {
                    std::process::exit(17);
                }
                json!({"applied":true})
            }
            "sim_unload"
                if store.is_some()
                    && params.as_object().unwrap().len() == 2
                    && params["epoch"] == 1
                    && !busy
                    && !resident.is_null()
                    && params["instance"] == resident["instance"]
                    && fault != "unload-fail" =>
            {
                if fault != "stuck" {
                    *resident = Value::Null;
                }
                storage::save(store.as_mut().unwrap(), resident)?;
                if fault == "pause-unload" {
                    storage::pause(method)?;
                }
                if fault == "lost-unload" {
                    std::process::exit(18);
                }
                json!({"applied":true})
            }
            "inspect" if params == &json!({}) => {
                let observed = match fault {
                    "unknown" | "busy" => fault,
                    _ if store.is_some() && resident.is_null() => "empty",
                    _ if store.is_none() && storage::verified_empty() => "empty",
                    _ => "unknown",
                };
                json!({"state":observed,"endpoint":if fault=="remote" {"192.0.2.1:12345"}else{"127.0.0.1:12345"}})
            }
            "probe" if params == &json!({}) => {
                match fault {
                    "crash" => std::process::exit(17),
                    "timeout" => std::thread::sleep(Duration::from_secs(10)),
                    "oversized" => return output.write_all(&65537u32.to_be_bytes()),
                    "truncated" => return output.write_all(b"\0\0\0\x08{"),
                    "malformed" => return output.write_all(b"\0\0\0\x01{"),
                    "wrong-id" => reply_id += 1,
                    _ => (),
                }
                if fault == "reject" {
                    Value::Null
                } else {
                    json!({"applied":true})
                }
            }
            _ => Value::Null,
        };
        drop(state);
        let reply = if result.is_null() {
            json!({"id":reply_id,"error":"rejected"})
        } else {
            json!({"id":reply_id,"result":result})
        };
        let body = serde_json::to_vec(&reply)?;
        output.write_all(&(body.len() as u32).to_be_bytes())?;
        output.write_all(&body)?;
        output.flush()?;
    }
}

#[test]
fn slots_require_matching_load_settings() {
    let mut profile = json!({"model":"fixture","context":8192,"settings":{"lanes":1}});
    assert!(validate(&profile));
    profile["max_parallel"] = json!(2);
    profile["unified_kv_cache"] = json!(true);
    assert!(!validate(&profile));
    profile["settings"]["maxParallelPredictions"] = json!(2);
    assert!(!validate(&profile));
    profile["settings"]["useUnifiedKvCache"] = json!(true);
    assert!(validate(&profile));
    profile["max_parallel"] = json!(3);
    assert!(!validate(&profile));
}
