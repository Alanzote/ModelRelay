use serde_json::{Value, json};
#[cfg(test)]
use std::collections::VecDeque;
use std::{
    io::ErrorKind,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};
use tungstenite::{Message, WebSocket};

#[cfg(not(test))]
#[path = "peer/http.rs"]
mod http;

pub(super) struct Peer {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    worker: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct State {
    active: Option<TcpStream>,
    stopping: bool,
    predictions: u64,
    #[cfg(not(test))]
    http_worker: Option<JoinHandle<()>>,
    fault: String,
    #[cfg(test)]
    calls: Vec<String>,
    #[cfg(test)]
    processing_sequence: VecDeque<(&'static str, u64)>,
    #[cfg(not(test))]
    trace: Option<std::fs::File>,
    model: Option<Model>,
    generation: u64,
}

struct Model {
    info: Value,
    config: Value,
}

impl Peer {
    pub(super) fn new() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        let worker = thread::spawn(move || {
            while !shared.lock().unwrap().stopping {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream.set_nodelay(true).unwrap();
                        {
                            let mut state = shared.lock().unwrap();
                            if state.stopping {
                                break;
                            }
                            state.active = Some(stream.try_clone().unwrap());
                        }
                        serve(stream, &shared);
                        shared.lock().unwrap().active = None;
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        thread::park_timeout(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            state,
            worker: Some(worker),
        }
    }

    #[cfg(not(test))]
    pub(super) fn listen(&self, endpoint: SocketAddr) -> Result<(), ()> {
        self.state.lock().unwrap().trace =
            Some(std::fs::File::create_new("calls.txt").map_err(|_| ())?);
        http::listen(endpoint, Arc::clone(&self.state))
    }

    pub(super) fn address(&self) -> SocketAddr {
        self.address
    }
    pub(super) fn fault(&self, mode: &str) {
        self.state.lock().unwrap().fault = mode.into();
    }
    #[cfg(test)]
    pub(super) fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }
    #[cfg(test)]
    pub(super) fn set_processing_sequence(
        &self,
        seq: impl IntoIterator<Item = (&'static str, u64)>,
    ) {
        self.state.lock().unwrap().processing_sequence = seq.into_iter().collect();
    }
    #[cfg(test)]
    pub(super) fn resident(&self) -> bool {
        self.state.lock().unwrap().model.is_some()
    }
    pub(super) fn reset_backend(&self) {
        let mut state = self.state.lock().unwrap();
        if state.predictions != 0 {
            return;
        }
        state.model = None;
        if let Some(stream) = &state.active {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        {
            let mut state = self.state.lock().unwrap();
            state.stopping = true;
            if let Some(stream) = &state.active {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        #[cfg(not(test))]
        {
            let worker = self.state.lock().unwrap().http_worker.take();
            if let Some(worker) = worker {
                worker.thread().unpark();
                worker.join().unwrap();
            }
        }
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            worker.join().unwrap();
        }
    }
}

fn read(ws: &mut WebSocket<TcpStream>) -> Option<Value> {
    let Message::Text(text) = ws.read().ok()? else {
        return None;
    };
    serde_json::from_str(&text).ok()
}

fn serve(stream: TcpStream, shared: &Mutex<State>) -> Option<()> {
    let mut ws = tungstenite::accept(stream).ok()?;
    let auth = read(&mut ws)?;
    if auth.as_object()?.len() != 3
        || auth["authVersion"] != 1
        || auth["clientIdentifier"]
            .as_str()?
            .strip_prefix("guest:")?
            .is_empty()
        || auth["clientPasskey"].as_str()?.is_empty()
    {
        return None;
    }
    ws.send(Message::text(r#"{"success":true}"#)).ok()?;
    for id in 0_u64.. {
        let request = read(&mut ws)?;
        // Never hold the state lock during socket I/O, including fault disconnects.
        let replies = shared.lock().unwrap().handle(id, &request)?;
        let disconnect = replies.last()?["type"] == "channelSend";
        for reply in replies {
            ws.send(Message::text(reply.to_string())).ok()?;
        }
        if disconnect {
            return None;
        }
    }
    Some(())
}

impl State {
    fn record(&mut self, method: &str) -> std::io::Result<()> {
        #[cfg(test)]
        self.calls.push(method.into());
        #[cfg(not(test))]
        {
            use std::io::Write;
            let file = self.trace.as_mut().ok_or(ErrorKind::NotConnected)?;
            file.write_all(format!("{method}\n").as_bytes())?;
        }
        Ok(())
    }
    fn handle(&mut self, id: u64, request: &Value) -> Option<Vec<Value>> {
        let endpoint = request["endpoint"].as_str()?;
        if !matches!(
            endpoint,
            "listLoaded"
                | "getLoadConfig"
                | "getBasePredictionConfig"
                | "getInstanceProcessingState"
                | "loadModel"
                | "unloadModel"
        ) {
            return None;
        }
        self.record(endpoint).ok()?;
        if self.predictions != 0 && matches!(endpoint, "loadModel" | "unloadModel") {
            return None;
        }
        if endpoint == "loadModel" {
            return self.load(id, request);
        }
        let mut expected = json!({"type":"rpcCall","callId":id,"endpoint":endpoint});
        if endpoint != "listLoaded" {
            let info = &self.model.as_ref()?.info;
            expected["parameter"] = if endpoint == "unloadModel" {
                json!({"identifier":info["identifier"]})
            } else {
                json!({"specifier":{"type":"instanceReference","instanceReference":info["instanceReference"]}})
            };
            if endpoint == "getInstanceProcessingState" {
                expected["parameter"]["throwIfNotFound"] = json!(true);
            }
        }
        if request != &expected {
            return None;
        }
        let mut reply = json!({"type":"rpcResult","callId":id});
        reply["result"] = match endpoint {
            "listLoaded" => self.list(),
            "getLoadConfig" => {
                let mut config = self.model.as_ref()?.config.clone();
                if self.fault == "drift" {
                    let context = config["fields"]
                        .as_array_mut()?
                        .iter_mut()
                        .find(|field| field["key"] == "llm.load.contextLength")?;
                    context["value"] = json!(context["value"].as_u64()?.wrapping_add(1));
                }
                config
            }
            "getBasePredictionConfig" => {
                let fields: Vec<_> = (0..9)
                    .map(|i| {
                        let value = if i == 0 && self.fault == "prediction" {
                            99
                        } else {
                            i
                        };
                        json!({"key":format!("prediction.{i}"),"value":value})
                    })
                    .collect();
                json!({"fields":fields})
            }
            "getInstanceProcessingState" => {
                #[cfg(test)]
                if let Some((status, queued)) = self.processing_sequence.pop_front() {
                    json!({ "status": status, "queued": queued })
                } else {
                    json!({
                        "status": if self.predictions != 0 || self.fault == "busy" { "generating" } else { "idle" },
                        "queued": u8::from(self.fault == "queued")
                    })
                }
                #[cfg(not(test))]
                json!({
                    "status": if self.predictions != 0 || self.fault == "busy" { "generating" } else { "idle" },
                    "queued": u8::from(self.fault == "queued")
                })
            }
            "unloadModel" => {
                if self.fault != "stuck" {
                    self.model = None;
                }
                match self.fault.as_str() {
                    "lost-unload" => return None,
                    "bad-ack" => Value::Null,
                    _ => return Some(vec![reply]),
                }
            }
            _ => return None,
        };
        Some(vec![reply])
    }

    fn list(&self) -> Value {
        let Some(model) = &self.model else {
            return json!([]);
        };
        let mut info = model.info.clone();
        match self.fault.as_str() {
            "foreign" => {
                info["identifier"] =
                    json!(format!("other-{}", info["identifier"].as_str().unwrap()))
            }
            "reference" => info["instanceReference"] = json!("replacement"),
            "device" => info["deviceIdentifier"] = json!("other-device"),
            "multiple" => return json!([info, info]),
            _ => {}
        }
        json!([info])
    }

    fn load(&mut self, id: u64, request: &Value) -> Option<Vec<Value>> {
        let p = &request["creationParameter"];
        let key = p["modelKey"].as_str()?;
        let identifier = p["identifier"].as_str()?;
        let config = &p["loadConfigStack"]["layers"][0]["config"];
        if self.model.is_some()
            || key.is_empty()
            || identifier.is_empty()
            || !config["fields"].is_array()
            || request
                != &json!({
                    "type":"channelCreate","endpoint":"loadModel","channelId":id,
                    "creationParameter":{"modelKey":key,"identifier":identifier,
                        "loadConfigStack":{"layers":[{"layerName":"apiOverride","config":config}]}}
                })
        {
            return None;
        }
        self.generation += 1;
        let info = json!({"type":"llm","modelKey":key,"identifier":identifier,
            "instanceReference":format!("ref-{}",self.generation),"deviceIdentifier":null});
        self.model = Some(Model {
            info: info.clone(),
            config: config.clone(),
        });
        if self.fault == "lost-load" {
            return None;
        }
        if self.fault == "load-error" {
            self.model = None;
            return Some(vec![json!({
                "type":"channelError",
                "channelId":id,
                "error":{"title":"secret-backend-error"}
            })]);
        }
        let channel = id + u64::from(self.fault == "wrong-id");
        let mut replies: Vec<_> = [
            json!({"type":"resolved","info":{"modelKey":key}}),
            json!({"type":"progress","progress":0.5}),
            json!({"type":"success","info":info}),
        ]
        .into_iter()
        .map(|message| json!({"type":"channelSend","channelId":channel,"message":message}))
        .collect();
        match self.fault.as_str() {
            "duplicate-success" => replies.push(replies[2].clone()),
            "wrong-model" => replies[0]["message"]["info"]["modelKey"] = json!("other"),
            "wrong-success" => replies[2]["message"]["info"]["identifier"] = json!("other"),
            "early-close" => replies.truncate(1),
            "bad-progress" => replies[1]["message"]["progress"] = json!(1.1),
            _ => (),
        }
        if self.fault != "lost-close" {
            replies.push(json!({"type":"channelClose","channelId":channel}));
        }
        Some(replies)
    }
}
