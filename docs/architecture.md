# Architecture & Public Contracts

## Boundary model

```mermaid
flowchart TD
 T["T3 Code (Skill Platform)"] --> O["OpenCode (Agentic Platform)"]
 O -->|"OpenAI-compatible HTTP/SSE"| P["ModelRelay proxy & scheduler"]
 O <-->|"MCP JSON-RPC 2.0 stdio"| MCP["modelrelay mcp (isolated child)"]
 MCP -.->|"Loopback GET /status (capacity)"| P
 U["CLI & Windows Tray"] -->|"Authenticated named pipe"| C["ModelRelay Supervisor"]
 C --> P
 C <-->|"Length-prefixed JSON IPC"| B["LM Studio backend plugin"]
 C -->|"Compiled monitor trait"| M["Windows hardware monitor"]
 U <-->|"Length-prefixed JSON IPC"| PR["Provider plugin (e.g. opencode)"]
 U <-->|"Length-prefixed JSON IPC"| SB["Skill binding plugin (e.g. t3-opencode)"]
 B -->|"Native WS lifecycle"| L["LM Studio"]
 P -->|"Direct loopback HTTP/SSE"| L
```

Core principles:
- **Strict separation of concerns:** Model identity, hardware profile, logical route, inference backend, agentic runtime (OpenCode), and skill platform (T3 Code) remain completely independent. Generic core (`crates/modelrelay-core/`, `crates/modelrelay-skills/`, `crates/modelrelay-cli/`) contains zero vendor/model/platform-specific schemas or paths.
- **Cross-platform crate & dependency hygiene:** Root `Cargo.toml` is a pure virtual Cargo workspace using `[workspace.dependencies]`. All OS-specific crates and Win32 API features are strictly isolated under `[target.'cfg(windows)'.dependencies]` (`modelrelay-tray` owns all GUI/Shell/GDI APIs; `modelrelay-plugin-sdk`, `modelrelay-monitor`, and `modelrelay-skills` have zero OS dependencies).
- **Typed `serde` contracts & shared plugin SDK (`crates/modelrelay-plugin-sdk`):** All production wire messages across host IPC, HTTP status/error responses, diagnostics JSONL, MCP JSON-RPC 2.0, and out-of-process plugins use typed `#[derive(Serialize, Deserialize)]` structs (zero hand-rolled `json!()`). Plugins share `modelrelay-plugin-sdk` for typed framing, manifest/handshake structs, and trait-based stdio runners (`ProviderPlugin` + `serve_provider`, `SkillBindingPlugin` + `serve_skill_binding`, `ObserverPlugin` + `serve_observer`).
- **Uniform pinned plugin contract:** Backend (`kind: "backend"`), provider (`kind: "provider"`), and skill binding (`kind: "skill_binding"`) plugins are independently compiled executables with `plugin.json` manifests (`schema: 1`, `host: 1`), explicit SHA-256 pinning (`pins.json`), reparse-point checks, and length-prefixed JSON stdio `hello` capability negotiation. `modelrelay discover` is strictly inert.
- **Lifecycle vs. inference split:** Backend plugins own native inspection and lifecycle operations (`lmstudio-backend` with capability `"lifecycle"`). Inference traffic goes directly from the Rust proxy to the verified loopback HTTP endpoint, preserving raw HTTP status, SSE bytes, tool IDs, reasoning deltas, and backpressure.
- **Decoupled MCP child (`modelrelay mcp`):** `crates/modelrelay-mcp` is a workspace library crate folded into `modelrelay-cli` with zero coupling into `modelrelay-core` scheduler/proxy internals. Each `modelrelay mcp` invocation runs as an isolated stdio child process, synchronizes via the OS-locked external store (`current.json`), and reads relay capacity solely over loopback `GET /status` (failing closed to `1`).
- **Fail-closed safety & content-free telemetry:** Ambiguous residency, uncertain cancellation, timeouts, or malformed frames permanently block admissions (`blocked = true`) until verified recovery. Prompts, responses, reasoning, tool arguments, permits, and credentials are never logged.

## Workspace layout

```text
Cargo.toml                           # Pure virtual workspace + [workspace.package] + [workspace.dependencies]
crates/
  modelrelay-core/                   # Core supervisor, proxy, scheduler, control pipe, diagnostics, recovery, plugin_host
  modelrelay-cli/                    # `modelrelay.exe` CLI binary + integration tests (`tests/acceptance.rs`)
  modelrelay-tray/                   # Windows tray host library + console-free `modelrelay-tray.exe` launcher (all GUI deps isolated here)
  modelrelay-mcp/                    # Decoupled stdio JSON-RPC 2.0 MCP server & workflow engine (7 static typed tools)
  modelrelay-skills/                 # Pure cross-platform v3.3 role renderer + embedded `templates/` (`*.md`, `routes.json`)
  modelrelay-plugin-sdk/             # Shared typed plugin contracts, length-prefixed framing & stdio trait runners
  modelrelay-monitor/                # Pure cross-platform hardware Monitor trait & numeric Sample contract
  modelrelay-monitor-windows/        # Windows CPU/RAM + optional NVML monitor implementation
plugins/                             # Independently built out-of-process plugins (own Cargo.toml, Cargo.lock, plugin.json)
  lmstudio-backend/                  # `lmstudio-backend`, `lmstudio-observer`, `--example lmstudio-fixture`
  opencode-provider/                 # OpenCode `provider` plugin (`providers.modelrelay`, `mcp.servers.modelrelay`, `.opencode/skills`)
  t3-opencode-binding/               # `t3-opencode` `skill_binding` plugin (T3 delegation + skill handshake)
tests/
  fixtures/                          # Consolidated test fixtures (`mock-backend/`, `skills-pilot/`, `http_request.rs`, synthetic peers)
  offline/                           # Deterministic offline regression suites (`mcp_contract.py`, `v33_acceptance.py`, etc.)
  desktop/                           # Job-free Windows desktop, control-pipe, deadline, concurrency, and tray suites
  opencode/                          # Opt-in OpenCode binary compatibility & skill delivery suites
benchmarks/                          # Standalone llama-server engine parameter benchmarks
resources/windows/                   # Shared Windows shell & tray icons / RC templates
tools/                               # Unified test runner (`test.ps1`) and Windows icon generator
```

## Proxy, scheduler & concurrency

- **HTTP endpoints (loopback only):** `GET /health`, `GET /status`, `GET /metrics`, `GET /v1/models`, `POST /v1/chat/completions`.
- **Single-model residency (`max_resident_profiles = 1`):** Only one profile is loaded at a time.
- **Qualified same-profile concurrency (`max_parallel: 1..=4`):** Opt-in profiles with `unified_kv_cache: true` allow concurrent same-profile requests to share the verified resident subject to conservative KV budgeting and a starvation-free drain barrier with bounded per-profile `switch_grace_ms` (`0..=15_000`). See [`docs/concurrency.md`](concurrency.md).
- **Request limits & isolation:** Serialized chat requests are capped at 8 MiB; per-slot cancellation drains disconnected upstream streams without disturbing siblings while blocking new admissions on any ambiguous failure.
- **Control plane:** CLI and Windows tray share one supervisor via per-run authenticated Windows named pipes (`PID` + creation time + user + executable image verification). No shutdown or diagnostics control is exposed on the HTTP listener.

For the active unified `v3.4` implementation plan, see [`docs/v34-plan.md`](v34-plan.md) (and [`docs/ui-tray-plan.md`](ui-tray-plan.md) for the locked `egui` UI spec). The archived `v3.3` plugin & MCP specification lives at [`docs/history/v33-plan.md`](history/v33-plan.md), alongside earlier proposals in [`docs/history/`](history/README.md) and [`DECISIONS.md`](../DECISIONS.md).
