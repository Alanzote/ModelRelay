# Architecture & Public Contracts

## Boundary model

```mermaid
flowchart TD
 T["T3 Code (Skill Platform)"] --> O["OpenCode (Agentic Platform)"]
 O -->|"OpenAI-compatible HTTP/SSE"| P["ModelRelay proxy & scheduler"]
 U["CLI & Windows Tray"] -->|"Authenticated named pipe"| C["ModelRelay Supervisor"]
 C --> P
 C <-->|"Length-prefixed JSON IPC"| B["LM Studio backend plugin"]
 C -->|"Compiled monitor trait"| M["Windows hardware monitor"]
 B -->|"Native WS lifecycle"| L["LM Studio"]
 P -->|"Direct loopback HTTP/SSE"| L
```

Core principles:
- **Strict separation of concerns:** Model identity, hardware profile, logical route, inference backend, agentic runtime (OpenCode), and skill platform (T3 Code) remain independent. Generic core (`src/`) contains no vendor/model-specific schemas.
- **Lifecycle vs. inference split:** Backend plugins run as independently compiled executables over length-prefixed JSON stdio IPC (`validate`, `inspect`, `load`, `unload`, `progress`). Inference traffic goes directly from the Rust proxy to the verified loopback HTTP endpoint, preserving raw HTTP status, SSE bytes, tool IDs, reasoning deltas, and backpressure.
- **Fail-closed safety:** Ambiguous residency, uncertain cancellation, timeouts, or malformed frames permanently block admissions (`blocked = true`) until verified recovery. No automatic replay, unowned model eviction, or external service shutdown.
- **Content-free telemetry:** Prompts, responses, reasoning, tool arguments, and credentials are never logged in core, diagnostics, or `modelrelay-agent`.

## Workspace layout

```text
src/                       # Core supervisor, proxy, scheduler, control pipe, CLI, tray, diagnostics, skills
contracts/
  monitor/                 # Public Rust Monitor trait & numeric Sample schema
  skills/                  # Compile-time role renderer & SHA-256 digests from roles/
plugins/
  lmstudio-backend/        # Independently built LM Studio WebSocket adapter + pinned SDK fixtures
  windows-monitor/         # Windows CPU/RAM + optional NVML hardware sampler
integrations/
  agent/                   # Standalone `modelrelay-agent` CLI (batch plans, scope/drift checks, permits)
  opencode/                # Reviewed OpenCode provider fragment
roles/                     # Modular v3.2 role fragments (architect, coordinator, developer, shared, dispatch, routes)
fixtures/mock-backend/     # Independently built mock plugin exercising the exact public backend contract
tests/
  acceptance.rs            # Rust integration tests
  fixtures/                # Shared synthetic HTTP/WS/desktop/OpenCode test peers
  offline/                 # Deterministic offline regression suites
  desktop/                 # Job-free Windows desktop, control-pipe, deadline, concurrency, and tray suites
  opencode/                # Opt-in OpenCode binary compatibility & skill delivery suites
benchmarks/                # Standalone llama-server engine parameter benchmarks
tools/                     # Unified test runner (`test.ps1`) and Windows icon generator
```

## Proxy, scheduler & concurrency

- **HTTP endpoints (loopback only):** `GET /health`, `GET /status`, `GET /metrics`, `GET /v1/models`, `POST /v1/chat/completions`.
- **Single-model residency (`max_resident_profiles = 1`):** Only one profile is loaded at a time.
- **Qualified same-profile concurrency (`max_parallel: 1..=4`):** Opt-in profiles with `unified_kv_cache: true` allow concurrent same-profile requests to share the verified resident subject to conservative KV budgeting and a starvation-free drain barrier with bounded per-profile `switch_grace_ms` (`0..=15_000`). See [`docs/concurrency.md`](concurrency.md).
- **Request limits & isolation:** Serialized chat requests are capped at 8 MiB; per-slot cancellation drains disconnected upstream streams without disturbing siblings while blocking new admissions on any ambiguous failure.
- **Control plane:** CLI and Windows tray share one supervisor via per-run authenticated Windows named pipes (`PID` + creation time + user + executable image verification). No shutdown or diagnostics control is exposed on the HTTP listener.

For early plugin framing/handshake details and historical design proposals, see [`docs/history/m1-m4/m2-contract.md`](history/m1-m4/m2-contract.md) and [`DECISIONS.md`](../DECISIONS.md).
