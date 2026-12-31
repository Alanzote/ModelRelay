# Architecture & Public Contracts

## Boundary model

```mermaid
flowchart TD
 T["T3 Code (Skill Platform)"] --> O["OpenCode (Agentic Platform)"]
 O -->|"OpenAI-compatible HTTP/SSE"| P["ModelRelay proxy & scheduler"]
 O <-->|"MCP JSON-RPC 2.0 stdio"| MCP["modelrelay mcp (isolated child)"]
 MCP -.->|"Loopback GET /status (capacity)"| P
 U["Headless CLI & egui Tray"] -->|"Authenticated named pipe"| C["ModelRelay Supervisor"]
 C --> P
 C <-->|"Length-prefixed JSON IPC"| B["LM Studio backend plugin"]
 C -->|"Compiled monitor trait"| M["Windows hardware monitor"]
 U <-->|"Shared modelrelay-ops + JSON IPC"| PR["Provider plugin (e.g. opencode)"]
 U <-->|"Shared modelrelay-ops + JSON IPC"| SB["Platform / binding plugin (e.g. t3-code)"]
 B -->|"Native WS lifecycle"| L["LM Studio"]
 P -->|"Direct loopback HTTP/SSE"| L
```

Core principles:
- **Strict separation of concerns:** Model identity, hardware profile, logical route, inference backend, agentic runtime (OpenCode), and skill platform (T3 Code) remain completely independent. Generic core (`crates/modelrelay-core/`, `crates/modelrelay-ops/`, `crates/modelrelay-ui/`, `crates/modelrelay-skills/`, `crates/modelrelay-cli/`) contains zero vendor/model/platform-specific schemas or paths.
- **Cross-platform crate & dependency hygiene:** Root `Cargo.toml` is a pure virtual Cargo workspace using `[workspace.dependencies]`. All OS-specific crates and Win32 API features are strictly isolated under `[target.'cfg(windows)'.dependencies]`. `modelrelay.exe` (`modelrelay-cli`) links **zero** GUI/tray crates (`egui`, `eframe`, `winit`, `glow`, `rfd`), while `modelrelay-tray.exe` (`modelrelay-tray`) hosts the standalone `winit` + `egui_glow` UI over `modelrelay-tray-platform`, `modelrelay-tray-windows`, and pure cross-platform `modelrelay-ui`.
- **Typed `serde` contracts & shared plugin SDK (`crates/modelrelay-plugin-sdk`):** All production wire messages across host IPC, HTTP status/error responses, diagnostics JSONL, structured operator logs (`logs/operator-*.jsonl`), MCP JSON-RPC 2.0, and out-of-process plugins use typed `#[derive(Serialize, Deserialize)]` structs (zero hand-rolled `json!()`). Plugins share `modelrelay-plugin-sdk` for typed framing, manifest/handshake structs, declarative `settings_schema`, `discover_models`, `starter_presets`, `McpDeliveryMode::{ManagedFile, GuidedManual}`, and composable stdio runners (`serve_integration`, `serve_provider`, `serve_skill_binding`, `serve_observer`).
- **Uniform pinned plugin contract & capability routing:** Backend (`kind: "backend"`, strictly segregated for hardware lifecycle), provider (`kind: "provider"`), skill binding (`kind: "skill_binding"`), and multi-capability platform (`kind: "platform"`) plugins are independently compiled executables with `plugin.json` manifests (`schema: 1`, `host: 1`, optional fail-closed validated `display_name`, `description`, `author`, and `http(s)` `homepage` metadata), explicit SHA-256 pinning (`plugins/pins.json`), reparse-point checks, and length-prefixed JSON stdio `hello` capability negotiation. `modelrelay-plugin-sdk::manifest` provides a single vendor-neutral descriptor catalog (`describe_plugin_kind`, `describe_capability`, `sort_capabilities_for_display`) shared by the Tray UI and CLI. `modelrelay discover`, `modelrelay plugins`, and `modelrelay-ops::plugins::scan_plugins` are strictly inert.
- **Lifecycle vs. inference split:** Backend plugins own native inspection and lifecycle operations (`lmstudio-backend` with capability `"lifecycle"`). Inference traffic goes directly from the Rust proxy to the verified loopback HTTP endpoint, preserving raw HTTP status, SSE bytes, tool IDs, reasoning deltas, and backpressure.
- **Decoupled MCP child (`modelrelay mcp`):** `crates/modelrelay-mcp` is a workspace library crate folded into `modelrelay-cli` with zero coupling into `modelrelay-core` scheduler/proxy internals. Each `modelrelay mcp` invocation runs as an isolated stdio child process, synchronizes via the OS-locked external store (`current.json`), and reads relay capacity solely over loopback `GET /status` (failing closed to `1`).
- **Fail-closed safety & content-free telemetry:** Ambiguous residency, uncertain cancellation, timeouts, or malformed frames permanently block admissions (`blocked = true`) until verified recovery. Prompts, responses, reasoning, tool arguments, permits, and credentials are never logged.

## Workspace layout

```text
Cargo.toml                           # Pure virtual workspace + [workspace.package] + [workspace.dependencies]
crates/
  modelrelay-bench/                  # Hardware-agnostic benchmark engine (lifecycle, raw_engine_benchmark, agentic suites, compare, promote)
  modelrelay-core/                   # Core supervisor, proxy, scheduler, control pipe, diagnostics, recovery, plugin_host, JSONL logger
  modelrelay-ops/                    # Shared transactional engine (provider/integration, skills + active-batch guard, config_mgr, plugins, project_settings, autostart, reports, logs)
  modelrelay-cli/                    # Lean headless `modelrelay.exe` CLI binary (zero GUI deps) + integration tests (`tests/acceptance.rs`)
  modelrelay-tray/                   # Standalone lazy `winit` + `egui_glow` `modelrelay-tray.exe` companion binary (embeds 5 tray state icons)
  modelrelay-tray-platform/          # Pure cross-platform OS traits (PlatformTray, SingleInstance, HostLifetime, OsTheme, FilePicker)
  modelrelay-tray-windows/           # Windows Win32 Shell_NotifyIconW, TaskbarCreated, DPI anchor & single-instance implementation
  modelrelay-ui/                     # Pure cross-platform `egui` views (popover, Overview, Projects, Settings, Benchmarks, Diagnostics, Setup) & headless tests
  modelrelay-mcp/                    # Decoupled stdio JSON-RPC 2.0 MCP server (7 static typed tools, recovery, worktree parallel writers)
  modelrelay-skills/                 # Pure cross-platform role renderer + embedded `templates/` (`*.md`, `routes.json`)
  modelrelay-plugin-sdk/             # Shared typed plugin contracts, framing, settings_schema, McpDeliveryMode & serve_integration
  modelrelay-monitor/                # Pure cross-platform hardware Monitor trait & numeric Sample contract
  modelrelay-monitor-windows/        # Windows CPU/RAM + optional NVML monitor implementation
plugins/                             # Independently built out-of-process plugins (own Cargo.toml, Cargo.lock, plugin.json)
  lmstudio-backend/                  # `lmstudio-backend` (+ generic validation, settings_schema, discover_models, starter_presets, http_cancel, raw_engine_benchmark), `lmstudio-observer`, `--example lmstudio-fixture`
  opencode-provider/                 # OpenCode `provider` plugin (`providers.modelrelay` w/ provider_routes, `mcp.servers.modelrelay`, `.opencode/skills`, `settings_schema`)
  t3-code/                           # `t3-code` `platform` plugin (`skill_binding` + `GuidedManual` `mcp_config` via serve_integration)
tests/
  fixtures/                          # Consolidated test fixtures (`mock-backend/`, `skills-pilot/`, `http_request.rs`, synthetic peers)
  offline/                           # Deterministic offline regression suites (`mcp_contract.py`, `provider_and_mcp_acceptance.py`, etc.)
  desktop/                           # Job-free Windows desktop, control-pipe, deadline, concurrency, and tray suites
  opencode/                          # Opt-in OpenCode binary compatibility & skill delivery suites
benchmarks/                          # Declarative end-to-end agentic benchmark suites (e.g., benchmarks/taskboard/)
resources/windows/                   # Shared Windows shell & tray icons / RC templates
tools/                               # Cross-platform test runner (`test.py`), version checker (`version.py`), store migration & icon generator
```

## Proxy, scheduler & concurrency

- **HTTP endpoints (loopback only):** `GET /health`, `GET /status`, `GET /metrics`, `GET /v1/models`, `POST /v1/chat/completions`.
- **Single-model residency (`max_resident_profiles = 1`):** Only one profile is loaded at a time.
- **Qualified same-profile concurrency (`max_parallel: 1..=4`):** Opt-in profiles with `unified_kv_cache: true` allow concurrent same-profile requests to share the verified resident subject to conservative KV budgeting and a starvation-free drain barrier with bounded per-profile `switch_grace_ms` (`0..=15_000`). See [`docs/concurrency.md`](concurrency.md).
- **Request limits & cancellation:** Serialized chat requests are capped at 8 MiB. Under default `cancel_mode: "drain"`, a client disconnect drains the upstream stream without disturbing sibling slots; under opt-in `cancel_mode: "abort"` (requires backend capability `"http_cancel"`), the upstream HTTP connection is dropped immediately and a fail-closed `wait_idle` quiescence barrier verifies backend idleness and config parity before admitting new work. Any ambiguous failure or timeout permanently blocks admissions until verified recovery.
- **Control plane:** CLI and Windows tray share one supervisor via per-run authenticated Windows named pipes (`PID` + creation time + user + executable image verification). No shutdown or diagnostics control is exposed on the HTTP listener.

### Named route presets

Schema 1 accepts an optional `presets` array in `config/relay.json`. Each entry has a unique `id`, an optional `description` and a complete `routes` array. Every table must cover all role aliases and stay within the referenced profile contexts. If present, `default_preset` names a table identical to top-level `routes`. Existing configurations use top-level routes directly.

The scheduler resolves all pinned tables at startup. On Windows, `modelrelay preset list`, `use <id>` and `reset` share the verified local control plane with the tray's **Active Preset** selector. Operation 6 carries a length-prefixed UTF-8 ID (up to 128 bytes, zero for reset). Switching requires an idle, unblocked relay outside shutdown. The switch changes routing and capacity reporting in memory only. It leaves the resident alone until normal request admission and expires on restart.

With the relay stopped, `modelrelay preset set-default <id>` previews the change, requires `APPLY`, backs up the configuration and updates both the routes and their pin. Provider limits are compared against local receipts. Use `--sync-provider` to include one owned provider in the review. For older receipts without limits, first run an explicit provider update. Ambiguous ownership or drift blocks sync. If the provider commit fails, the command attempts a drift-checked configuration rollback.

For the versioning contract, see [`docs/versioning.md`](versioning.md) and [`CHANGELOG.md`](../CHANGELOG.md); for current CLI and tray companion operation, see [`docs/operator-cli.md`](operator-cli.md). Archived pre-reset specifications (`v3.3`, `v3.4`, `ui-tray-plan`) and historical reports live in [`docs/history/`](history/README.md) alongside [`DECISIONS.md`](../DECISIONS.md).

## Agentic benchmark boundaries

The benchmark crate stages disposable Git projects, hands execution to a native
host or CLI, and independently verifies the result. The pinned provider receives
the selected route limits through the public SDK and renders only workspace
configuration. The guided watcher uses MCP's own store key and verifies current
and archived state tuples, including batch identity and checksum. No application
session database participates. Matrices serialize runs across arms, reuse the
daemon's idle-only preset control and restore the original selection before
reporting partial or complete results.

The benchmark operator skill is opt-in. Global transactions use a separate
`operator-skill-state` receipt namespace. Project receipts retain the original
three-file ordering and optionally append the operator document. The same hash,
backup, batch guard, conflict and rollback checks protect both scopes.
