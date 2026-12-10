//! Offline HTTP/1 transport experiment. No listener, backend lifecycle or logging API.
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Request, Response,
    body::{Body, Frame, Incoming},
    header::{CONTENT_LENGTH, HOST, HeaderMap, HeaderName},
};
use hyper_util::rt::TokioIo;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{OwnedSemaphorePermit, Semaphore},
    time::{Instant, Sleep, timeout},
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Output = http_body_util::combinators::UnsyncBoxBody<Bytes, Error>;
const BODY_LIMIT: usize = 1024 * 1024;
const HEADER_BUFFER: usize = 16384;
const HEADER_COUNT: usize = 64;
const WAIT: Duration = Duration::from_secs(2);
const RESPONSE: Duration = Duration::from_secs(5);
fn fault() -> Error {
    std::io::Error::other("transport rejected or uncertain").into()
}

/// Shared FIFO gate. A transport fault permanently blocks this experimental instance.
/// It offers no backend-idle assertion or recovery API.
#[derive(Debug, PartialEq, Eq)]
pub enum GateState {
    Ready,
    Active,
    AwaitingVerification,
    Uncertain,
}
#[derive(Clone)]
pub struct Transport {
    endpoint: SocketAddr,
    routes: Arc<BTreeMap<String, String>>,
    gate: Arc<Semaphore>,
    blocked: Arc<AtomicUsize>,
    waiting: Arc<AtomicUsize>,
    prepared: Arc<AtomicUsize>,
    queue_limit: usize,
}
struct Waiting(Arc<AtomicUsize>);
impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
struct Lease {
    _permit: OwnedSemaphorePermit,
    blocked: Arc<AtomicUsize>,
    complete: bool,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.blocked
            .store(if self.complete { 2 } else { 3 }, Ordering::SeqCst);
    }
}
impl Transport {
    pub fn new(
        endpoint: SocketAddr,
        routes: BTreeMap<String, String>,
        queue_limit: usize,
    ) -> Result<Self, Error> {
        if !endpoint.ip().is_loopback()
            || endpoint.port() == 0
            || routes.is_empty()
            || queue_limit == 0
        {
            return Err(fault());
        }
        Ok(Self {
            endpoint,
            routes: Arc::new(routes),
            gate: Arc::new(Semaphore::new(1)),
            blocked: Arc::new(AtomicUsize::new(0)),
            waiting: Arc::new(AtomicUsize::new(0)),
            prepared: Arc::new(AtomicUsize::new(0)),
            queue_limit,
        })
    }
    pub fn is_blocked(&self) -> bool {
        self.blocked.load(Ordering::SeqCst) >= 2
    }
    pub fn state(&self) -> GateState {
        match self.blocked.load(Ordering::SeqCst) {
            0 => GateState::Ready,
            1 => GateState::Active,
            2 => GateState::AwaitingVerification,
            _ => GateState::Uncertain,
        }
    }
    /// Synthetic prepare count only; never a model-load metric.
    pub fn prepared(&self) -> usize {
        self.prepared.load(Ordering::SeqCst)
    }
    pub fn queued(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }
    pub async fn forward(&self, request: Request<Incoming>) -> Result<Response<Output>, Error> {
        if request.method() != hyper::Method::POST
            || request.uri().path_and_query().map(|p| p.as_str()) != Some("/v1/chat/completions")
        {
            return Err(fault());
        }
        if request.headers().contains_key("content-encoding") {
            return Err(fault());
        }
        let (mut parts, body) = request.into_parts();
        let bytes = timeout(WAIT, Limited::new(body, BODY_LIMIT).collect())
            .await??
            .to_bytes();
        let _: unique::Checked = serde_json::from_slice(&bytes)?;
        let mut json: serde_json::Value = serde_json::from_slice(&bytes)?;
        let route = json
            .get("model")
            .and_then(|v| v.as_str())
            .ok_or_else(fault)?;
        let model = self.routes.get(route).ok_or_else(fault)?;
        json["model"] = serde_json::Value::String(model.clone());
        let bytes = serde_json::to_vec(&json)?;
        if self.is_blocked() {
            return Err(fault());
        }
        let previous = self.waiting.fetch_add(1, Ordering::SeqCst);
        let waiting = Waiting(self.waiting.clone());
        if previous >= self.queue_limit {
            return Err(fault());
        }
        let permit = timeout(WAIT, self.gate.clone().acquire_owned()).await??;
        drop(waiting);
        if self.is_blocked() {
            return Err(fault());
        }
        self.blocked.store(1, Ordering::SeqCst);
        let lease = Lease {
            _permit: permit,
            blocked: self.blocked.clone(),
            complete: false,
        };
        self.prepared.fetch_add(1, Ordering::SeqCst);
        strip_hop_headers(&mut parts.headers);
        // Caller credentials and arbitrary extension headers never cross this boundary.
        parts
            .headers
            .retain(|name, _| matches!(name.as_str(), "content-type" | "accept"));
        parts
            .headers
            .insert(HOST, self.endpoint.to_string().parse()?);
        parts.headers.remove(CONTENT_LENGTH);
        parts.uri = "/v1/chat/completions".parse()?;
        let request = Request::from_parts(parts, Full::new(Bytes::from(bytes)));
        let stream = timeout(WAIT, TcpStream::connect(self.endpoint)).await??;
        let mut builder = hyper::client::conn::http1::Builder::new();
        builder
            .max_buf_size(HEADER_BUFFER)
            .max_headers(HEADER_COUNT);
        let (mut sender, connection) =
            timeout(WAIT, builder.handshake(TokioIo::new(stream))).await??;
        let driver = Driver(tokio::spawn(async move {
            let _ = connection.await;
        }));
        let response = timeout(WAIT, sender.send_request(request)).await??;
        let (mut parts, body) = response.into_parts();
        strip_hop_headers(&mut parts.headers);
        Ok(Response::from_parts(
            parts,
            Guarded {
                body,
                failed: false,
                lease,
                _driver: driver,
                deadline: Box::pin(tokio::time::sleep_until(Instant::now() + RESPONSE)),
            }
            .boxed_unsync(),
        ))
    }
}
/// HTTP entity bytes are preserved; HTTP/1 wire framing is regenerated by Hyper.
pub fn strip_hop_headers(headers: &mut HeaderMap) {
    let nominated: Vec<HeaderName> = headers
        .get_all("connection")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|v| HeaderName::from_bytes(v.trim().as_bytes()).ok())
        .collect();
    for name in nominated {
        headers.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "proxy-connection",
    ] {
        headers.remove(name);
    }
}
struct Guarded {
    body: Incoming,
    failed: bool,
    lease: Lease,
    _driver: Driver,
    deadline: Pin<Box<Sleep>>,
}
struct Driver(tokio::task::JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl Body for Guarded {
    type Data = Bytes;
    type Error = Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Error>>> {
        use std::future::Future;
        if self.failed || self.lease.complete {
            return Poll::Ready(None);
        }
        if self.deadline.as_mut().poll(cx).is_ready() {
            self.failed = true;
            self.lease.blocked.store(3, Ordering::SeqCst);
            return Poll::Ready(Some(Err(fault())));
        }
        match Pin::new(&mut self.body).poll_frame(cx) {
            Poll::Ready(None) => {
                self.lease.complete = true;
                self.lease.blocked.store(2, Ordering::SeqCst);
                Poll::Ready(None)
            }
            Poll::Ready(Some(Err(_))) => {
                self.failed = true;
                self.lease.blocked.store(3, Ordering::SeqCst);
                Poll::Ready(Some(Err(fault())))
            }
            Poll::Ready(Some(Ok(frame))) => {
                // This slice deliberately does not support trailers; never forward hop-by-hop trailer fields.
                if frame.is_trailers() {
                    self.failed = true;
                    self.lease.blocked.store(3, Ordering::SeqCst);
                    Poll::Ready(Some(Err(fault())))
                } else {
                    Poll::Ready(Some(Ok(frame)))
                }
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

mod unique {
    use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
    use std::{collections::HashSet, fmt};
    pub(super) struct Checked;
    impl<'de> Deserialize<'de> for Checked {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct Check;
            impl<'de> Visitor<'de> for Check {
                type Value = Checked;
                fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                    f.write_str("unambiguous JSON")
                }
                fn visit_bool<E: de::Error>(self, _: bool) -> Result<Checked, E> {
                    Ok(Checked)
                }
                fn visit_i64<E: de::Error>(self, _: i64) -> Result<Checked, E> {
                    Ok(Checked)
                }
                fn visit_u64<E: de::Error>(self, _: u64) -> Result<Checked, E> {
                    Ok(Checked)
                }
                fn visit_f64<E: de::Error>(self, _: f64) -> Result<Checked, E> {
                    Ok(Checked)
                }
                fn visit_str<E: de::Error>(self, _: &str) -> Result<Checked, E> {
                    Ok(Checked)
                }
                fn visit_unit<E: de::Error>(self) -> Result<Checked, E> {
                    Ok(Checked)
                }
                fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Checked, A::Error> {
                    while a.next_element::<Checked>()?.is_some() {}
                    Ok(Checked)
                }
                fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Checked, A::Error> {
                    let mut keys = HashSet::new();
                    while let Some(key) = a.next_key::<String>()? {
                        if !keys.insert(key) {
                            return Err(de::Error::custom("duplicate JSON member"));
                        }
                        a.next_value::<Checked>()?;
                    }
                    Ok(Checked)
                }
            }
            d.deserialize_any(Check)
        }
    }
}
#[cfg(test)]
mod terminal_tests {
    use super::*;
    #[test]
    fn timeout_or_body_error_is_terminal_under_repeated_poll() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for expired in [true, false] {
                    use tokio::io::AsyncWriteExt;
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let address = listener.local_addr().unwrap();
                    let peer = tokio::spawn(async move {
                        let (mut socket, _) = listener.accept().await.unwrap();
                        // Synthetic HTTP fault fixture, never an HTTP parser.
                        socket
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nx")
                            .await
                            .unwrap();
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    });
                    let stream = TcpStream::connect(address).await.unwrap();
                    let (mut sender, connection) =
                        hyper::client::conn::http1::handshake(TokioIo::new(stream))
                            .await
                            .unwrap();
                    let driver = Driver(tokio::spawn(async move {
                        let _ = connection.await;
                    }));
                    let response = sender
                        .send_request(
                            Request::builder()
                                .uri("/")
                                .header(HOST, "localhost")
                                .body(Full::new(Bytes::new()))
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                    let blocked = Arc::new(AtomicUsize::new(1));
                    let gate = Arc::new(Semaphore::new(1));
                    let mut body = Guarded {
                        body: response.into_body(),
                        failed: false,
                        lease: Lease {
                            _permit: gate.acquire_owned().await.unwrap(),
                            blocked: blocked.clone(),
                            complete: false,
                        },
                        _driver: driver,
                        deadline: Box::pin(tokio::time::sleep(if expired {
                            Duration::ZERO
                        } else {
                            RESPONSE
                        })),
                    };
                    if expired {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    loop {
                        if body.frame().await.unwrap().is_err() {
                            break;
                        }
                    }
                    assert_eq!(blocked.load(Ordering::SeqCst), 3);
                    assert!(body.frame().await.is_none());
                    assert!(body.frame().await.is_none());
                    assert_eq!(blocked.load(Ordering::SeqCst), 3);
                    drop(body);
                    assert_eq!(blocked.load(Ordering::SeqCst), 3);
                    peer.abort();
                }
            });
    }
}
