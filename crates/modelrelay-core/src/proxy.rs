//! Loopback-only HTTP/1 routing. Each connection serves exactly one request.
use crate::control::BlockReason;
use crate::diagnostics::Trace;
use crate::{
    Error, Result, Supervisor,
    scheduler::{AbortStage, Approval, Lease, Scheduler},
};
use bytes::Bytes;
use tokio::time::Instant;

use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    Request, Response,
    body::Incoming,
    header::{HeaderMap, HeaderName},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    convert::Infallible,
    future::Future,
    net::SocketAddr,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{Notify, Semaphore, futures::OwnedNotified},
    time::timeout,
};

const FIFO_WAIT: Duration = Duration::from_secs(30 * 60);
#[derive(Clone, Copy)]
struct Deadline {
    at: Instant,
    reason: Option<BlockReason>,
    absolute: Option<Instant>,
    disconnected: bool,
    partial_event: bool,
    slot: Option<u64>,
    abort_on_disconnect: bool,
    active_for_cancel: bool,
}
impl Deadline {
    fn passive_with_abort(seconds: u64, abort_on_disconnect: bool) -> Self {
        Self {
            at: Instant::now() + Duration::from_secs(seconds),
            reason: None,
            absolute: None,
            disconnected: false,
            partial_event: false,
            slot: None,
            abort_on_disconnect,
            active_for_cancel: false,
        }
    }
    #[cfg(test)]
    fn preparation(now: Instant) -> Self {
        Self::preparation_with_abort(now, false)
    }
    fn preparation_with_abort(now: Instant, abort_on_disconnect: bool) -> Self {
        Self {
            at: now + Duration::from_secs(300),
            reason: Some(BlockReason::PreparationTimeout),
            absolute: None,
            disconnected: false,
            partial_event: false,
            slot: None,
            abort_on_disconnect,
            active_for_cancel: true,
        }
    }
    #[cfg(test)]
    fn inference(now: Instant) -> Self {
        Self::inference_with_abort(now, false)
    }
    fn inference_with_abort(now: Instant, abort_on_disconnect: bool) -> Self {
        Self {
            at: now + Duration::from_secs(600),
            reason: Some(BlockReason::FirstBodyTimeout),
            absolute: Some(now + Duration::from_secs(3600)),
            disconnected: false,
            partial_event: false,
            slot: None,
            abort_on_disconnect,
            active_for_cancel: true,
        }
    }
    // Never reset a disconnect observed during preparation when arming the
    // inference timer. The caller holds the same lock as Downstream.
    fn begin_inference(&mut self, now: Instant) -> bool {
        if self.disconnected {
            return false;
        }
        *self = Self::inference_with_abort(now, self.abort_on_disconnect);
        true
    }
    fn arm_cancel_settle(&mut self, now: Instant) {
        self.reason = Some(BlockReason::CancellationUnverified);
        self.at = self
            .absolute
            .unwrap_or_else(|| now + Duration::from_secs(3600));
    }
    fn progress(&mut self, now: Instant) {
        if let Some(end) = self.absolute
            && now < self.at
        {
            let idle = now + Duration::from_secs(120);
            self.at = idle.min(end);
            self.reason = Some(if idle >= end {
                BlockReason::AbsoluteInferenceTimeout
            } else {
                BlockReason::InactivityTimeout
            });
        }
    }
}
type Clock = Arc<Mutex<Deadline>>;

// After admission, keep Hyper consuming the original upstream exchange even
// when the client disappears. Only downstream transport errors become a sink.
// Queued requests, simulation and bounded qualification retain normal EOF.
struct Downstream {
    scheduler: Arc<Scheduler>,
    socket: TcpStream,
    clock: Option<Clock>,
    cancel: Option<Arc<Notify>>,
}
impl Downstream {
    fn disconnected(&self) -> bool {
        self.clock
            .as_ref()
            .is_some_and(|c| c.lock().unwrap().disconnected)
    }
    fn disconnect(&self) -> bool {
        let Some(clock) = &self.clock else {
            return false;
        };
        let mut d = clock.lock().unwrap();
        if d.reason.is_none() && !d.active_for_cancel {
            return false;
        }
        if !d.disconnected {
            d.disconnected = true;
            let abort = d.abort_on_disconnect;
            if !abort {
                d.bound_fragment();
            }
            let slot = d.slot;
            drop(d);
            if let Some(id) = slot {
                self.scheduler.phase(
                    id,
                    if abort {
                        crate::control::Phase::Cancelling
                    } else {
                        crate::control::Phase::Draining
                    },
                );
            }
            crate::live::diagnostic("client_disconnected");
            if abort && let Some(notify) = &self.cancel {
                notify.notify_waiters();
            }
        }
        true
    }
}
impl Deadline {
    fn bound_fragment(&mut self) {
        // An incomplete first SSE event is not proof of forward progress.
        // Give it a short opportunity to complete before failing closed.
        if !self.abort_on_disconnect
            && self.disconnected
            && self.partial_event
            && self.reason == Some(BlockReason::FirstBodyTimeout)
        {
            self.at = self.at.min(Instant::now() + Duration::from_secs(2));
        }
    }
}
impl AsyncRead for Downstream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.disconnected() {
            return Poll::Pending;
        }
        let before = buf.filled().len();
        let room = buf.remaining();
        let result = Pin::new(&mut self.socket).poll_read(cx, buf);
        if result.is_ready() && room > 0 && buf.filled().len() == before && self.disconnect() {
            // No further client input is needed for this single-request connection.
            return Poll::Pending;
        }
        result
    }
}
impl AsyncWrite for Downstream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if !self.disconnected() {
            let result = Pin::new(&mut self.socket).poll_write(cx, bytes);
            if !matches!(result, Poll::Ready(Err(_) | Ok(0))) || !self.disconnect() {
                return result;
            }
        }
        Poll::Ready(Ok(bytes.len()))
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.disconnected() {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.socket).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.disconnected() {
            return Poll::Ready(Ok(()));
        }
        let result = Pin::new(&mut self.socket).poll_shutdown(cx);
        if matches!(result, Poll::Ready(Err(_))) && self.disconnect() {
            return Poll::Ready(Ok(()));
        }
        result
    }
}

// Poll the timer alongside Hyper even when a stalled downstream stops polling frames.
async fn serve_operator(socket: TcpStream, scheduler: Arc<Scheduler>) {
    let clock = Arc::new(Mutex::new(Deadline::passive_with_abort(
        360,
        scheduler.abort_enabled(),
    )));
    let cancel = Arc::new(Notify::new());
    let mut connection = std::pin::pin!(serve_one(
        socket,
        scheduler.clone(),
        Some(clock.clone()),
        Some(cancel),
    ));
    let mut timer = std::pin::pin!(tokio::time::sleep(Duration::ZERO));
    std::future::poll_fn(|cx| {
        use std::task::Poll;
        let before = *clock.lock().unwrap();
        if Instant::now() >= before.at {
            return Poll::Ready(());
        }
        if connection.as_mut().poll(cx).is_ready() {
            return Poll::Ready(());
        }
        timer.as_mut().reset(clock.lock().unwrap().at);
        if timer.as_mut().poll(cx).is_ready() {
            cx.waker().wake_by_ref();
        }
        Poll::Pending
    })
    .await
}

type Body = UnsyncBoxBody<Bytes, hyper::Error>;
// Keep both the upstream driver and the exclusive lease alive until the
// downstream connection has flushed, including when the body has reached EOF.
type Capture = Option<Arc<Mutex<Trace>>>;
type Tracking = Arc<
    Mutex<
        Option<(
            Lease,
            Driver,
            Option<Arc<Mutex<Completion>>>,
            Capture,
            Arc<AtomicBool>,
            Arc<AtomicBool>,
        )>,
    >,
>;

struct AbortableBody<B> {
    inner: B,
    clock: Option<Clock>,
    cancel: Pin<Box<OwnedNotified>>,
    aborted: Arc<AtomicBool>,
}

impl<B> AbortableBody<B> {
    fn new(inner: B, clock: Option<Clock>, notify: Arc<Notify>, aborted: Arc<AtomicBool>) -> Self {
        let mut cancel = Box::pin(notify.notified_owned());
        cancel.as_mut().enable();
        Self {
            inner,
            clock,
            cancel,
            aborted,
        }
    }
}

impl<B> hyper::body::Body for AbortableBody<B>
where
    B: hyper::body::Body<Data = Bytes, Error = hyper::Error> + Unpin,
{
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<std::result::Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        if self
            .clock
            .as_ref()
            .is_some_and(|c| c.lock().unwrap().disconnected)
            || self.cancel.as_mut().poll(cx).is_ready()
        {
            self.aborted.store(true, Ordering::Release);
            return Poll::Ready(None);
        }
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

fn arm_cancel_deadline(clock: &Option<Clock>) {
    if let Some(c) = clock {
        c.lock().unwrap().arm_cancel_settle(Instant::now());
    }
}

// Pass frames through untouched. A disconnected client still requires the
// original upstream terminal evidence. Never log or persist body contents.
enum Completion {
    Invalid(String),
    Json(Vec<u8>),
    Events {
        line: Vec<u8>,
        finished: bool,
        done: bool,
        terminated: bool,
    },
}
fn terminal_choice(choice: &serde_json::Value) -> bool {
    matches!(
        choice["finish_reason"].as_str(),
        Some("stop" | "length" | "tool_calls" | "function_call" | "content_filter")
    )
}
// Qualification admits the single-choice OpenAI-compatible stream shape.
// Usage can be attached to the final choice or sent in a separate event.
fn event(
    line: &[u8],
    finished: &mut bool,
    done: &mut bool,
    progress: &mut bool,
    chunks: &mut u64,
    trace: Option<&mut Trace>,
) -> std::result::Result<(), &'static str> {
    let Some(data) = line.strip_prefix(b"data:") else {
        return Err("unexpected non-data SSE line in stream");
    };
    if data.trim_ascii() == b"[DONE]" {
        *done = *finished;
        *progress |= *done;
        return if *done {
            Ok(())
        } else {
            Err("stream sent [DONE] before terminal finish_reason")
        };
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
        return Err("malformed JSON in SSE event");
    };
    if value.get("error").is_some() {
        return Err("backend returned an error object in SSE stream");
    }
    if let Some(t) = trace {
        t.observe(&value)
    }
    match value["choices"].as_array().map(Vec::as_slice) {
        Some([]) => {
            if value["usage"].is_object() {
                Ok(())
            } else {
                Err("empty choices SSE event missing usage object")
            }
        }
        Some([choice]) if !*finished && choice.is_object() => {
            *finished = terminal_choice(choice);
            let delta = &choice["delta"];
            let has_delta = ["content", "reasoning_content", "reasoning", "refusal"]
                .iter()
                .any(|key| delta[key].as_str().is_some_and(|s| !s.is_empty()))
                || delta["tool_calls"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty())
                || delta["function_call"].is_object();
            if has_delta {
                *chunks = chunks.saturating_add(1);
            }
            *progress |= *finished || has_delta;
            if *finished || (choice["finish_reason"].is_null() && choice["delta"].is_object()) {
                Ok(())
            } else {
                Err("unexpected choice payload in SSE stream")
            }
        }
        _ => Err("unexpected choices payload in SSE stream"),
    }
}
impl Completion {
    #[cfg(test)]
    fn observe(&mut self, bytes: &[u8]) -> (bool, u64) {
        self.observe_with(bytes, None)
    }
    fn invalid_reason(&self) -> Option<&str> {
        match self {
            Self::Invalid(reason) => Some(reason.as_str()),
            _ => None,
        }
    }
    fn observe_with(&mut self, bytes: &[u8], mut trace: Option<&mut Trace>) -> (bool, u64) {
        let mut progress = false;
        let mut chunks = 0u64;
        match self {
            Self::Invalid(_) => (),
            Self::Json(body) if body.len() + bytes.len() <= 8 * 1024 * 1024 => {
                progress = !bytes.trim_ascii().is_empty();
                chunks = u64::from(progress);
                body.extend_from_slice(bytes)
            }
            Self::Json(_) => {
                *self = Self::Invalid("non-streaming response exceeded 8 MiB limit".into())
            }
            Self::Events {
                line,
                finished,
                done,
                terminated,
            } => {
                for &b in bytes {
                    if b == b'\n' {
                        let data = line.trim_ascii();
                        if data.is_empty() {
                            *terminated = *done;
                        } else if !data.starts_with(b":") {
                            if *done {
                                *self = Self::Invalid(
                                    "streaming response had trailing data after [DONE]".into(),
                                );
                                return (false, 0);
                            }
                            if let Err(why) = event(
                                data,
                                finished,
                                done,
                                &mut progress,
                                &mut chunks,
                                trace.as_deref_mut(),
                            ) {
                                *self = Self::Invalid(why.into());
                                return (false, 0);
                            }
                        }
                        line.clear();
                    } else if line.len() < 1024 * 1024 {
                        line.push(b)
                    } else {
                        *self = Self::Invalid("streaming SSE line exceeded 1 MiB limit".into());
                        return (false, 0);
                    }
                }
            }
        }
        (progress, chunks)
    }
    #[cfg(test)]
    fn complete(&self) -> bool {
        self.complete_with(None).is_ok()
    }
    fn complete_with(&self, trace: Option<&mut Trace>) -> std::result::Result<(), String> {
        match self {
            Self::Invalid(reason) => Err(reason.clone()),
            Self::Json(body) => {
                let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
                    return Err("malformed JSON response body".into());
                };
                if let Some(t) = trace {
                    t.observe(&v)
                }
                if !v.is_object() {
                    return Err("non-object JSON response body".into());
                }
                if v.get("error").is_some() {
                    return Err("backend returned an error object in JSON response".into());
                }
                if v["choices"].as_array().is_some_and(|c| {
                    c.len() == 1 && terminal_choice(&c[0]) && c[0]["message"].is_object()
                }) {
                    Ok(())
                } else {
                    Err("JSON response missing terminal finish_reason or message".into())
                }
            }
            Self::Events {
                line,
                finished,
                done,
                terminated,
            } => {
                if *terminated && line.trim_ascii().is_empty() {
                    Ok(())
                } else if !*finished {
                    Err("stream ended before terminal finish_reason".into())
                } else if !*done {
                    Err("stream ended without [DONE] sentinel".into())
                } else {
                    Err("stream ended without terminating blank line".into())
                }
            }
        }
    }
}

#[derive(Serialize)]
struct OpenAiErrorEnvelope<'a> {
    error: OpenAiErrorBody<'a>,
}

#[derive(Serialize)]
struct OpenAiErrorBody<'a> {
    message: &'a str,
    #[serde(rename = "type")]
    error_type: &'static str,
    param: Option<()>,
    code: &'static str,
}

#[derive(Serialize)]
struct HealthReply {
    mode: &'static str,
}

#[derive(Serialize)]
struct ModelListItem<'a> {
    id: &'a str,
    object: &'static str,
}

#[derive(Serialize)]
struct ModelsListReply<'a> {
    object: &'static str,
    data: Vec<ModelListItem<'a>>,
}

#[derive(Serialize)]
struct SimpleErrorReply {
    error: &'static str,
}

fn reply(code: u16, body: &impl Serialize) -> Response<Body> {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(
            Full::new(Bytes::from(bytes))
                .map_err(|never| match never {})
                .boxed_unsync(),
        )
        .unwrap()
}

// Existence of a named kernel object prevents another supervising process
// in a different run directory from qualifying this same loopback port.
// This cannot exclude direct clients or confer ownership of a resident.
pub(crate) fn reserve_endpoint(port: u16) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };
    let name: Vec<u16> = format!("Global\\ModelRelay-qualification-127.0.0.1-{port}\0")
        .encode_utf16()
        .collect();
    // SAFETY: NUL-terminated name lives through the call. The returned
    // non-null handle is owned exactly once, including on collision.
    unsafe {
        let raw = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        let error = GetLastError();
        if raw.is_null() {
            return Err(Error::Blocked);
        }
        let guard = OwnedHandle::from_raw_handle(raw);
        if error == ERROR_ALREADY_EXISTS {
            return Err(Error::Busy);
        }
        Ok(guard)
    }
}

/// Consume a single reviewed relay file. Keep the same read share through
/// parsing, so a later path replacement cannot change the approved profiles.
pub async fn qualify(
    root: &std::path::Path,
    digest: &str,
    requests: u64,
    seconds: u64,
    acknowledgments: [&std::ffi::OsStr; 3],
) -> Result<()> {
    let [exclusive, race, idle] = acknowledgments;
    if exclusive != "--exclusive-use"
        || race != "--accept-identifier-unload-race"
        || idle != "--accept-experimental-idle"
    {
        return Err(Error::Config);
    }
    if !(1..=32).contains(&requests) || !(1..=1800).contains(&seconds) {
        return Err(Error::Config);
    }
    let root = root.canonicalize().map_err(|_| Error::Path)?;
    let path = crate::config::child(&root, "relay.json")?;
    let _pin = crate::config::pin_image(&path, digest)?;
    let host = Supervisor::open(&root, Duration::from_secs(15))?;
    let guard = reserve_endpoint(host.config.backends[0].endpoint.port())?;
    let listener = exclusive_listener(([127, 0, 0, 1], 0).into())?;
    let limits = crate::scheduler::Limits {
        max_requests: requests,
        seconds,
        expires: std::time::Instant::now() + Duration::from_secs(seconds),
    };
    serve_qualification(host, digest, Some(limits), guard, listener, None).await
}

pub(crate) async fn serve_qualification(
    host: Supervisor,
    digest: &str,
    limits: Option<crate::scheduler::Limits>,
    guard: std::os::windows::io::OwnedHandle,
    listener: TcpListener,
    operator: Option<(&std::path::Path, crate::live::Launch)>,
) -> Result<()> {
    if limits.is_none() != operator.is_some() {
        return Err(Error::Config);
    }
    let expires = limits.as_ref().map(|l| l.expires);
    let approval = Approval {
        digest: digest.to_owned(),
        limits,
        desktop_close: operator
            .as_ref()
            .is_some_and(|(_, launch)| launch.1.as_ref().is_some_and(|d| d.eligible())),
        _endpoint_guard: guard,
    };
    let scheduler = match tokio::task::spawn_blocking(move || {
        Scheduler::start_detailed(host, Some(approval))
    })
    .await
    .map_err(|_| Error::Launch)?
    {
        Ok(scheduler) => scheduler,
        Err((err, detail)) => {
            // No HTTP requests can be admitted until Scheduler::start succeeds.
            if let Some(d) = &detail {
                eprintln!("Startup preflight failed: {d}");
            }
            if let Some((root, mut launch)) = operator {
                crate::live::preflight_failed(detail.as_deref());
                launch.fail(detail.as_deref()).await;
                eprintln!(
                    "Could not verify an idle, empty backend. Check the server address, configured model in relay.json, loaded models and other clients. No requests were served."
                );
                if crate::live::record_failed_preflight(root).is_err() {
                    eprintln!("Could not seal preflight history. Preserve this run for review.");
                }
            }
            return Err(err);
        }
    };
    let proxy = Simulation {
        listener,
        scheduler,
    };
    if let Some(expires) = expires {
        if std::time::Instant::now() >= expires {
            return Err(Error::Timeout);
        }
        tokio::time::timeout_at(expires.into(), proxy.serve())
            .await
            .map_err(|_| Error::Timeout)?
    } else {
        proxy.serve_inner(operator).await
    }
}

fn exclusive_listener(addr: SocketAddr) -> Result<TcpListener> {
    exclusive_socket(addr)?
        .listen(128)
        .map_err(|_| Error::Endpoint)
}

pub(crate) fn exclusive_socket(addr: SocketAddr) -> Result<tokio::net::TcpSocket> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::*;
    let socket = if addr.is_ipv4() {
        tokio::net::TcpSocket::new_v4()
    } else {
        tokio::net::TcpSocket::new_v6()
    }
    .map_err(|_| Error::Endpoint)?;
    let enabled = 1i32;
    // SAFETY: live unbound socket, pointer to a four-byte BOOL for this call.
    if unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&enabled as *const i32).cast(),
            4,
        )
    } != 0
    {
        return Err(Error::Endpoint);
    }
    socket.bind(addr).map_err(|_| Error::Endpoint)?;
    Ok(socket)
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
        let listener = exclusive_listener(addr)?;
        let scheduler = tokio::task::spawn_blocking(move || Scheduler::start(host, None))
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
        self.serve_inner(None).await
    }
    async fn serve_inner(
        self,
        operator: Option<(&std::path::Path, crate::live::Launch)>,
    ) -> Result<()> {
        use crate::control::{Control, DRAIN, interrupted};
        let address = self.address()?;
        let control = Control::start(self.scheduler.clone(), address)?;
        let root = if let Some((root, mut launch)) = operator {
            crate::logging::set_run_id(&control.id);
            launch.ready().await?;
            crate::live::diagnostic("ready");
            Some((root, launch.1))
        } else {
            println!("{} http://{address}", self.scheduler.mode());
            eprintln!(
                "Run {} | listener {address} | backend {} | Ctrl+C or modelrelay stop --run {}",
                control.id, self.scheduler.endpoint, control.id
            );
            None
        };
        let connections = Arc::new(Semaphore::new(32));
        loop {
            if interrupted() || control.failed() || self.scheduler.stats.lock().unwrap().draining {
                if root.is_some() {
                    crate::live::diagnostic(if interrupted() {
                        "interrupt"
                    } else if control.failed() {
                        "control_failure"
                    } else {
                        "stop_requested"
                    });
                }
                self.scheduler.drain();
                drop(self.listener);
                timeout(DRAIN, async {
                    loop {
                        {
                            let stats = self.scheduler.stats.lock().unwrap();
                            if stats.active == 0 && stats.queued == 0 {
                                break;
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .map_err(|_| Error::Timeout)?;
                // Give rejected waiters and the control reply a chance to flush.
                tokio::time::sleep(Duration::from_millis(50)).await;
                if control.failed() || self.scheduler.stats.lock().unwrap().drain_failed {
                    return Err(Error::Blocked);
                }
                if let Some((root, desktop)) = root {
                    if interrupted() {
                        return Err(Error::Blocked);
                    }
                    let scheduler = self.scheduler.clone();
                    let digest = tokio::task::spawn_blocking(move || scheduler.cleanup_operator())
                        .await
                        .map_err(|_| Error::Launch)??;
                    if control.failed() {
                        return Err(Error::Blocked);
                    }
                    crate::live::complete(root, &digest)?;
                    crate::live::diagnostic("drain_complete");
                    if interrupted() || control.failed() {
                        return Err(Error::Blocked);
                    }
                    if let Some(d) = desktop {
                        let monitor = control.monitor();
                        tokio::task::spawn_blocking(move || d.close(monitor))
                            .await
                            .map_err(|_| Error::DesktopClose)?
                            .map_err(|_| Error::DesktopClose)?;
                    }
                }
                self.scheduler.diagnostics.shutdown().await;
                return Ok(());
            }
            let accept = async {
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
                Ok::<_, Error>((permit, socket))
            };
            let Ok(accepted) = timeout(Duration::from_millis(25), accept).await else {
                continue;
            };
            let (permit, socket) = accepted?;
            let scheduler = self.scheduler.clone();
            tokio::spawn(async move {
                let _permit = permit;
                if scheduler.approval.is_some() && scheduler.limits().is_none() {
                    return serve_operator(socket, scheduler).await;
                }
                let duration = scheduler.limits().map_or(Duration::from_secs(60), |a| {
                    a.expires
                        .saturating_duration_since(std::time::Instant::now())
                        .min(Duration::from_secs(360))
                });
                let (clock, cancel) = if scheduler.abort_enabled() {
                    (
                        Some(Arc::new(Mutex::new(Deadline::passive_with_abort(
                            360, true,
                        )))),
                        Some(Arc::new(Notify::new())),
                    )
                } else {
                    (None, None)
                };
                let _ = timeout(duration, serve_one(socket, scheduler, clock, cancel)).await;
            });
        }
    }
}
async fn serve_one(
    socket: TcpStream,
    scheduler: Arc<Scheduler>,
    clock: Option<Clock>,
    cancel: Option<Arc<Notify>>,
) {
    let tracking: Tracking = Arc::default();
    let connection = tracking.clone();
    let downstream = Downstream {
        scheduler: scheduler.clone(),
        socket,
        clock: clock.clone(),
        cancel: cancel.clone(),
    };
    let delivery = clock.clone();
    let service = service_fn(move |request| {
        let scheduler = scheduler.clone();
        let tracking = connection.clone();
        let clock = clock.clone();
        let cancel = cancel.clone();
        async move {
            let response =
                match handle(request, scheduler.clone(), tracking, clock.clone(), cancel).await {
                    Ok(response) => response,
                    Err(error) => {
                        if let Some(c) = clock {
                            let abort = c.lock().unwrap().abort_on_disconnect;
                            *c.lock().unwrap() = Deadline::passive_with_abort(120, abort);
                        }
                        error_response(&scheduler, error)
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
        .serve_connection(TokioIo::new(downstream), service)
        .await;
    let exchange = tracking.lock().unwrap().take();
    if let Some((mut lease, driver, completion, trace, aborted, seen_progress)) = exchange {
        let was_aborted = aborted.load(Ordering::Acquire)
            || delivery.as_ref().is_some_and(|d| {
                let g = d.lock().unwrap();
                g.abort_on_disconnect && g.disconnected
            });
        if was_aborted {
            // Immediately close the upstream TCP socket before verifying quiescence.
            drop(driver);
            let invalid = completion
                .as_ref()
                .and_then(|c| c.lock().unwrap().invalid_reason().map(str::to_owned));
            if let Some(why) = invalid {
                lease.set_detail(why);
            } else {
                let already_complete = completion.as_ref().is_some_and(|c| {
                    c.lock()
                        .unwrap()
                        .complete_with(trace.as_ref().map(|t| t.lock().unwrap()).as_deref_mut())
                        .is_ok()
                });
                if already_complete {
                    if lease.finish(true).await.is_ok()
                        && let Some(t) = trace
                    {
                        t.lock().unwrap().finish(true);
                    }
                } else {
                    // Backends like LM Studio emit HTTP 200 SSE headers before
                    // prompt prefill completes. If no response progress arrived
                    // yet, enforce the prefill settle budget and dwell check.
                    let stage = if seen_progress.load(Ordering::Acquire) {
                        AbortStage::Streaming
                    } else {
                        AbortStage::BeforeHeaders
                    };
                    crate::live::diagnostic("upstream_abort_sent");
                    arm_cancel_deadline(&delivery);
                    if let Ok(settle_us) = lease.finish_aborted(stage).await
                        && let Some(t) = trace
                    {
                        t.lock().unwrap().finish_aborted(stage.label(), settle_us);
                    }
                }
            }
        } else if result.is_ok() {
            let outcome = match completion {
                None => Ok(()),
                Some(c) => c
                    .lock()
                    .unwrap()
                    .complete_with(trace.as_ref().map(|t| t.lock().unwrap()).as_deref_mut()),
            };
            match outcome {
                Ok(()) => {
                    let canceled = delivery.is_some_and(|d| d.lock().unwrap().disconnected);
                    if lease.finish(canceled).await.is_ok()
                        && let Some(t) = trace
                    {
                        t.lock().unwrap().finish(canceled)
                    }
                }
                Err(why) => {
                    lease.set_detail(why);
                }
            }
        } else {
            let invalid = completion
                .as_ref()
                .and_then(|c| c.lock().unwrap().invalid_reason().map(str::to_owned));
            if let Some(why) = invalid {
                lease.set_detail(why);
            } else if delivery.is_some_and(|d| d.lock().unwrap().disconnected) {
                lease.set_detail("client disconnected before response completed");
            } else {
                lease.set_detail("connection closed or upstream stream failed before completion");
            }
        }
    }
}

const BODY_LIMIT: usize = 8 * 1024 * 1024;

fn error_response(s: &Scheduler, error: Error) -> Response<Body> {
    let status = match error {
        Error::Config => 400,
        Error::Busy => 429,
        Error::Blocked => 503,
        _ => 502,
    };
    let (blocked, draining, reason, detail) = {
        let m = s.stats.lock().unwrap();
        (
            m.blocked,
            m.draining,
            m.blocked_reason,
            m.blocked_detail.clone(),
        )
    };
    let (error_type, code, message) = if blocked && matches!(status, 502 | 503) {
        (
            "server_error",
            "modelrelay_blocked",
            crate::control::format_blocked_provider_message(reason, detail.as_deref()),
        )
    } else if error == Error::Blocked && draining {
        (
            "server_error",
            "modelrelay_draining",
            "ModelRelay is draining for shutdown and not accepting new requests.".into(),
        )
    } else if error == Error::Busy {
        (
            "rate_limit_error",
            "queue_full",
            "ModelRelay request queue is full (8 waiting requests). Retry after active requests finish.".into(),
        )
    } else if error == Error::Config {
        (
            "invalid_request_error",
            "invalid_request",
            "Invalid ModelRelay request.".into(),
        )
    } else {
        (
            "server_error",
            "backend_error",
            format!("ModelRelay request failed ({error:?})."),
        )
    };
    reply(
        status,
        &OpenAiErrorEnvelope {
            error: OpenAiErrorBody {
                message: &message,
                error_type,
                param: None,
                code,
            },
        },
    )
}

fn reject(s: &Scheduler, status: u16, code: &'static str, message: &str) -> Response<Body> {
    *s.stats
        .lock()
        .unwrap()
        .pre_admission_rejections
        .entry(code)
        .or_default() += 1;
    reply(
        status,
        &OpenAiErrorEnvelope {
            error: OpenAiErrorBody {
                message,
                error_type: if status == 429 {
                    "rate_limit_error"
                } else {
                    "invalid_request_error"
                },
                param: None,
                code,
            },
        },
    )
}

fn oversized(s: &Scheduler) -> Response<Body> {
    reject(
        s,
        413,
        "request_too_large",
        &format!(
            "Request exceeds {BODY_LIMIT} bytes. Compact the conversation or start a fresh session with a concise handoff."
        ),
    )
}

enum BodyFailure {
    TooLarge,
    Read,
}

// Discard a single already-in-flight body chunk on early rejections (such as
// 429 body_budget_exhausted) so Windows does not send TCP RST on unread bytes
// before the client reads the JSON error response.
async fn drain_initial_chunk(mut incoming: Incoming) {
    let _ = timeout(Duration::from_millis(25), incoming.frame()).await;
}

// Copy frames directly so tiny chunks cannot accumulate per-frame metadata.
async fn read_body(
    mut incoming: Incoming,
    declared_oversize: bool,
) -> std::result::Result<Vec<u8>, BodyFailure> {
    let mut bytes = Vec::new();
    let mut received = 0;
    while let Some(frame) = incoming.frame().await {
        if let Ok(data) = frame.map_err(|_| BodyFailure::Read)?.into_data() {
            // Closing mid-upload can reset the Windows socket before the client
            // reads the 413. Discard a bounded overrun under the same deadline.
            received += data.len();
            if received > 2 * BODY_LIMIT {
                return Err(BodyFailure::TooLarge);
            }
            if declared_oversize || received > BODY_LIMIT {
                continue;
            }
            let needed = bytes.len() + data.len();
            if needed > bytes.capacity() {
                bytes.reserve_exact(needed.next_power_of_two() - bytes.len());
            }
            bytes.extend_from_slice(&data);
        }
    }
    if declared_oversize || received > BODY_LIMIT {
        Err(BodyFailure::TooLarge)
    } else {
        Ok(bytes)
    }
}

async fn handle(
    request: Request<Incoming>,
    s: Arc<Scheduler>,
    tracking: Tracking,
    clock: Option<Clock>,
    cancel: Option<Arc<Notify>>,
) -> Result<Response<Body>> {
    let path = request.uri().path();
    if request.method() == "GET" {
        return Ok(match path {
            "/health" => reply(200, &HealthReply { mode: s.mode() }),
            "/status" | "/metrics" => {
                let m = s.stats.lock().unwrap();
                reply(200, &s.status_payload(&m))
            }
            "/v1/models" => reply(
                200,
                &ModelsListReply {
                    object: "list",
                    data: s
                        .routes
                        .keys()
                        .map(|id| ModelListItem {
                            id,
                            object: "model",
                        })
                        .collect(),
                },
            ),
            _ => reply(
                404,
                &SimpleErrorReply {
                    error: "unknown endpoint",
                },
            ),
        });
    }
    if request.method() != "POST" || path != "/v1/chat/completions" {
        return Ok(reply(
            404,
            &SimpleErrorReply {
                error: "unknown endpoint",
            },
        ));
    }
    if request.headers().contains_key("content-encoding")
        || request.headers().contains_key("upgrade")
    {
        drain_initial_chunk(request.into_body()).await;
        return Ok(reject(
            &s,
            400,
            "unsupported_headers",
            "Content encoding and protocol upgrades are unsupported.",
        ));
    }
    let declared_oversize = request
        .headers()
        .get("content-length")
        .and_then(|h| h.to_str().ok()?.parse::<u64>().ok())
        .is_some_and(|n| n > BODY_LIMIT as u64);
    if declared_oversize && request.headers().contains_key("expect") {
        return Ok(oversized(&s));
    }
    // Hold through queueing and upload. Bound simultaneous input payloads,
    // plus transient parse copies and per-slot upstream serialization.
    let Ok(_slot) = s.body_slots.try_acquire() else {
        drain_initial_chunk(request.into_body()).await;
        return Ok(reject(
            &s,
            429,
            "body_budget_exhausted",
            "Too many concurrent request bodies.",
        ));
    };
    let bytes = match timeout(
        Duration::from_secs(5),
        read_body(request.into_body(), declared_oversize),
    )
    .await
    {
        _ if declared_oversize => return Ok(oversized(&s)),
        Err(_) => return Ok(reject(&s, 408, "body_timeout", "Request body timed out.")),
        Ok(Err(BodyFailure::TooLarge)) => return Ok(oversized(&s)),
        Ok(Err(BodyFailure::Read)) => {
            return Ok(reject(
                &s,
                400,
                "body_read_error",
                "Could not read request body.",
            ));
        }
        Ok(Ok(bytes)) => bytes,
    };
    let Ok(Fields(mut fields)) = serde_json::from_slice(&bytes) else {
        return Ok(reject(
            &s,
            400,
            "invalid_json",
            "Expected a JSON object with up to 4096 unique top-level fields.",
        ));
    };
    let request_bytes = bytes.len();
    drop(bytes);
    let Some(route) = fields
        .remove("model")
        .and_then(|v| serde_json::from_str::<String>(v.get()).ok())
    else {
        return Ok(reject(&s, 400, "invalid_model", "Expected a model string."));
    };
    let Some(target) = s.routes.get(&route) else {
        return Ok(reject(&s, 400, "unknown_route", "Unknown model route."));
    };
    let invalid_generation = || {
        Ok(reject(
            &s,
            400,
            "invalid_generation",
            "Invalid generation parameters.",
        ))
    };
    let mut cap = target.cap;
    let mut found = false;
    for key in ["max_tokens", "max_completion_tokens"] {
        if let Some(v) = fields.get_mut(key) {
            let Ok(limit) = serde_json::from_str::<u64>(v.get()) else {
                return invalid_generation();
            };
            if found || limit == 0 {
                return invalid_generation();
            }
            found = true;
            cap = limit.min(target.cap.into()) as u32;
            if limit > u64::from(target.cap) {
                *v = raw(target.cap)?
            }
        }
    }
    if !found {
        fields.insert("max_tokens".to_owned(), raw(target.cap)?);
    }
    if s.approval.is_some() && fields.get("n").is_some_and(|n| n.get() != "1") {
        return invalid_generation();
    }
    let Ok(streaming) = fields
        .get("stream")
        .map(|v| serde_json::from_str::<bool>(v.get()).map_err(|_| Error::Config))
        .transpose()
    else {
        return invalid_generation();
    };
    let streaming = streaming.unwrap_or(false);
    let messages = fields
        .get("messages")
        .and_then(|v| crate::diagnostics::Trace::count_messages(v.get()));
    // Charge 1 token per 2.5 ingress bytes plus per-message template overhead.
    // Live coding payloads measure 3.12-4.29 bytes/token, so this remains
    // fail-closed while letting two moderate Developer prompts share 128K KV.
    let prompt = estimate_prompt_tokens(request_bytes, messages);
    let mut trace = s.diagnostics.begin(
        s.mode(),
        target.profile_index,
        target.context,
        cap,
        request_bytes,
        streaming,
    );
    let mut lease = if let Some(c) = &clock {
        let abort = c.lock().unwrap().abort_on_disconnect;
        *c.lock().unwrap() = Deadline::passive_with_abort(FIFO_WAIT.as_secs() + 120, abort);
        let admission = s
            .acquire(target, prompt, cap, Some(Instant::now() + FIFO_WAIT))
            .await;
        *c.lock().unwrap() = Deadline::passive_with_abort(120, abort);
        match admission {
            Ok(lease) => {
                *c.lock().unwrap() = Deadline::preparation_with_abort(Instant::now(), abort);
                lease
            }
            Err(Error::Timeout) => {
                return Ok(reject(
                    &s,
                    504,
                    "queue_timeout",
                    "FIFO wait expired before admission.",
                ));
            }
            Err(error) => return Err(error),
        }
    } else {
        s.acquire(target, prompt, cap, None).await?
    };
    if let Some(t) = &mut trace {
        t.admitted(&lease.info)
    }
    if let Some(timer) = clock.clone() {
        lease.timeout = Some(Box::new(move || {
            let d = *timer.lock().unwrap();
            if Instant::now() >= d.at {
                d.reason.map(|reason| {
                    let detail = match reason {
                        BlockReason::PreparationTimeout => {
                            "model preparation exceeded 300s deadline"
                        }
                        BlockReason::FirstBodyTimeout if d.disconnected && d.partial_event => {
                            "disconnected stream did not finish first SSE event within 2s"
                        }
                        BlockReason::FirstBodyTimeout => {
                            "no response progress received within 600s first-body deadline"
                        }
                        BlockReason::InactivityTimeout => {
                            "response stream stalled with no progress for 120s"
                        }
                        BlockReason::AbsoluteInferenceTimeout => {
                            "inference exceeded 3600s absolute time limit"
                        }
                        BlockReason::CancellationUnverified => {
                            "post-cancel idle verification exceeded bounded settle deadline"
                        }
                        _ => "request deadline exceeded",
                    };
                    (reason, detail.to_owned())
                })
            } else {
                None
            }
        }));
    }
    let prepared = lease.prepare(target).await;
    if let Some(t) = &mut trace {
        t.prepared(&lease.info, prepared.is_ok());
        t.messages(messages);
    }
    let instance = prepared?;
    if clock
        .as_ref()
        .is_some_and(|c| !c.lock().unwrap().begin_inference(Instant::now()))
    {
        lease.finish(true).await?;
        return Err(Error::Cancelled);
    }
    lease.reason = BlockReason::InferenceFailedOrCancelled;
    fields.insert("model".to_owned(), raw(instance)?);
    let body = serde_json::to_vec(&fields).map_err(|_| {
        lease.set_detail("failed to serialize upstream request");
        Error::Config
    })?;
    drop(fields);
    let socket = TcpStream::connect(s.endpoint).await.map_err(|_| {
        lease.set_detail("could not connect to backend HTTP endpoint");
        Error::Disconnected
    })?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
        .await
        .map_err(|_| {
            lease.set_detail("backend HTTP handshake failed");
            Error::Disconnected
        })?;
    let driver = Driver(tokio::spawn(async move {
        let _ = connection.await;
    }));
    // Only locally generated headers go upstream. Never forward credentials.
    let upstream = Request::post("/v1/chat/completions")
        .header("host", s.endpoint.to_string())
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(Bytes::from(body)))
        .map_err(|_| {
            lease.set_detail("failed to construct upstream HTTP request");
            Error::Protocol
        })?;
    if s.limits()
        .is_some_and(|a| std::time::Instant::now() >= a.expires)
    {
        lease.set_detail("qualification time window expired before upstream send");
        return Err(Error::Timeout);
    }
    if clock
        .as_ref()
        .is_some_and(|c| c.lock().unwrap().disconnected)
    {
        lease.finish(true).await?;
        return Err(Error::Cancelled);
    }
    lease.attempt();
    if let Some(timer) = &clock {
        timer.lock().unwrap().slot = Some(lease.id);
    }
    if let Some(t) = &mut trace {
        t.sent()
    }
    let response = if let Some(cancel_notify) = cancel.as_ref().filter(|_| s.abort_enabled()) {
        let outcome = {
            let mut notified = std::pin::pin!(cancel_notify.notified());
            notified.as_mut().enable();
            let mut send = std::pin::pin!(sender.send_request(upstream));
            std::future::poll_fn(|cx| {
                if clock
                    .as_ref()
                    .is_some_and(|c| c.lock().unwrap().disconnected)
                    || notified.as_mut().poll(cx).is_ready()
                {
                    return Poll::Ready(Ok(None));
                }
                match send.as_mut().poll(cx) {
                    Poll::Ready(Ok(resp)) => Poll::Ready(Ok(Some(resp))),
                    Poll::Ready(Err(_)) => Poll::Ready(Err(())),
                    Poll::Pending => Poll::Pending,
                }
            })
            .await
        };
        match outcome {
            Ok(Some(resp)) => resp,
            Ok(None) => {
                drop(sender);
                drop(driver);
                crate::live::diagnostic("upstream_abort_sent");
                arm_cancel_deadline(&clock);
                let settle_us = lease.finish_aborted(AbortStage::BeforeHeaders).await?;
                if let Some(mut t) = trace {
                    t.finish_aborted(AbortStage::BeforeHeaders.label(), settle_us);
                }
                return Err(Error::Cancelled);
            }
            Err(()) => {
                lease.set_detail("upstream inference request failed before response headers");
                return Err(Error::Disconnected);
            }
        }
    } else {
        sender.send_request(upstream).await.map_err(|_| {
            lease.set_detail("upstream inference request failed before response headers");
            Error::Disconnected
        })?
    };
    let (mut parts, body) = response.into_parts();
    if parts.status.is_informational() {
        lease.set_detail("backend returned unexpected 1xx informational status");
        return Err(Error::Protocol);
    }
    strip(&mut parts.headers);
    if let Some(t) = &mut trace {
        t.response(parts.status.as_u16())
    }
    let trace = trace.map(|t| Arc::new(Mutex::new(t)));
    let completion = s.approval.as_ref().map(|_| {
        let media = parts
            .headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .unwrap_or("")
            .trim();
        let initial = if parts.status.as_u16() != 200 {
            Completion::Invalid(format!("backend returned HTTP {}", parts.status.as_u16()))
        } else if parts.headers.contains_key("content-encoding") {
            Completion::Invalid("backend returned unsupported content-encoding header".into())
        } else if streaming && media.eq_ignore_ascii_case("text/event-stream") {
            Completion::Events {
                line: Vec::new(),
                finished: false,
                done: false,
                terminated: false,
            }
        } else if !streaming && media.eq_ignore_ascii_case("application/json") {
            Completion::Json(Vec::new())
        } else {
            Completion::Invalid(format!(
                "backend returned unexpected content-type for {} response",
                if streaming {
                    "streaming"
                } else {
                    "non-streaming"
                }
            ))
        };
        Arc::new(Mutex::new(initial))
    });
    if let Some(why) = completion
        .as_ref()
        .and_then(|c| c.lock().unwrap().invalid_reason().map(str::to_owned))
    {
        s.invalid_response(why);
    }
    let slot_id = lease.id;
    let aborted = Arc::new(AtomicBool::new(false));
    let seen_progress = Arc::new(AtomicBool::new(false));
    *tracking.lock().unwrap() = Some((
        lease,
        driver,
        completion.clone(),
        trace.clone(),
        aborted.clone(),
        seen_progress.clone(),
    ));
    let scheduler_for_frame = s.clone();
    let mut generating = false;
    let clock_for_abort = clock.clone();

    let body = body.map_frame(move |frame| {
        if let Some(bytes) = frame.data_ref() {
            let mut capture = trace.as_ref().map(|t| t.lock().unwrap());
            if let Some(t) = &mut capture
                && !bytes.is_empty()
            {
                t.frame()
            }
            if let Some(c) = &completion {
                let (progress, chunks, invalid) = {
                    let mut guard = c.lock().unwrap();
                    let (progress, chunks) = guard.observe_with(bytes, capture.as_deref_mut());
                    let invalid = guard.invalid_reason().map(str::to_owned);
                    (progress, chunks, invalid)
                };
                if let Some(why) = invalid {
                    scheduler_for_frame.invalid_response(why);
                }
                if progress {
                    if !generating {
                        generating = true;
                        seen_progress.store(true, Ordering::Release);
                        scheduler_for_frame.phase(slot_id, crate::control::Phase::Generating);
                    }
                    scheduler_for_frame.add_generating_chunks(chunks);
                }
                if let Some(clock) = &clock {
                    let mut d = clock.lock().unwrap();
                    if progress {
                        d.progress(Instant::now());
                    } else if streaming && !bytes.is_empty() {
                        d.partial_event = true;
                        d.bound_fragment();
                    }
                }
            } else if !bytes.is_empty() {
                if !generating {
                    generating = true;
                    seen_progress.store(true, Ordering::Release);
                    scheduler_for_frame.phase(slot_id, crate::control::Phase::Generating);
                }
                scheduler_for_frame.add_generating_chunks(1);
            }
        }
        frame
    });
    let boxed: Body = if let Some(cancel_notify) = cancel.filter(|_| s.abort_enabled()) {
        AbortableBody::new(body, clock_for_abort, cancel_notify, aborted).boxed_unsync()
    } else {
        body.boxed_unsync()
    };
    Ok(Response::from_parts(parts, boxed))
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

fn estimate_prompt_tokens(request_bytes: usize, messages: Option<usize>) -> u64 {
    (request_bytes as u64).saturating_mul(2).div_ceil(5) + 32 * messages.unwrap_or(0) as u64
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
                    // Bound per-entry allocations independently of input bytes.
                    // Nested histories and tool schemas are opaque raw JSON.
                    if fields.len() >= 4096 {
                        return Err(serde::de::Error::custom("too many top-level fields"));
                    }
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

#[cfg(test)]
mod deadline_tests {
    use super::*;
    #[test]
    fn preparing_disconnect_survives_phase_change() {
        let now = Instant::now();
        let mut d = Deadline::preparation(now);
        d.disconnected = true;
        assert!(!d.begin_inference(now));
        assert!(d.disconnected);
        assert_eq!(d.reason, Some(BlockReason::PreparationTimeout));
        let mut connected = Deadline::preparation(now);
        assert!(connected.begin_inference(now));
        assert_eq!(connected.reason, Some(BlockReason::FirstBodyTimeout));
    }
    #[test]
    fn bounded_phases_and_no_late_refresh() {
        let now = Instant::now();
        assert_eq!(FIFO_WAIT.as_secs(), 1800);
        assert_eq!(
            Deadline::preparation(now).at - now,
            Duration::from_secs(300)
        );
        let mut d = Deadline::inference(now);
        assert_eq!(d.at - now, Duration::from_secs(600));
        d.progress(d.at);
        assert_eq!(d.reason, Some(BlockReason::FirstBodyTimeout));
        for seconds in (500..3600).step_by(100) {
            d.progress(now + Duration::from_secs(seconds));
            assert_eq!(d.at - now, Duration::from_secs((seconds + 120).min(3600)));
        }
        assert_eq!(d.reason, Some(BlockReason::AbsoluteInferenceTimeout));
    }
    #[test]
    fn prompt_token_estimate_scales_conservatively_for_dual_slots() {
        assert_eq!(estimate_prompt_tokens(0, None), 0);
        assert_eq!(estimate_prompt_tokens(1, None), 1);
        // Two ~32K-token Developer payloads (~118 KB, 30 messages, 16K cap + 512 margin)
        // must fit concurrently inside a 131,072-token unified KV pool.
        let moderate = estimate_prompt_tokens(118_000, Some(30)) + 16_384 + 512;
        assert_eq!(moderate, 47_200 + 960 + 16_384 + 512);
        assert!(moderate * 2 <= 131_072);
        // Two ~45K-token payloads (~165 KB, 40 messages, 16K cap + 512 margin)
        // exceed 131,072 combined and serialize fail-closed.
        let heavy = estimate_prompt_tokens(165_000, Some(40)) + 16_384 + 512;
        assert!(heavy * 2 > 131_072);
        // A ~350 KB single payload exceeds 128K and clamps to full context when solo.
        assert!(estimate_prompt_tokens(350_000, Some(1)) >= 131_072);
    }
    #[test]
    fn fragmented_events_ignore_heartbeats() {
        let mut c = Completion::Events {
            line: vec![],
            finished: false,
            done: false,
            terminated: false,
        };
        assert_eq!(
            c.observe(b": ping\r\n\r\ndata: {\"choices\":[{\"delta\":{}}]}\n\n"),
            (false, 0)
        );
        assert_eq!(
            c.observe(br#"data: {"choices":[{"delta":{"reasoning_content":"#),
            (false, 0)
        );
        assert_eq!(c.observe(b"\"x\"}}]}\n\n"), (true, 1));
        assert_eq!(
            c.observe(
                b"data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"b\"}}]}\n\n"
            ),
            (true, 2)
        );
        assert_eq!(c.observe(b": keepalive\n\n"), (false, 0));
        assert_eq!(
            c.observe(b"data: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"),
            (true, 0)
        );
        assert!(c.complete());
    }

    #[test]
    fn completion_errors_are_specific_and_content_free() {
        let mut sse_err = Completion::Events {
            line: vec![],
            finished: false,
            done: false,
            terminated: false,
        };
        sse_err.observe(b"data: {\"error\":{\"message\":\"SECRET_PROMPT_TEXT\"}}\n\n");
        let why = sse_err.complete_with(None).unwrap_err();
        assert_eq!(why, "backend returned an error object in SSE stream");
        assert!(!why.contains("SECRET_PROMPT_TEXT"));

        let mut sse_no_done = Completion::Events {
            line: vec![],
            finished: false,
            done: false,
            terminated: false,
        };
        sse_no_done.observe(b"data: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n\n");
        assert_eq!(
            sse_no_done.complete_with(None).unwrap_err(),
            "stream ended without [DONE] sentinel"
        );

        let mut json_err = Completion::Json(Vec::new());
        json_err.observe(b"{\"error\":\"PRIVATE_BACKEND_DETAIL\"}");
        let why = json_err.complete_with(None).unwrap_err();
        assert_eq!(why, "backend returned an error object in JSON response");
        assert!(!why.contains("PRIVATE_BACKEND_DETAIL"));
    }
}
