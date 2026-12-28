use super::{Shared, record};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

pub fn listen(endpoint: &Value, shared: Shared) -> Option<String> {
    let address = endpoint.as_str()?.parse::<SocketAddrV4>().ok()?;
    if *address.ip() != Ipv4Addr::LOCALHOST || address.port() == 0 {
        return None;
    }
    let listener = TcpListener::bind(address).ok()?;
    thread::Builder::new()
        .spawn(move || {
            let mut workers = Vec::<thread::JoinHandle<()>>::new();
            for incoming in listener.incoming() {
                let Ok(mut socket) = incoming else { break };
                workers.retain(|worker| !worker.is_finished());
                if workers.len() < 8 {
                    let shared = shared.clone();
                    workers.push(thread::spawn(move || {
                        // A failed inference leaves its reservation held.
                        let _ = serve(&mut socket, &shared);
                    }));
                }
            }
        })
        .ok()?;
    Some(address.to_string())
}

fn fault() -> io::Result<String> {
    match fs::read_to_string("fault.txt") {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

fn serve(socket: &mut TcpStream, shared: &Shared) -> io::Result<()> {
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.set_nodelay(true)?;
    let Some(body) = crate::http_request::request(socket) else {
        return socket.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    let resident = {
        let mut state = shared.lock().unwrap();
        let limit = super::parallel(&state.resident["settings"]).unwrap_or(0);
        if state.predictions >= limit || body["model"] != state.resident["instance"] {
            drop(state);
            return socket.write_all(
                b"HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
        state.predictions += 1;
        state.resident.clone()
    };
    record("inference")?;
    let mode = fault()?;
    match mode.trim() {
        "http-error" => return respond(socket, shared, "429 Too Many Requests", b"limited", false),
        "short" => return respond(socket, shared, "200 OK", b"{", true),
        "abort-hold-prefill" => {
            socket.set_read_timeout(Some(Duration::from_millis(25)))?;
            let mut probe = [0u8; 1];
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                match socket.read(&mut probe) {
                    Ok(0) | Err(_) if fault()?.trim() != "abort-hold-prefill" => break,
                    Ok(0) => {
                        record("upstream_aborted_prefill")?;
                        thread::sleep(Duration::from_millis(60));
                        shared.lock().unwrap().predictions -= 1;
                        return Ok(());
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => {
                        record("upstream_aborted_prefill")?;
                        thread::sleep(Duration::from_millis(60));
                        shared.lock().unwrap().predictions -= 1;
                        return Ok(());
                    }
                    Ok(_) => {}
                }
            }
            return Err(io::ErrorKind::TimedOut.into());
        }
        _ => {}
    }
    if body["stream"] == true {
        let first = b"data: {\"reasoning\":\"r\"}\n\n";
        if mode.trim() == "crash-stream" {
            // Promise more bytes than the first event, then wait until the
            // independent reader has actually received it before crashing.
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                first.len() + 1
            )?;
            socket.write_all(first)?;
            let deadline = Instant::now() + Duration::from_secs(5);
            while fault()?.trim() == "crash-stream" && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            std::process::exit(20);
        }
        socket.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        )?;
        if mode.trim() == "abort-headers-only" {
            socket.set_read_timeout(Some(Duration::from_millis(25)))?;
            let mut probe = [0u8; 1];
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if fault()?.trim() != "abort-headers-only" {
                    break;
                }
                match socket.read(&mut probe) {
                    Ok(0) => {
                        record("upstream_aborted_headers_only")?;
                        shared.lock().unwrap().predictions -= 1;
                        return Ok(());
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => {
                        record("upstream_aborted_headers_only")?;
                        shared.lock().unwrap().predictions -= 1;
                        return Ok(());
                    }
                    Ok(_) => {}
                }
            }
            return Err(io::ErrorKind::TimedOut.into());
        }
        let id = body["fixture_id"].as_u64().filter(|n| (1..=99).contains(n));
        if let Some(id) = id {
            socket.write_all(format!("data: {{\"reasoning\":\"r{id}\"}}\n\n").as_bytes())?;
            if fs::exists(format!("abort-{id}"))? {
                socket.set_read_timeout(Some(Duration::from_millis(25)))?;
                let mut probe = [0u8; 1];
                let deadline = Instant::now() + Duration::from_secs(15);
                while Instant::now() < deadline {
                    if !fs::exists(format!("abort-{id}"))? {
                        break;
                    }
                    match socket.read(&mut probe) {
                        Ok(0) => {
                            record(&format!("upstream_aborted_{id}"))?;
                            thread::sleep(Duration::from_millis(40));
                            shared.lock().unwrap().predictions -= 1;
                            return Ok(());
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                            ) =>
                        {
                            if socket.write_all(b": ping\n\n").is_err() {
                                record(&format!("upstream_aborted_{id}"))?;
                                thread::sleep(Duration::from_millis(40));
                                shared.lock().unwrap().predictions -= 1;
                                return Ok(());
                            }
                        }
                        Err(_) => {
                            record(&format!("upstream_aborted_{id}"))?;
                            thread::sleep(Duration::from_millis(40));
                            shared.lock().unwrap().predictions -= 1;
                            return Ok(());
                        }
                        Ok(_) => {}
                    }
                }
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            while fs::exists(format!("hold-{id}"))? {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                thread::sleep(Duration::from_millis(10));
            }
            if fs::exists(format!("malformed-{id}"))? {
                return finish(socket, shared, b"data: {\n\n");
            }
        } else {
            socket.write_all(first)?;
        }
        if mode.trim() == "large" {
            let block = [b'x'; 16384];
            for _ in 0..512 {
                socket.write_all(b":")?;
                socket.write_all(&block)?;
                socket.write_all(b"\n\n")?;
            }
        }
        if mode.trim() == "hold" {
            let deadline = Instant::now() + Duration::from_secs(10);
            while fault()?.trim() == "hold" {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        if matches!(mode.trim(), "abort-hold" | "abort-stuck") {
            socket.set_read_timeout(Some(Duration::from_millis(25)))?;
            let mut probe = [0u8; 1];
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if !matches!(fault()?.trim(), "abort-hold" | "abort-stuck") {
                    break;
                }
                match socket.read(&mut probe) {
                    Ok(0) => {
                        record("upstream_aborted")?;
                        if fault()?.trim() != "abort-stuck" {
                            thread::sleep(Duration::from_millis(60));
                            shared.lock().unwrap().predictions -= 1;
                        }
                        return Ok(());
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        if socket.write_all(b": ping\n\n").is_err() {
                            record("upstream_aborted")?;
                            if fault()?.trim() != "abort-stuck" {
                                thread::sleep(Duration::from_millis(60));
                                shared.lock().unwrap().predictions -= 1;
                            }
                            return Ok(());
                        }
                    }
                    Err(_) => {
                        record("upstream_aborted")?;
                        if fault()?.trim() != "abort-stuck" {
                            thread::sleep(Duration::from_millis(60));
                            shared.lock().unwrap().predictions -= 1;
                        }
                        return Ok(());
                    }
                    Ok(_) => {}
                }
            }
        }
        let call = id.unwrap_or(7);
        writeln!(socket, "data: {{\"id\":\"call_{call}\",\"tool\":\"t\"}}\n")?;
        socket.write_all(b"data: {\"usage\":3,\"finish\":\"stop\"}\n\n")?;
        return finish(socket, shared, b"data: [DONE]\n\n");
    }
    let result = json!({
        "profile":resident["profile"], "context":resident["context"],
        "limit":body["max_tokens"].as_u64(),
        "tools_preserved":body["tools"] == json!([{"type":"function"}]),
        "extra":body["extra"] == true,
    });
    respond(
        socket,
        shared,
        "200 OK",
        &serde_json::to_vec(&result)?,
        false,
    )
}

fn respond(
    socket: &mut TcpStream,
    shared: &Shared,
    status: &str,
    body: &[u8],
    short: bool,
) -> io::Result<()> {
    let length = body.len() + usize::from(short);
    let kind = if status == "200 OK" {
        "application/json"
    } else {
        "text/plain"
    };
    write!(
        socket,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    finish(socket, shared, body)
}

fn finish(socket: &mut TcpStream, shared: &Shared, bytes: &[u8]) -> io::Result<()> {
    // Serialize snapshots with completion, including a failed final write.
    let mut state = shared.lock().unwrap();
    socket.write_all(bytes)?;
    state.predictions -= 1;
    Ok(())
}
