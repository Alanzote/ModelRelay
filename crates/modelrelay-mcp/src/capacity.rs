use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

pub const DEFAULT_RELAY_URL: &str = "http://127.0.0.1:1236";

#[derive(Deserialize, Serialize, Clone)]
pub struct Route {
    pub profile: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub switch_grace_ms: u64,
    pub output_cap: u32,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CapacitySnapshot {
    pub verified: bool,
    pub max_resident_profiles: u32,
    pub max_concurrent_inference: u32,
    pub max_concurrent_writers: u32,
    pub recommended_parallel_tasks: u32,
    pub shared_context_tokens: Option<u32>,
    pub unified_kv_cache: bool,
    pub routes: BTreeMap<String, Route>,
}

#[derive(Deserialize)]
struct RelayStatus {
    blocked: bool,
    draining: bool,
    capacity: RelayCapacity,
}

#[derive(Deserialize)]
struct RelayCapacity {
    max_resident_profiles: u32,
    routes: BTreeMap<String, Route>,
}

pub fn query_url(url: &str) -> CapacitySnapshot {
    fetch(url)
        .and_then(verified)
        .unwrap_or_else(|| CapacitySnapshot {
            verified: false,
            max_resident_profiles: 1,
            max_concurrent_inference: 1,
            max_concurrent_writers: 1,
            recommended_parallel_tasks: 1,
            shared_context_tokens: None,
            unified_kv_cache: false,
            routes: BTreeMap::new(),
        })
}

pub fn recommended_slots(url: &str) -> (usize, CapacitySnapshot) {
    let cap = query_url(url);
    let slots = if cap.verified {
        (cap.recommended_parallel_tasks as usize).clamp(1, 2)
    } else {
        1
    };
    (slots, cap)
}

// No DNS, proxy, redirects or retries. Bound both response size and wall time.
fn fetch(url: &str) -> Option<RelayStatus> {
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

fn verified(status: RelayStatus) -> Option<CapacitySnapshot> {
    if status.blocked || status.draining || status.capacity.max_resident_profiles != 1 {
        return None;
    }
    let routes = status.capacity.routes;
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
    Some(CapacitySnapshot {
        verified: true,
        max_resident_profiles: 1,
        max_concurrent_inference: route.max_parallel,
        max_concurrent_writers: route.max_parallel.min(2),
        recommended_parallel_tasks: route.max_parallel.min(2),
        shared_context_tokens: Some(route.context),
        unified_kv_cache: route.unified_kv_cache,
        routes,
    })
}
