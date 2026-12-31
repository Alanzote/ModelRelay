# Building a ModelRelay Plugin

ModelRelay is intentionally vendor-neutral: core proxy, scheduler, supervisor, CLI, transactional ops, benchmarks, and `egui` UI contain zero hardcoded model engines or agent runtimes. All first-party integrations ([`plugins/lmstudio-backend`](../plugins/lmstudio-backend/), [`plugins/opencode-provider`](../plugins/opencode-provider/), and [`plugins/t3-code`](../plugins/t3-code/)) use the exact same out-of-process protocol and public Rust SDK ([`crates/modelrelay-plugin-sdk`](../crates/modelrelay-plugin-sdk/)) available to third-party plugins.

> **Security model:** Plugins run as trusted user-level executables (not sandboxed). ModelRelay defends against accidental or tampered execution by keeping discovery (`modelrelay plugins`, `modelrelay discover`) strictly inert, rejecting symlinks/reparse points, and verifying exact SHA-256 digests of both `plugin.json` and the plugin executable against `plugins/pins.json` before spawning any plugin.

---

## 1. Directory & Manifest (`plugin.json`)

Every plugin lives in its own subdirectory under `<install-dir>/plugins/<plugin-id>/` containing a `plugin.json` manifest (`schema: 1`) and the compiled executable:

```text
<install-dir>/plugins/my-plugin/
├── plugin.json
└── my-plugin.exe      # (or `my-plugin` on Unix)
```

Example `plugin.json`:

```json
{
  "schema": 1,
  "host": 1,
  "kind": "backend",
  "id": "my-backend",
  "version": "0.1.0",
  "display_name": "My Backend",
  "description": "Manages local inference lifecycle and model validation for My Engine.",
  "author": "Your Name or Org",
  "homepage": "https://github.com/you/modelrelay-my-backend",
  "executable": "my-backend",
  "min": 1,
  "max": 1,
  "capabilities": [
    "validate",
    "inspect",
    "lifecycle",
    "discover_models",
    "settings_schema"
  ]
}
```

### Manifest validation rules (fail-closed)

- `schema`: must be `1`.
- `host`: host contract version, currently `1`.
- `id`: 1–80 ASCII characters (`A-Z`, `a-z`, `0-9`, `-`, `_`). Must match `HelloReply.plugin` returned at runtime.
- `version`: strict SemVer 2.0.0 string (`MAJOR.MINOR.PATCH[-pre][+build]`). Independent of ModelRelay's core version.
- `kind`:
  - `"backend"` — strictly segregated for hardware/model lifecycle engines.
  - `"provider"` — configures an AI coding agent to route LLM requests through ModelRelay.
  - `"skill_binding"` — supplies platform-specific role skill delegation instructions.
  - `"platform"` — multi-capability host integration (e.g., combining `"skill_binding"` and `"mcp_config"`).
- `executable`: filename resolved via `modelrelay_plugin_sdk::manifest::resolve_executable_filename`. Extensionless stems (e.g., `"my-backend"`) work cross-platform (automatically appending `.exe` on Windows); `<stem>.exe` is also accepted on Windows for backward compatibility. Path separators (`/` or `\`) and `..` are rejected.
- `min` / `max`: supported integer wire protocol versions (currently `1..=1`).
- Optional metadata (all cryptographically covered by `plugins/pins.json` `manifest_sha256`):
  - `display_name` (≤ 80 chars, single-line, no control chars)
  - `description` (≤ 300 chars, single-line, no control chars)
  - `author` (≤ 80 chars, single-line, no control chars)
  - `homepage` (≤ 256 ASCII chars, strictly `https://` or `http://`, valid host, no embedded credentials)

---

## 2. Wire Transport & `hello` Negotiation

ModelRelay communicates with plugins over **stdin/stdout** using length-prefixed UTF-8 JSON frames:

- Each frame is a **4-byte big-endian `u32` length** followed by that many UTF-8 JSON bytes (`framing::DEFAULT_MAX_FRAME`).
- Request envelope: `{"id": 1, "method": "hello", "params": {"min": 1, "max": 1}}` (monotonically increasing `id`, starting with `"hello"` as the first request).
- Success reply: `{"id": 1, "result": { ... }}`
- Rejection reply: `{"id": 1, "error": "rejected", "detail": "optional bounded content-free reason"}`
- **Write zero non-protocol bytes to stdout.** Use stderr only for fatal startup diagnostics (never emit prompts, secrets, or user content).

Every plugin must answer `hello` with:

```json
{
  "plugin": "my-backend",
  "version": 1,
  "capabilities": ["validate", "inspect", "lifecycle"]
}
```

ModelRelay verifies that `plugin == manifest.id`, `version` is within `min..=max`, and the negotiated capabilities match what the requested operation needs. Any method for an unadvertised capability must fail closed with `"rejected"`.

---

## 3. Capabilities Reference

Capabilities drive both runtime routing and user-friendly capability chips in the CLI (`modelrelay plugins`) and Tray UI (`modelrelay_plugin_sdk::manifest::describe_capability`):

| Capability | Typical `kind` | RPC Methods & Behavior |
| --- | --- | --- |
| `validate` | `backend` | `validate` — verify profile model, context, `max_parallel`, `unified_kv_cache`, and backend-specific `settings` before startup or config save. |
| `inspect` | `backend` | `inspect` — read resident model state and idle status. |
| `lifecycle` | `backend` | `operator_begin`, `qualify_begin`, `snapshot`, `qualify_load`, `qualify_unload` — verified single-resident model loading, unloading, and quiescence checks (with optional load progress frames). |
| `http_cancel` | `backend` | `wait_idle` — enables opt-in `cancel_mode: "abort"` by polling until the backend proves verified idle + config/identity parity after an upstream HTTP abort. |
| `discover_models` | `backend` | `discover_models` — read-only model catalog listing for Setup Wizard and Settings. |
| `settings_schema` | `backend` / `provider` / `platform` | `settings_schema` — declarative UI form sections (`SettingField`, optional `ProfileFieldBinding` to bind capacity fields without vendor hardcoding, and optional `desktop_preset` executable candidates). |
| `starter_presets` | `backend` | `starter_presets` — hardware-tier starter profiles, routes, and roles for the Initial Setup Wizard. |
| `profile_calibration` | `backend` | `calibrate_profile` captures canonical settings for [benchmark calibration](benchmarks.md#calibrate-a-profile). |
| `raw_engine_benchmark` | `backend` | `raw_engine_discover`, `raw_engine_start`, `raw_engine_stop` — optional isolated engine discovery and benchmarking for `modelrelay benchmark --engine raw`. |
| `observation` | `backend` (observer) | Read-only observer mode (`ObserverPlugin` + `serve_observer`): allows `validate` + one `inspect`, rejecting all mutation RPCs. |
| `provider` | `provider` / `platform` | `config_location`, `provider_fragment`, `apply_config` — transactional LLM provider config generation/removal. |
| `provider_routes` | `provider` / `platform` | Accepts per-route context, `input_limit`, and `output_cap` from the verified operator preset. |
| `mcp_config` | `provider` / `platform` | `mcp_delivery` (`McpDeliveryMode::ManagedFile` or `McpDeliveryMode::GuidedManual`) plus `config_location`/`apply_config` when managed. |
| `skills_layout` | `provider` / `platform` | `skills_layout` — declares where project-local role skill files live (e.g., `.opencode/skills`). |
| `skill_binding` | `skill_binding` / `platform` | `binding` — supplies platform-specific worker/dispatcher markdown fragments (`SkillBindingPayload`) rendered into role `SKILL.md` files. |

Unknown third-party capability strings are allowed and automatically formatted in Title Case in the UI and CLI.

---

## 4. Building an Integration Plugin (Provider / Platform / Skill Binding)

For non-backend plugins, implement [`IntegrationPlugin`](../crates/modelrelay-plugin-sdk/src/integration.rs) and call `serve_integration`. The SDK handles framing, `hello` negotiation, and fail-closed capability gating automatically.

1. Create a standalone Cargo crate (independent `Cargo.toml` and `Cargo.lock`) depending on `modelrelay-plugin-sdk`:

```toml
[workspace]

[package]
name = "my-platform-plugin"
version = "0.1.0"
edition = "2024"
rust-version = "1.89"

[dependencies]
modelrelay-plugin-sdk = { path = "../../crates/modelrelay-plugin-sdk" }
```

2. Implement `IntegrationPlugin` in `src/main.rs`:

```rust
use modelrelay_plugin_sdk::{
    integration::{IntegrationPlugin, serve_integration},
    provider::{McpDeliveryMode, McpDeliveryParams},
    skill_binding::SkillBindingPayload,
};

struct MyPlatform;

impl IntegrationPlugin for MyPlatform {
    fn id(&self) -> &'static str {
        "my-platform"
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &["skill_binding", "mcp_config"]
    }

    fn mcp_delivery(&self, params: McpDeliveryParams) -> Result<McpDeliveryMode, &'static str> {
        let exe = params.modelrelay_exe.unwrap_or_else(|| "modelrelay".into());
        Ok(McpDeliveryMode::GuidedManual {
            title: "Configure ModelRelay MCP in My Platform".into(),
            steps: vec![
                "Open My Platform MCP settings.".into(),
                "Add a stdio server named `modelrelay` using the command below.".into(),
            ],
            command_args: vec![exe, "mcp".into()],
            snippet_json: None,
            cli_command: None,
            verify_hint: Some("Confirm the `modelrelay` server connects cleanly.".into()),
        })
    }

    fn binding(&self, skills_dir: Option<&str>) -> Result<SkillBindingPayload, &'static str> {
        let dir = skills_dir.unwrap_or("{{skills_dir}}");
        Ok(SkillBindingPayload {
            id: "my-platform".into(),
            worker_md: format!("Read `{dir}/modelrelay-{{role}}/SKILL.md` before starting."),
            dispatcher_md: "Delegate bounded tasks using native subagents.".into(),
        })
    }
}

fn main() {
    if let Err(err) = serve_integration(&MyPlatform) {
        eprintln!("my-platform plugin failed: {err}");
        std::process::exit(1);
    }
}
```

See real first-party implementations for complete patterns:
- Managed config + provider routes + settings schema: [`plugins/opencode-provider/src/main.rs`](../plugins/opencode-provider/src/main.rs)
- Skill binding + guided manual MCP: [`plugins/t3-code/src/main.rs`](../plugins/t3-code/src/main.rs)

---

## 5. Building a Backend Plugin (`kind: "backend"`)

Backend plugins manage an inference engine's model lifecycle while keeping actual `/v1/chat/completions` traffic flowing directly from ModelRelay's Rust proxy to the verified loopback HTTP endpoint.

Key contracts in [`crates/modelrelay-plugin-sdk/src/backend.rs`](../crates/modelrelay-plugin-sdk/src/backend.rs):

- **Validation (`validate`):** Parse `ValidateParams` (`model`, `context`, optional `max_parallel`, `unified_kv_cache`, and raw backend `settings`) and return `ValidateReply { valid: true }` or reject with a sanitized, content-free detail string.
- **Session begin (`operator_begin` / `qualify_begin`):** Verify the endpoint (rejecting non-loopback unless `allow_remote_backend: true`), check backend reachability/exclusivity, and return `BeginReply { endpoint, run }`.
- **Snapshot (`snapshot`):** Return `SnapshotReply { epoch, resident, idle }`. Fail closed if multiple unknown models are loaded, if residency is ambiguous, or if live load/prediction settings drifted from the expected profile.
- **Load & unload (`qualify_load`, `qualify_unload`):** Load the requested `ResidentSpec` (optionally emitting progress frames during long loads) and unload strictly by exact owned `instance` identifier—never run a global "unload all" command.
- **Optional fast abort (`http_cancel` -> `wait_idle`):** Poll until the owned instance proves idle for `min_idle_checks` consecutive checks separated by `dwell_ms` within `timeout_ms` while verifying config and identity parity.
- **Optional read-only observer (`observation`):** Use `ObserverPlugin` + `serve_observer` for a separate binary that cannot mutate backend state.

Reference implementations:
- Full production backend + observer + offline fixture: [`plugins/lmstudio-backend/`](../plugins/lmstudio-backend/)
- Minimal synthetic backend + benchmark fixture: [`tests/fixtures/mock-backend/`](../tests/fixtures/mock-backend/)

---

### Optional profile calibration

Advertise `CAP_PROFILE_CALIBRATION` in both the manifest and hello. Before lifecycle setup, accept SDK `CalibrateProfileParams` on `calibrate_profile`. Enforce loopback unless `allow_remote_backend` is explicit. Require verified empty residency, resolve one downloaded model, and load it once with the requested capacity and backend-defined settings. CLI overrides arrive as a flat object with literal dotted keys.

Read the live load and prediction settings, preserving all effective fields in the same format accepted by `validate`. Reject unsupported requests and capacity drift. Check ownership and idle state before unloading, verify empty residency, then return `CalibrateProfileReply` with the exact key, capacity, `canonical_settings` and `load_ms`. On failure, clean up only a positively identified instance created by this call. Never replay an ambiguous mutation or return prompts, credentials or raw backend errors.

## 6. Testing, Staging & Pinning Your Plugin

1. **Unit-test stdio framing in-process:** Use `serve_integration_io` with `std::io::Cursor` (see [`crates/modelrelay-plugin-sdk/src/lib.rs`](../crates/modelrelay-plugin-sdk/src/lib.rs)) so you test `hello`, valid RPCs, invalid parameters, and unadvertised-capability rejection deterministically without spawning processes.
2. **Stage into a disposable ModelRelay directory:**
   ```powershell
   New-Item -ItemType Directory -Force .\local\dev-relay\plugins\my-platform | Out-Null
   Copy-Item path\to\my-platform.exe, path\to\plugin.json .\local\dev-relay\plugins\my-platform
   ```
3. **Inspect inertly and approve:**
   ```powershell
   cd .\local\dev-relay
   .\modelrelay.exe plugins
   .\modelrelay.exe plugins approve my-platform
   .\modelrelay.exe doctor
   ```
   On Windows, you can also embed PE `VERSIONINFO` metadata using [`resources/windows/plugin.rc`](../resources/windows/plugin.rc) (see [`plugins/t3-code/build.rs`](../plugins/t3-code/build.rs)).

---

## 7. Plugin Safety Checklist

Before publishing a plugin, verify that it upholds ModelRelay's fail-closed contract:

- **Never evict unrelated models or kill external processes indiscriminately.** Track and unload only the exact model instance or child process your plugin created.
- **Never mutate private application databases.** If a host platform has no sanctioned external config file, return `McpDeliveryMode::GuidedManual` instead.
- **Never leak prompts, responses, credentials, or raw backend secrets** in `detail` strings or stderr output. Keep `detail` messages short, printable ASCII, and actionable.
- **Fail closed on unknown fields, drift, or invalid state.** Use `#[serde(deny_unknown_fields)]` on incoming parameter structs and reject ambiguous states rather than guessing.
- **Respect loopback-by-default.** Reject non-loopback backend endpoints unless `allow_remote_backend` is explicitly `true`.

### Disposable project configuration

A pinned provider advertising `project_config` implements the SDK's
`ProviderPlugin::project_config`. Empty parameters return a single project
filename. With `current_json` and `merge_mcp_json`, return the merged document
for that same filename, rejecting conflicts and keeping unrelated configuration.
Do not access user files. The host confines writes to the staged workspace and
uses `apply_config` for provider routes and local relay registration.
