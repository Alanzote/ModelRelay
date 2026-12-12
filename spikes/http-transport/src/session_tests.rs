use super::*;
use hyper::service::service_fn;
use std::{convert::Infallible, future::Future};
use tokio::io::AsyncWriteExt;

fn run(future: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future);
}
// Synthetic fixture authority only. No native/backend idle evidence producer exists.
struct SyntheticIdle {
    id: usize,
    route: String,
    binding: Binding,
}
fn proof(token: &Completion) -> SyntheticIdle {
    SyntheticIdle {
        id: token.exchange_id,
        route: token.route.clone(),
        binding: token.binding.clone(),
    }
}
fn verify(transport: &Transport, token: &Completion, idle: &SyntheticIdle) -> Result<(), Error> {
    if !Arc::ptr_eq(&transport.blocked, &token.transport.blocked)
        || token.expired()
        || transport.state() != GateState::AwaitingVerification
        || transport.prepared() != token.exchange_id
        || idle.id != token.exchange_id
        || idle.route != token.route
        || idle.binding != token.binding
    {
        return Err(fault());
    }
    let permit = transport
        .retained
        .lock()
        .unwrap()
        .take()
        .ok_or_else(fault)?;
    transport.blocked.store(0, Ordering::SeqCst);
    drop(permit);
    Ok(())
}
struct Fixture {
    sessions: Arc<Sessions>,
    upstream: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.upstream.abort();
    }
}
#[derive(Clone, Copy)]
enum Mode {
    Full,
    Stall,
    Fail,
    NoHeaders,
}
struct FaultBody {
    first: bool,
    fail: bool,
}
impl Body for FaultBody {
    type Data = Bytes;
    type Error = Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Error>>> {
        if self.first {
            self.first = false;
            return Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(b"initial")))));
        }
        if self.fail {
            Poll::Ready(Some(Err(fault())))
        } else {
            Poll::Pending
        }
    }
}
async fn fixture(cap: usize) -> Fixture {
    fixture_mode(cap, Mode::Full).await
}
async fn fixture_mode(cap: usize, mode: Mode) -> Fixture {
    fixture_options(cap, mode, None).await
}
async fn fixture_options(cap: usize, mode: Mode, bytes: Option<usize>) -> Fixture {
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut transport = Transport::new(
        upstream.local_addr().unwrap(),
        BTreeMap::from([("route".into(), "instance".into())]),
        4,
    )
    .unwrap();
    if let Some(bytes) = bytes {
        transport.limits.response_bytes = bytes;
        transport.witness = Some(Arc::new(Mutex::new(Vec::new())));
    }
    let task = tokio::spawn(async move {
        loop {
            let (socket, _) = upstream.accept().await.unwrap();
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(
                        TokioIo::new(socket),
                        service_fn(move |_: Request<Incoming>| async move {
                            if matches!(mode, Mode::NoHeaders) {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                            }
                            let body: Output = if matches!(mode, Mode::Stall | Mode::Fail) {
                                FaultBody {
                                    first: true,
                                    fail: matches!(mode, Mode::Fail),
                                }
                                .boxed_unsync()
                            } else {
                                Full::new(Bytes::from_static(b"opaque response"))
                                    .map_err(|e: Infallible| match e {})
                                    .boxed_unsync()
                            };
                            Ok::<_, Infallible>(Response::new(body))
                        }),
                    )
                    .await;
            });
        }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sessions = Sessions::new(
        listener,
        transport,
        cap,
        BTreeMap::from([(
            "route".into(),
            Binding {
                profile_fingerprint: "synthetic-profile".into(),
                backend_generation: 9,
            },
        )]),
    )
    .unwrap();
    Fixture {
        sessions: Arc::new(sessions),
        upstream: task,
    }
}
fn serve(sessions: &Arc<Sessions>) -> tokio::task::JoinHandle<Result<Completion, Error>> {
    let sessions = sessions.clone();
    tokio::spawn(async move { sessions.accept_and_serve().await })
}
async fn request(sessions: &Sessions) -> TcpStream {
    let mut socket = TcpStream::connect(sessions.local_addr().unwrap())
        .await
        .unwrap();
    let body = r#"{"model":"route","messages":[]}"#;
    socket.write_all(format!("POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes()).await.unwrap();
    socket
}
async fn receive(mut socket: TcpStream) {
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    timeout(WAIT, socket.read_to_end(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert!(bytes.ends_with(b"opaque response"));
}
async fn queued(transport: &Transport, count: usize) {
    timeout(WAIT, async {
        while transport.queued() != count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
#[test]
fn connection_completion_and_synthetic_idle_release_fifo() {
    run(async {
        let f = fixture(4).await;
        let t = &f.sessions.transport;
        let first = serve(&f.sessions);
        receive(request(&f.sessions).await).await;
        let token = first.await.unwrap().unwrap();
        assert_eq!(token.state(), GateState::AwaitingVerification);
        let second = serve(&f.sessions);
        let second_socket = request(&f.sessions).await;
        queued(t, 1).await;
        let third = serve(&f.sessions);
        let third_socket = request(&f.sessions).await;
        queued(t, 2).await;
        assert_eq!(t.prepared(), 1);
        let mut wrong = proof(&token);
        wrong.binding.backend_generation += 1;
        assert!(verify(t, &token, &wrong).is_err());
        wrong = proof(&token);
        wrong.binding.profile_fingerprint.push('x');
        assert!(verify(t, &token, &wrong).is_err());
        wrong = proof(&token);
        wrong.route.push('x');
        assert!(verify(t, &token, &wrong).is_err());
        wrong = proof(&token);
        wrong.id += 1;
        assert!(verify(t, &token, &wrong).is_err());
        let other = fixture(1).await;
        assert!(verify(&other.sessions.transport, &token, &proof(&token)).is_err());
        verify(t, &token, &proof(&token)).unwrap();
        assert!(verify(t, &token, &proof(&token)).is_err());
        receive(second_socket).await;
        let second_token = second.await.unwrap().unwrap();
        assert_eq!(second_token.exchange_id(), 2);
        assert_eq!(t.prepared(), 2);
        assert_eq!(t.queued(), 1);
        assert!(verify(t, &token, &proof(&token)).is_err());
        verify(t, &second_token, &proof(&second_token)).unwrap();
        receive(third_socket).await;
        let mut third_token = third.await.unwrap().unwrap();
        assert_eq!(third_token.exchange_id(), 3);
        third_token.expires = Instant::now();
        assert!(verify(t, &third_token, &proof(&third_token)).is_err());
        assert_eq!(t.state(), GateState::AwaitingVerification);
    });
}
#[test]
fn queued_network_close_cancels_without_prepare() {
    run(async {
        let f = fixture(3).await;
        let first = serve(&f.sessions);
        receive(request(&f.sessions).await).await;
        let token = first.await.unwrap().unwrap();
        let waiting = serve(&f.sessions);
        let socket = request(&f.sessions).await;
        queued(&f.sessions.transport, 1).await;
        drop(socket); // Actual peer full close, no server task abortion.
        assert!(timeout(WAIT, waiting).await.unwrap().unwrap().is_err());
        queued(&f.sessions.transport, 0).await;
        assert_eq!(f.sessions.transport.prepared(), 1);
        assert_eq!(
            f.sessions.transport.state(),
            GateState::AwaitingVerification
        );
        verify(&f.sessions.transport, &token, &proof(&token)).unwrap();
    });
}
#[test]
fn ingress_cap_closes_flood_before_prepare() {
    run(async {
        let f = fixture(1).await;
        let occupied = serve(&f.sessions);
        let stalled = TcpStream::connect(f.sessions.local_addr().unwrap())
            .await
            .unwrap();
        timeout(WAIT, async {
            while f.sessions.ingress.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        for _ in 0..16 {
            let rejected = serve(&f.sessions);
            let mut socket = TcpStream::connect(f.sessions.local_addr().unwrap())
                .await
                .unwrap();
            let _ = socket
                .write_all(
                    b"POST /v1/chat/completions HTTP/1.1\r\nContent-Length: 999999999\r\n\r\n",
                )
                .await;
            assert!(timeout(WAIT, rejected).await.unwrap().unwrap().is_err());
        }
        assert_eq!(f.sessions.transport.prepared(), 0);
        drop(stalled);
        assert!(timeout(WAIT, occupied).await.unwrap().unwrap().is_err());
    });
}

#[test]
fn owned_session_disconnect_and_upstream_faults_are_terminal() {
    run(async {
        use tokio::io::AsyncReadExt;
        for mode in [Mode::Stall, Mode::Fail, Mode::NoHeaders] {
            let f = fixture_mode(3, mode).await;
            let active = serve(&f.sessions);
            let mut socket = request(&f.sessions).await;
            if matches!(mode, Mode::Stall) {
                let mut bytes = [0; 128];
                assert!(
                    timeout(WAIT, socket.read(&mut bytes))
                        .await
                        .unwrap()
                        .unwrap()
                        > 0
                );
                drop(socket);
            } else {
                let mut bytes = Vec::new();
                let _ = timeout(Duration::from_secs(4), socket.read_to_end(&mut bytes))
                    .await
                    .unwrap();
            }
            assert!(
                timeout(Duration::from_secs(4), active)
                    .await
                    .unwrap()
                    .unwrap()
                    .is_err()
            );
            assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
            let rejected = serve(&f.sessions);
            let mut socket = request(&f.sessions).await;
            let mut bytes = Vec::new();
            let _ = timeout(WAIT, socket.read_to_end(&mut bytes)).await.unwrap();
            assert!(rejected.await.unwrap().is_err());
            assert_eq!(f.sessions.transport.prepared(), 1);
        }
    });
}
#[test]
fn response_lifetime_timeout_blocks_queued_prepare() {
    run(async {
        use tokio::io::AsyncReadExt;
        let f = fixture_mode(3, Mode::Stall).await;
        let active = serve(&f.sessions);
        let mut socket = request(&f.sessions).await;
        let mut bytes = [0; 128];
        assert!(
            timeout(WAIT, socket.read(&mut bytes))
                .await
                .unwrap()
                .unwrap()
                > 0
        );
        let waiting = serve(&f.sessions);
        let waiting_socket = request(&f.sessions).await;
        queued(&f.sessions.transport, 1).await;
        // Queue has its own two-second deadline; it cannot prepare while active.
        assert!(
            timeout(Duration::from_secs(3), waiting)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
        drop(waiting_socket);
        let mut rest = Vec::new();
        let _ = timeout(Duration::from_secs(6), socket.read_to_end(&mut rest))
            .await
            .unwrap();
        assert!(active.await.unwrap().is_err());
        assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        assert_eq!(f.sessions.transport.prepared(), 1);
    });
}

#[test]
fn session_task_loss_cancels_owned_exchange() {
    run(async {
        use tokio::io::AsyncReadExt;
        let f = fixture_mode(2, Mode::Stall).await;
        let active = serve(&f.sessions);
        let mut socket = request(&f.sessions).await;
        let mut bytes = [0; 128];
        assert!(
            timeout(WAIT, socket.read(&mut bytes))
                .await
                .unwrap()
                .unwrap()
                > 0
        );
        active.abort();
        assert!(active.await.err().unwrap().is_cancelled());
        assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        assert_eq!(f.sessions.transport.prepared(), 1);
    });
}
#[test]
fn ingress_header_body_limits_and_absolute_header_deadline() {
    run(async {
        use tokio::io::AsyncReadExt;
        let f = fixture(2).await;
        for body in [false, true] {
            let task = serve(&f.sessions);
            let mut socket = TcpStream::connect(f.sessions.local_addr().unwrap())
                .await
                .unwrap();
            let wire = if body {
                let bytes = "x".repeat(BODY_LIMIT + 1);
                format!(
                    "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                    bytes.len(),
                    bytes
                )
            } else {
                format!(
                    "POST /v1/chat/completions HTTP/1.1\r\nHost: localhost\r\nX-Large: {}\r\n\r\n",
                    "x".repeat(HEADER_BUFFER * 2)
                )
            };
            let _ = socket.write_all(wire.as_bytes()).await;
            let mut response = Vec::new();
            let _ = timeout(Duration::from_secs(3), socket.read_to_end(&mut response))
                .await
                .unwrap();
            assert!(task.await.unwrap().is_err());
        }
        assert_eq!(f.sessions.transport.prepared(), 0);
        let task = serve(&f.sessions);
        let _stalled = TcpStream::connect(f.sessions.local_addr().unwrap())
            .await
            .unwrap();
        assert!(
            timeout(Duration::from_secs(13), task)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
        assert_eq!(f.sessions.transport.prepared(), 0);
    });
}

#[cfg(feature = "experimental-harness")]
#[test]
fn experimental_policy_consumes_completion_and_never_resets_uncertain() {
    struct Adapter(Binding);
    impl ExperimentalIdleAdapter for Adapter {
        fn inspect_same_owned_idle(&mut self) -> Result<Binding, Error> {
            Ok(self.0.clone())
        }
    }
    run(async {
        let f = fixture_options(1, Mode::Full, Some(1024)).await;
        for i in 0..2 {
            let server = serve(&f.sessions);
            receive(request(&f.sessions).await).await;
            let completion = server.await.unwrap().unwrap();
            assert_eq!(
                completion.transient_upstream_bytes().unwrap(),
                b"opaque response"
            );
            assert!(completion.transient_upstream_bytes().unwrap().is_empty());
            let mut binding = completion.binding().clone();
            if i == 1 {
                binding.backend_generation += 1;
            }
            let result = completion.experimental_operator_verify(&mut Adapter(binding));
            assert_eq!(result.is_ok(), i == 0);
        }
        assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        let server = serve(&f.sessions);
        let socket = request(&f.sessions).await;
        drop(socket);
        assert!(server.await.unwrap().is_err());
        assert_eq!(f.sessions.transport.prepared(), 2);
    });
}
#[test]
fn bounded_response_bytes_block_before_oversized_frame_release() {
    run(async {
        use tokio::io::AsyncReadExt;
        let f = fixture_options(1, Mode::Full, Some(4)).await;
        let server = serve(&f.sessions);
        let mut socket = request(&f.sessions).await;
        let mut bytes = Vec::new();
        let _ = socket.read_to_end(&mut bytes).await;
        assert!(server.await.unwrap().is_err());
        assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        assert_eq!(f.sessions.transport.prepared(), 1);
        assert!(
            !bytes
                .windows(b"opaque response".len())
                .any(|b| b == b"opaque response")
        );
        assert!(
            f.sessions
                .transport
                .witness
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .is_empty()
        );
    });
}

#[cfg(feature = "experimental-harness")]
#[test]
fn expired_or_rejected_backend_adapter_is_terminal() {
    struct Reject(Option<Binding>);
    impl ExperimentalIdleAdapter for Reject {
        fn inspect_same_owned_idle(&mut self) -> Result<Binding, Error> {
            self.0.clone().ok_or_else(fault)
        }
    }
    run(async {
        for expired in [false, true] {
            let f = fixture_options(1, Mode::Full, Some(1024)).await;
            let server = serve(&f.sessions);
            receive(request(&f.sessions).await).await;
            let mut completion = server.await.unwrap().unwrap();
            if expired {
                completion.expires = Instant::now();
            }
            let binding = if expired {
                Some(completion.binding().clone())
            } else {
                None
            };
            assert!(
                completion
                    .experimental_operator_verify(&mut Reject(binding))
                    .is_err()
            );
            assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        }
    });
}
#[cfg(feature = "experimental-harness")]
#[test]
fn unexpected_experimental_request_never_prepares() {
    run(async {
        let f = fixture_options(1, Mode::Full, Some(1024)).await;
        f.sessions
            .expect_fixed_request(serde_json::json!({"model":"route","messages":["fixed"]}))
            .unwrap();
        let server = serve(&f.sessions);
        let mut socket = request(&f.sessions).await;
        use tokio::io::AsyncReadExt;
        let mut bytes = Vec::new();
        let _ = socket.read_to_end(&mut bytes).await;
        assert!(server.await.unwrap().is_err());
        assert_eq!(f.sessions.transport.prepared(), 0);
    });
}

#[test]
fn active_data_then_queued_close_and_active_drop_hold_single_lease() {
    run(async {
        let f = fixture_mode(3, Mode::Stall).await;
        let active = serve(&f.sessions);
        let socket = TcpStream::connect(f.sessions.local_addr().unwrap())
            .await
            .unwrap();
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
            .await
            .unwrap();
        let driver = Driver(tokio::spawn(async move {
            let _ = connection.await;
        }));
        let response = sender
            .send_request(
                Request::post("/v1/chat/completions")
                    .header("host", "localhost")
                    .body(Full::new(Bytes::from_static(
                        br#"{"model":"route","messages":[]}"#,
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        let mut body = response.into_body();
        let first = timeout(WAIT, body.frame()).await.unwrap().unwrap().unwrap();
        assert_eq!(first.data_ref().unwrap().as_ref(), b"initial");
        assert!(!body.is_end_stream());
        let waiting = serve(&f.sessions);
        let queued_socket = request(&f.sessions).await;
        queued(&f.sessions.transport, 1).await;
        assert_eq!(f.sessions.transport.prepared(), 1);
        drop(queued_socket);
        assert!(timeout(WAIT, waiting).await.unwrap().unwrap().is_err());
        queued(&f.sessions.transport, 0).await;
        assert_eq!(f.sessions.transport.state(), GateState::Active);
        drop(body);
        drop(sender);
        drop(driver);
        assert!(timeout(WAIT, active).await.unwrap().unwrap().is_err());
        assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        let token = Completion {
            exchange_id: 1,
            route: "route".into(),
            binding: f.sessions.bindings["route"].clone(),
            transport: f.sessions.transport.clone(),
            expires: Instant::now() + WAIT,
        };
        // Even hypothetical matching idle cannot authorize release after an uncertain cut.
        assert!(verify(&f.sessions.transport, &token, &proof(&token)).is_err());
        assert_eq!(f.sessions.transport.gate.available_permits(), 0);
        assert_eq!(f.sessions.transport.prepared(), 1);
        assert_eq!(f.sessions.transport.queued(), 0);
    });
}

#[cfg(feature = "experimental-harness")]
#[test]
fn finite_batch_budget_rejects_mismatch_and_exhaustion_before_prepare() {
    run(async {
        for wrong in [false, true] {
            let f = fixture_options(1, Mode::Full, Some(1024)).await;
            f.sessions.expect_fixed_budget(serde_json::json!({"model":"route","messages":if wrong {serde_json::json!(["wrong"])}else{serde_json::json!([])}}),1).unwrap();
            let server = serve(&f.sessions);
            let mut socket = request(&f.sessions).await;
            let mut received = Vec::new();
            tokio::io::AsyncReadExt::read_to_end(&mut socket, &mut received)
                .await
                .unwrap();
            let result = server.await.unwrap();
            if wrong {
                assert!(result.is_err());
                assert_eq!(f.sessions.transport.prepared(), 0);
            } else {
                let completion = result.unwrap();
                verify(&f.sessions.transport, &completion, &proof(&completion)).unwrap();
                let server = serve(&f.sessions);
                let mut socket = request(&f.sessions).await;
                let mut received = Vec::new();
                tokio::io::AsyncReadExt::read_to_end(&mut socket, &mut received)
                    .await
                    .unwrap();
                assert!(server.await.unwrap().is_err());
                assert_eq!(f.sessions.transport.prepared(), 1);
            }
        }
    });
}
#[test]
fn shared_listener_remains_exclusively_bound_between_phases() {
    run(async {
        let f = fixture(1).await;
        let listener = f.sessions.listener.clone();
        let address = listener.local_addr().unwrap();
        drop(f);
        assert!(TcpListener::bind(address).await.is_err());
        drop(listener);
        assert!(TcpListener::bind(address).await.is_ok());
    });
}

#[cfg(feature = "experimental-harness")]
mod events {
    use super::*;

    type Records = Arc<Mutex<Vec<(&'static str, usize, u64)>>>;

    async fn observed(mode: Mode, reject: &'static str) -> (Fixture, Records) {
        let mut f = fixture_mode(4, mode).await;
        let records = Records::default();
        let log = records.clone();
        let sessions = Arc::get_mut(&mut f.sessions).unwrap();
        sessions.transport = sessions
            .transport
            .clone()
            .bounded_experiment()
            .with_event_sink(Arc::new(move |name, id, us| {
                log.lock().unwrap().push((name, id, us));
                name != reject
            }));
        (f, records)
    }

    #[test]
    fn admission_ids_survive_queued_cancellation() {
        run(async {
            let (f, records) = observed(Mode::Full, "").await;
            let s = &f.sessions;
            let first = serve(s);
            receive(request(s).await).await;
            let token = first.await.unwrap().unwrap();
            let canceled = serve(s);
            let socket = request(s).await;
            queued(&s.transport, 1).await;
            let next = serve(s);
            let next_socket = request(s).await;
            queued(&s.transport, 2).await;
            drop(socket);
            assert!(timeout(WAIT, canceled).await.unwrap().unwrap().is_err());
            tokio::time::sleep(Duration::from_millis(5)).await;
            verify(&s.transport, &token, &proof(&token)).unwrap();
            receive(next_socket).await;
            assert_eq!(next.await.unwrap().unwrap().exchange_id(), 2);
            let log = records.lock().unwrap();
            assert_eq!(
                log.iter()
                    .map(|&(name, id, _)| (name, id))
                    .collect::<Vec<_>>(),
                [
                    ("request_admitted", 1),
                    ("queue_acquired", 1),
                    ("upstream_attempt", 1),
                    ("response_complete", 1),
                    ("request_admitted", 2),
                    ("request_admitted", 3),
                    ("queue_abandoned", 2),
                    ("queue_acquired", 3),
                    ("upstream_attempt", 3),
                    ("response_complete", 3)
                ]
            );
            assert!(log[7].2 >= 5000);
            assert!(log.iter().all(|&(name, _, us)| !matches!(
                name,
                "request_admitted" | "upstream_attempt"
            ) || us == 0));
        });
    }

    #[test]
    fn queued_sink_failure_blocks_and_active_drop_records_one_interruption() {
        run(async {
            use tokio::io::AsyncReadExt;
            let (f, records) = observed(Mode::Stall, "queue_abandoned").await;
            let s = &f.sessions;
            let active = serve(s);
            let mut socket = request(s).await;
            timeout(WAIT, socket.read_exact(&mut [0; 1]))
                .await
                .unwrap()
                .unwrap();
            let cancel = serve(s);
            let waiting = request(s).await;
            queued(&s.transport, 1).await;
            drop(waiting);
            assert!(timeout(WAIT, cancel).await.unwrap().unwrap().is_err());
            assert_eq!(s.transport.state(), GateState::Uncertain);
            drop(socket);
            assert!(timeout(WAIT, active).await.unwrap().unwrap().is_err());
            let rejected = serve(s);
            let _socket = request(s).await;
            assert!(timeout(WAIT, rejected).await.unwrap().unwrap().is_err());
            let log = records.lock().unwrap();
            assert_eq!(log.len(), 6);
            assert_eq!(log[5].0, "response_interrupted");
            assert_eq!(log[5].1, 1);
            assert!(log[5].2 > 0);
            assert_eq!(s.transport.prepared(), 1);
        });
    }

    #[test]
    fn rejected_attempt_never_sends_http_bytes() {
        run(async {
            use tokio::io::AsyncReadExt;
            let (mut f, _) = observed(Mode::Full, "upstream_attempt").await;
            let mock = TcpListener::bind("127.0.0.1:0").await.unwrap();
            Arc::get_mut(&mut f.sessions).unwrap().transport.endpoint = mock.local_addr().unwrap();
            let served = serve(&f.sessions);
            let _socket = request(&f.sessions).await;
            let (mut upstream, _) = timeout(WAIT, mock.accept()).await.unwrap().unwrap();
            assert!(timeout(WAIT, served).await.unwrap().unwrap().is_err());
            assert_eq!(
                timeout(WAIT, upstream.read(&mut [0; 1]))
                    .await
                    .unwrap()
                    .unwrap(),
                0
            );
            assert_eq!(f.sessions.transport.state(), GateState::Uncertain);
        });
    }
}
