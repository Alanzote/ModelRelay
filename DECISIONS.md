# Architecture decisions

## Developer Combo B, Architect `512K` MTP optimization & compaction mitigation | 2026-12-25

Live evidence from pilot project batch **S38** (`86.3 min`, `119` requests, `8` clean compactions with `0` truncations) showed Developer thrashing on repeated post-compaction full-file re-reads (`55k–65k` tokens per reset), while live Taskboard `B1` diagnostics (`session-6.jsonl`) showed unoptimized Architect decoding at `45.1 t/s` vs `72.2 t/s` on Combo B Developer.

- **Developer skill discipline (`crates/modelrelay-skills/templates/developer.md`):** Instruct Developer to use bounded range reads on large files, keep concise external scratch working notes (`notes.md`) across context loss so post-compaction resume avoids full-file re-reads, edit incrementally, and verify intricate offset/index arithmetic via short side-effect-free scripts rather than multi-turn prose loops.
- **Keep shared `settings.prediction` aligned to LM Studio's per-model defaults (`budgetTokens: 8192`, `cpuThreads: 12`) and preserve Architect reasoning:** Live `loadModel` verification showed LM Studio does not accept per-load prediction overrides (`getBasePredictionConfig` always returns the shared per-model defaults), while `llm.load.llama.cpuThreadPoolSize = 8` controls `--threads 8` on `llama-server`. Keep `preserve_thinking` enabled on Architect (`524K` context) to preserve cross-turn Q&A deliberation and interactive KV-cache reuse.
- **OpenCode `compaction.background = false`:** Disable speculative background compaction on local single-GPU hardware so unused/discarded background summaries never consume GPU inference or contend with a second Developer slot.
- **Developer Combo B (`256K / p2 / 21/41 / --load-mode none / --no-mmproj / draftMtp`):** Directly measured GPU sweeps on `llama.cpp 2.90.0 CUDA 11` (RTX 4090) proved `draft-mtp` (`draft-max=3`, `+71%` decode), `--load-mode none` (`-44%` load, `+22%` prefill), `--no-mmproj` (`-1,991 MiB` VRAM), and `8` CPU threads (beating `10` and `12`). Combined Combo B (`262,144` context, `21/41` CPU expert layers, `tryMmap: false`, `keepModelInMemory: false`, `draftMtp: true`, `draftDspark: false`, `argumentsOverride` disabling `--mmproj` + adding `--no-mmproj`, `cpuThreadPoolSize: 8`, `input_limit: 245,760` → `~208.9K` OpenCode trigger) ran at `7.67 s` load, `22,402 MiB` VRAM (`2,162 MiB` free), `3,740.6 t/s` prefill, and `103.21 t/s` decode (`+53%`), and passed live Taskboard `B1` (`86/86` ok, `8.39 s` load, `72.2 t/s` live gen, `75.6%` median MTP acceptance, `0` compactions).
- **Architect `512K` optimization (`512K / p1 / 31/41 / --load-mode none / mmproj ON / draftMtp`):** Preserve `mmproj-F32.gguf` on Architect so image viewing stays intact, while applying `--load-mode none` (`tryMmap: false`, `keepModelInMemory: false`) and `draftMtp: true` (`draftDspark: false`). Directly measured GPU sweep on `2.90.0 CUDA 11` improved `512K / cpu31` load `13.78 → 9.74 s` (`-29%`), 64K prefill `2,183 → 2,832 t/s` (`+30%`), and decode `48.5 → 70.6–72.4 t/s` (`+46–49%`) at `23,067 MiB` VRAM (`1,497 MiB` free). Admitted strictly fail-closed in `plugins/lmstudio-backend/src/native/live_adapter.rs` alongside benchmarked `512K / 33/41` (`21,389 MiB`) and `384K / 27/41` (`22,663 MiB`, `78.7–81.8 t/s`) while rejecting WDDM-spilling splits (`512K / 29/41`) and `--no-mmproj` on Architect.

## ModelRelay `v3.4` offline implementation details (CPs 1–7) | 2026-12-24

Completed Phases 1–6 of the unified `v3.4` plan ([docs/v34-plan.md](docs/v34-plan.md)) with the following concrete engineering choices locked into code:

- **Direct `winit` + `egui_glow` + `glutin` lazy window host (replacing `eframe`):** During the Mandatory Windows Event-Loop Validation Gate, `eframe 0.33.3` exhibited two structural tray-app defects on Windows: (1) `epi_integration::post_rendering` unconditionally called `window.set_visible(true)` after frame 1 (opening an empty window despite `.with_visible(false)`), and (2) once the root window was hidden, Windows stopped delivering `WM_PAINT` to `RedrawWindow(..., RDW_INTERNALPAINT)`, permanently starving `App::update()`. Replaced `eframe` in `crates/modelrelay-tray` with a direct `winit` (`ApplicationHandler<AppEvent>`) + `egui_glow` + `glutin` host (using the exact cached crate versions, zero new external crates) that starts with **zero** windows and **zero** GL contexts, wakes via `EventLoopProxy::send_event`, creates/destroys the popover and main windows lazily on demand, deduplicates `NOTIFYICON_VERSION_4` click messages (`NIN_SELECT | NIN_KEYSELECT` + `WM_CONTEXTMENU` only, with a 400 ms post-double-click guard), and releases the Win32 `SHARED` mutex before calling `Shell_NotifyIconW` or waking the event loop. Automated `cargo tree -p modelrelay-cli --offline` verification in `tools/test.ps1` continues to enforce zero GUI/tray crate dependencies on `modelrelay.exe`.
- **Binary resource & tray host swap:** Moved `tray.rc` (5 tray state icons at 7 sizes) and tray hosting out of `modelrelay.exe` into standalone `modelrelay-tray.exe` (`FileDescription: "ModelRelay tray companion"`). `modelrelay tray [--port PORT]` spawns sibling `modelrelay-tray.exe` detached with `CREATE_BREAKAWAY_FROM_JOB` and treats exit code `0` on an existing single-instance wake as clean success.
- **Worktree parallel writers (`maxConcurrentWriters: 2`) gated behind Phase 3a recovery:** Unlocked `maxConcurrentWriters = route.max_parallel.min(2)` on verified `max_parallel >= 2` only after landing Architect-only `mr_close(action: "amend_scope")`, Coordinator-only `mr_activate_wave(action: "replace_pre_ready")`, and validate-all-before-mutate error aggregation (fixing premature batch blocking on recoverable `mr_settle` receipt errors). Common-repo external store resolution shares one `agent-v3/<hash(P)>/` store across `P`, `W1`, and `W2`; Wave 2+ after uncommitted settled edits uses opt-in `mr_submit(action: "sync_worktree")`; `mr_settle` defaults to `cleanup_worktree: false` (preserving host-owned worktrees) with opt-in `true` and non-destructive `reader_active` refusal.
- **Platform plugin `t3-code` replacing `t3-opencode-binding`:** Retired `plugins/t3-opencode-binding` in favor of `plugins/t3-code` (`kind: "platform"`, capabilities `["skill_binding", "mcp_config"]`, `McpDeliveryMode::GuidedManual`) over `serve_integration`, preserving seamless upgrade and 1-step rollback from existing `v3.3` (`t3-opencode`) and `v3.2` skill receipts.
- **Structured JSONL operator logs (`logs/operator-*.jsonl`):** Replaced root `operator-<ms>-<pid>.log` files with typed, content-free JSONL records (`schema: 1`, UTC ISO-8601 `ts`, `4 MiB` rotation capped at `4` per run, startup retention `<= 16` regular files, file/line-only panic hook) and shared bounded read-only inspection (`modelrelay logs` CLI and Diagnostics UI tab, rejecting reparse points and files `> 16 MiB`).

## Operator preset owns provider route limits | 2026-12-24

Supersedes the fixed Developer preset below and the proposed v3.4 fallback. Provider rendering requires the negotiated `provider_routes` capability. The CLI reads the verified operator preset and rechecks its digest after consent. The public SDK carries route aliases, resolved profile contexts, optional route `input_limit` and route `output_cap`. The plugin maps these to its platform schema. Missing or invalid route lists fail closed during rendering. Removal and recovery stay available without a valid preset.

An omitted `input_limit` leaves the client input limit unset. The Developer value 114,688 is an explicit operator choice. It does not change proxy admission or backend allocation. See [model limits](docs/platforms.md#model-limits).

## Earlier Developer compaction in the OpenCode provider | 2026-12-24

Both S31 Developer summary failures ended at 131,071 tokens with backend truncation. Set the OpenCode Developer preset's `limit.input` to 114,688 while retaining 131,072 context and 16,384 output. With OpenCode 2.6.7's default 15% buffer, the calculated trigger moves from 111,412 to 97,485 tokens. Large tool results can still overshoot it. Keep Architect, shared compaction settings, relay limits and backend allocation unchanged. The preset lives in the provider plugin and applies through provider install or update.

## Locked cross-platform `egui` tray & desktop companion plan, `modelrelay-ops`, active-batch guard & opt-in remote backend | 2026-12-23

Lock the architecture and UX specification in [docs/ui-tray-plan.md](docs/ui-tray-plan.md) before writing code (decoupled from `v3.4` worktree-isolated parallel writers):

- **Lean headless `modelrelay.exe` + dedicated `modelrelay-tray.exe`:** Keep `modelrelay.exe` completely free of `egui`/graphics/windowing dependencies (`modelrelay tray` spawns `modelrelay-tray.exe` detached with job-breakaway). Build `modelrelay-tray.exe` from cross-platform workspace crates: `modelrelay-ops` (shared CLI/UI transactional engine), `modelrelay-tray-platform` (OS-agnostic tray/instance/theme/picker traits), `modelrelay-tray-windows` (Windows `Shell_NotifyIconW` / `TaskbarCreated` / single-instance wake / job-breakaway implementation, leaving macOS/Linux behind the same traits), and `modelrelay-ui` (pure `egui` views and headless-testable state machine).
- **Sleeping `eframe` + `glow` host with unified `egui` tray popover:** Use `eframe` with `glow` (already present in the local Cargo cache) to keep GPU VRAM overhead minimal on local-AI workstations and maintain zero idle redraws when hidden. Both left- and right-click on the tray icon open a compact borderless `egui` popover (status card, phase/load progress bar, blocked banner, `Start`/`Stop`/`Restart`, contextual Diagnostics strip, async Projects badge, quick nav, `Quit tray (leaves relay running)`); double-click or a second launch focuses the single tabbed main companion window (`Overview`, `Projects`, `Settings`, `Diagnostics`, plus `Initial Setup` wizard mode when unconfigured). Store cosmetic UI prefs (`theme`, window size) in a tiny unpinned `config/ui.json` ignored by the relay.
- **Opt-in remote backend (`allow_remote_backend`) with pinned `SocketAddr`:** Keep the proxy listener strictly `127.0.0.1` and backend endpoints loopback by default. Allow non-loopback backend endpoints only behind explicit `allow_remote_backend: true` in `config/pins.json`, keeping `relay.json` pinned to `SocketAddr` (with an optional UI "Resolve hostname → IP" helper), displaying an unencrypted-LAN/VPN warning, and automatically disabling local `desktop` launch/close.
- **Declarative plugin settings, capability routing & safe MCP delivery without vendor hardcoding:** Keep `kind: "backend"` strictly segregated for hardware lifecycle while routing non-backend integration plugins by capabilities (`provider`, `mcp_config`, `skills_layout`, `skill_binding`, `settings_schema`), allowing optional `kind: "platform"` for multi-capability host plugins (e.g., `t3-code` advertising both `skill_binding` and `mcp_config`) and allowing `modelrelay provider` (optionally aliased as `integration`) to target any pinned non-backend plugin with `provider` or `mcp_config`. Extend `modelrelay-plugin-sdk` with composable `serve_integration`, `McpDeliveryMode::{ManagedFile, GuidedManual}` (so platforms without a sanctioned external MCP config file render copyable guided instructions without ever touching private app databases), capability-gated `settings_schema`, read-only `discover_models`, `starter_presets`, and optional provider `routes` (context/output caps). In Setup Step 3 and Settings Section 3 (*Integrations: Providers & MCP*), separate LLM Provider selection from single-owner MCP Registration (auto-scoping `opencode` to `target: provider` when a shared host owns MCP, plus a non-blocking duplicate-MCP advisory), display capability chips in *Plugins & Pins*, and enforce stopped-relay apply safety with timestamped backups and 1-step config rollback.
- **Zero-DB Projects manager & strict fail-closed active-batch guard:** Auto-discover managed projects directly from `<install-dir>/skill-state/` receipts + native folder picker (`rfd`), with 2-click inline confirmation (file/SHA-256 summary, no typing `APPLY`). Build a strict fail-closed `agent-v3` active-batch guard into shared `modelrelay-ops` so both `modelrelay skills` CLI and the Projects UI block write transactions on unclosed or corrupt batches while allowing read-only `plan`/`status`.
- **Mandatory Windows event-loop validation gate:** Sequence delivery across 4 gated phases — (1) `modelrelay-ops` + active-batch guard + `allow_remote_backend`, (2) SDK & plugin RPCs, (3) cross-platform crate split + Windows `eframe`/`glow`/popover event-loop verification gate before full screens, and (4) complete `egui` surfaces & acceptance suites.

## Unified `config/` + `plugins/` operator layout & `v3.2` store checksum compatibility | 2026-12-23

- **Clean `config/` + single `plugins/` layout for installed operator packages:** Replaced the legacy `live/` bundle (`live/relay.json`, `live/pins.json`, `live/plugins/<backend>/`) with two clearly separated top-level directories beside `modelrelay.exe`: `config/` (`config/relay.json` + `config/pins.json` holding `relay_sha256` and optional `desktop` policy) and `plugins/` (`plugins/pins.json` pinning all enabled `backend`, `provider`, and `skill_binding` plugins alongside `plugins/<id>/`). `crates/modelrelay-core/src/live.rs` loads the live backend plugin from `<install>/plugins/<id>/`, verifies it against `<install>/plugins/pins.json` (`kind == "backend"`, matching `manifest_sha256` and `executable_sha256` against `config/relay.json`, capability `"lifecycle"`), and file-pins both `config/pins.json` and `plugins/pins.json` into the launch digest passed to `__operator`. Disposable simulations (`modelrelay start <sim-dir>`) continue to use `<sim-dir>/plugins/` via `Supervisor::open`.
- **Canonical `v3.2` store compatibility in `modelrelay-mcp`:** Preserved `#[serde(default, skip_serializing_if = "std::ops::Not::not")] pub v31: bool` on `Record` (always `false` / omitted on new `v3.3` records) and ordered `Finding` fields alphabetically (`code`, `name`, `op`, `path`, `reason`, `seconds`, `severity`) to match `v3.2`'s `serde_json::Value` key order so in-progress `v3.2` batches (e.g., pilot project `S24`) load under `v3.3` `modelrelay mcp` with exact checksum parity and zero manual store edits.

## Typed `serde` contracts & shared `modelrelay-plugin-sdk` | 2026-12-23

Eliminated hand-constructed `serde_json::json!()` across all production code in `crates/` and `plugins/`, replacing it with explicit `#[derive(Serialize, Deserialize)]` structs and a shared, zero-OS-dependency plugin SDK crate (`crates/modelrelay-plugin-sdk`):

- **Shared plugin contracts & transport runners (`crates/modelrelay-plugin-sdk`):** Centralizes length-prefixed JSON framing (`framing`), manifest/pinning schemas (`manifest`), and typed plugin RPC contracts (`backend`, `provider`, `skill_binding`) shared directly by both the host (`modelrelay-core`, `modelrelay-cli`) and out-of-process plugins (`plugins/lmstudio-backend`, `plugins/opencode-provider`, `plugins/t3-opencode-binding`). Exposes trait-based plugin bases (`ProviderPlugin` + `serve_provider`, `SkillBindingPlugin` + `serve_skill_binding`, `ObserverPlugin` + `serve_observer`) so plugins implement typed Rust methods and delegate framing, `hello` negotiation, and error/result encoding to the SDK.
- **Typed serialization across core, MCP, and backend wire:** Replaced all manual JSON assembly in HTTP proxy replies (`modelrelay-core/src/proxy.rs`), scheduler status/capacity payloads (`scheduler.rs`), diagnostics JSONL records (`diagnostics.rs`), role routes (`modelrelay-skills`), LM Studio WS RPC/channel frames (`plugins/lmstudio-backend/src/native/{wire.rs,lifecycle.rs}`), and the entire MCP server & workflow engine (`crates/modelrelay-mcp/src/{capacity.rs,contract.rs,engine.rs,mcp.rs}`). Compile-time struct definitions (`ReviewRecord` omitting `permit_digest`/`before`/`after`; `DispatchBrief` omitting `permit` and redundant `assignment`/`skillHash`) enforce redaction and payload compactness statically (`roleRoutes` once at top-level of `mr_status`; compact `capacityVerified` on `mr_activate_wave` instead of repeating the full `capacity` tree). Preserved the clean `Taskboard` pilot baseline in `benchmarks/taskboard/` for repeatable cross-version T3 Code benchmarking.

## Clean virtual Cargo workspace & cross-platform crate boundaries (`crates/`) | 2026-12-23

Reorganized the repository into a pure virtual Cargo workspace under `crates/` with centralized `[workspace.package]` and `[workspace.dependencies]` in root `Cargo.toml`, isolating OS-specific dependencies strictly under `[target.'cfg(windows)'.dependencies]`:

- **Dedicated crates under `crates/`:** Split monolithic root `src/` into `crates/modelrelay-core` (proxy, scheduler, supervisor, IPC, diagnostics, recovery, plugin host — zero GUI/Shell/GDI/CLI deps), `crates/modelrelay-cli` (`modelrelay.exe` binary + `tests/acceptance.rs`), and `crates/modelrelay-tray` (Windows tray host library + console-free `modelrelay-tray.exe` launcher, owning all `Win32_UI_Shell`/`Win32_Graphics_Gdi` deps with clean `#[cfg(not(windows))]` stubs). Renamed and relocated `integrations/agent` → `crates/modelrelay-mcp`, `contracts/monitor` → `crates/modelrelay-monitor`, `plugins/windows-monitor` → `crates/modelrelay-monitor-windows`, and `contracts/skills` + `roles/` → `crates/modelrelay-skills` (with role templates and `routes.json` co-located in `crates/modelrelay-skills/templates/`).
- **Clean top-level separation:** `plugins/` now holds exclusively independently compiled out-of-process plugins (`lmstudio-backend`, `opencode-provider`, `t3-opencode-binding`), and `tests/fixtures/` consolidates all test fixtures (including `mock-backend/`, `skills-pilot/`, and `http_request.rs`).

## `v3.3` implementation refinements (pure `modelrelay mcp`, pinned `provider`/`skill_binding` plugins, fail-closed skill receipts) | 2026-12-23

During `v3.3` offline implementation ([docs/history/v33-plan.md](docs/history/v33-plan.md)), refined two implementation details under the locked 4-pillar architecture:

- **Pure stdio MCP replacement (no legacy `modelrelay-agent` CLI fallback):** Per explicit user direction ("no need to keep backwards compatibility to old `modelrelay-agent` commands; completely replacing it with a proper stdio mcp"), retired `modelrelay-agent.exe`, legacy `modelrelay agent` CLI subcommands, historical `v3-alpha6`/`v3.1` hash fallback constants, and `src/agent_install.rs`. `modelrelay mcp` is now the sole agent workflow interface (strict JSON-RPC 2.0 stdio, 7 static typed tools, role scoping, multi-project roots), keeping `integrations/agent` lean (zero `clap` dependency) and requiring either a verified project skill receipt or an explicit `skill_hash` on `mr_activate_wave` (failing closed with `skill_not_installed`).
- **Uniform out-of-process pinned plugin contract for `provider` and `skill_binding`:** Implemented `plugins/opencode-provider` (`kind: "provider"`, `id: "opencode"`, owning `providers.modelrelay`, `mcp.servers.modelrelay`, and `.opencode/skills`) and `plugins/t3-opencode-binding` (`kind: "skill_binding"`, `id: "t3-opencode"`, owning T3 delegation & skill handshake) as independently compiled executables speaking the same length-prefixed JSON stdio `hello` contract and explicit SHA-256 pinning (`plugins/pins.json`) as backend plugins, verified with `src/plugin_host.rs` and `src/provider.rs`. Confirmed `opencode.json` local MCP schema (`mcp.servers.modelrelay = {"type": "local", "command": ["<abs-path>", "mcp"]}`) directly against local OpenCode `v2.6.7` in an isolated temp home, stripping Windows `\\?\` verbatim prefixes before writing config commands.

## Locked `v3.3` direction (unified `modelrelay mcp` & full plugin decoupling) and `v3.4` worktree writers | 2026-12-23

Lock the `v3.3` architecture scope before implementation and defer worktree-isolated parallel writers to `v3.4` (open for additional features) so new worktree capabilities land cleanly on top of the typed MCP contract instead of extending the legacy shell CLI twice:

- **Single binary with strict library boundary (`modelrelay mcp` + `modelrelay agent`):** Fold `integrations/agent` into `modelrelay.exe` as a decoupled workspace library crate (zero direct coupling into `src/scheduler.rs` or `src/proxy.rs`; relay capacity remains read strictly over loopback `GET /status`). Expose a stdio JSON-RPC 2.0 server (`modelrelay mcp`, spawned as an isolated child process independent of the running hardware daemon) with a compact, static, KV-cache-friendly typed tool surface (`mr_status`, `mr_plan`, `mr_activate_wave`, `mr_submit`, `mr_settle`, `mr_review`, `mr_close`), preserving worker-vs-dispatcher permit boundaries, multi-project root resolution, and optional `--role` filtering. Provide a `clap`-backed `modelrelay agent ...` fallback for scripts/humans, retire standalone `modelrelay-agent.exe` and `src/agent_install.rs`, and update role skills to MCP-native `v3.3` contracts.
- **Clean LM Studio backend plugin packaging:** Promote the live LM Studio lifecycle adapter out of `--example native-live` into the primary `[[bin]]` `lmstudio-backend.exe` (`id: "lmstudio"`, capability `"lifecycle"`, staged under `plugins/<plugin-id>/` rather than hardcoded `plugins/native/`). Keep the read-only observation adapter (`lmstudio-observer`) and offline test stub (`lmstudio-fixture`) in separate binaries to preserve compiled-out zero-mutation guarantees without misleading `native-live`/`qualification` naming.
- **Dedicated OpenCode `provider` plugin:** Extract every OpenCode-specific concern — `opencode.json` provider fragment, reversible `opencode.json` MCP server setup (plan/status/install/update/uninstall/rollback with SHA-256 ownership receipts, backups, and conflict detection, verified against pinned OpenCode), and `.opencode/skills/` path layout — into its own decoupled `provider` plugin so core contains zero OpenCode schemas or paths.
- **Pluggable skill platform bindings (`--binding`):** Move all T3 Code delegation details (`orchestrator_capabilities`, `delegate_task`, `task_status`, and skill-load handshake) out of generic `roles/dispatch.md` and compile-time `contracts/skills` into an explicit skill binding plugin (`t3-opencode`) passed via `--binding` on `modelrelay skills install`. Core roles remain platform-agnostic so future agentic or skill platforms can be added or swapped cleanly.
- **`v3.4` (open):** Defer worktree-isolated parallel writers (`maxConcurrentWriters: 2` pairing native `delegate_task` `isolation: "worktree"` with per-worktree verification and fail-closed integration) to `v3.4` on top of `modelrelay mcp`.

## Calibrated KV prompt reservation, tool-call generation window, Coordinator route clarity & Architect switch grace | 2026-12-23

Following analysis of live v3.1/v3.2 pilot project sessions (`session-2`–`session-4`, 960 requests) and the `16,384` Developer `output_cap` increase:

- **Calibrated ingress KV reservation (`2.5 bytes/token`):** Replace the `1 token / ingress byte` prompt estimator in [src/proxy.rs](src/proxy.rs) with `(request_bytes * 2).div_ceil(5) + 32 * messages` (still ~25% more conservative than the `3.12 bytes/token` worst-case floor measured across 357 live Developer turns and ~14% above the `2.85 bytes/token` dense-code live test). This eliminates false `kv_budget` single-slot clamping while preserving fail-closed unified-KV admission across two concurrent Developer slots with `16,384` output caps.
- **Tool-call generation window in diagnostics:** Advance `Trace.last` (and private `first_tool`, keeping the JSONL schema unchanged) on `tool_calls`, `function_call`, and `refusal` SSE deltas in [src/diagnostics.rs](src/diagnostics.rs) so `estimated_generation_tps` spans the full generation duration on tool-call turns instead of freezing at the end of reasoning.
- **Explicit Coordinator route visibility:** Document directly in [roles/architect.md](roles/architect.md) and [integrations/agent/src/help.json](integrations/agent/src/help.json) that `modelrelay-coordinator` is a role skill dispatched onto `modelrelay/developer` (or `modelrelay/architect` for research), never a separate `modelrelay/coordinator` route, and expose `roleRoutes` from embedded `roles/routes.json` on `AG capacity` responses.
- **Asymmetric `architect.switch_grace_ms = 2000`:** Enable a bounded 2-second switch grace on the live `architect` profile (`developer` remains `1500 ms`) to prevent sub-second post-dispatch reloads of the large `524K` Architect resident without introducing starvation.

## Per-route output caps aligned with OpenCode provider limits | 2026-12-22

Align ModelRelay's per-route `output_cap` (hardware/route authority in `relay.json`) with OpenCode's declared `limit.output` so clients and proxy never disagree and silent clamping does not surprise high-reasoning turns:

- **`architect` (`524,288` context, `max_parallel = 1`):** `32,768` output tokens (serial profile with large context; zero concurrency cost).
- **`developer` (`131,072` context, `max_parallel = 2`):** `16,384` output tokens (doubles headroom over `8,192` for `reasoning_effort: high` and multi-file edits while keeping combined 2-slot output reservation to `32,768`, leaving `~97K` unified KV for two overlapping prompts).
- Update [integrations/opencode/provider-fragment.json](integrations/opencode/provider-fragment.json) and OpenCode acceptance expectations to mirror `architect: 32768` and `developer: 16384`. Apply live `local/operator/live/relay.json` (+ `pins.json`) and user `opencode.json` updates only between closed batches while the operator is stopped, with backups and SHA-256 verification.

## Content-free blocked-state diagnostics and visualization | 2026-12-22

Following a live pilot project incident where live prediction config drift (`llm.prediction.repeatPenalty` added during streaming) tripped `QuiescenceUnverified` without surfacing which verification step failed, extend the generic IPC and status contracts to carry bounded, content-free failure causes end to end:

- **Generic optional IPC `Failure.detail`:** Allow backend plugins to attach an optional `detail` string on `{"id": N, "error": "rejected", "detail": "..."}` while omitting `"detail"` whenever absent so existing wire checks (`{"id": N, "error": "rejected"}`) remain exact. The host (`src/ipc.rs`) sanitizes `detail` defensively to single-line printable ASCII capped at 240 bytes without changing `Error`'s `Copy`/`Eq` contract or hardcoding vendor schemas in `src/`.
- **Key-only config drift & content-free causes:** In `plugins/lmstudio-backend`, report structural failure causes (resident disappearance/change category, resident count, sanitized `[A-Za-z0-9_-]` processing status token + numeric queue count, and load/prediction config drift with field counts and sanitized `extra`/`missing`/`changed` key names) while excluding config values, prompt/response text, tool arguments, credentials, raw backend error messages, instance references, model keys, and guest identifiers.
- **Backward-compatible status & actionable UX:** Add `blocked_detail: Option<String>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) to `control::Status` and `Metrics`, append sanitized detail to `operator-*.log` `blocked_<Reason>` entries, return standard OpenAI-compatible `{"error":{"message":...,"type":...,"param":null,"code":...}}` JSON on HTTP `502`/`503` blocked/draining/queue-full rejections (matching `reject()` so OpenCode and T3 Code surface the reason, cause, and recovery steps directly), and render shared vendor-neutral `BlockReason` labels, explanations, causes, and recovery steps in `modelrelay status`, `modelrelay watch`, and `modelrelay-tray` (UTF-16-bounded tooltip, grayed menu rows keeping `&Details — Blocked` intact, and Details dialog).

## v3.2 repository cleanup, embedded skills bundle & CLI consolidation | 2026-12-22

Following deployment of `v3.2` to pilot project (the sole active project), consolidate disconnected tools, tests, and documentation while preserving all historical evidence:

- **Compile-time embedded role bundle (`contracts/skills`):** Render the active modular role fragments in `roles/` into self-contained `modelrelay-{architect,coordinator,developer}/SKILL.md` files and compute their SHA-256 digests directly in Rust at build time, shared by both `modelrelay` (`src/skills.rs`) and `modelrelay-agent` (`integrations/agent`). This eliminates all 17 `tools/render_roles*.py` scripts, adjacent `skills-vX/` staging folders, manual 4-place SHA-256 updates, the 52 hardcoded historical hash constants, and `--alpha`/`--v3-1`/`--v3-2` flags. Retain full transactional safety (external receipts, `APPLY` consent, drift/link refusal, `pending.json` crash lock, 1-step rollback) using self-consistent receipt verification (`sha256(text) == sha256`) so existing pilot project receipts remain valid without a hardcoded version museum.
- **Retire `modelrelay-verify`, `spikes/`, and superseded one-off harnesses:** Move the 5 pinned LM Studio SDK fixtures into `plugins/lmstudio-backend/fixtures/` so product code has zero dependency on `spikes/`. Preserve the full pre-cleanup tree at annotated Git tag `archive/pre-v32-cleanup`, then remove `spikes/`, legacy `modelrelay-verify` (renaming `integrations/verifier` → `integrations/agent`), dead M4/v1 manual verifiers/port-bridge scripts, one-off pilots (`timing_pilot`, `alpha_pilot`, `alpha_native_fixture`, `cancel_queue`, `cancel_sdk`), and `chat_compare` (superseded by native `modelrelay diagnostics`).
- **Built-in `diagnostics report` and `modelrelay agent` PATH installer:** Add offline `modelrelay diagnostics report <file> [--json]` to summarize exported/sealed JSONL captures (wall-clock totals, per-profile medians, short-residency switches, and GPU/VRAM/power/PCIe/CPU hardware stats) without ad-hoc scripts. Fold `tools/verifier_path.py` into `modelrelay agent plan|status|install|remove` with identical `.modelrelay.json` receipt compatibility and Windows link/PATH-shadowing checks.
- **Tiered test & benchmark layout (`tools/test.ps1`):** Split `tests/` into `tests/{fixtures,offline,desktop,opencode}` (+ root `tests/acceptance.rs`), move standalone `llama-server` engine harnesses (`prefill.py`, `parallel_compare.py`) into `benchmarks/` pending a future hardware-agnostic `modelrelay benchmark` module, and unify all active test tiers behind `tools/test.ps1`.
- **Living docs vs. `docs/history/`:** Preserve all dated Phase 0, R01–R04, M1–M4, and v2–v3.1 reports verbatim under `docs/history/` with a chronological timeline index (`docs/history/README.md`) while keeping `docs/` concise and strictly aligned with current repository behavior.

## v3.2 agent hardening, partial settlement closure, permit-file safety and short-residency switch telemetry | 2026-12-22

Based on the pilot project v3.1 pilot investigation (`TSTA` schema-probe detour, `S12` undeclared `build-windows/` scope block, `S13` provider output-limit truncation trapping settled `S13.T1`, `S14` stdout-filtered one-use permit loss and closed-batch `summary()` confusion, and post-dispatch Architect reload ping-pongs), harden `modelrelay-agent`, publish an immutable `roles/v3.2` skill package, and add content-free short-residency switch telemetry:

- **Actionable, content-free CLI diagnostics, read-only `plan --validate` & 0-arg `status`:** Return optional structural `detail` and `hint` fields alongside existing error `code` / `unevaluated` fields (including usage errors and archive-aware `reference` mismatches) without echoing raw input content, permits, or secrets. Add read-only `plan --validate FILE` and 0-arg `status` (using `store::peek()` with zero store or lock creation) and emit non-blocking `undeclared_ignored_dirs` warnings on both `plan --validate` and `plan` whenever pre-existing top-level ignored directories are absent from task `workspaces` and `protected`. Substitute the concrete batch ID into `inline_brief` (`Check AG status <BATCH> before edits`) and `verified` `action` hints. In `summary(&s)`, emit `activeAssignments: []`, `current: null`, and omit live elapsed/advisory fields on closed (`accepted`, `abandoned`, `partially_accepted`) batches.
- **Fail-closed `--permit-file PATH` on `activate-next` and `settle`:** Prevent stdout-filtering permit loss and keep plaintext one-use permits out of agent transcripts without weakening digest-only store security. `activate-next BATCH [--max-slots 1|2] --permit-file PATH` validates that `PATH` is absolute, contains no `..`, does not already exist, and lies strictly outside both the Git repository root and the AG store directory before mutating state; it writes the 32-hex permit to `PATH` and returns `"permitFile"` without printing `"permit"` to stdout. `settle ASSIGNMENT --permit-file PATH ...` validates and reads the regular file, checks `pin(permit) == permit_digest`, and deletes `PATH` automatically on successful settlement (`"permitFileDeleted": true`). Legacy `--permit` and stdout `permit` remain backward compatible when `--permit-file` is omitted.
- **Fail-closed root partial acceptance (`accept-settled`) with no blocked-batch retry:** Allow root to close a blocked batch's cleanly settled prefix (`state: "partially_accepted"`, `closed: true`, backward-compatible `partial_acceptance` field) only when `blocked && !closed && cursor > 0 && cursor < tasks.len()`, all settled prefix records are clean, all trailing records are unsubmitted and unsettled, full root attestations (`--native-settled --scope-reviewed --checks-passed --reason`) are provided, and **zero** post-settlement checkout drift exists (`files == s.base && !staged && head_ok`). Any disk mutation by the failed trailing task fails closed with `code: "drift"`. Keep plan immutability and no blocked-batch task retry; unexecuted suffix tasks are planned freshly in a new batch. Enrich `review BATCH` with a compact `settledSummary`.
- **Immutable `roles/v3.2` (`--v3-2`) & allowlisted Developer skill pin:** Keep `roles/v1`–`roles/v3.1` byte-for-byte untouched. Render `roles/v3.2` via `tools/render_roles_v3_2.py` (`aeb4d1e1...`) and add `--v3-2` / rollback support in `src/skills.rs`. Document explicit `modelrelay-agent` role command boundaries, complete workflows (preflight, single-task direct, multi-task coordinated, 2-slot mixed/read-only pairing, research-only, dependency gates, normal closure), numbered fail-closed recovery paths across all three roles (clean settled prefix via `accept-settled`, drifted/unrecoverable via `block`+`abandon`, lost permit via `block`+`abandon`, Developer `resume`/`correct_submission`/immediate-stop, Coordinator escalation/deferred-writer resume), `--permit-file` usage, output-cap scratch discipline, zero post-dispatch tool calls after `delegate_task`, serial Architect research, and sequential `skill` → `hash` → `READY` startup. In `modelrelay-agent`, `activate-next --max-slots` automatically pins `HASH_V32` (`b0e33694...`) via an optional backward-compatible `Record.skill_hash` field when `.opencode/skills/modelrelay-developer/SKILL.md` matches `HASH_V32` on disk, preserving exact `v3-alpha6` and `v3.1` snapshot checksums.
- **Short-residency switch telemetry:** Track content-free `short_residency_switches` (cross-profile switches evicting a resident that served `<= 2` requests since load) on `GET /status`, `GET /metrics`, named-pipe `Status`, and CLI `status`/`watch` output when nonzero.
- **Live rollout hold:** Binary deployment to `local/operator/` and `~/.local/bin/`, optional `architect` `switch_grace_ms` config tuning, and pilot project `--v3-2` skill rollout remain held behind separate approval between closed batches.

## Native cold startup and 19-layer profile | 2026-12-21

The native-live adapter checks the read-only system catalog before opening its lifecycle session. Both routes must already name the same model. Require a unique exact local LLM match. Poll an absent key every 250 ms for up to 12 seconds within the host's 15-second begin window, respecting earlier qualification expiry. Reject ambiguous matches, malformed replies and transport failures. Keep the separate residency and idle checks. Never replay a load or inference.

Allow the reviewed 19/41 CPU expert ratio alongside 17/41 only for the pinned 131,072-context, two-session map. Keep the earlier presets and installed defaults unchanged. The extra measured memory margin makes 19/41 the preferred candidate for further workload trials.

## v3.1 offline implementation choices | 2026-12-21

- One mutex protects the FIFO, resident state, slot phases, reservations and metrics. Backend IPC runs outside it. The first lease verifies the resident and opens Serving. Concurrent leases reuse its instance. Non-final releases decrement the count under the same lock that elects the final verifier. Blocking is permanent and independent of outstanding sibling leases. The existing journal format and valid transitions are unchanged.
- Reserve one token per ingress byte, 32 per message, the clamped output allowance and a 512-token margin. Clamp the reservation to context so a large request can run alone. This deliberately overestimates many text requests. It is an admission estimate, not a tokenizer or a guarantee of available VRAM.
- Cross-profile FIFO heads drain the active wave. A nonzero grace starts when final idle verification completes. Up to two warm follow-ups may bypass that head within one fixed deadline. Neither follow-up renews the deadline. Generation takes precedence over prompt processing and then draining in aggregate displays. Individual counts remain visible.
- The native SDK map uses `llm.load.numParallelSessions` for `maxParallelPredictions`. Normalize the alternative load key in the plugin and reject conflicting values. The staged operator map differs from the exact Developer SDK fixture only in context and slot count. Historical configs omit new validation fields on the wire.
- Coordinator queries loopback capacity once and passes its decision as `--max-slots 1` or `--max-slots 2`. This explicit choice selects the v3.1 skill pin. Unflagged legacy plans retain their alpha6 pin and serial behavior. Only the fixed Developer assignment route is eligible. A shared checkout cannot attribute changes to individual workers, so mixed pairs overlap analysis only. Writers wait for all readers to settle before edits. Reader checks compare content, ignored and untracked paths, modification times, directory timestamps and read-only flags. They detect ordinary write-and-restore cycles but cannot prove absence of changes that also restore all observed metadata. The first reservation fixes whether pairing is allowed.

## ModelRelay v3.1 qualified same-profile concurrency, switch grace and capacity-aware coordination | 2026-12-21

Adopt the [v3.1 full concurrency plan](docs/v31-concurrency.md) for offline implementation and independent acceptance, revising the universal single-inference rule while preserving strict single-model residency (`max_resident_profiles = 1`), fail-closed ownership/recovery, and raw HTTP/SSE passthrough.

- **Evidence:** Isolated multi-turn pilot project simulations (`2026-12-21`, 288 requests, 328,704 generated tokens, RTX 4090, CUDA 11 `2.89.0`, 17 CPU expert layers) showed `128K / 2` concurrent Developer execution improved aggregate throughput by `+34.2%` to `+40.6%`, cut total makespan by `25.5%` to `28.9%`, cut worst follow-up TTFT from `57.8–60.6 s` to `2.16–3.05 s`, preserved `93.7–94.8%` warm prompt reuse, and showed no meaningful single-stream regression. Tonight's live pilot project diagnostics (`session-2.jsonl`, 234 requests, 21,028 samples) showed `19/25` queued requests (`971.8 s`, 74% of queue wait) were Developer-behind-Developer (100% fitting `128K` with 8K output reserves on both slots vs. 0% at `64K` and 89% at `96K`), and exposed a `#113 → #116` strict-FIFO profile ping-pong that wasted ~`4.6 min` by evicting a `316K` Architect resident `0.16 s` before its next turn arrived.
- **Generic profile contract:** Add optional backward-compatible `max_parallel` (default `1`, range `1..=4`), `unified_kv_cache` (required `true` when `max_parallel > 1`), and per-profile `switch_grace_ms` (default `0`, bounded `0..=15_000`) to `Profile` in generic core. Both `plugins/lmstudio-backend` and `fixtures/mock-backend` enforce matching `validate` parity (`llm.load.maxParallelPredictions` and `llm.load.useUnifiedKvCache` in the LM Studio adapter) with no vendor schemas in `src/`.
- **Two-level admission & `0↔1` idle/journal boundary:** Keep `verify_idle` and `Journal` transitions (`Resident ↔ Serving`) strictly on `0 → 1` and `1 → 0` active-count transitions; same-profile concurrent entrants (`1 → N`) join the verified `Serving` resident directly subject to `active_slots < max_parallel`, fail-closed conservative unified-KV budgeting, and an open drain barrier. Enforce starvation-free profile switches by closing the drain barrier after at most `switch_grace_ms` and a bounded coalesce cap, draining `N → 0` and verifying idle before unloading/loading.
- **Per-slot isolation & diagnostics:** Keep cancellation and deadline tracking per connection so a mid-stream disconnect on one slot drains that stream without disturbing siblings; any ambiguous failure or timeout blocks new admissions immediately while letting surviving siblings settle, and remains permanently blocked after `active → 0`. Return exact per-request lifecycle, timing, slot occupancy, reserved KV, and `queue_reason` directly from the scheduler to diagnostics instead of diffing global counters.
- **Capacity-aware agent & `roles/v3.1`:** Expose factual read-only per-route capacity on `GET /status`, `GET /metrics`, and named-pipe `Status`. Extend `modelrelay-agent` with `capacity` discovery (failing closed to `1` when unreachable), explicit `readOnly` tasks, and bounded multi-active dispatch enforcing `max_concurrent_writers = 1` (at most 1 writer + 1 independent read-only task, or 2 read-only tasks on the same route) while preserving `v3-alpha6` snapshot compatibility. Publish immutable `roles/v3.1` (leaving `v1`–`v3-alpha6` intact) so Coordinators dispatch serially at capacity `1` and exploit parallel same-profile capacity only when verified `>= 2`.
- **Live hold:** Keep `128K / 2` live qualification, `17` vs. `19` CPU expert VRAM headroom checks (`656 MiB` minimum observed headroom at `128K / 2`), operator binary rollout, OpenCode `131072` provider updates, and pilot project upgrades behind separate explicit approval.

## Compare growing Developer histories | 2026-12-21

Use a fresh isolated engine per synthetic history pair. Compare completing one client at a time, alternating requests and staggered independent clients. Keep prompt prefixes deterministic with synthetic substitutes for prior outputs, report observed reuse and separate first completion from total elapsed time. No change to production admission or Coordinator policy.

## Isolate parallel prediction measurements | 2026-12-21

Compare simultaneous and sequential submission with the same cold token inputs directly on temporary llama-server instances. Keep one-slot simultaneous submission as a queueing control and compare equal workloads against the 64K one-slot baseline. Preserve production FIFO and single inference. Client overlap alone cannot qualify concurrent cancellation or agent dispatch.

## Opt-in performance diagnostics | 2026-12-20

Use one per-supervisor recorder behind the existing authenticated control pipe. Recording starts only on explicit request. Reuse the operator response validator and sample verified lifecycle counter deltas under the existing lease. Only typed numeric observations and fixed labels cross a bounded channel. The request path never waits for sensors or storage. Stop cuts off unfinished work, and export reads the sealed handle for the current session. Keep eight local slots and a bounded export per slot. A full queue loses observations and reports drops. An unavailable writer leaves relay operation intact.

Use a public Rust monitor contract with a separately compiled Windows plugin linked into the binary. Detailed opts in to this known implementation only. Add no discovery path for arbitrary executables. No backend API, lifecycle settings, client payloads or approval contracts change. Use the configured profile index, context and output cap instead of copying arbitrary config or names. Record returned engine rates separately from estimates. Missing cache counts cannot establish cold prefill. See the [field guide](docs/diagnostics.md).

## Alpha 6 unchanged declarations, flag-based root gates, and content-free chunk telemetry | 2026-12-20

Based on pilot project's live `v3-alpha5` batches (`S5`–`S8`), allow `needs: []` for verify-or-fix tasks with non-empty `operations` and add `--unchanged PATH=REASON` (plus JSON `unchanged`) to `modelrelay-agent submit` so Developers never make cosmetic edits to pass `missing_change`. Undeclared omissions on `needs` paths still fail closed with `missing_change`, while declared unchanged paths are cross-checked against scope and disk reality and emitted as non-blocking `unchanged_claimed` `info` records in `AG review` for Architect judgment. Add explicit flag-based `approve`, `accept`, and `abandon` (requiring explicit boolean attestations, never silently defaulting them true) and an `action` reminder on `verified` batches so root closes `current.json` before committing. Keep `v3-alpha` through `v3-alpha5` immutable and promote `roles/v3-alpha6` (`294fbb1`) as the current opt-in `--alpha` candidate.

For relay telemetry (`3f8194d`), fix named-pipe contention between `modelrelay-tray` and `modelrelay watch` via concurrent bounded `exchange` tasks, `ERROR_PIPE_BUSY` retries, and clean `watch` exit/retry handling. Retain raw `/v1/chat/completions` HTTP/SSE passthrough rather than subscribing to LM Studio's unfiltered prompt/response `diagnostics.streamLogs` channel or translating to `/api/v1/chat`; instead count forwarded generation delta chunks (`phase_chunks`) without inspecting or logging content so `watch`, `status`, `/metrics`, and the tray show live progress during generation.

## Alpha 5 inline frozen briefs and flag-based submit/settle | 2026-12-20

Inline compact frozen task details (`Objective`, `Ops`, `Checks`, `Deliverables`, `Protected`, `Workspaces`, `Facts`, `Scratch`, never `permit`) directly in `dispatch.brief` so Developers begin work immediately after `READY` (retaining `task` and `resume` for recovery), and support plain CLI flags on `modelrelay-agent submit` and `settle` alongside `FILE`/`-` JSON to avoid PowerShell JSON quoting overhead. Keep `v3-alpha` through `v3-alpha4` immutable and promote `roles/v3-alpha5` (`6313153`) as the current opt-in `--alpha` candidate. See [Round 6 observations](docs/alpha-comparison.md#round-6-optimization--v3-alpha5-inline-frozen-brief--flag-based-submitsettle-vs-v27--2026-12-20).

## Alpha 4 atomic settle-and-activate chaining | 2026-12-20

Support `modelrelay-agent settle ASSIGNMENT FILE --next` to atomically settle the finished task and—only when settlement passes all checks and the next task is immediately `eligible` with no approval gate—activate the next task with a fresh private permit in the same locked transaction. Keep `v3-alpha`, `v3-alpha2`, and `v3-alpha3` immutable and promote `roles/v3-alpha4` (`07bf745`) as the current opt-in `--alpha` candidate. See [Round 5 observations](docs/alpha-comparison.md#round-5-optimization--v3-alpha4-settle---next--concise-dispatch-vs-v27--2026-12-20).

## Live phase and model-load progress telemetry & T3 UI boundary | 2026-12-20

Stream backend `load` progress (`0–100%` integer updates, bounded to 128 frames per call without extending deadlines) over the existing length-prefixed JSON IPC and surface live request phase (`idle`, `unloading`, `loading`, `verifying`, `prompt_processing`, `generating`, `draining`), active profile, load percentage, and phase elapsed time on `GET /metrics`, `modelrelay status`, `modelrelay watch`, and the Windows tray. Do not inject synthetic progress text into `/v1/chat/completions` SSE reasoning/content streams or call private T3 session APIs. Both exact `0–100%` prompt processing progress and active HTTP-request cancellation require LM Studio's native prediction channel (or `/api/v1/chat`) behind a separate parity-qualified backend boundary. Promote the standalone-verified Alpha 3 role package (`roles/v3-alpha3`, `3c89a89`) as the current opt-in `--alpha` candidate while keeping `v3-alpha` and `v3-alpha2` immutable. See [Round 3 observations](docs/alpha-comparison.md#round-3-repeat--alpha-3-v3-alpha3-and-live-progress-telemetry--2026-12-20).

## Alpha 2 dispatcher permit, local timing and HTTP cancellation boundary | 2026-12-20

Require a private one-use dispatcher `permit` (returned once by `activate-next` and excluded from `dispatch.brief` and redacted from `review`/`status`) before `settle` advances ownership, reject `ses_` and equal task/child IDs, and direct Developers to stop immediately after `submit` (`stop_and_return_done`). Remove manual timestamp fields from `Receipt`; record `activated`, `submitted_at` and `settled_at` locally inside `modelrelay-agent`. Preserve preparation-phase disconnects across the transition into inference deadlines in `src/proxy.rs`. Keep FIFO drain for HTTP-dispatched inference: although native SDK cancellation plus idle/identity proof hands off cleanly to a same-instance HTTP follow-up, the SDK handle cannot cancel requests originated over `/v1/chat/completions`, and replacing the HTTP transport with a native prediction bridge requires separate parity qualification. Hold pilot project rollout until the standalone Alpha 2 missing-operands (`blocked`) regression is resolved. See [Round 2 observations](docs/alpha-comparison.md#round-2-repeat--alpha-2-v3-alpha2-vs-v27--2026-12-20).

## Live Alpha hold | 2026-12-20

Withhold rollout until a worker cannot advance its own assignment using uncorroborated settlement. Keep independent root verification. A native SDK prediction handle supports prompt and generation cancellation. That capability does not establish a safe stop for HTTP-originated requests. Retain FIFO drain until a matching terminal signal and backend idle can both be demonstrated. See [observations](docs/alpha-comparison.md).

## Alpha implementation boundaries | 2026-12-20

Build a second binary in the existing verifier integration. Share only low-level Git and path utilities with the legacy verifier. Keep legacy entry points and opt in to Alpha through explicit package selection. Use a single locked project snapshot with atomic replacement, plan binding and a corruption checksum. Agent inputs and native receipts remain declarations requiring independent corroboration.

Require ordered tasks and explicit dependencies for repeated writes. Both completed and verified edges wait for deterministic verification and native settlement in this first Alpha. Root approvals apply to individual dependency edges. A three-times-estimate advisory on unfinished work is an experimental default. Never invalidate a successful receipt for elapsed overrun alone. Keep text capture opt-in, bounded and external. The passive CLI provides no asynchronous intervention or permission enforcement.

## Third experimental generation | 2026-12-20

Adopt the [v3.0 Alpha plan](docs/v3-alpha.md) for future work. Move assignment validation, execution records and actionable JSON findings into an independently deployable agent CLI. Preserve native delegation and settlement, Architect acceptance and the FIFO inference gate. Separate elapsed estimates from correctness. Qualify backend cancellation independently. Existing contracts remain in force until explicitly upgraded.

## Windows executable identity

Use the installed Windows SDK resource compiler on MSVC builds. The CLI and console-free launcher share a checked-in, multi-size application icon and use distinct file descriptions. Cargo supplies the application version. Project skills have their own version. These resources make the files identifiable in Explorer. Publisher verification and release security checks remain separate.

The notification icon reuses the application's M and running tile. Only the CLI hosts the notification window, so it carries the four extra background palettes. File Explorer always shows the static application icon. Keep text labels in the tooltip and menu so operators can distinguish states without relying on color.

These choices guide development as of 2026-12-12. [Status](STATUS.md) records what has been demonstrated. When a decision changes, preserve its rationale and link the new evidence.

## 1. Use Rust for the core, HTTP transport and first backend plugin

Proceed with Rust on the tested LM Studio baseline. The [native lifecycle run](docs/r02-sdk-live-evidence.md) matched both profiles against the official SDK. The [transport run](docs/r03-v3-live-evidence.md) and [focused follow-up](docs/r03-followup-live-evidence.md) demonstrated streaming and tool exchanges. Keep the SDK as an independent development oracle. A Node lifecycle bridge would require a specific parity gap, a proposal and explicit approval.

The experiments stay available for regression. Extract validated behavior into small production components with independent tests. Keep fixed prompts, observer scripts, approval receipts and experimental idle assumptions out of the application. Record version compatibility, maintenance, licensing questions and overhead in R04 before making support claims.

## 2. Separate lifecycle control from inference traffic

Use independently deployable executables with a versioned local protocol. Discover manifests without execution and require explicit enablement of unknown plugins. First-party plugins use the same handshake and capability checks as the synthetic fixture. They run with user privileges.

The backend plugin owns native inspection and lifecycle operations. The proxy sends inference directly to a verified loopback endpoint and preserves HTTP status, SSE entity bytes, tool IDs, reasoning and backpressure. This keeps large model traffic out of plugin IPC. Keep model-specific settings in presets and adapters. See the [contract design](docs/architecture.md).

## 3. Give one scheduler authority over the backend

One supervisor serves the CLI and eventual tray. A bounded FIFO spans every route. The selected request holds exclusive access through inspection, any authorized profile change, response completion and verification of idle state. Reuse requires matching identity and complete configuration. A queued cancellation must cause no load or upstream request.

A scripted load sequence cannot establish dynamic routing. Prove P01 with requests arriving at the same long-lived scheduler, starting with verified Architect residency. Test other arrival orders and fault paths too. Keep role assignment and agent dependencies in the native platforms.

## 4. Block when ownership or completion is uncertain

The [observed native interface](docs/idle-identity-evidence.md) provides an activity snapshot and identifier-based unload. It does not establish an exclusive lease, a server generation, an atomic unload of an exact instance or a link from an HTTP disconnect to prediction completion. An experiment ID, process ID or later idle snapshot cannot fill those gaps.

After an ambiguous operation, retain the block, report the last verified state and require fresh evidence before any recovery. No automatic replay, adoption, unload or service stop. Keep external services running. The current qualification window uses a separately approved exclusive-use assumption limited to that run.

**2026-12-18 Windows launch lifetime.** The tray and operator share a launcher that requests job breakaway. The launcher checks the retained child handle and each host checks itself before serving. Reject any residual job membership, even without an immediate kill-on-close flag. In a nested environment, the innermost job alone cannot establish lifetime independence. Respect job restrictions and leave the choice of desktop launch to the operator. Plugin supervision and external service ownership remain unchanged.

**2026-12-18 operator recovery.** A fresh pinned service started after verified absence, two empty inventory checks, listener ownership and normal plugin preflight can establish a clean hardware boundary for one valid interrupted operator history. Keep the original journal and a separate recovery digest. No old completion, ownership or authority is inferred. A surviving runtime or unverifiable history still blocks. Lifecycle diagnostics use fixed events and source locations only.

**2026-12-18 offline cancellation candidate.** A client disconnect cannot prove backend cancellation or distinguish a manual stop from loss of transport. Keep the admitted operator exchange alive under the existing deadlines and discard downstream bytes. Require the original complete upstream result and a fresh same-instance idle check, or skip dispatch if the disconnect was already observed after preparation. Allow two seconds for an unproven SSE fragment to establish progress after disconnect. This bounds an abandoned partial stream while allowing normal streaming to settle. Count settled cancellations separately. Queued drops still do no work. Simulation and bounded qualification retain their existing refusal behavior. Verified with synthetic peers only. No live authorization or deployment.

## 5. Validate the coding workflow before desktop polish

Deliver a CLI proxy first. Preserve the current route IDs and the working JavaScript proxy while qualifying the replacement on a separate port. Resolve OpenCode provider precedence before proposing changes. Use an isolated, reversible integration and a disposable repository to verify real tools and native T3 delegation. Then build the tray and installer against the same supervisor.

Keep installation transactions independent for each platform. Require plans, consent, ownership receipts, drift checks and rollback. No private application databases, overlapping agent runtime, speculative scheduler or additional platform in the first release.

## 6. Pin the executable and validate each new session

M2 uses [schema 1 JSON and length-prefixed stdio](docs/m2-contract.md). Keep the approved SHA-256 digest in the operator's backend configuration so replacing a plugin directory cannot grant consent. Use Windows CNG from the cached Windows bindings. Recheck the image on every launch and compare the negotiated capabilities with the manifest. Start with one backend instance per supervisor.

Every session begins without a verified observation. The fixture must validate every profile and report empty on the configured loopback endpoint before a synthetic probe. Failure discards the session. A fresh handshake cannot release the block on its own. The offline fixture has no durable side effects beyond its test trace. Design durable reconciliation separately before real lifecycle mutations.

## 7. Keep simulation authority separate from native lifecycle authority

The [M3 CLI simulation](docs/m3-simulation.md) requires an explicit simulation capability and starts a loopback listener in the synthetic child. The scheduler selects only from configured routes and retains one permit until both downstream connection completion and a fresh idle inspection of the same resident. Any incomplete active exchange closes the gate. The mock owns all of its in-memory state. Its epoch and completion signals grant no authority over an external service. Native adapters must supply independently verified evidence before any real mutation.

## 8. Consume a diagnostic session after one observation

The [observation capability](docs/m3-native-inspection.md) uses the public handshake and pin checks. Only an explicit observation requests backend reads. The adapter keeps native identity, settings and guest material inside the child. The host maps validated match indices to logical profile IDs and consumes the session. Even a complete match grants no inference, mutation or ownership authority. A future lifecycle contract must address those separately.

## 9. Preserve uncertainty across reconnection

The [isolated lifecycle controller](docs/m3-native-lifecycle.md) persists intent before each synthetic mutation. It keeps authority on the verified connection only. Reopening a journal can block work but cannot establish ownership. A clean history also requires fresh empty observations. Even a later empty snapshot cannot resolve a lost acknowledgement on its own.

The [simulation host](docs/m3-process-recovery.md) persists its intent separately from the mock's resident. After process loss, either history can prevent the next request. A blocked simulation exposes diagnostics and refuses inference. Durable state never transfers an earlier session's permission to unload. Native integration still requires independent ownership and completion evidence.

## 10. Exercise native routing in a distinct qualification executable

The [integrated fixture](docs/m3-integrated-routing.md) uses the existing simulation capability and the same controller as the isolated lifecycle tests. HTTP checks the actual identifier and configuration held by the WebSocket peer. The controller can only connect to its embedded peer. The regular executable exposes observation alone and has no switch to enable lifecycle control. This keeps the integration test independent of any installed service.

## 11. Separate supervised qualification from unattended lifecycle authority

The [operator window](docs/m3-supervised-qualification.md) uses a separate executable, explicit qualification capability and one-use directory. The regular plugin stays read-only and the synthetic plugin retains its embedded peer. Only the operator may assert exclusive use, acknowledge the identifier-only unload race and accept experimental idle observations after a complete exchange. These assumptions do not resolve an interrupted response, a lost session or a stale receipt.

The Windows mutex coordinates participating supervisors on one port. Other clients can bypass it. An unverified exchange permanently blocks admissions. A fresh directory cannot be used to recover an earlier uncertain operation. Saved settings are outside the proxy contract. Their temporary change and restoration require a separate reviewed procedure.

## 12. Deliver role instructions explicitly through the native platform

The [v1 bundle](docs/m4-role-delivery.md) separates generic role and batch requirements from the platform binding and model routes. The renderer stages self-contained documents with downstream sections for explicit handoff. The active role determines authority. Coordinator and Developer share one route without sharing duties. The renderer installs nothing and schedules no tasks.

OpenCode tool delivery establishes that the requested text reached a model request. Native children must still acknowledge the assigned version, hashes, route and scope. A successful worker report is insufficient for batch acceptance. The Architect checks the terminal tree, protected evidence and integrated changes independently.

## 13. Verify delivery and identity separately from receipt contents

The [nested regression](docs/m4-nested.md) produced valid receipts despite missing role instructions. For the next T3 qualification, assign the unique client request ID as the worker reference before dispatch. The worker can echo that value without guessing its native ID. The operator associates it with the native ID returned at dispatch and checks the same ID at completion.

Freeze the assignment digest separately from the role bundle. Compare the actual child message with both in memory. Keep native message text out of logs and files. This is an operator acceptance check after completion. It grants no permissions and cannot prevent a worker from acting before verification.

## 14. Assign independent verification explicitly

For a read-only qualification the Architect may freeze [evidence-only Coordinator duties](roles/v1/coordinator.md). Supply the verified workspace state and a complete assignment mapping. The Coordinator checks native events and reported results, blocks dependent work on missing or conflicting required evidence, and leaves independent checks pending. The Architect verifies the actual messages, files, hashes, commands, scope and terminal tree before accepting anything. Default integration duties still apply outside this explicit mode.

Role instructions do not restrict the runtime. Require separate evidence for [native tool enforcement](docs/m4-restrictions.md) and retain the existing admission limit.

## 15. Separate workflow qualification from permission hardening

The operator prioritized a complete nested workflow and a disposable repository pilot. T3 and OpenCode retain native permission decisions. Defer further permission-mode experiments to integration hardening. Keep independent acceptance, scope auditing, native approvals and ownership checks in force. Workflow success provides no evidence of sandboxing. Finish the operator CLI before tray work.

## 16. Keep operator control separate from inference

The [Windows CLI](docs/operator-cli.md) uses a local named pipe per process generation. The PID and creation time identify a run. Pipe discovery alone conveys no authority. Both peers verify the Windows user and executable path using the connected process handles. The controller checks the generation and waits on the original process handle. This assumes a trusted local installation. No stop endpoint is exposed on the inference listener.

For foreground simulation and qualification, Ctrl+C and a verified stop share the scheduler drain path. Queued requests are rejected, the active stream gets a bounded drain interval, and uncertainty remains in the recovery journal. Status reports the last verified profile as history. These foreground modes leave external residents and services intact.

## 17. Make supervised startup an operator command before tray work

An operator launch failed because the manual plan pointed at a Cargo hard link. Keep the standalone-file requirement in the historical launcher. For normal supervised use, bind the existing qualification server directly on loopback and use an executable-relative reviewed package. This avoids resolving executable plugins from the project a user happens to be working in. Preserve separate per-run evidence, explicit consent, the qualification limits and the existing simulation syntax. Offline diagnostics must leave the backend untouched.

## 18. Separate operator process lifetime from terminal lifetime

The user reported successful switching with the foreground CLI and requested persistent operation. Plain `start` now selects a distinct operator session with no duration or admission cap. Retain operation deadlines and the legacy `qualify` limits. Confirm consent before launching a hidden same-image process without inherited handles. Verify both process generations, user, image, preset digest and actual listener before returning success. The monitor has no shutdown authority on Ctrl+C.

Explicit operator stop drains then verifies the exact owned instance against the continuing plugin session, requests targeted unload and checks for empty residency before sealing history. On this hardware at most one resident can be owned at once. Identity drift, busy state or uncertain completion prevents a cleanup success claim. An external service remains running. Unload by identifier and observed idle remain experimental and require exclusive use.

## 19. Keep public routes independent of physical models

Use `modelrelay/architect` and `modelrelay/developer` in the current provider and versioned role mapping. Coordinator uses the Developer route. Display names omit context lengths. Preserve numeric provider limits, physical model identity and hardware profiles. Historical snapshots and old receipts retain their original meaning. Regenerate role bundles for the new route mapping.

## 20. Use Clap for the Windows CLI

Define the public command grammar with Clap derive so parsing, usage, suggestions and help share one source. Keep consent, plugin checks, process authentication and lifecycle policy in the runtime. Hiding the background entry point from help confers no authority. Preserve a successful no-argument help screen and distinguish usage errors from runtime failures.

## 21. Keep skill ownership outside the target project

Ship the rendered, pinned v1 bundle beside the portable CLI. Only three project-local OpenCode role directories belong to this integration. Bind the external receipt to the project path and Windows directory identity. Refuse adoption, recheck state after explicit consent, preserve the preceding bytes for one rollback and block interrupted transactions. No inference, global installation, provider changes or T3 thread creation are part of skill management. A successful installation proves file delivery only.

## 22. Minimize role transfers and repeated checks

Skills v2 keeps the existing names and routes. The trusted Architect body includes the expected hashes of its two child files. Native skill loading and short assignments replace generated copies of downstream contracts. The parent assigns a stable worker reference before dispatch. Only the native record supplies actual dispatch IDs. Reconcile them on wake, reject mismatches and use no additional tools between dispatch and wake. Preserve scoped conflict checks and independent final acceptance. This is a role contract, with no runtime enforcement or proven latency improvement yet.

## 2026-12-16 ? v2.1 request limits and role receipts

Limit a serialized chat request to 8 MiB independently of the token context. This provides eight times the previous headroom for multi-byte content, tools and history. Limit concurrent readers and queued uploads to ten body slots. Preserve the single inference gate, raw nested fields and cancellation behavior. Return specific input errors and count them before admission without retaining inputs. See [request size](docs/request-size.md) for the Windows overrun handling and evidence limits.

Publish a separately pinned v2.1 skill bundle under the same names and routes. Recognize v1 and v2 receipts for explicit upgrades and rollback. Require both the initial child acknowledgement and its verbatim terminal evidence. The Architect retains final acceptance. Only the Architect runs repository-wide baseline and final checks absent drift. No host-side orchestration or automatic upgrade.

## 2026-12-16 - Image input belongs to the OpenCode preset

Declare image input only for routes bound to a reviewed multimodal model. Keep tool support, output type, reasoning compatibility and numeric limits unchanged. The role skills and generic relay do not determine vision capability. Existing installations require an explicit, separately reviewed provider update.

## Skills v2.2 - one assignment reference and one acknowledgement

The v2.1 pilot supplied one identifier where the contract expected two identical values. Use batch/task/attempt once as the native client request ID and receipt reference. Each child checks the full installed SHA-256 against the assigned digest before work. Its eight-character prefix is for reporting only. Reconcile initial evidence on native wake. A successful terminal report cannot repair a missing receipt.

The Architect owns baseline and independent acceptance. After skill verification the Coordinator uses the frozen plan and native records only. Developers inspect assigned conflicts and diffs and run their own checks. Escalate drift. No new runtime enforcement or project journal. Compare completed batches separately by delivered version.

## Windows tray uses the existing operator

Use Win32 through the cached windows-sys binding. A hidden window receives shell callbacks and timers. A worker performs discovery, confirmation and operator changes while the UI pumps messages. A native prototype delivered five timer ticks in 157 ms during a 300 ms worker delay. No GUI framework is required for this menu.

The console-free launcher delegates to its adjacent CLI so the authenticated control path and executable identity stay the same. A session mutex prevents duplicate icons. Recheck the run ID after consent, keep restart on its verified port and require fresh start consent. Closing the monitor leaves the operator and external service independent. Managed backend ownership is a separate gate.

## 2026-12-17 - Desktop launch is an explicit operator action

Defer Windows login startup. A local package may pin a desktop executable separately from its backend plugin. Only authenticated operator startup after consent and endpoint reservation may launch it. Check the listener process, user, path and generation before plugin startup. The plugin retains all native residency and model decisions. Desktop verification is a startup observation, not continuous service ownership.

The installed LM Studio CLI reports server running state and port. Its stop command accepts no server identity. A desktop can host successive HTTP listeners with the same PID. No conditional shutdown or server-wide idle proof was established. Preserve the HTTP server until both are available, even after a verified cold launch. Never substitute daemon shutdown or process termination.

## 2026-12-17 - Graceful shutdown of the launched desktop

The operator approved a single normal window close under exclusive use. This supersedes leaving every cold launch running. It does not authorize an untargeted server-stop command. Single-instance behavior is insufficient proof. Retain the exact process handle and generation only for the run that launched the verified listener. Never adopt a pre-existing desktop or reconstruct authority from a journal.

Seal model cleanup separately from desktop exit. Require an unchanged listener and process, no active backend TCP clients, two empty results from the reviewed inventory command and one matching top-level window. Check again before posting WM_CLOSE once. Require process exit and listener release. Report skipped or unverified closure separately and prevent automatic restart. The checks cannot exclude new work racing the final observation. Graceful shutdown depends on desktop close settings and exclusive use.

## Background service launch with retained process identity

Use the installed CLI's desktop service flag as a reviewed package option. Launch the pinned runtime directly so ModelRelay keeps the original process handle. A short-lived launcher cannot prove ownership of the later listener. Never claim ownership by observing a matching process after a command returns. An existing listener gets no launch arguments. Preserve configurations without flags. No Windows login registration, daemon installation or fallback to a second GUI launch.

## Server-only lifecycle for the Windows preset

The service-mode trial showed no main window for the previous close mechanism. Stopping the HTTP listener leaves the runtime alive. The operator approved a single controller stop under exclusive use with fresh ownership, connection and inventory checks. This supersedes the earlier restriction on the global CLI stop only for a verified run-owned listener with explicit stop arguments. The CLI cannot close the race after the final check. Never stop a listener present before Start or send WM_CLOSE in service mode. Preserve the attached desktop and background runtime.

## Direct operator actions

Choosing Start, Stop or Restart in the tray authorizes that operation. CLI start proceeds without reading stdin. The offline doctor command displays the plan and risks. Keep the same verification gates, including a fresh check of the selected run before stop and of the tray run list before launch. Restart requires successful shutdown. Preserve error and warning dialogs, explicit Details, skill installation consent and qualification restrictions. Opening or quitting the tray does not change relay state.

## Skills v2.3 - research uses the Architect profile

Choose dispatch by phase and task count. A single research assignment goes directly to a read-only Architect. A research batch uses a Coordinator on the Architect route and serial Architect researchers, keeping the larger context available throughout. The Coordinator retains its own skill and cannot accept the result. A delegated Architect must receive an explicit research assignment and cannot dispatch children. Implementation keeps the existing Developer mapping. Review research evidence before authorizing writes.

The root passes its verified installed skill digest down through the frozen brief. This avoids a circular reference between the Architect and Coordinator skill hashes. The route table records phase-specific bindings separately from generic role instructions. No scheduler, provider or model settings change.

## v2.4 operator deadlines and research completion

On 2026-12-17 a pilot project research calculation resumed after a replacement had been dispatched. The next request spent about 280 seconds waiting and disconnected after about 80 seconds of backend service. This matches the old 360-second connection limit. There was no per-request timeout tag to prove attribution.

Separate FIFO waiting from preparation and generation in operator mode. Expiry before admission must leave the gate usable. Once admitted, retain the lease through downstream delivery and idle verification. Bound active stalls and total runtime separately. Record only a reason code and keep ambiguous failures blocked. The [operator limits](docs/operator-cli.md#operator-timeouts-and-recovery) are initial choices subject to live evaluation.

Treat READY as intermediate evidence during work. A native turn ending does not prove descendant or background settlement. Reconcile native records before advancing or authorizing a replacement. The skill contract leaves orchestration with the host.

## v2.5 bounded assignments | 2026-12-18

The reported pilot project T52 attempt lasted 4 h 41 min with unlimited work, 638 reads across 47 targets and 301 assistant messages. A 69-minute interval between edits included 218 reads. These are reported activity counts. They establish neither inference volume nor the cause of the delay.

Separate retry permission from elapsed work. Freeze a UTC deadline and finite first-dispatch budget per assignment. Include waits and retries so a resume cannot renew the budget. Use smaller verifiable outcomes, private evidence checkpoints and early escalation for loops. Trial 10 minutes to investigation evidence, 15 minutes between checkpoints and 30?45 minutes per task. These values are experimental. Preserve native async waits, settlement, partial effects and approvals even beyond expiry. The skills guide behavior. No host watchdog, task scheduler, new logging or change to relay timeouts. Keep the v2.4 bundle immutable for receipt verification and rollback.

## Ignored baseline | 2026-12-18

Separate an existing ignored file from a change during a batch. Bind a sorted inventory to the plan ID and recompute it at settlement. This avoids a mutable sidecar and preserves the scope check for ignored paths. Raw hashing adds work proportional to local data size. Check links by target without traversing them. Keep pre-existing tracked edits and ordinary untracked files outside this change. The new ID format requires the same verifier for both checks.

## Verifier command discovery | 2026-12-18

Provide an explicit user-bin install with a digest receipt. Avoid changing global environment settings, writing binaries into worker scope or modifying active skill releases. Keep invocation instructions in executable help so an incomplete command explains both mandatory checks. A user-bin copy must be upgraded separately from the portable package.

## v2.6 implementation feasibility | 2026-12-18

T62 exposed a reported contradiction between required registration and forbidden build edits. Freeze required operations separately from permission grants and reject missing coverage before dispatch. Treat predicate evidence as an assertion requiring semantic review. Preserve the native one-writer flow and keep ordinary corrections inside the same attempt. Escalate authority conflicts immediately. Two switches remain a target.

Use a standalone Rust verifier with existing locked dependencies, Git and supplied compact evidence. Limit the first verifier to clean roots, disjoint file ownership, a single attempt per task, fixed budget origins and ordered implementation records. Reject ambiguity instead of modifying the checkout. No lifecycle, transport, tray, provider or supervisor changes. See [boundaries and pilot](docs/v26.md).

## v2.7 outcome evidence | 2026-12-19

The RGB565 documentation task finished within its overall allowance. Using a commit as the first timed milestone led to a revised plan and a second commit with identical tree contents. Keep the original task and batch limits, drop intermediate time gates and require an observed outcome. Only the Architect commits after independent verification. Preserve v2.6 assignment and evidence checks for old records.

Bind the batch origin to the preflight ID. Use corroborated native dispatch and terminal timestamps to charge each worker, including waits. A missing dispatch time in a budget query uses the earlier batch origin conservatively. No shell queries by Coordinators. The verifier cannot authenticate native observations or stop a process. Repeated investigation without evidence remains an immediate stop condition. Retain initial preflight IDs independently. No retrospective reissue.
