#[cfg(not(feature = "experimental-harness"))]
fn main() {
    eprintln!("mock_overhead requires --features experimental-harness");
    std::process::exit(2);
}

#[cfg(feature = "experimental-harness")]
fn main() {
    if bench::run().is_err() {
        eprintln!("mock measurement failed or timed out");
        std::process::exit(1);
    }
}

#[cfg(feature = "experimental-harness")]
mod bench {
    use bytes::Bytes;
    use http_body_util::{BodyExt, Full, Limited};
    use hyper::{Request, Response, StatusCode, body::Incoming, service::service_fn};
    use hyper_util::rt::TokioIo;
    use modelrelay_http_transport_spike::{
        Binding, Error, ExperimentalIdleAdapter, Sessions, Transport,
    };
    use std::{
        net::SocketAddr,
        time::{Duration, Instant},
    };
    use tokio::{
        net::{TcpListener, TcpStream},
        time::timeout,
    };

    const WARM: usize = 50;
    const PAIRS: usize = 500;
    const PATH: &str = "/v1/chat/completions";
    const DIRECT: &[u8] = br#"{"model":"mock"}"#;
    const ROUTED: &[u8] = br#"{"model":"role"}"#;
    const ENTITY: &[u8] = &[b'x'; 4096];

    struct SyntheticIdle(Binding);
    impl ExperimentalIdleAdapter for SyntheticIdle {
        fn inspect_same_owned_idle(&mut self) -> Result<Binding, Error> {
            Ok(self.0.clone())
        }
    }

    async fn respond(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Error> {
        if request.method() != hyper::Method::POST
            || request.uri() != PATH
            || Limited::new(request.into_body(), DIRECT.len())
                .collect()
                .await?
                .to_bytes()
                != DIRECT
        {
            return Err("unexpected mock request".into());
        }
        Ok(Response::new(Full::new(Bytes::from_static(ENTITY))))
    }

    async fn trial(addr: SocketAddr, body: &'static [u8]) -> Result<i128, Error> {
        let request = Request::post(PATH)
            .header("host", addr.to_string())
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from_static(body)))?;
        let start = Instant::now();
        let stream = TcpStream::connect(addr).await?;
        let (mut client, connection) =
            hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
        let driver = tokio::spawn(connection);
        let response = client.send_request(request).await?;
        let status = response.status();
        let bytes = Limited::new(response.into_body(), ENTITY.len())
            .collect()
            .await?
            .to_bytes();
        let ns = start.elapsed().as_nanos() as i128;
        drop(client);
        driver.await??;
        if status != StatusCode::OK || bytes != ENTITY {
            return Err("mock parity failure".into());
        }
        Ok(ns)
    }

    fn report(label: &str, mut samples: Vec<i128>) {
        samples.sort_unstable();
        let us = |pct: usize| samples[(pct * samples.len()).div_ceil(100) - 1] as f64 / 1000.;
        println!("{label} p50_us={:.3} p95_us={:.3}", us(50), us(95));
    }

    async fn measure() -> Result<(), Error> {
        let upstream = TcpListener::bind("127.0.0.1:0").await?;
        let direct = upstream.local_addr()?;
        let idle = SyntheticIdle(Binding {
            profile_fingerprint: "synthetic".into(),
            backend_generation: 1,
        });
        let sessions = Sessions::new(
            TcpListener::bind("127.0.0.1:0").await?,
            Transport::new(direct, [("role".into(), "mock".into())].into(), 1)?
                .bounded_experiment(),
            1,
            [("role".into(), idle.0.clone())].into(),
        )?;
        let proxy = sessions.local_addr()?;
        let mock = tokio::spawn(async move {
            for _ in 0..2 * (WARM + PAIRS) {
                let (socket, _) = upstream.accept().await?;
                hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(socket), service_fn(respond))
                    .await?;
            }
            Ok::<_, Error>(())
        });
        let relay = tokio::spawn(async move {
            let mut idle = idle;
            for _ in 0..WARM + PAIRS {
                sessions
                    .accept_and_serve()
                    .await?
                    .experimental_operator_verify(&mut idle)?;
            }
            Ok::<_, Error>(())
        });
        let mut baseline = Vec::with_capacity(PAIRS);
        let mut routed = Vec::with_capacity(PAIRS);
        let mut delta = Vec::with_capacity(PAIRS);
        for i in 0..WARM + PAIRS {
            let (a, b) = if i % 2 == 0 {
                (trial(direct, DIRECT).await?, trial(proxy, ROUTED).await?)
            } else {
                let b = trial(proxy, ROUTED).await?;
                (trial(direct, DIRECT).await?, b)
            };
            if i >= WARM {
                baseline.push(a);
                routed.push(b);
                delta.push(b - a);
            }
        }
        mock.await??;
        relay.await??;
        println!("warm_pairs={WARM} measured_pairs={PAIRS}");
        report("direct", baseline);
        report("sessions", routed);
        report("paired_delta", delta);
        Ok(())
    }

    pub fn run() -> Result<(), Error> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async { timeout(Duration::from_secs(30), measure()).await? })
    }
}
