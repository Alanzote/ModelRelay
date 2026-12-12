//! Loopback-only HTTP/1 simulation. Each connection serves exactly one request.
use crate::{
    Error, Result, Supervisor,
    scheduler::{Lease, Scheduler},
};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited, combinators::UnsyncBoxBody};
use hyper::{
    Request, Response,
    body::Incoming,
    header::{HeaderMap, HeaderName},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{json, value::RawValue};
use std::{
    collections::BTreeMap,
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::timeout,
};

type Body = UnsyncBoxBody<Bytes, hyper::Error>;
// Keep both the upstream driver and the exclusive lease alive until the
// downstream connection has flushed, including when the body has reached EOF.
type Tracking = Arc<Mutex<Option<(Lease, Driver)>>>;

fn reply(code: u16, body: serde_json::Value) -> Response<Body> {
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(
            Full::new(Bytes::from(body.to_string()))
                .map_err(|never| match never {})
                .boxed_unsync(),
        )
        .unwrap()
}

pub struct Simulation {
    listener: TcpListener,
    scheduler: Arc<Scheduler>,
}
impl Simulation {
    pub async fn bind(host: Supervisor, addr: SocketAddr) -> Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(Error::Endpoint);
        }
        let listener = TcpListener::bind(addr).await.map_err(|_| Error::Endpoint)?;
        let scheduler = tokio::task::spawn_blocking(move || Scheduler::start(host))
            .await
            .map_err(|_| Error::Launch)??;
        Ok(Self {
            listener,
            scheduler,
        })
    }
    pub fn address(&self) -> Result<SocketAddr> {
        self.listener.local_addr().map_err(|_| Error::Endpoint)
    }
    pub async fn serve(self) -> Result<()> {
        let connections = Arc::new(Semaphore::new(32));
        loop {
            let permit = connections
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| Error::Blocked)?;
            let (socket, _) = self
                .listener
                .accept()
                .await
                .map_err(|_| Error::Disconnected)?;
            let scheduler = self.scheduler.clone();
            tokio::spawn(async move {
                let _permit = permit;
                let _ = timeout(Duration::from_secs(60), serve_one(socket, scheduler)).await;
            });
        }
    }
}
async fn serve_one(socket: TcpStream, scheduler: Arc<Scheduler>) {
    let tracking: Tracking = Arc::default();
    let connection = tracking.clone();
    let service = service_fn(move |request| {
        let scheduler = scheduler.clone();
        let tracking = connection.clone();
        async move {
            let response = match handle(request, scheduler, tracking).await {
                Ok(response) => response,
                Err(error) => {
                    let code = match error {
                        Error::Config => 400,
                        Error::Busy => 429,
                        Error::Blocked => 503,
                        _ => 502,
                    };
                    reply(code, json!({"error":format!("{error:?}")}))
                }
            };
            Ok::<_, Infallible>(response)
        }
    });
    let result = hyper::server::conn::http1::Builder::new()
        .keep_alive(false)
        .half_close(false)
        .max_buf_size(32768)
        .max_headers(64)
        .serve_connection(TokioIo::new(socket), service)
        .await;
    let exchange = tracking.lock().unwrap().take();
    if result.is_ok()
        && let Some((lease, _driver)) = exchange
    {
        let _ = lease.finish().await;
    }
}

async fn handle(
    request: Request<Incoming>,
    s: Arc<Scheduler>,
    tracking: Tracking,
) -> Result<Response<Body>> {
    let path = request.uri().path();
    if request.method() == "GET" {
        return Ok(match path {
            "/health" => reply(200, json!({"mode":"simulation"})),
            "/status" | "/metrics" => {
                let m = s.stats.lock().unwrap();
                reply(200, json!(&*m))
            }
            "/v1/models" => reply(
                200,
                json!({"object":"list","data":s.routes.keys().map(|id|json!({"id":id,"object":"model"})).collect::<Vec<_>>()}),
            ),
            _ => reply(404, json!({"error":"unknown endpoint"})),
        });
    }
    if request.method() != "POST" || path != "/v1/chat/completions" {
        return Ok(reply(404, json!({"error":"unknown endpoint"})));
    }
    if request.headers().contains_key("content-encoding")
        || request.headers().contains_key("upgrade")
    {
        return Err(Error::Config);
    }
    let bytes = timeout(
        Duration::from_secs(5),
        Limited::new(request.into_body(), 1024 * 1024).collect(),
    )
    .await
    .map_err(|_| Error::Config)?
    .map_err(|_| Error::Config)?
    .to_bytes();
    let mut fields = serde_json::from_slice::<Fields>(&bytes)
        .map_err(|_| Error::Config)?
        .0;
    let route: String = serde_json::from_str(fields.remove("model").ok_or(Error::Config)?.get())
        .map_err(|_| Error::Config)?;
    let target = s.routes.get(&route).ok_or(Error::Config)?;
    let mut found = false;
    for key in ["max_tokens", "max_completion_tokens"] {
        if let Some(v) = fields.get_mut(key) {
            let limit: u64 = serde_json::from_str(v.get()).map_err(|_| Error::Config)?;
            if found || limit == 0 {
                return Err(Error::Config);
            }
            found = true;
            if limit > u64::from(target.cap) {
                *v = raw(target.cap)?
            }
        }
    }
    if !found {
        fields.insert("max_tokens".to_owned(), raw(target.cap)?);
    }
    let mut lease = s.acquire().await?;
    let instance = lease.prepare(target).await?;
    fields.insert("model".to_owned(), raw(instance)?);
    let body = serde_json::to_vec(&fields).map_err(|_| Error::Config)?;
    let socket = TcpStream::connect(s.endpoint)
        .await
        .map_err(|_| Error::Disconnected)?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
        .await
        .map_err(|_| Error::Disconnected)?;
    let driver = Driver(tokio::spawn(async move {
        let _ = connection.await;
    }));
    // Only locally generated headers go upstream. Never forward credentials.
    let upstream = Request::post("/v1/chat/completions")
        .header("host", s.endpoint.to_string())
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(Bytes::from(body)))
        .map_err(|_| Error::Protocol)?;
    lease.attempt();
    let response = sender
        .send_request(upstream)
        .await
        .map_err(|_| Error::Disconnected)?;
    let (mut parts, body) = response.into_parts();
    if parts.status.is_informational() {
        return Err(Error::Protocol);
    }
    strip(&mut parts.headers);
    *tracking.lock().unwrap() = Some((lease, driver));
    Ok(Response::from_parts(parts, body.boxed_unsync()))
}

struct Driver(tokio::task::JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort()
    }
}

fn strip(headers: &mut HeaderMap) {
    let names: Vec<HeaderName> = headers
        .get_all("connection")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(','))
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    for name in names {
        headers.remove(name);
    }
    for key in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "proxy-connection",
        "set-cookie",
    ] {
        headers.remove(key);
    }
}

fn raw(value: impl serde::Serialize) -> Result<Box<RawValue>> {
    serde_json::value::to_raw_value(&value).map_err(|_| Error::Config)
}
// Retain opaque nested JSON exactly, including large numbers and tool arguments.
// Reject duplicate top-level routing or policy fields before admission.
struct Fields(BTreeMap<String, Box<RawValue>>);
impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a request object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Fields, A::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = map.next_entry()? {
                    if fields.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom("duplicate field"));
                    }
                }
                Ok(Fields(fields))
            }
        }
        d.deserialize_map(Visitor)
    }
}
