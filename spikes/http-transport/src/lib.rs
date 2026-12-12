//! Offline HTTP/1 transport experiment. No executable, backend lifecycle or logging API.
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
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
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
#[cfg(feature = "experimental-harness")]
pub type EventSink = Arc<dyn Fn(&'static str, usize, u64) -> bool + Send + Sync>;

#[cfg(feature = "experimental-harness")]
struct Events {
    sink: EventSink,
    sequence: Mutex<usize>,
    gate: Arc<Semaphore>,
}

#[cfg(feature = "experimental-harness")]
impl Events {
    // Serialize callback failures with admission and upstream dispatch.
    fn emit(&self, name: &'static str, id: usize, elapsed: Duration) -> Result<(), Error> {
        let micros = elapsed.as_micros().try_into().unwrap_or(u64::MAX);
        if !(self.sink)(name, id, micros) {
            self.gate.close();
        }
        if self.gate.is_closed() {
            Err(fault())
        } else {
            Ok(())
        }
    }
}

#[cfg(feature = "experimental-harness")]
struct Trace {
    events: Arc<Events>,
    id: usize,
    start: Instant,
    pending: Option<&'static str>,
}

#[cfg(feature = "experimental-harness")]
impl Trace {
    fn finish(&mut self, event: &'static str) -> Result<(), Error> {
        self.pending = None;
        let elapsed = self.start.elapsed();
        let _lock = self.events.sequence.lock().unwrap();
        self.events.emit(event, self.id, elapsed)
    }
}

#[cfg(feature = "experimental-harness")]
impl Drop for Trace {
    fn drop(&mut self) {
        if let Some(event) = self.pending {
            let _ = self.finish(event);
        }
    }
}

#[derive(Clone)]
pub struct Transport {
    #[cfg(feature = "experimental-harness")]
    events: Option<Arc<Events>>,
    limits: Limits,
    witness: Option<Arc<Mutex<Vec<u8>>>>,
    expected_request: Arc<Mutex<Option<serde_json::Value>>>,
    fixed_budget: Arc<Mutex<Option<(serde_json::Value, usize)>>>,
    endpoint: SocketAddr,
    routes: Arc<BTreeMap<String, String>>,
    gate: Arc<Semaphore>,
    blocked: Arc<AtomicUsize>,
    waiting: Arc<AtomicUsize>,
    prepared: Arc<AtomicUsize>,
    queue_limit: usize,
    retained: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
}
struct Waiting(Arc<AtomicUsize>);
impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
struct Lease {
    permit: Option<OwnedSemaphorePermit>,
    retained: Arc<Mutex<Option<OwnedSemaphorePermit>>>,
    blocked: Arc<AtomicUsize>,
    complete: bool,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.blocked
            .store(if self.complete { 2 } else { 3 }, Ordering::SeqCst);
        *self.retained.lock().unwrap() = self.permit.take();
    }
}
#[derive(Clone, Copy)]
struct Limits {
    wait: Duration,
    response: Duration,
    session: Duration,
    response_bytes: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            wait: WAIT,
            response: RESPONSE,
            session: Duration::from_secs(12),
            response_bytes: usize::MAX,
        }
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
            #[cfg(feature = "experimental-harness")]
            events: None,
            limits: Limits::default(),
            witness: None,
            expected_request: Arc::new(Mutex::new(None)),
            fixed_budget: Arc::new(Mutex::new(None)),
            endpoint,
            routes: Arc::new(routes),
            gate: Arc::new(Semaphore::new(1)),
            blocked: Arc::new(AtomicUsize::new(0)),
            waiting: Arc::new(AtomicUsize::new(0)),
            prepared: Arc::new(AtomicUsize::new(0)),
            queue_limit,
            retained: Arc::new(Mutex::new(None)),
        })
    }
    /// Fixed bounded experiment; leaves ordinary defaults unchanged.
    #[cfg(feature = "experimental-harness")]
    pub fn bounded_experiment(mut self) -> Self {
        self.limits = Limits {
            wait: Duration::from_secs(90),
            response: Duration::from_secs(90),
            session: Duration::from_secs(190),
            response_bytes: 1024 * 1024,
        };
        self.witness = Some(Arc::new(Mutex::new(Vec::new())));
        self
    }
    /// Attach before cloning the bounded transport for Sessions. The synchronous
    /// callback must not reenter the transport. Returning false closes the gate.
    #[cfg(feature = "experimental-harness")]
    pub fn with_event_sink(mut self, sink: EventSink) -> Self {
        self.events = Some(Arc::new(Events {
            sink,
            sequence: Mutex::new(0),
            gate: self.gate.clone(),
        }));
        self
    }
    pub fn is_blocked(&self) -> bool {
        #[cfg(feature = "experimental-harness")]
        if self.gate.is_closed() {
            return true;
        }
        self.blocked.load(Ordering::SeqCst) >= 2
    }
    pub fn state(&self) -> GateState {
        #[cfg(feature = "experimental-harness")]
        if self.gate.is_closed() {
            return GateState::Uncertain;
        }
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
        self.forward_tracked(request, None).await
    }
    async fn forward_tracked(
        &self,
        request: Request<Incoming>,
        tracking: Option<Tracking>,
    ) -> Result<Response<Output>, Error> {
        if request.method() != hyper::Method::POST
            || request.uri().path_and_query().map(|p| p.as_str()) != Some("/v1/chat/completions")
        {
            return Err(fault());
        }
        if request.headers().contains_key("content-encoding") {
            return Err(fault());
        }
        let (mut parts, body) = request.into_parts();
        let bytes = timeout(self.limits.wait, Limited::new(body, BODY_LIMIT).collect())
            .await??
            .to_bytes();
        let _: unique::Checked = serde_json::from_slice(&bytes)?;
        let mut json: serde_json::Value = serde_json::from_slice(&bytes)?;
        if let Some(expected) = self.expected_request.lock().unwrap().take()
            && json != expected
        {
            return Err(fault());
        }
        {
            let mut budget = self.fixed_budget.lock().unwrap();
            if let Some((expected, remaining)) = budget.as_mut() {
                if *remaining == 0 || json != *expected {
                    return Err(fault());
                }
                *remaining -= 1;
            }
        }
        let route = json
            .get("model")
            .and_then(|v| v.as_str())
            .ok_or_else(fault)?;
        let model = self.routes.get(route).ok_or_else(fault)?;
        let route = route.to_owned();
        json["model"] = serde_json::Value::String(model.clone());
        let bytes = serde_json::to_vec(&json)?;
        if self.state() == GateState::Uncertain {
            return Err(fault());
        }
        let previous = self.waiting.fetch_add(1, Ordering::SeqCst);
        let waiting = Waiting(self.waiting.clone());
        if previous >= self.queue_limit {
            return Err(fault());
        }
        let acquire = self.gate.clone().acquire_owned();
        #[cfg(feature = "experimental-harness")]
        let mut trace = None;
        #[cfg(feature = "experimental-harness")]
        let mut acquire = std::pin::pin!(acquire);
        #[cfg(feature = "experimental-harness")]
        let acquire = std::future::poll_fn(|cx| {
            if let Some(events) = &self.events
                && trace.is_none()
            {
                if self.witness.is_none() || tracking.is_none() || events.gate.is_closed() {
                    return Poll::Ready(Err(fault()));
                }
                // Tokio registers the FIFO waiter on first poll. Keep that
                // poll and assignment of its admission ID in the same order.
                let mut sequence = events.sequence.lock().unwrap();
                *sequence += 1;
                trace = Some(Trace {
                    events: events.clone(),
                    id: *sequence,
                    start: Instant::now(),
                    pending: Some("queue_abandoned"),
                });
                events.emit("request_admitted", *sequence, Duration::ZERO)?;
                // A cooperative yield here could let another waiter register first.
                return std::pin::pin!(tokio::task::unconstrained(acquire.as_mut()))
                    .poll(cx)
                    .map_err(Into::into);
            }
            acquire.as_mut().poll(cx).map_err(Into::into)
        });
        let permit = timeout(self.limits.wait, acquire).await??;
        #[cfg(feature = "experimental-harness")]
        if let Some(trace) = &mut trace {
            trace.finish("queue_acquired")?;
        }
        drop(waiting);
        if self.is_blocked() {
            return Err(fault());
        }
        self.blocked.store(1, Ordering::SeqCst);
        if let Some(witness) = &self.witness {
            witness.lock().unwrap().clear();
        }
        let mut lease = Lease {
            permit: Some(permit),
            retained: self.retained.clone(),
            blocked: self.blocked.clone(),
            complete: false,
        };
        let id = self.prepared.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(tracking) = &tracking {
            *tracking.lock().unwrap() = Some(Exchange {
                id,
                route,
                #[cfg(feature = "experimental-harness")]
                trace,
            });
        }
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
        let stream = timeout(self.limits.wait, TcpStream::connect(self.endpoint)).await??;
        let mut builder = hyper::client::conn::http1::Builder::new();
        builder
            .max_buf_size(HEADER_BUFFER)
            .max_headers(HEADER_COUNT);
        let (mut sender, connection) =
            timeout(self.limits.wait, builder.handshake(TokioIo::new(stream))).await??;
        let driver = Driver(tokio::spawn(async move {
            let _ = connection.await;
        }));
        let send = {
            #[cfg(feature = "experimental-harness")]
            let _dispatch = if let Some(events) = &self.events {
                let lock = events.sequence.lock().unwrap();
                if events.gate.is_closed() {
                    return Err(fault());
                }
                let mut slot = tracking.as_ref().ok_or_else(fault)?.lock().unwrap();
                let trace = slot
                    .as_mut()
                    .and_then(|e| e.trace.as_mut())
                    .ok_or_else(fault)?;
                events.emit("upstream_attempt", trace.id, Duration::ZERO)?;
                trace.start = Instant::now();
                trace.pending = Some("response_interrupted");
                Some(lock)
            } else {
                None
            };
            sender.send_request(request)
        };
        let response = timeout(self.limits.wait, send).await??;
        let (mut parts, body) = response.into_parts();
        strip_hop_headers(&mut parts.headers);
        if body.is_end_stream() {
            lease.complete = true;
            lease.blocked.store(2, Ordering::SeqCst);
        }
        Ok(Response::from_parts(
            parts,
            Guarded {
                body,
                witness: self.witness.clone(),
                remaining: self.limits.response_bytes,
                failed: false,
                lease,
                _driver: driver,
                deadline: Box::pin(tokio::time::sleep_until(
                    Instant::now() + self.limits.response,
                )),
            }
            .boxed_unsync(),
        ))
    }
}
/// Explicit configured identity snapshot; no hardware inspection is performed here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub profile_fingerprint: String,
    pub backend_generation: u64,
}
struct Exchange {
    #[cfg(feature = "experimental-harness")]
    trace: Option<Trace>,
    id: usize,
    route: String,
}
type Tracking = Arc<Mutex<Option<Exchange>>>;

/// Evidence that an owned, keepalive-disabled Hyper connection finished successfully.
/// This is socket-write completion, not remote consumption or backend idle evidence.
/// Default builds offer no release; the opt-in experimental feature requires a backend adapter.
pub struct Completion {
    exchange_id: usize,
    route: String,
    binding: Binding,
    transport: Transport,
    expires: Instant,
}
impl Completion {
    pub fn exchange_id(&self) -> usize {
        self.exchange_id
    }
    pub fn route(&self) -> &str {
        &self.route
    }
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    pub fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }
    pub fn state(&self) -> GateState {
        self.transport.state()
    }
}

/// Explicit experimental operator policy, never a native lease/generation claim.
#[cfg(feature = "experimental-harness")]
pub trait ExperimentalIdleAdapter {
    fn inspect_same_owned_idle(&mut self) -> Result<Binding, Error>;
}
#[cfg(feature = "experimental-harness")]
impl Completion {
    /// Transient bytes from this upstream exchange only; never persist or log.
    pub fn transient_upstream_bytes(&self) -> Result<Vec<u8>, Error> {
        Ok(std::mem::take(
            &mut *self
                .transport
                .witness
                .as_ref()
                .ok_or_else(fault)?
                .lock()
                .unwrap(),
        ))
    }
    /// Consumes completion; cannot recover Uncertain or release another exchange.
    pub fn experimental_operator_verify(
        self,
        adapter: &mut impl ExperimentalIdleAdapter,
    ) -> Result<(), Error> {
        let checked = adapter.inspect_same_owned_idle();
        if self.expired()
            || self.transport.state() != GateState::AwaitingVerification
            || self.transport.prepared() != self.exchange_id
            || checked.as_ref().ok() != Some(&self.binding)
        {
            self.transport.blocked.store(3, Ordering::SeqCst);
            return Err(fault());
        }
        let permit = self
            .transport
            .retained
            .lock()
            .unwrap()
            .take()
            .ok_or_else(fault)?;
        self.transport.blocked.store(0, Ordering::SeqCst);
        drop(permit);
        Ok(())
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        if self.transport.state() == GateState::AwaitingVerification
            && self.transport.prepared() == self.exchange_id
        {
            self.transport.blocked.store(3, Ordering::SeqCst);
        }
    }
}
/// Bounded offline listener harness, without a serve binary or background tasks.
/// Each invocation owns exactly one accepted connection and its service future.
/// Dropping it cancels that exact connection, including a queued forward future.
pub struct Sessions {
    listener: Arc<TcpListener>,
    transport: Transport,
    ingress: Arc<Semaphore>,
    bindings: BTreeMap<String, Binding>,
}
impl Sessions {
    pub fn new(
        listener: TcpListener,
        transport: Transport,
        cap: usize,
        bindings: BTreeMap<String, Binding>,
    ) -> Result<Self, Error> {
        Self::new_shared(Arc::new(listener), transport, cap, bindings)
    }
    /// Retain the same exclusively bound listener across bounded phases.
    pub fn new_shared(
        listener: Arc<TcpListener>,
        transport: Transport,
        cap: usize,
        bindings: BTreeMap<String, Binding>,
    ) -> Result<Self, Error> {
        let address = listener.local_addr()?;
        if !address.ip().is_loopback()
            || address.port() == 0
            || cap == 0
            || cap > 64
            || bindings.len() != transport.routes.len()
            || transport.routes.keys().any(|route| {
                bindings
                    .get(route)
                    .is_none_or(|b| b.profile_fingerprint.is_empty())
            })
        {
            return Err(fault());
        }
        Ok(Self {
            listener,
            transport,
            ingress: Arc::new(Semaphore::new(cap)),
            bindings,
        })
    }
    /// Exact next synthetic request, before routing; accidental local clients fail closed.
    #[cfg(feature = "experimental-harness")]
    pub fn expect_fixed_request(&self, value: serde_json::Value) -> Result<(), Error> {
        if self.transport.state() != GateState::Ready {
            return Err(fault());
        }
        let mut expected = self.transport.expected_request.lock().unwrap();
        if expected.is_some() {
            return Err(fault());
        }
        *expected = Some(value);
        Ok(())
    }
    /// Finite identical synthetic requests; exhaustion rejects before prepare.
    #[cfg(feature = "experimental-harness")]
    pub fn expect_fixed_budget(&self, value: serde_json::Value, count: usize) -> Result<(), Error> {
        if self.transport.state() != GateState::Ready || count == 0 || count > 10 {
            return Err(fault());
        }
        let mut budget = self.transport.fixed_budget.lock().unwrap();
        if budget.is_some() || self.transport.expected_request.lock().unwrap().is_some() {
            return Err(fault());
        }
        *budget = Some((value, count));
        Ok(())
    }
    pub fn local_addr(&self) -> Result<SocketAddr, Error> {
        Ok(self.listener.local_addr()?)
    }
    pub async fn accept_and_serve(&self) -> Result<Completion, Error> {
        let (socket, _) = self.listener.accept().await?;
        // Admission precedes Hyper allocation/parsing and request body collection.
        // Over-capacity sockets close immediately; no error response allocation.
        let _admission = self.ingress.clone().try_acquire_owned()?;
        let tracking = Arc::new(Mutex::new(None));
        let mut guard = SessionGuard {
            transport: self.transport.clone(),
            tracking: tracking.clone(),
            successful: false,
        };
        let transport = self.transport.clone();
        let service_tracking = tracking.clone();
        let service = hyper::service::service_fn(move |request| {
            let transport = transport.clone();
            let tracking = service_tracking.clone();
            async move {
                let response = transport
                    .forward_tracked(request, Some(tracking))
                    .await
                    .unwrap_or_else(|_| {
                        Response::builder()
                            .status(400)
                            .body(
                                Full::new(Bytes::new())
                                    .map_err(|e: std::convert::Infallible| match e {})
                                    .boxed_unsync(),
                            )
                            .unwrap()
                    });
                Ok::<_, std::convert::Infallible>(response)
            }
        });
        let mut builder = hyper::server::conn::http1::Builder::new();
        builder
            .keep_alive(false)
            .half_close(false)
            .max_buf_size(HEADER_BUFFER)
            .max_headers(HEADER_COUNT);
        // Absolute whole-connection lifetime also bounds initial header waiting.
        // No detached connection/service tasks exist at this boundary.
        timeout(
            self.transport.limits.session,
            builder.serve_connection(TokioIo::new(socket), service),
        )
        .await??;
        // Recording completion can synchronously flush a journal. It must not
        // extend the freshness window measured from the actual socket write.
        let expires = Instant::now() + WAIT;
        if self.transport.state() != GateState::AwaitingVerification {
            return Err(fault());
        }
        let exchange = tracking.lock().unwrap().take().ok_or_else(fault)?;
        #[cfg(feature = "experimental-harness")]
        if let Some(mut trace) = exchange.trace {
            trace.finish("response_complete")?;
        }
        let binding = self
            .bindings
            .get(&exchange.route)
            .ok_or_else(fault)?
            .clone();
        guard.successful = true;
        Ok(Completion {
            exchange_id: exchange.id,
            route: exchange.route,
            binding,
            transport: self.transport.clone(),
            expires,
        })
    }
}
struct SessionGuard {
    transport: Transport,
    tracking: Tracking,
    successful: bool,
}
impl Drop for SessionGuard {
    fn drop(&mut self) {
        if !self.successful && self.tracking.lock().unwrap().is_some() {
            self.transport.blocked.store(3, Ordering::SeqCst);
        }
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
    witness: Option<Arc<Mutex<Vec<u8>>>>,
    remaining: usize,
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
                    if let Some(data) = frame.data_ref() {
                        if data.len() > self.remaining {
                            self.failed = true;
                            self.lease.blocked.store(3, Ordering::SeqCst);
                            return Poll::Ready(Some(Err(fault())));
                        }
                        self.remaining -= data.len();
                        if let Some(witness) = &self.witness {
                            witness.lock().unwrap().extend_from_slice(data);
                        }
                    }
                    if self.body.is_end_stream() {
                        self.lease.complete = true;
                        self.lease.blocked.store(2, Ordering::SeqCst);
                    }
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
                        witness: None,
                        remaining: usize::MAX,
                        body: response.into_body(),
                        failed: false,
                        lease: Lease {
                            permit: Some(gate.acquire_owned().await.unwrap()),
                            retained: Arc::new(Mutex::new(None)),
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

#[cfg(test)]
mod session_tests;
