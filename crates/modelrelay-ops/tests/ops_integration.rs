use modelrelay_mcp::store::BatchGuard;
use modelrelay_ops::{
    config_mgr::{
        BackendDoc, ModelDoc, ProfileDoc, RelayConfigDoc, RoleDoc, RouteDoc, apply_config_plan,
        plan_config_change,
    },
    plugins::pin_plugin,
    skills::{self, Action, Options, SkillDriftState, list_managed_projects},
};
use serde_json::value::RawValue;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn build_plugin(manifest: &str, target_dir: &str, exe_name: &str) -> PathBuf {
    let ws = workspace_root();
    let status = Command::new(env!("CARGO"))
        .current_dir(&ws)
        .args([
            "build",
            "--locked",
            "--offline",
            "--manifest-path",
            manifest,
            "--target-dir",
            target_dir,
        ])
        .status()
        .unwrap();
    assert!(status.success(), "failed building {manifest}");
    ws.join(target_dir).join("debug").join(exe_name)
}

fn mock_backend_exe() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        build_plugin(
            "tests/fixtures/mock-backend/Cargo.toml",
            "local/mock-build",
            "mock-backend.exe",
        )
    })
}

fn opencode_exe() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        build_plugin(
            "plugins/opencode-provider/Cargo.toml",
            "local/opencode-provider-build",
            "opencode-provider.exe",
        )
    })
}

fn t3_code_exe() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        build_plugin(
            "plugins/t3-code/Cargo.toml",
            "local/t3-code-build",
            "t3-code.exe",
        )
    })
}

fn temp_sandbox(label: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = workspace_root().join(format!(
        "local/ops-int-{label}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn config_mgr_validates_live_against_mock_backend_rpc() {
    let root = temp_sandbox("config-rpc");
    let plugins = root.join("plugins");
    let mock_dir = plugins.join("mock");
    fs::create_dir_all(&mock_dir).unwrap();
    fs::copy(mock_backend_exe(), mock_dir.join("mock-backend.exe")).unwrap();
    fs::write(
        mock_dir.join("plugin.json"),
        include_str!("../../../tests/fixtures/mock-backend/plugin.json"),
    )
    .unwrap();
    let pin = pin_plugin(&plugins, "mock").unwrap();

    // Valid mock-backend settings pass live `validate` RPC.
    let valid_relay = RelayConfigDoc {
        schema: 1,
        backends: vec![BackendDoc {
            id: "local".into(),
            plugin: "mock".into(),
            sha256: pin.executable_sha256.clone(),
            endpoint: "127.0.0.1:1234".parse().unwrap(),
        }],
        models: vec![ModelDoc {
            id: "m1".into(),
            key: "fixture-model".into(),
        }],
        profiles: vec![ProfileDoc {
            id: "p1".into(),
            model: "m1".into(),
            backend: "local".into(),
            context: 8192,
            max_parallel: 1,
            unified_kv_cache: false,
            switch_grace_ms: 0,
            settings: RawValue::from_string(r#"{"lanes":1}"#.into()).unwrap(),
        }],
        routes: vec![RouteDoc {
            id: "developer".into(),
            profile: "p1".into(),
            input_limit: Some(6144),
            output_cap: 1024,
        }],
        roles: vec![RoleDoc {
            id: "developer".into(),
            route: "developer".into(),
        }],
    };
    let plan = plan_config_change(&root, &plugins, &valid_relay, false, None, true).unwrap();
    apply_config_plan(&root, &plan, false).unwrap();

    // Invalid mock-backend settings (mock-backend rejects `invalid: true`) fail closed!
    let mut bad_relay = valid_relay.clone();
    bad_relay.profiles[0].settings = RawValue::from_string(r#"{"invalid":true}"#.into()).unwrap();
    assert!(plan_config_change(&root, &plugins, &bad_relay, false, None, true).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn list_managed_projects_enumerates_receipts_and_detects_drift() {
    let root = temp_sandbox("projects");
    let install = root.join("install");
    let plugins = install.join("plugins");

    let oc_dir = plugins.join("opencode");
    fs::create_dir_all(&oc_dir).unwrap();
    fs::copy(opencode_exe(), oc_dir.join("opencode-provider.exe")).unwrap();
    fs::write(
        oc_dir.join("plugin.json"),
        include_str!("../../../plugins/opencode-provider/plugin.json"),
    )
    .unwrap();
    pin_plugin(&plugins, "opencode").unwrap();

    let t3_dir = plugins.join("t3-code");
    fs::create_dir_all(&t3_dir).unwrap();
    fs::copy(t3_code_exe(), t3_dir.join("t3-code.exe")).unwrap();
    fs::write(
        t3_dir.join("plugin.json"),
        include_str!("../../../plugins/t3-code/plugin.json"),
    )
    .unwrap();
    pin_plugin(&plugins, "t3-code").unwrap();

    let project = root.join("proj-a");
    fs::create_dir_all(&project).unwrap();

    assert!(list_managed_projects(&install).unwrap().is_empty());

    let opts = Options {
        project: project.clone(),
        binding: None,
        provider: None,
        plugins_dir: Some(plugins),
        installation_dir: Some(install.clone()),
    };
    let prepared = skills::prepare(Action::Install, &opts).unwrap();
    assert_eq!(
        prepared.preview.available_version,
        modelrelay_skills::VERSION
    );
    assert_eq!(
        prepared.preview.available_binding.as_deref(),
        Some("t3-code")
    );
    skills::commit(prepared).unwrap();

    let projects = list_managed_projects(&install).unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(
        projects[0].installed_version.as_deref(),
        Some(modelrelay_skills::VERSION)
    );
    assert_eq!(projects[0].binding.as_deref(), Some("t3-code"));
    assert_eq!(projects[0].provider.as_deref(), Some("opencode"));
    assert_eq!(projects[0].skills_dir.as_deref(), Some(".opencode/skills"));
    assert_eq!(projects[0].drift_state, SkillDriftState::UpToDate);
    assert_eq!(projects[0].batch_guard, BatchGuard::None);

    // Induce drift on disk -> list_managed_projects surfaces Drift without mutating anything.
    fs::write(
        project.join(".opencode/skills/modelrelay-developer/SKILL.md"),
        "user modified",
    )
    .unwrap();
    let drifted = list_managed_projects(&install).unwrap();
    assert_eq!(drifted[0].drift_state, SkillDriftState::Drift);

    let _ = fs::remove_dir_all(&root);
}
