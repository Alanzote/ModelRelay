use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    sync::{Arc, Mutex},
    time::Duration,
};
mod http;
#[path = "../../http_request.rs"]
mod http_request;
mod storage;

#[derive(Default)]
struct State {
    resident: Value,
    busy: bool,
}
type Shared = Arc<Mutex<State>>;

fn record(method: &str) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open("calls.txt")?
        .write_all(format!("{method}\n").as_bytes())
}

fn valid_profile(value: &Value) -> bool {
    value["model"].as_str().is_some_and(|m| !m.is_empty())
        && value["context"].as_u64().is_some_and(|n| n > 0)
        && value["settings"].as_object().is_some_and(|s| s.len() == 1)
        && matches!(value["settings"]["lanes"].as_u64(), Some(1..=16))
}

fn valid_resident(value: &Value) -> bool {
    value.as_object().is_some_and(|r| r.len() == 5)
        && ["instance", "profile"]
            .iter()
            .all(|key| value[*key].as_str().is_some_and(|s| !s.is_empty()))
        && valid_profile(value)
        && value["context"].as_u64().unwrap() <= u64::from(u32::MAX)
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
        let busy = state.busy || fault == "busy";
        let resident = &mut state.resident;
        let result = match method {
            "hello" if params == &json!({"min":1,"max":1}) => {
                let mut info = json!({"plugin":"mock","version":1,"capabilities":["inspect","validate","probe","simulation"]});
                match fault {
                    "incompatible" => info["version"] = json!(2),
                    "wrong-plugin" => info["plugin"] = json!("other"),
                    "missing-capability" => info["capabilities"] = json!(["inspect"]),
                    _ => (),
                }
                info
            }
            "validate" if params.as_object().unwrap().len() == 3 && valid_profile(params) => {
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
            "sim_load"
                if store.is_some()
                    && params.as_object().unwrap().len() == 2
                    && params["epoch"] == 1
                    && !busy
                    && resident.is_null()
                    && valid_resident(&params["resident"])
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
