use super::*;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

pub fn query(args: &[String]) -> Result<Value> {
    let url = match args {
        [] => "http://127.0.0.1:1236",
        [flag, url] if flag == "--url" => url,
        _ => return Err("usage"),
    };
    Ok(fetch(url).and_then(verified).unwrap_or_else(|| {
        json!({
            "verified":false,"maxResidentProfiles":1,"maxConcurrentInference":1,
            "maxConcurrentWriters":1,"recommendedParallelTasks":1,
            "sharedContextTokens":null,"unifiedKvCache":false,"routes":{},
            "roleRoutes":modelrelay_skills::role_routes()
        })
    }))
}

// No DNS, proxy, redirects or retries. Bound both response size and wall time.
fn fetch(url: &str) -> Option<Value> {
    let addr: SocketAddr = url
        .strip_prefix("http://")?
        .trim_end_matches('/')
        .parse()
        .ok()?;
    if !addr.ip().is_loopback() || addr.port() == 0 {
        return None;
    }
    let timeout = Duration::from_secs(2);
    let until = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    write!(
        stream,
        "GET /status HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    loop {
        stream
            .set_read_timeout(Some(until.checked_duration_since(Instant::now())?))
            .ok()?;
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        if bytes.len() > 131072 {
            return None;
        }
    }
    let (headers, body) = std::str::from_utf8(&bytes).ok()?.split_once("\r\n\r\n")?;
    let mut lines = headers.lines();
    let mut status = lines.next()?.split_whitespace();
    if !matches!(status.next()?, "HTTP/1.0" | "HTTP/1.1") || status.next()? != "200" {
        return None;
    }
    for header in lines {
        let (name, value) = header.split_once(':')?;
        if name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-length")
                && value.trim().parse::<usize>().ok()? != body.len())
        {
            return None;
        }
    }
    serde_json::from_str(body).ok()
}

#[derive(Deserialize, Serialize)]
struct Route {
    profile: String,
    context: u32,
    max_parallel: u32,
    unified_kv_cache: bool,
    switch_grace_ms: u64,
    output_cap: u32,
}

fn verified(status: Value) -> Option<Value> {
    let c = &status["capacity"];
    if status["blocked"] != false || status["draining"] != false || c["max_resident_profiles"] != 1
    {
        return None;
    }
    let routes: BTreeMap<String, Route> = serde_json::from_value(c["routes"].clone()).ok()?;
    if routes.values().any(|r| {
        r.profile.is_empty()
            || !(1..=4).contains(&r.max_parallel)
            || r.max_parallel > 1 && !r.unified_kv_cache
            || r.switch_grace_ms > 15000
            || !(1..=r.context).contains(&r.output_cap)
    }) {
        return None;
    }
    let route = routes.get("developer")?;
    Some(json!({
        "verified":true,"maxResidentProfiles":1,"maxConcurrentInference":route.max_parallel,
        "maxConcurrentWriters":1,"recommendedParallelTasks":route.max_parallel.min(2),
        "sharedContextTokens":route.context,"unifiedKvCache":route.unified_kv_cache,"routes":routes,
        "roleRoutes":modelrelay_skills::role_routes()
    }))
}
