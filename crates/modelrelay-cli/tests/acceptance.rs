use modelrelay_core::{Error, State, Supervisor, discover, executable_hash};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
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

fn fixture() -> &'static Path {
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

fn mock_exe_name() -> String {
    format!("mock-backend{}", std::env::consts::EXE_SUFFIX)
}

struct Sandbox {
    root: PathBuf,
    dir: PathBuf,
    config: Value,
    manifest: Value,
}
impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = workspace_root().join(format!(
            "local/accept-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let binary = fixture();
        fs::create_dir_all(&root).unwrap();
        let dir = root.join("plugins/fixture");
        fs::create_dir_all(&dir).unwrap();
        fs::copy(binary, dir.join(mock_exe_name())).unwrap();
        let mut config: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/mock-backend/relay.example.json"
        ))
        .unwrap();
        config["backends"][0]["sha256"] = json!(executable_hash(binary).unwrap());
        let mut manifest: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/mock-backend/plugin.json"
        ))
        .unwrap();
        if !cfg!(windows) {
            manifest["executable"] = json!("mock-backend");
        }
        let s = Self {
            root,
            dir,
            config,
            manifest,
        };
        s.save();
        s
    }
    fn save(&self) {
        fs::write(self.root.join("relay.json"), self.config.to_string()).unwrap();
        fs::write(self.dir.join("plugin.json"), self.manifest.to_string()).unwrap();
    }
    fn fault(&self, fault: &str) {
        fs::write(self.dir.join("fault.txt"), fault).unwrap()
    }
    fn calls(&self) -> String {
        fs::read_to_string(self.dir.join("calls.txt")).unwrap_or_default()
    }
    fn open(&self) -> modelrelay_core::Result<Supervisor> {
        Supervisor::open(&self.root, Duration::from_secs(1))
    }
    fn cli(&self, cmd: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_modelrelay"))
            .arg(cmd)
            .arg(&self.root)
            .output()
            .unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap()
    }
}

#[test]
fn real_cli_two_models_shared_roles_no_settings_disclosed() {
    let mut s = Sandbox::new();
    s.config["models"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"second","key":"alternate/family@other"}));
    s.config["profiles"].as_array_mut().unwrap().push(json!({"id":"long","model":"second","backend":"local","context":8192,"settings":{"lanes":3}}));
    s.config["routes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"deep","profile":"long","output_cap":2048}));
    s.save();
    let out = s.cli("check");
    assert!(out.status.success(), "{:?}", out.stderr);
    let status: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        status,
        json!({"backend":"local","plugin":"mock","state":"verified_empty","roles":s.config["roles"],"routes":s.config["routes"]})
    );
    assert_eq!(s.calls(), "hello\nvalidate\nvalidate\ninspect\n");
}

#[test]
fn invalid_configuration_never_starts_child() {
    let mut s = Sandbox::new();
    let original = s.config.clone();
    for (pointer, bad) in [
        ("/schema", json!(2)),
        ("/profiles/0/context", json!(0)),
        ("/profiles/0/model", json!("absent")),
        ("/profiles/0/backend", json!("absent")),
        ("/routes/0/profile", json!("absent")),
        ("/routes/0/output_cap", json!(0)),
        ("/routes/0/output_cap", json!(4097)),
        ("/roles/0/route", json!("absent")),
        ("/roles/0/id", json!("reviewer")),
        ("/backends/0/endpoint", json!("10.0.0.1:1")),
        ("/backends/0/plugin", json!("unknown")),
        ("/backends/0/sha256", json!("bad")),
    ] {
        s.config = original.clone();
        *s.config.pointer_mut(pointer).unwrap() = bad;
        s.save();
        assert!(!s.cli("check").status.success(), "{pointer}");
        assert!(!s.dir.join("calls.txt").exists());
    }
}

#[test]
fn discovery_is_inert_and_rejects_duplicates_and_unsafe_manifests() {
    let mut s = Sandbox::new();
    fs::remove_file(s.root.join("relay.json")).unwrap();
    let out = s.cli("discover");
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!(["mock"])
    );
    let original = s.manifest.clone();
    for (field, bad) in [
        ("executable", json!("../mock-backend.exe")),
        ("executable", json!("C:\\windows\\cmd.exe")),
        ("min", json!(2)),
        ("host", json!(2)),
        ("schema", json!(99)),
        ("kind", json!("unknown")),
        ("capabilities", json!(["inspect", "inspect"])),
        ("display_name", json!("")),
        ("display_name", json!(" bad leading")),
        ("description", json!("line1\nline2")),
        ("author", json!("")),
        ("homepage", json!("file:///C:/Windows/cmd.exe")),
        ("homepage", json!("javascript:alert(1)")),
    ] {
        s.manifest = original.clone();
        s.manifest[field] = bad;
        s.save();
        assert!(s.open().is_err(), "{field}");
    }
    s.manifest = original;
    s.save();
    let other = s.root.join("plugins/duplicate");
    fs::create_dir(&other).unwrap();
    let exe_name = mock_exe_name();
    for file in ["plugin.json", exe_name.as_str()] {
        fs::copy(s.dir.join(file), other.join(file)).unwrap();
    }
    assert_eq!(discover(&s.root), Err(Error::Duplicate));
    assert!(!s.dir.join("calls.txt").exists());
}

#[test]
fn unconfigured_plugin_is_listed_but_never_launched() {
    let s = Sandbox::new();
    let other = s.root.join("plugins/untrusted");
    fs::create_dir(&other).unwrap();
    let mut manifest = s.manifest.clone();
    manifest["id"] = json!("untrusted");
    fs::write(other.join("plugin.json"), manifest.to_string()).unwrap();
    let exe_name = mock_exe_name();
    fs::copy(s.dir.join(&exe_name), other.join(&exe_name)).unwrap();
    assert_eq!(discover(&s.root).unwrap(), ["mock", "untrusted"]);
    assert!(s.cli("check").status.success());
    assert!(!other.join("calls.txt").exists());
}

#[test]
fn binary_changed_after_preflight_is_refused() {
    let s = Sandbox::new();
    let mut host = s.open().unwrap();
    let exe = s.dir.join(mock_exe_name());
    fs::write(&exe, "abc").unwrap();
    assert_eq!(
        executable_hash(&exe).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(host.connect(), Err(Error::Integrity));
    assert!(!s.dir.join("calls.txt").exists());
}

#[test]
fn opaque_settings_are_rejected_by_plugin_before_probe() {
    let mut s = Sandbox::new();
    s.config["profiles"][0]["settings"] = json!({"lanes":17,"private":"do-not-echo"});
    s.save();
    let out = s.cli("check");
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("do-not-echo"));
    assert_eq!(s.calls(), "hello\nvalidate\n");
}

#[test]
fn handshake_must_match_manifest() {
    for fault in ["wrong-plugin", "missing-capability", "incompatible"] {
        let s = Sandbox::new();
        s.fault(fault);
        let mut host = s.open().unwrap();
        assert_eq!(host.connect(), Err(Error::Handshake));
        assert_eq!(host.probe(), Err(Error::Blocked));
        assert_eq!(s.calls(), "hello\n");
    }
}

#[test]
fn inspection_must_prove_empty_on_configured_endpoint() {
    for fault in ["remote", "busy", "unknown"] {
        let s = Sandbox::new();
        s.fault(fault);
        let mut host = s.open().unwrap();
        host.connect().unwrap();
        assert_eq!(
            host.inspect(),
            Err(if fault == "remote" {
                Error::Endpoint
            } else {
                Error::Unverified
            })
        );
        assert_eq!(host.probe(), Err(Error::Blocked));
        assert_eq!(s.calls(), "hello\nvalidate\ninspect\n");
    }
}

#[test]
fn failed_mutation_is_never_replayed_even_across_restart() {
    for (fault, error) in [
        ("crash", Error::Disconnected),
        ("timeout", Error::Timeout),
        ("oversized", Error::Protocol),
        ("malformed", Error::Protocol),
        ("wrong-id", Error::Protocol),
        ("truncated", Error::Disconnected),
        ("reject", Error::Rejected),
    ] {
        let s = Sandbox::new();
        let mut host = s.open().unwrap();
        host.connect().unwrap();
        host.inspect().unwrap();
        s.fault(fault);
        let start = Instant::now();
        assert_eq!(host.probe(), Err(error), "{fault}");
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(host.status().state, State::Blocked);
        assert_eq!(host.probe(), Err(Error::Blocked));
        s.fault("unknown");
        host.connect().unwrap();
        assert_eq!(host.status().state, State::AwaitingInspection);
        assert_eq!(host.probe(), Err(Error::Blocked));
        assert_eq!(host.inspect(), Err(Error::Unverified));
        assert_eq!(host.probe(), Err(Error::Blocked));
        drop(host);
        s.fault("");
        let mut fresh = s.open().unwrap();
        fresh.connect().unwrap();
        assert_eq!(fresh.probe(), Err(Error::Blocked));
        fresh.inspect().unwrap();
        assert_eq!(fresh.status().state, State::VerifiedEmpty);
        assert_eq!(
            s.calls(),
            "hello\nvalidate\ninspect\nprobe\nhello\nvalidate\ninspect\nhello\nvalidate\ninspect\n"
        );
        fresh.probe().unwrap();
        assert_eq!(fresh.probe(), Err(Error::Blocked));
        assert_eq!(s.calls().lines().filter(|m| *m == "probe").count(), 2);
    }
}

#[test]
fn plugins_cli_lists_approves_and_revokes_inertly() {
    use std::io::Write;
    use std::process::Stdio;

    let s = Sandbox::new();
    let plugins_dir = s.root.join("plugins");
    // Stage under plugins/mock so directory name matches manifest.id ("mock");
    // keep Sandbox's plugins/fixture to verify directory/id mismatch fails closed.
    let mock_dir = plugins_dir.join("mock");
    fs::create_dir(&mock_dir).unwrap();
    let exe_name = mock_exe_name();
    for file in ["plugin.json", exe_name.as_str()] {
        fs::copy(s.dir.join(file), mock_dir.join(file)).unwrap();
    }

    // 1. Default JSON list reports metadata and Unpinned status without executing binary.
    let list_out = Command::new(env!("CARGO_BIN_EXE_modelrelay"))
        .args(["plugins", "--json", "--plugins-dir"])
        .arg(&plugins_dir)
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let listed: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let items = listed.as_array().unwrap();
    assert_eq!(items.len(), 2);
    let fixture_item = items.iter().find(|v| v["id"] == "fixture").unwrap();
    assert_eq!(fixture_item["status"], "invalid_manifest");
    let mock_item = items.iter().find(|v| v["id"] == "mock").unwrap();
    assert_eq!(mock_item["display_name"], "Mock Backend");
    assert_eq!(mock_item["author"], "ModelRelay");
    assert_eq!(mock_item["status"], "unpinned");
    assert!(!mock_dir.join("calls.txt").exists());

    // 2. Human-readable list displays friendly labels and description.
    let text_out = Command::new(env!("CARGO_BIN_EXE_modelrelay"))
        .args(["plugins", "list", "--plugins-dir"])
        .arg(&plugins_dir)
        .output()
        .unwrap();
    assert!(text_out.status.success());
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(stdout.contains("Mock Backend (mock) v0.1.0  [Model Backend]  [Not approved]"));
    assert!(stdout.contains("Fast Abort (http_cancel)"));
    assert!(!mock_dir.join("calls.txt").exists());

    // 3. Declined approval leaves pins.json untouched.
    let mut declined = Command::new(env!("CARGO_BIN_EXE_modelrelay"))
        .args(["plugins", "approve", "mock", "--plugins-dir"])
        .arg(&plugins_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    declined.stdin.take().unwrap().write_all(b"NO\n").unwrap();
    assert!(!declined.wait_with_output().unwrap().status.success());
    assert!(!plugins_dir.join("pins.json").exists());

    // 4. APPLY approves and pins the plugin cleanly.
    let mut approved = Command::new(env!("CARGO_BIN_EXE_modelrelay"))
        .args(["plugins", "approve", "mock", "--plugins-dir"])
        .arg(&plugins_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    approved
        .stdin
        .take()
        .unwrap()
        .write_all(b"APPLY\n")
        .unwrap();
    let app_out = approved.wait_with_output().unwrap();
    assert!(
        app_out.status.success(),
        "{}",
        String::from_utf8_lossy(&app_out.stderr)
    );
    assert!(plugins_dir.join("pins.json").is_file());
    assert!(!s.dir.join("calls.txt").exists());

    // 5. Re-approving an already verified plugin is a clean no-op without stdin.
    let noop_out = Command::new(env!("CARGO_BIN_EXE_modelrelay"))
        .args(["plugins", "approve", "mock", "--plugins-dir"])
        .arg(&plugins_dir)
        .output()
        .unwrap();
    assert!(noop_out.status.success());
    assert!(String::from_utf8_lossy(&noop_out.stdout).contains("already approved"));

    // 6. APPLY revokes approval while leaving plugin files on disk intact.
    let mut revoked = Command::new(env!("CARGO_BIN_EXE_modelrelay"))
        .args(["plugins", "revoke", "mock", "--plugins-dir"])
        .arg(&plugins_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    revoked.stdin.take().unwrap().write_all(b"APPLY\n").unwrap();
    assert!(revoked.wait_with_output().unwrap().status.success());
    assert!(s.dir.join("plugin.json").is_file());
    assert!(!s.dir.join("calls.txt").exists());
}
