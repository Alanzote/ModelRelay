# Architecture and public plugin contracts

## Boundary model

```mermaid
flowchart TD
 T[T3 Code: Skill Platform] --> O[OpenCode: Agentic Platform]
 O -->|OpenAI compatible HTTP| P[ModelRelay proxy and FIFO scheduler]
 U[Tray and CLI] --> C[Core: profiles, configuration, supervision]
 C --> P
 C <-->|versioned local IPC| B[LM Studio backend plugin]
 C <-->|versioned local IPC| A[OpenCode agentic plugin]
 C <-->|versioned local IPC| S[T3 skill plugin]
 A --> O
 S --> T
 B -->|native lifecycle and service control| L[LM Studio]
 P -->|direct HTTP and SSE| L
```

T3 Code owns orchestration semantics and user-facing workflow; OpenCode owns coding agent runtime and provider registration; LM Studio owns inference. Core routes and supervises, not session planning. prior host historically combines both platform roles, so capability negotiation may allow one plugin to expose multiple interfaces later; no implementation now. T3 integration declares a dependency on a compatible OpenCode agentic integration (explicit instance/route binding), not a combined platform contract. Avoid requiring every Skill Platform to have identical tool APIs. Skill installation and provider registration are distinct transactions.

## Plugin design

The [decision record](../DECISIONS.md) defines the process boundary. The [M2 contract](m2-contract.md) specifies the implemented JSON formats, compatibility checks and fault behavior. The broader schemas and endpoint names below remain design proposals.

Drop a directory with manifest, independently compiled executable, optional schema and assets into `plugins/`. Discover without executing; require explicit enablement of new/untrusted plugins; validate manifest/path containment, duplicate IDs, kind, executable integrity, host/protocol compatibility and declared dependencies. First-party release bundles may be preapproved through installation consent. No DLL ABI dependency: Rust's native ABI is not stable; `abi_stable` and C ABI considered but process isolation/versioning and simpler updates favor executable plugins. No hot-unload promise; drain, stop owned child, replace, re-handshake. Process separation is crash isolation, not security sandbox.

Example manifest (illustrative):

```toml
[plugin]
id = "modelrelay.backend.lmstudio"
name = "LM Studio"
version = "0.1.0"
kind = "inference-backend"
protocol_version = 1
requires_host = ">=0.1.0, <0.2.0"
[entrypoint]
windows = "lmstudio-backend.exe"
[capabilities]
service_management = true
model_lifecycle = true
configuration_inspection = true
openai_chat_completions = true
```

Use length-bounded framed JSON over stdio (proposed simplest cross-language IPC); reserve stdout for protocol and stderr for sanitized logs. Specify framing, request IDs, success/error, timeouts, cancellation, handshake version range/capabilities, process exit and restart limits; negotiate supported features and reject incompatible versions before mutation. Do not automatically replay uncertain mutations after child failure. Reinspect actual backend before recovery. Avoid sending raw inference through IPC for HTTP-compatible backends. A future incompatible transport can negotiate another interface; not required now. Restrict endpoints to configured loopback unless user later explicitly authorizes other connectivity. Credentials local and redacted. Use protocol fixtures and a separately compiled synthetic plugin to demonstrate independence; no extra real adapters.

Proposed Rust SDK internal traits (wire schema, not Rust ABI; exact names may change):

| Contract | Operations / obligations |
|---|---|
| `InferenceBackend` | discover/probe/capabilities; start/stop/status service with ownership evidence; list downloaded/resident; validate profile; load with instance ID; inspect full effective config; unload specific instance; return verified inference endpoint/transport; await quiescence or explicit unknown/blocked |
| `AgenticPlatform` | discover/capabilities; render provider model registration from routes; plan/apply/verify/update/rollback/uninstall owned changes; report actual catalog and provider compatibility; optional lifecycle only where supported |
| `SkillPlatform` | discover/capabilities and compatible agentic platform bindings; render role instructions/skills from shared contracts; plan/apply/verify/update/rollback/uninstall; native orchestration feature discovery, user-assisted checks when required; no invented host session RPC |

Common types: PluginInfo/Capabilities, typed errors with retry safety, versioned ProfileSpec (opaque adapter config), ValidatedProfile/fingerprint, ResidentInstance with real identity and actual config, EndpointDescriptor, ServiceStatus/Ownership, IntegrationPlan (exact before/after hashes, consent/conflicts), IntegrationReceipt, VerificationReport. Stop/unload/rollback require ownership and expected current state. `awaitQuiescent` is a contract, not a claim LM Studio exposes such an API. Unknown activity blocks switching until safely recovered. Platform plugin may return pending approval or manual verification; never report staged instructions as installed. Generic core should depend only on protocol/ports, not concrete adapter crates.

## Registry and configuration

Versioned TOML or JSON manifest, validated at runtime; explicit migration and local overrides. Resolve paths relative to manifest, reject escapes/unknown versions/invalid caps. Distinguish stable logical route, profile ID, physical model key, backend instance, role binding. Fingerprint full intended backend config, model identity and relevant runtime identity. Multiple roles may share one route; Coordinator and Developer do. If multiple routes share identical physical profile, reuse only if verified; simplest initial restriction one route per profile is acceptable. Keep old route IDs `qwen-architect` and `qwen-developer` for compatibility during migration; preferred new logical names `modelrelay-architect` and `modelrelay-developer` only via explicit coordinated migration. Generic role templates use configured bindings, not hardcoded family or context. OpenCode model ID is provider/route, e.g. `modelrelay/qwen-developer`.

Example configuration semantics (not implemented schema): backend plugin instance `lmstudio-local`, loopback HTTP 1234 and native WS 1234; proxy 1236; OpenCode provider `modelrelay`; T3 binds to installed OpenCode instance; Architect route qwen-architect -> profile q6-512k; Coordinator/Developer -> qwen-developer -> q6-64k; output cap 32768; reasoning effort high initially for OpenCode; saved budget 8192. Preset supplies exact JSON references. Model-dependent capabilities explicit. New models require profile qualification and tool tests, not changes to core or role logic. Do not advertise unavailable vision/reasoning levels. Profile reduction does not compact existing context: separate threads until native context management verified.

## Proxy and scheduler

The [M3 simulation](m3-simulation.md) uses one FIFO queue and one exclusive permit across all routes. The next admitted request determines the profile. The historical [scripted batch](consolidated-qualification-batch.md) preselected each resident. Native integration still needs its own evidence for the transitions below.

| State | What allows the next step |
|---|---|
| Offline or reconnecting | Probe capabilities and reconcile live residency. Discard stale authority on lost continuity. |
| Empty or verified resident | Select the oldest valid waiter. Remove canceled waiters before any backend work. Reinspect the request's target and actual resident. |
| Switching | Verify ownership and quiescence before unloading. Confirm empty, load the requested profile and verify identity and full configuration. Skip switching on verified reuse. |
| Serving | Allow one upstream inference. Hold the permit across the entire stream, backpressure and downstream completion. |
| Verifying completion | Establish completion and quiescence for the same work and instance before admitting another request. |
| Blocked | Reject new work with a safe reason. Preserve the last verified observation separately from present uncertainty. Require explicit reconciliation before resuming. |

Ambiguity from any state leads to Blocked. The active disconnect experiment intentionally ends there. A process-local binding or random correlation value cannot prove backend generation. The proposed [drain investigation](../DECISIONS.md) has no release authority.

Endpoints `GET /health`, `/status`, `/metrics`, `/v1/models`, `POST /v1/chat/completions`. Catalog lists configured routes even when backend offline, readiness separate. No unknown route auto-load. Forward request JSON including unknown keys, tools, tool-choice, reasoning, usage and output limits; rewrite only validated model routing and explicit policy, preserve smaller caller limits. Raw upstream HTTP status and SSE bytes/backpressure; no model-specific reasoning reconstruction. Strip hop-by-hop headers. Bound body, queue, timeouts. FIFO across routes; verify actual resident config/identity; unload owned old instance, await completion, load and inspect target before inference. Hold gate through response lifetime; cancel queued request without loading, abort active request and establish idle before release; if not provable, block. Handle disconnect/restart by invalidating cached state and reinspection, no replay. Single instance/process lock per backend; direct clients bypass proxy, disclose limitation and require exclusive managed use for switching. Unknown/multiple residents: refuse, ask operator to resolve. Adopt known existing profile only with explicit policy/verification.

Metrics and logs: request received/selected/start/end/fail/cancel; route, fingerprint, safe error class, queue/switch/inference/end-to-end durations, initialLoad/profileTransition/reloadSameProfile/adoption separately. No prompt, response, tool args, secrets. First byte not necessarily first token. Counter baseline/delta and active/queued invariants; rotating logs. Do not infer agent dependencies from inference traffic. Native terminal handoff is preferred over proxy priority/grace-window/batch lock; scheduler changes only if real evidence warrants.

## Suggested workspace

```
crates/{core,protocol,plugin-sdk,plugin-host,proxy,cli,desktop}/
plugins/{lmstudio-backend,opencode-agentic,t3-skill}/
contracts/  presets/  tests/{unit,integration,acceptance}/
packaging/  docs/  reference/
```

Start small; split crates when useful, no premature giant workspace. CLI/tray share one supervisor and config state. Plugin contract version independent of application and plugin release version. Future model/backends are extension goals, not tested functionality.
