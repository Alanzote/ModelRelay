//! Bounded developer cancellation experiment. No engine cancellation authority.
use crate::{Error, r02_executor as lifecycle, r02_observer as observer};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;
use modelrelay_http_transport_spike::{Binding, GateState, Sessions, Transport};
use serde_json::{Value, json};
use std::{collections::BTreeMap, net::SocketAddr, path::Path, time::Duration};
use tokio::net::{TcpListener, TcpStream};
const ROUTE: &str = "modelrelay-r03-cancellation";
const TOTAL: u64 = 600;
pub(crate) fn request() -> Value {
    json!({"model":ROUTE,"messages":[{"role":"user","content":"Write the integers from 1 through 500, one integer per line. Continue until 500 without commentary."}],"max_tokens":512,"reasoning_effort":"high","stream":true,"stream_options":{"include_usage":true}})
}
pub fn plan(run: &str, model: &str, expires: u64, observation: &Value) -> Result<Value, Error> {
    let mut m = crate::r03_harness::plan(run, model, expires, observation)?;
    m["schema"] = json!("modelrelay-r03-cancellation-v1");
    m["experiment_mode"] = json!("active-http-disconnect");
    m["compatibility_contract"] = json!("http-disconnect-fail-closed-v1");
    m["evidence_schema"] = json!("cancellation-safe-counters-v1");
    m["profile"]["temporary_identifier"] = json!(format!("modelrelay-r03-cancellation-{run}"));
    m["route"] = json!(ROUTE);
    m["requests"] = json!({"active":request()});
    m["limits"] = json!({"total_seconds":TOTAL,"load_seconds":120,"max_upstream_inferences":1,"max_local_requests":1,"context_allocation":65536,"max_output_tokens":512,"max_request_bytes":16384,"max_response_bytes":1048576,"first_data_seconds":90,"retries":0});
    m["scope"] = json!(
        "one Developer startup load, exact40 including8threads, one SDK parity observation; pre-inference exact identity/config and idle check; one bounded post-disconnect exact identity/config and processing-state read without cancellation authority; one HTTP inference maximum; disconnect after first nonempty observed data while receiver entity incomplete and transport has not observed upstream end; offline queued cancellation only; no live queue validation; no tools, transitions or application configuration"
    );
    m["trigger"] = json!(
        "first nonempty downstream HTTP data frame, not necessarily token; already-ended entity is NOT_EXERCISED"
    );
    m["recovery"] = json!(
        "always return owned callback error after inference intent; no unload, reset, replay, next inference or automatic cleanup; backend remains running and model resident; manual recovery needs separate fresh authority; journal is not ownership"
    );
    m["risk"] = json!(
        "operator exclusive-use isolated window; no native lease or backend epoch; HTTP disconnect may leave inference active; deliberate no unload and manual recovery with fresh authority"
    );
    m["quiescence"] = json!(
        "UNSUPPORTED: HTTP disconnect and subsequent idle snapshot do not prove engine cancellation or request completion; native SDK cancel is a different control surface"
    );
    Ok(m)
}
pub fn authorize(manifest: &[u8], receipt: &[u8], token: &str, now: u64) -> Result<Value, Error> {
    let m = lifecycle::parse(manifest)?;
    let expires = m["expires_unix"].as_u64().ok_or(Error::State)?;
    if expires <= now || expires - now < TOTAL || expires - now > 3600 {
        return Err(Error::Expired);
    }
    if m != plan(
        m["run_uuid"].as_str().ok_or(Error::State)?,
        m["model_key"].as_str().ok_or(Error::State)?,
        expires,
        &m["observer"],
    )? {
        return Err(Error::InvalidResult);
    }
    if !(16..=128).contains(&token.len())
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(Error::State);
    }
    if lifecycle::parse(receipt)?
        != json!({"schema":"modelrelay-r03-cancellation-consent-v1","reviewed_manifest":m,"approval_token":token,"operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_left_resident_no_automatic_cleanup":true,"http_cancellation_correlation_unsupported":true})
    {
        return Err(Error::State);
    }
    Ok(m)
}
struct Driver<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for Driver<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
async fn cut(address: SocketAddr, transport: Transport) -> Result<bool, Error> {
    let socket = TcpStream::connect(address)
        .await
        .map_err(|_| Error::State)?;
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
        .await
        .map_err(|_| Error::State)?;
    let _driver = Driver(tokio::spawn(async move {
        let _ = conn.await;
    }));
    let req = Request::post("/v1/chat/completions")
        .header("host", address.to_string())
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(&request()).map_err(|_| Error::State)?,
        )))
        .map_err(|_| Error::State)?;
    let response = sender.send_request(req).await.map_err(|_| Error::State)?;
    if response.status() != 200 {
        return Err(Error::InvalidResult);
    }
    let mut body = response.into_body();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Error::State)?;
        if frame.data_ref().is_some_and(|b| !b.is_empty()) {
            return Ok(
                !hyper::body::Body::is_end_stream(&body) && transport.state() == GateState::Active
            );
        }
    }
    Ok(false)
}
pub(crate) async fn exercise(
    listener: TcpListener,
    backend: SocketAddr,
    identifier: &str,
    fingerprint: String,
) -> Result<Value, Error> {
    exercise_shared(
        std::sync::Arc::new(listener),
        backend,
        identifier,
        fingerprint,
        None,
    )
    .await
}
pub(crate) async fn exercise_shared(
    listener: std::sync::Arc<TcpListener>,
    backend: SocketAddr,
    identifier: &str,
    fingerprint: String,
    sink: Option<lifecycle::EventSink>,
) -> Result<Value, Error> {
    let transport = Transport::new(
        backend,
        BTreeMap::from([(ROUTE.into(), identifier.into())]),
        1,
    )
    .map_err(|_| Error::State)?
    .bounded_experiment();
    let transport = if let Some(sink) = sink {
        transport.with_event_sink(sink)
    } else {
        transport
    };
    let sessions = Sessions::new_shared(
        listener,
        transport.clone(),
        1,
        BTreeMap::from([(
            ROUTE.into(),
            Binding {
                profile_fingerprint: fingerprint,
                backend_generation: rand::random(),
            },
        )]),
    )
    .map_err(|_| Error::State)?;
    sessions
        .expect_fixed_request(request())
        .map_err(|_| Error::State)?;
    let address = sessions.local_addr().map_err(|_| Error::State)?;
    let client_transport = transport.clone();
    let client = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(90), cut(address, client_transport)).await
    });
    let client = Driver(client);
    let server = sessions.accept_and_serve().await;
    let client_result = (&mut { client }.0).await.map_err(|_| Error::State)?;
    // A completion token is deliberately never verified, even on a racing EOF.
    let clean_completion = server.is_ok();
    drop(server);
    let triggered = client_result.map_err(|_| Error::Expired)?? && !clean_completion;
    let uncertain = transport.state() == GateState::Uncertain;
    Ok(
        json!({"event":"cancellation_summary","trigger_observed":triggered,"first_data_is_token":false,"prepared":transport.prepared(),"gate_uncertain":uncertain,"p04_fail_closed":triggered && uncertain && transport.prepared()==1,"active_cancellation":if triggered && uncertain {"observed HTTP disconnect"}else{"NOT_EXERCISED: entity completed or completion raced disconnect"},"engine_quiescence":"UNSUPPORTED","r03_cancellation":"PARTIAL","automatic_unload":false}),
    )
}
pub fn execute(manifest: &[u8], receipt: &[u8], token: &str, root: &Path) -> Result<Value, Error> {
    let m = authorize(manifest, receipt, token, lifecycle::epoch()?)?;
    observer::validate(&m["observer"])?;
    let listener = std::net::TcpListener::bind("127.0.0.1:1237").map_err(|_| Error::State)?;
    listener.set_nonblocking(true).map_err(|_| Error::State)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::State)?;
    let listener = {
        let _entered = runtime.enter();
        TcpListener::from_std(listener).map_err(|_| Error::State)?
    };
    let mut listener = Some(listener);
    let mut summary = None;
    let result = lifecycle::developer_scope(&m, root, &mut |run, identity, profile| {
        run.inspect_owned_idle(identity, profile)?;
        run.safe_event(
            json!({"event":"inference_intent","scenario":"active_http_disconnect","request":1}),
        )?;
        let owned_listener = listener.take().ok_or(Error::State)?;
        let identifier = identity["identifier"].as_str().ok_or(Error::State)?;
        let fingerprint =
            crate::profile::fingerprint(profile.native()).map_err(|_| Error::State)?;
        let measured = runtime
            .block_on(async {
                tokio::time::timeout(
                    run.remaining(),
                    exercise(
                        owned_listener,
                        "127.0.0.1:1234".parse().expect("constant"),
                        identifier,
                        fingerprint,
                    ),
                )
                .await
            })
            .map_err(|_| Error::Expired)??;
        run.safe_event(measured.clone())?;
        match run.cancellation_snapshot(identity, profile) {
            Ok(snapshot) => run.safe_event(snapshot)?,
            Err(_) => run.safe_event(json!({"event":"post_cancel_snapshot","observation":"unavailable","release_authority":false}))?,
        }
        summary = Some(measured);
        Err(Error::State) // Intentional: shared lifecycle must never unload after this experiment.
    });
    match (result, summary) {
        (Err(_), Some(summary)) => Ok(summary),
        _ => Err(Error::State),
    }
}

#[cfg(test)]
pub(crate) fn offline_fixture(finite: bool) -> Value {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        use hyper::{
            Response,
            body::{Body, Frame},
            service::service_fn,
        };
        use std::{
            pin::Pin,
            task::{Context, Poll},
        };
        struct FixtureBody(bool, bool);
        impl Body for FixtureBody {
            type Data = Bytes;
            type Error = std::convert::Infallible;
            fn poll_frame(
                mut self: Pin<&mut Self>,
                _: &mut Context<'_>,
            ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
                if self.0 {
                    self.0 = false;
                    Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(
                        b"PRIVATE_RESPONSE_SENTINEL",
                    )))))
                } else if self.1 {
                    Poll::Ready(None)
                } else {
                    Poll::Pending
                }
            }
            fn is_end_stream(&self) -> bool {
                !self.0 && self.1
            }
            fn size_hint(&self) -> hyper::body::SizeHint {
                let mut h = hyper::body::SizeHint::new();
                if self.1 {
                    h.set_exact(25);
                }
                h
            }
        }
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = upstream.local_addr().unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = count.clone();
        let backend = tokio::spawn(async move {
            let (socket, _) = upstream.accept().await.unwrap();
            let service = service_fn(move |_: hyper::Request<hyper::body::Incoming>| {
                observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async move {
                    Ok::<_, std::convert::Infallible>(Response::new(FixtureBody(true, finite)))
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(socket), service)
                .await;
            assert!(
                tokio::time::timeout(Duration::from_millis(50), upstream.accept())
                    .await
                    .is_err()
            );
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let summary = exercise(listener, endpoint, "owned-fixture", "fixture-full40".into())
            .await
            .unwrap();
        backend.await.unwrap();
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(!summary.to_string().contains("PRIVATE_RESPONSE_SENTINEL"));
        summary
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_first_data_disconnect_and_eof_race_are_distinct() {
        let active = offline_fixture(false);
        assert_eq!(active["p04_fail_closed"], true);
        assert_eq!(active["gate_uncertain"], true);
        let ended = offline_fixture(true);
        assert_eq!(ended["trigger_observed"], false);
        assert_eq!(ended["p04_fail_closed"], false);
        assert_eq!(ended["r03_cancellation"], "PARTIAL");
    }
    #[test]
    fn exact_cancellation_manifest_rejects_old_scope_and_missing_consent() {
        let observation = observer::configuration(
            std::env::current_exe().unwrap().to_str().unwrap(),
            std::env::current_exe().unwrap().to_str().unwrap(),
            &"a".repeat(64),
            "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66",
        )
        .unwrap();
        let m = plan(
            "12345678-1234-4234-8234-123456789abc",
            "fixture/model",
            2000,
            &observation,
        )
        .unwrap();
        let token = "fixture-reviewed-token";
        let consent = json!({"schema":"modelrelay-r03-cancellation-consent-v1","reviewed_manifest":m,"approval_token":token,"operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_left_resident_no_automatic_cleanup":true,"http_cancellation_correlation_unsupported":true});
        let bytes = serde_json::to_vec(&m).unwrap();
        assert!(authorize(&bytes, &serde_json::to_vec(&consent).unwrap(), token, 1000).is_ok());
        for field in [
            "schema",
            "scope",
            "trigger",
            "recovery",
            "limits",
            "requests",
            "profile",
            "quiescence",
        ] {
            let mut changed = m.clone();
            changed[field] = Value::Null;
            assert!(
                authorize(
                    &serde_json::to_vec(&changed).unwrap(),
                    &serde_json::to_vec(&consent).unwrap(),
                    token,
                    1000
                )
                .is_err()
            );
        }
        assert!(authorize(&bytes, b"{}", token, 1000).is_err());
        assert!(authorize(&bytes, &serde_json::to_vec(&consent).unwrap(), token, 1500).is_err());
    }
}
