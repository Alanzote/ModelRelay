//! End-to-end offline acceptance for capability-gated native HTTP cancellation
//! (`CancelMode::Abort` + `http_cancel` + `wait_idle`) across single-slot,
//! pre-headers/mid-prefill, dual-slot (`max_parallel = 2`), and fail-closed drift.
use modelrelay_core::{CancelMode, Error, Supervisor, executable_hash, proxy::Simulation};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn mock_backend_exe() -> &'static Path {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY.get_or_init(|| {
        let ws = workspace_root();
        let build = Command::new(env!("CARGO"))
            .current_dir(&ws)
            .args([
                "build",
                "--locked",
                "--offline",
                "--manifest-path",
                "tests/fixtures/mock-backend/Cargo.toml",
                "--target-dir",
                "local/mock-build",
            ])
            .status()
            .unwrap();
        assert!(build.success());
        ws.join(format!(
            "local/mock-build/debug/mock-backend{}",
            std::env::consts::EXE_SUFFIX
        ))
    })
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Sandbox {
    root: PathBuf,
    plugin_dir: PathBuf,
}

impl Sandbox {
    fn new(max_parallel: u32, capabilities: &[&str]) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let root = workspace_root().join(format!(
            "local/http-cancel-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let plugin_dir = root.join("plugins/mock");
        fs::create_dir_all(&plugin_dir).unwrap();
        let exe_name = format!("mock-backend{}", std::env::consts::EXE_SUFFIX);
        let exe = plugin_dir.join(&exe_name);
        fs::copy(mock_backend_exe(), &exe).unwrap();
        let manifest = json!({
            "schema": 1,
            "host": 1,
            "kind": "backend",
            "id": "mock",
            "version": "0.1.0",
            "executable": "mock-backend",
            "min": 1,
            "max": 1,
            "capabilities": capabilities,
        });
        fs::write(plugin_dir.join("plugin.json"), manifest.to_string()).unwrap();

        let backend_port = free_port();
        let sha = executable_hash(&exe).unwrap();
        let settings = if max_parallel > 1 {
            json!({
                "lanes": 1,
                "maxParallelPredictions": max_parallel,
                "useUnifiedKvCache": true
            })
        } else {
            json!({ "lanes": 1 })
        };
        let cfg = json!({
            "schema": 1,
            "backends": [{
                "id": "primary",
                "plugin": "mock",
                "sha256": sha,
                "endpoint": format!("127.0.0.1:{backend_port}")
            }],
            "models": [{ "id": "m", "key": "fixture" }],
            "profiles": [{
                "id": "dev",
                "model": "m",
                "backend": "primary",
                "context": 131072,
                "max_parallel": max_parallel,
                "unified_kv_cache": max_parallel > 1,
                "switch_grace_ms": 0,
                "settings": settings
            }],
            "routes": [{
                "id": "fast",
                "profile": "dev",
                "output_cap": 1024
            }],
            "roles": [{
                "id": "developer",
                "route": "fast"
            }]
        });
        fs::write(root.join("relay.json"), cfg.to_string()).unwrap();
        Self { root, plugin_dir }
    }

    fn set_fault(&self, fault: &str) {
        fs::write(self.plugin_dir.join("fault.txt"), fault).unwrap();
    }

    fn clear_fault(&self) {
        let _ = fs::remove_file(self.plugin_dir.join("fault.txt"));
    }

    fn touch(&self, name: &str) {
        fs::write(self.plugin_dir.join(name), b"").unwrap();
    }

    fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.plugin_dir.join(name));
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.plugin_dir.join("calls.txt"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn http_get_json(addr: SocketAddr, path: &str) -> Value {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    let (_, body) = raw.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(body).unwrap()
}

fn http_post_open(addr: SocketAddr, body: &Value) -> TcpStream {
    let payload = body.to_string();
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        s,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload
    )
    .unwrap();
    s.flush().unwrap();
    s
}

fn read_until_substring(s: &mut TcpStream, needle: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let n = s.read(&mut buf).unwrap();
        assert!(
            n > 0,
            "EOF before observing {:?}",
            String::from_utf8_lossy(needle)
        );
        out.extend_from_slice(&buf[..n]);
        if out.windows(needle.len()).any(|w| w == needle) {
            return out;
        }
    }
    panic!(
        "timeout waiting for {:?}; got ({} bytes): {:?}",
        String::from_utf8_lossy(needle),
        out.len(),
        String::from_utf8_lossy(&out[..out.len().min(512)])
    );
}

fn wait_status(addr: SocketAddr, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let st = http_get_json(addr, "/status");
        if pred(&st) {
            return st;
        }
        assert!(
            Instant::now() < deadline,
            "status never matched predicate: {st}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct RunningSim {
    addr: SocketAddr,
    stop: std::sync::Arc<tokio::sync::Notify>,
    handle: Option<std::thread::JoinHandle<()>>,
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Drop for RunningSim {
    fn drop(&mut self) {
        self.stop.notify_one();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn spawn_sim(sb: &Sandbox, cancel_mode: CancelMode) -> RunningSim {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let host = Supervisor::open_with_policy(
        &sb.root,
        &sb.root.join("plugins"),
        Duration::from_secs(10),
        false,
        cancel_mode,
    )
    .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = std::sync::Arc::new(tokio::sync::Notify::new());
    let stop_bg = stop.clone();
    let handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let sim = Simulation::bind(host, ([127, 0, 0, 1], 0).into())
                .await
                .unwrap();
            let addr = sim.address().unwrap();
            tx.send(addr).unwrap();
            let mut serve = std::pin::pin!(sim.serve());
            let mut cancel = std::pin::pin!(stop_bg.notified());
            std::future::poll_fn(|cx| {
                use std::{future::Future, task::Poll};
                if cancel.as_mut().poll(cx).is_ready() || serve.as_mut().poll(cx).is_ready() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
        });
    });
    let addr = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    // Wait briefly until listener is accepting on the serve loop.
    wait_status(addr, |st| st.is_object());
    RunningSim {
        addr,
        stop,
        handle: Some(handle),
        _serial: guard,
    }
}

#[test]
fn abort_mode_rejected_when_plugin_lacks_http_cancel_capability() {
    let sb = Sandbox::new(1, &["inspect", "validate", "probe", "simulation"]);
    let host = Supervisor::open_with_policy(
        &sb.root,
        &sb.root.join("plugins"),
        Duration::from_secs(10),
        false,
        CancelMode::Abort,
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let res = rt.block_on(Simulation::bind(host, ([127, 0, 0, 1], 0).into()));
    assert!(matches!(res, Err(Error::Unsupported)));
}

#[test]
fn streaming_disconnect_aborts_upstream_and_settles_via_wait_idle() {
    let sb = Sandbox::new(
        1,
        &["inspect", "validate", "probe", "simulation", "http_cancel"],
    );
    let sim = spawn_sim(&sb, CancelMode::Abort);
    let addr = sim.addr;

    sb.set_fault("abort-hold");
    let mut client = http_post_open(addr, &json!({"model": "fast", "stream": true}));
    let _ = read_until_substring(&mut client, b"data: {\"reasoning\":\"r\"}\n\n");
    // Drop client connection mid-stream -> proxy must abort upstream TCP and call wait_idle.
    drop(client);

    let settled = wait_status(addr, |st| {
        st["active"] == 0 && st["aborted_active"] == 1 && st["canceled_active"] == 1
    });
    assert_eq!(settled["blocked"], false);
    assert_eq!(settled["failed"], 0);
    let calls = sb.calls();
    assert!(calls.iter().any(|c| c == "upstream_aborted"), "{calls:?}");
    assert!(calls.iter().any(|c| c == "wait_idle"), "{calls:?}");

    // Subsequent normal request succeeds cleanly with zero reload.
    sb.clear_fault();
    let mut next = http_post_open(addr, &json!({"model": "fast", "stream": false}));
    let mut body = String::new();
    next.read_to_string(&mut body).unwrap();
    assert!(body.contains("200 OK") && body.contains("\"profile\":\"dev\""));
    let final_st = wait_status(addr, |st| st["active"] == 0 && st["completed"] == 1);
    assert_eq!(final_st["reloads"], 0);
    assert_eq!(final_st["blocked"], false);
}

#[test]
fn prefill_disconnect_before_headers_aborts_upstream_and_settles() {
    let sb = Sandbox::new(
        1,
        &["inspect", "validate", "probe", "simulation", "http_cancel"],
    );
    let sim = spawn_sim(&sb, CancelMode::Abort);
    let addr = sim.addr;

    sb.set_fault("abort-hold-prefill");
    let client = http_post_open(addr, &json!({"model": "fast", "stream": true}));
    // Wait until upstream has received the request and is stalled before headers.
    wait_status(addr, |st| st["active"] == 1 && st["attempts"] == 1);
    std::thread::sleep(Duration::from_millis(80));
    drop(client);

    let settled = wait_status(addr, |st| {
        st["active"] == 0 && st["aborted_active"] == 1 && st["canceled_active"] == 1
    });
    assert_eq!(settled["blocked"], false);
    assert_eq!(settled["failed"], 0);
    let calls = sb.calls();
    assert!(
        calls.iter().any(|c| c == "upstream_aborted_prefill"),
        "{calls:?}"
    );
    assert!(calls.iter().any(|c| c == "wait_idle"), "{calls:?}");

    sb.clear_fault();
    let mut next = http_post_open(addr, &json!({"model": "fast", "stream": false}));
    let mut body = String::new();
    next.read_to_string(&mut body).unwrap();
    assert!(body.contains("200 OK"));
    wait_status(addr, |st| st["active"] == 0 && st["completed"] == 1);
}

#[test]
fn streaming_headers_only_before_first_token_uses_prefill_dwell_policy() {
    let sb = Sandbox::new(
        1,
        &["inspect", "validate", "probe", "simulation", "http_cancel"],
    );
    let sim = spawn_sim(&sb, CancelMode::Abort);
    let addr = sim.addr;

    sb.set_fault("abort-headers-only");
    let mut client = http_post_open(addr, &json!({"model": "fast", "stream": true}));
    let _ = read_until_substring(&mut client, b"\r\n\r\n");
    let t_disc = Instant::now();
    drop(client);

    let settled = wait_status(addr, |st| {
        st["active"] == 0 && st["aborted_active"] == 1 && st["canceled_active"] == 1
    });
    // Pre-progress streaming disconnect must enforce BeforeHeaders 250ms confirmation dwell.
    assert!(
        t_disc.elapsed() >= Duration::from_millis(200),
        "expected >=200ms prefill dwell, got {:?}",
        t_disc.elapsed()
    );
    assert_eq!(settled["blocked"], false);
    assert_eq!(settled["failed"], 0);
    let calls = sb.calls();
    assert!(
        calls.iter().any(|c| c == "upstream_aborted_headers_only"),
        "{calls:?}"
    );
    assert!(calls.iter().any(|c| c == "wait_idle"), "{calls:?}");
}

#[test]
fn dual_slot_abort_holds_barrier_until_sibling_completes_then_admits_waiter() {
    let sb = Sandbox::new(
        2,
        &["inspect", "validate", "probe", "simulation", "http_cancel"],
    );
    let sim = spawn_sim(&sb, CancelMode::Abort);
    let addr = sim.addr;

    sb.touch("abort-1");
    sb.touch("hold-2");

    let mut slot1 = http_post_open(
        addr,
        &json!({"model": "fast", "stream": true, "fixture_id": 1}),
    );
    let _ = read_until_substring(&mut slot1, b"\"r1\"");

    let mut slot2 = http_post_open(
        addr,
        &json!({"model": "fast", "stream": true, "fixture_id": 2}),
    );
    let _ = read_until_substring(&mut slot2, b"\"r2\"");
    wait_status(addr, |st| st["active"] == 2 && st["active_generating"] == 2);

    // Abort Slot 1 while Slot 2 continues running.
    drop(slot1);
    wait_status(addr, |st| {
        st["active"] == 2 && st["active_cancelling"] == 1 && st["active_generating"] == 1
    });

    // Slot 3 arrives while Slot 1's abort is awaiting sibling completion -> must queue fail-closed!
    let mut slot3 = http_post_open(addr, &json!({"model": "fast", "stream": false}));
    wait_status(addr, |st| st["queued"] == 1 && st["attempts"] == 2);

    // Release Slot 2 -> completes byte-exact, wakes Slot 1's wait_idle, then admits Slot 3!
    sb.remove("hold-2");
    let mut slot2_rest = String::new();
    slot2.read_to_string(&mut slot2_rest).unwrap();
    assert!(slot2_rest.contains("call_2") && slot2_rest.contains("[DONE]"));

    let mut slot3_body = String::new();
    slot3.read_to_string(&mut slot3_body).unwrap();
    assert!(slot3_body.contains("200 OK") && slot3_body.contains("\"profile\":\"dev\""));

    let final_st = wait_status(addr, |st| st["active"] == 0 && st["completed"] == 2);
    assert_eq!(final_st["aborted_active"], 1);
    assert_eq!(final_st["canceled_active"], 1);
    assert_eq!(final_st["blocked"], false);
    assert_eq!(final_st["failed"], 0);
    let calls = sb.calls();
    assert!(calls.iter().any(|c| c == "upstream_aborted_1"), "{calls:?}");
    assert_eq!(calls.iter().filter(|c| *c == "wait_idle").count(), 1);
}

#[test]
fn simultaneous_dual_slot_abort_verifies_once_and_releases_both() {
    let sb = Sandbox::new(
        2,
        &["inspect", "validate", "probe", "simulation", "http_cancel"],
    );
    let sim = spawn_sim(&sb, CancelMode::Abort);
    let addr = sim.addr;

    sb.touch("abort-1");
    sb.touch("abort-2");

    let mut slot1 = http_post_open(
        addr,
        &json!({"model": "fast", "stream": true, "fixture_id": 1}),
    );
    let _ = read_until_substring(&mut slot1, b"\"r1\"");

    let mut slot2 = http_post_open(
        addr,
        &json!({"model": "fast", "stream": true, "fixture_id": 2}),
    );
    let _ = read_until_substring(&mut slot2, b"\"r2\"");
    wait_status(addr, |st| st["active"] == 2 && st["active_generating"] == 2);

    drop(slot1);
    drop(slot2);

    let settled = wait_status(addr, |st| {
        st["active"] == 0 && st["aborted_active"] == 2 && st["canceled_active"] == 2
    });
    assert_eq!(settled["blocked"], false);
    assert_eq!(settled["failed"], 0);
    let calls = sb.calls();
    assert!(calls.iter().any(|c| c == "upstream_aborted_1"), "{calls:?}");
    assert!(calls.iter().any(|c| c == "upstream_aborted_2"), "{calls:?}");
    assert_eq!(calls.iter().filter(|c| *c == "wait_idle").count(), 1);
}

#[test]
fn wait_idle_drift_latches_cancellation_unverified_fail_closed() {
    let sb = Sandbox::new(
        1,
        &["inspect", "validate", "probe", "simulation", "http_cancel"],
    );
    let sim = spawn_sim(&sb, CancelMode::Abort);
    let addr = sim.addr;

    sb.touch("abort-1");
    let mut client = http_post_open(
        addr,
        &json!({"model": "fast", "stream": true, "fixture_id": 1}),
    );
    let _ = read_until_substring(&mut client, b"\"r1\"");

    // Inject config drift before disconnecting so wait_idle returns drifted resident.
    sb.set_fault("drift");
    drop(client);

    let blocked = wait_status(addr, |st| st["active"] == 0 && st["blocked"] == true);
    assert_eq!(blocked["blocked_reason"], "cancellation_unverified");
    assert_eq!(blocked["failed"], 1);
    assert_eq!(blocked["aborted_active"], 0);
    assert!(!sb.calls().iter().any(|c| c == "sim_unload"));

    // Next request must receive HTTP 503 modelrelay_blocked.
    let mut rejected = http_post_open(addr, &json!({"model": "fast", "stream": false}));
    let mut resp = String::new();
    rejected.read_to_string(&mut resp).unwrap();
    assert!(resp.contains("503 Service Unavailable") && resp.contains("modelrelay_blocked"));
}
