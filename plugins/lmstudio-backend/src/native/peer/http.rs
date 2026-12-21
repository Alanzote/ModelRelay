use super::{Model, State};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub(super) fn listen(endpoint: SocketAddr, shared: Arc<Mutex<State>>) -> Result<(), ()> {
    if endpoint.ip() != Ipv4Addr::LOCALHOST || endpoint.port() == 0 {
        return Err(());
    }
    let mut state = shared.lock().unwrap();
    if state.http_worker.is_some() {
        return Err(());
    }
    let listener = TcpListener::bind(endpoint).map_err(|_| ())?;
    listener.set_nonblocking(true).map_err(|_| ())?;
    let worker_state = Arc::clone(&shared);
    let worker = thread::Builder::new()
        .spawn(move || {
            let mut workers = Vec::<thread::JoinHandle<()>>::new();
            while !worker_state.lock().unwrap().stopping {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        workers.retain(|worker| !worker.is_finished());
                        if workers.len() < 8 {
                            let shared = worker_state.clone();
                            workers.push(thread::spawn(move || {
                                // A failed inference leaves its reservation held.
                                let _ = serve(&mut socket, &shared);
                            }));
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::park_timeout(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for worker in workers {
                worker.join().unwrap();
            }
        })
        .map_err(|_| ())?;
    state.http_worker = Some(worker);
    Ok(())
}
fn result(model: &Model, generation: u64, active: u64, body: &Value) -> Option<Value> {
    let fields = model.config["fields"].as_array()?;
    let limit = fields
        .iter()
        .find(|field| field["key"] == "llm.load.numParallelSessions")
        .map_or(Some(1), |field| field["value"].as_u64())?;
    if active >= limit {
        return None;
    }
    let number = |key: &str| fields.iter().find(|field| field["key"] == key)?["value"].as_u64();
    Some(json!({
        "context": number("llm.load.contextLength")?,
        "threads": number("llm.load.llama.cpuThreadPoolSize")?,
        "limit": body["max_tokens"].as_u64(),
        "generation": generation,
    }))
}

fn hold() -> io::Result<bool> {
    let mut mode = String::new();
    match File::open("fault.txt") {
        Ok(file) => file.take(64).read_to_string(&mut mode)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    Ok(mode.trim() == "hold")
}

fn serve(socket: &mut TcpStream, shared: &Mutex<State>) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.set_nodelay(true)?;
    let Some(body) = crate::http_request::request(socket) else {
        return socket.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    let response = {
        let mut state = shared.lock().unwrap();
        let response = state
            .model
            .as_ref()
            .filter(|model| model.info["identifier"] == body["model"])
            .and_then(|model| result(model, state.generation, state.predictions, &body));
        if response.is_some() {
            state.predictions += 1;
            state.record("inference")?;
        }
        response
    };
    let Some(response) = response else {
        return socket
            .write_all(b"HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let bytes;
    let last: &[u8] = if body["stream"] == true {
        socket.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        )?;
        socket.write_all(b"data: {\"reasoning\":\"r\"}\n\n")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !shared.lock().unwrap().stopping && hold()? {
            thread::park_timeout(Duration::from_millis(10));
        }
        b"data: {\"id\":\"call_7\",\"tool\":\"t\"}\n\ndata: {\"usage\":3,\"finish\":\"stop\"}\n\ndata: [DONE]\n\n"
    } else {
        bytes = serde_json::to_vec(&response)?;
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )?;
        &bytes
    };
    let mut state = shared.lock().unwrap();
    socket.write_all(last)?;
    state.predictions -= 1;
    Ok(())
}
