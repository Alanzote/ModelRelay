use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response,
    body::{Frame, Incoming},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use modelrelay_http_transport_spike::{Error, Output, Transport};
use std::{
    collections::BTreeMap,
    convert::Infallible,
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
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
fn run(f: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f);
}
fn full(bytes: impl Into<Bytes>) -> Output {
    Full::new(bytes.into())
        .map_err(|e: Infallible| match e {})
        .boxed_unsync()
}
struct Frames(mpsc::Receiver<Result<Frame<Bytes>, std::io::Error>>);
impl hyper::body::Body for Frames {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.0.poll_recv(cx)
    }
}
struct Peer {
    address: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn server<F, Fut>(handler: F) -> Peer
where
    F: Fn(Request<Incoming>) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = Response<Output>> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let handler = handler.clone();
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .max_buf_size(16384)
                    .max_headers(64)
                    .serve_connection(
                        TokioIo::new(socket),
                        service_fn(move |request| {
                            let future = handler(request);
                            async { Ok::<_, Infallible>(future.await) }
                        }),
                    )
                    .await;
            });
        }
    });
    Peer { address, task }
}
async fn proxy(transport: Transport) -> Peer {
    server(move |request| {
        let t = transport.clone();
        async move {
            t.forward(request).await.unwrap_or_else(|_| {
                Response::builder()
                    .status(400)
                    .body(full("rejected"))
                    .unwrap()
            })
        }
    })
    .await
}
async fn send(
    address: SocketAddr,
    body: &str,
) -> (Response<Incoming>, tokio::task::JoinHandle<()>) {
    let socket = TcpStream::connect(address).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
        .await
        .unwrap();
    let driver = tokio::spawn(async {
        let _ = connection.await;
    });
    let response = sender
        .send_request(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("host", address.to_string())
                .header("content-type", "application/json")
                .header("authorization", "synthetic-secret")
                .header("connection", "x-private")
                .header("x-private", "private")
                .body(Full::new(Bytes::copy_from_slice(body.as_bytes())))
                .unwrap(),
        )
        .await
        .unwrap();
    (response, driver)
}
fn transport(address: SocketAddr, queue: usize) -> Transport {
    Transport::new(
        address,
        BTreeMap::from([("route".into(), "synthetic-instance".into())]),
        queue,
    )
    .unwrap()
}
const REQUEST: &str = r#"{"model":"route","max_tokens":3,"max_completion_tokens":2,"messages":[],"unknown":{"deep":[1,true],"precision":1234567890123456789012345678901234567890},"tools":[{"id":"call_001"}],"reasoning_effort":"high"}"#;
#[test]
fn network_sse_entity_bytes_and_headers() {
    run(async {
        let fixture = "data: {\"delta\":{\"reasoning\":\"caf\u{e9}\",\"tool_calls\":[{\"id\":\"call_001\",\"arguments\":\"{}\"}]}}\r\n\r\ndata: {\"usage\":{\"total_tokens\":9}}\n\ndata: [DONE]\n\n".as_bytes().to_vec();
        let expected = fixture.clone();
        let (capture_tx, mut capture) = mpsc::channel(1);
        let upstream = server(move |request| {
            let fixture = fixture.clone();
            let capture_tx = capture_tx.clone();
            async move {
                let (parts, body) = request.into_parts();
                let body = body.collect().await.unwrap().to_bytes();
                capture_tx.send((parts.headers, body)).await.unwrap();
                let (tx, rx) = mpsc::channel(1);
                tokio::spawn(async move {
                    for byte in fixture {
                        if tx
                            .send(Ok(Frame::data(Bytes::from(vec![byte]))))
                            .await
                            .is_err()
                        {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                });
                Response::builder()
                    .status(200)
                    .header("content-type", "text/event-stream")
                    .header("connection", "x-hop")
                    .header("x-hop", "remove")
                    .header("x-end", "retain")
                    .body(
                        Frames(rx)
                            .boxed_unsync()
                            .map_err(|e| -> Error { e.into() })
                            .boxed_unsync(),
                    )
                    .unwrap()
            }
        })
        .await;
        let t = transport(upstream.address, 2);
        let proxy = proxy(t.clone()).await;
        let (response, driver) = send(proxy.address, REQUEST).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        assert_eq!(response.headers()["x-end"], "retain");
        assert!(!response.headers().contains_key("x-hop"));
        assert_eq!(
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .as_ref(),
            expected
        );
        let (headers, bytes) = capture.recv().await.unwrap();
        assert!(!headers.contains_key("authorization"));
        assert!(!headers.contains_key("x-private"));
        let mut expected: serde_json::Value = serde_json::from_str(REQUEST).unwrap();
        expected["model"] = "synthetic-instance".into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            expected
        );
        assert_eq!(t.prepared(), 1);
        assert!(t.is_blocked());
        driver.abort();
    });
}
#[test]
fn error_and_nonstream_responses_are_opaque_no_replay() {
    run(async {
        for status in [200, 400, 429, 503] {
            let hits = Arc::new(AtomicUsize::new(0));
            let h = hits.clone();
            let upstream = server(move |_| {
                h.fetch_add(1, Ordering::SeqCst);
                async move {
                    Response::builder()
                        .status(status)
                        .header("content-type", "application/problem+json")
                        .header("content-encoding", "gzip")
                        .body(full(Bytes::from_static(b"\x1f\x8bsynthetic-opaque\x00")))
                        .unwrap()
                }
            })
            .await;
            let t = transport(upstream.address, 2);
            let proxy = proxy(t).await;
            let (response, driver) = send(proxy.address, REQUEST).await;
            assert_eq!(response.status().as_u16(), status);
            assert_eq!(
                response.headers()["content-type"],
                "application/problem+json"
            );
            assert_eq!(response.headers()["content-encoding"], "gzip");
            assert_eq!(
                response
                    .into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes()
                    .as_ref(),
                b"\x1f\x8bsynthetic-opaque\x00"
            );
            assert_eq!(hits.load(Ordering::SeqCst), 1);
            driver.abort();
        }
    });
}
#[test]
fn rejection_before_upstream_and_bounded_body() {
    run(async {
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let upstream = server(move |_| {
            h.fetch_add(1, Ordering::SeqCst);
            async { Response::new(full("unexpected")) }
        })
        .await;
        let t = transport(upstream.address, 1);
        let proxy = proxy(t.clone()).await;
        for body in [
            "{\"model\":\"unknown\"}".to_owned(),
            r#"{"model":"route","model":"route"}"#.to_owned(),
            r#"{"model":"route","tools":[{"arguments":{"x":1,"x":2}}]}"#.to_owned(),
            "x".repeat(1024 * 1024 + 1),
        ] {
            let (response, driver) = send(proxy.address, &body).await;
            assert_eq!(response.status(), 400);
            driver.abort();
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(t.prepared(), 0);
        assert!(
            Transport::new(
                "192.0.2.1:80".parse().unwrap(),
                BTreeMap::from([("r".into(), "m".into())]),
                1
            )
            .is_err()
        );
    });
}
#[test]
fn downstream_disconnect_blocks_next_prepare() {
    run(async {
        let upstream = server(|_| async {
            let (tx, rx) = mpsc::channel(1);
            tokio::spawn(async move {
                loop {
                    if tx
                        .send(Ok(Frame::data(Bytes::from(vec![b'x'; 16384]))))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            });
            Response::new(Frames(rx).map_err(|e| -> Error { e.into() }).boxed_unsync())
        })
        .await;
        let t = transport(upstream.address, 2);
        let proxy = proxy(t.clone()).await;
        let (mut response, driver) = send(proxy.address, REQUEST).await;
        response.body_mut().frame().await.unwrap().unwrap();
        drop(response);
        driver.abort();
        tokio::time::timeout(Duration::from_secs(2), async {
            while !t.is_blocked() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let (response, driver) = send(proxy.address, REQUEST).await;
        assert_eq!(response.status(), 400);
        assert_eq!(t.prepared(), 1);
        driver.abort();
    });
}
#[test]
fn slow_client_bounds_production_queue_and_cancelled_waiter_never_prepares() {
    run(async {
        let produced = Arc::new(AtomicUsize::new(0));
        let count = produced.clone();
        let upstream = server(move |_| {
            let count = count.clone();
            async move {
                let (tx, rx) = mpsc::channel(1);
                tokio::spawn(async move {
                    for _ in 0..4096 {
                        if tx
                            .send(Ok(Frame::data(Bytes::from(vec![b'x'; 16384]))))
                            .await
                            .is_err()
                        {
                            break;
                        }
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                });
                Response::new(Frames(rx).map_err(|e| -> Error { e.into() }).boxed_unsync())
            }
        })
        .await;
        let t = transport(upstream.address, 1);
        let (handles_tx, mut handles) = mpsc::channel(8);
        let tc = t.clone();
        let proxy = server(move |request| {
            let t = tc.clone();
            let tx = handles_tx.clone();
            async move {
                let forward = tokio::spawn(async move { t.forward(request).await });
                tx.send(forward.abort_handle()).await.unwrap();
                match forward.await {
                    Ok(Ok(response)) => response,
                    _ => Response::builder()
                        .status(400)
                        .body(full("rejected"))
                        .unwrap(),
                }
            }
        })
        .await;
        let (response, driver) = send(proxy.address, REQUEST).await;
        let _active = handles.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            produced.load(Ordering::SeqCst) < 4096,
            "slow client must prevent full 64MiB eager production"
        );
        assert_eq!(
            t.state(),
            modelrelay_http_transport_spike::GateState::Active
        );
        let address = proxy.address;
        let queued = tokio::spawn(async move { send(address, REQUEST).await });
        let cancel = handles.recv().await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while t.queued() != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let (rejected, extra_driver) = send(proxy.address, REQUEST).await;
        let _extra = handles.recv().await.unwrap();
        assert_eq!(rejected.status(), 400);
        extra_driver.abort();
        cancel.abort();
        let (_cancelled, queued_driver) = queued.await.unwrap();
        queued_driver.abort();
        assert_eq!(t.queued(), 0);
        assert_eq!(t.prepared(), 1);
        drop(response);
        driver.abort();
    });
}
#[test]
fn midstream_failure_is_uncertain_and_never_replayed() {
    run(async {
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let upstream = server(move |_| {
            h.fetch_add(1, Ordering::SeqCst);
            async {
                let (tx, rx) = mpsc::channel(1);
                tokio::spawn(async move {
                    tx.send(Ok(Frame::data(Bytes::from_static(b"data: partial\n\n"))))
                        .await
                        .unwrap();
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    let _ = tx
                        .send(Err(std::io::Error::other("synthetic upstream failure")))
                        .await;
                });
                Response::new(Frames(rx).map_err(|e| -> Error { e.into() }).boxed_unsync())
            }
        })
        .await;
        let t = transport(upstream.address, 1);
        let proxy = proxy(t.clone()).await;
        let (response, driver) = send(proxy.address, REQUEST).await;
        assert!(response.into_body().collect().await.is_err());
        tokio::time::timeout(Duration::from_secs(1), async {
            while !t.is_blocked() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            t.state(),
            modelrelay_http_transport_spike::GateState::Uncertain
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        driver.abort();
    });
}
