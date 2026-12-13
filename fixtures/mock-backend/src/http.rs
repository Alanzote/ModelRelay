use super::{Shared, record};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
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
            // One worker, one inference. Never resume after an ambiguous write.
            for incoming in listener.incoming() {
                let Ok(mut socket) = incoming else { break };
                let resident = {
                    let mut state = shared.lock().unwrap();
                    state.busy = true;
                    state.resident.clone()
                };
                if serve(&mut socket, &resident, &shared).is_err() {
                    shared.lock().unwrap().busy = true;
                    break;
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

fn serve(socket: &mut TcpStream, resident: &Value, shared: &Shared) -> io::Result<()> {
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.set_nodelay(true)?;
    let Some(body) = crate::http_request::request(socket) else {
        return respond(socket, shared, "400 Bad Request", b"invalid", false);
    };
    if resident.is_null() || body["model"] != resident["instance"] {
        return respond(socket, shared, "409 Conflict", b"conflict", false);
    }
    record("inference")?;
    let mode = fault()?;
    match mode.trim() {
        "http-error" => return respond(socket, shared, "429 Too Many Requests", b"limited", false),
        "short" => return respond(socket, shared, "200 OK", b"{", true),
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
        socket.write_all(first)?;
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
        socket.write_all(b"data: {\"id\":\"call_7\",\"tool\":\"t\"}\n\n")?;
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
    state.busy = false;
    let result = socket.write_all(bytes);
    state.busy = result.is_err();
    result
}
