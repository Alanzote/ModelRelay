# ModelRelay `v3.4` Unified Implementation Plan (Core, MCP, Plugins, Logging & `egui` Tray/Desktop UI)

This document is the unified implementation plan for **ModelRelay `v3.4`**, integrating the three `v3.4` agentic/MCP pillars, the skill active-batch guard, structured JSONL operator logging, and the full cross-platform **`egui` Tray & Desktop UI** overhaul ([`docs/ui-tray-plan.md`](ui-tray-plan.md)) on top of the `v3.3` virtual Rust workspace (`crates/`), typed `serde` contracts (zero `serde_json::json!()` in production code), and offline-verified Cargo crate cache (`egui` `0.33.3`, `eframe` `0.33.3`, `egui_glow` `0.33.3`, `glow` `0.16.0`, `winit` `0.30.13`, `rfd` `0.17.2`, `image` `0.25.10`).

The historical `v3.3` specification has been archived at [`docs/history/v33-plan.md`](history/v33-plan.md).

---

## Goal Description

1. **Worktree-isolated parallel writers (`maxConcurrentWriters: 2`, gated after Phase 3a recovery):** Pair T3 Code's native `delegate_task(isolation: "worktree")` with common-repo external store resolution, plan-time disjoint file-scope enforcement, per-worktree `mr_submit` (including opt-in `sync_worktree` base-sync for Wave 2+ after uncommitted settled edits), fail-closed atomic deliverable integration back onto the main checkout during `mr_settle`, and opt-in `cleanup_worktree` teardown (leaving T3-owned worktrees intact by default).
2. **Deterministic dispatch, in-batch recovery & validate-all MCP diagnostics (`modelrelay mcp` + `v3.4` skills):** Keep the exact 7-tool MCP surface (`mr_status`, `mr_plan`, `mr_activate_wave`, `mr_submit`, `mr_settle`, `mr_review`, `mr_close`) while adding: (a) verified 3-role skill receipt hashes, `mr_plan.workflow`, explicit `route`/`skill`/`skillHash`/`isolation`/`override` on `mr_activate_wave` dispatches, read-only `research_tasks` routing on `mr_status`, and streamlined `v3.4` role templates; (b) **Architect-authorized scope amendments** (`mr_close(action: "amend_scope")`, landed before enabling parallel writers) for omitted `research`/`generated` workspaces or workspace ops without mutating the frozen plan or redispatching a valid Developer; (c) **Coordinator-owned pre-execution dispatch recovery** (`mr_activate_wave` pre-reservation hash/route validation + `action: "replace_pre_ready"`) to revoke a failed pre-`READY` child's permit and re-issue a fresh permit without Architect intervention; and (d) **validate-all-before-mutate** multi-blocker error reporting across all 7 tools (fixing `mr_settle`'s premature batch-blocking on recoverable receipt errors).
3. **Explicit user-authorized cloud-assist & shared T3 MCP (local-first):** Allow assignment-level `override` (`provider`, `model`, `options`, optional `reason`) on Developer and Research tasks with per-assignment route validation and zero local GPU slot consumption; parameterize `WORKER_MD` over `skills_dir`; extend `modelrelay-plugin-sdk` and `plugin_host` with composable `serve_integration`, `McpDeliveryMode::{ManagedFile, GuidedManual}`, capability-based integration routing (`kind: "platform"`), declarative `settings_schema`, `discover_models`, and `starter_presets` (building on already-landed `provider_routes` + route `input_limit` from `22e8b36`/`0cfd260`); replace `plugins/t3-opencode-binding` with `plugins/t3-code` (`kind: "platform"`, `["skill_binding", "mcp_config"]`, `GuidedManual`); and support seamless `t3-opencode` → `t3-code` receipt upgrade/rollback plus duplicate-MCP advisories.
4. **Shared `modelrelay-ops` transactional engine, active-batch guard & `allow_remote_backend`:** Extract shared transactional `provider`/`integration`, `skills` (with strict fail-closed `agent-v3` active-batch guard), `diagnostics_report`, `logs` inspection, transactional operator `config` edit/backup/pin/1-step rollback, and inert `plugins/` manifest inspection + `plugins/pins.json` pin management into `crates/modelrelay-ops` used identically by `modelrelay-cli` and `modelrelay-ui`; add backward-compatible `allow_remote_backend: bool` opt-in on `config/pins.json` (enforcing `SocketAddr` + `desktop: None`).
5. **Structured operator logging & `modelrelay logs` CLI:** Replace flat root `operator-<ms>-<pid>.log` files with typed, content-free JSONL records (`schema: 1`, ISO-8601 UTC `ts`, `level`, `component`, `event`, `pid`, `run_id`, `request_id`, `plugin_id`, `reason`, `detail`, `fields`) under `<install-dir>/logs/operator-<ts>-<pid>.jsonl` with bounded rotation, startup retention pruning, and read-only `modelrelay logs` inspection (also surfaced in the UI).
6. **Cross-platform `egui` Tray & Desktop UI overhaul ([`docs/ui-tray-plan.md`](ui-tray-plan.md)):** Split `modelrelay.exe` into a lean, strictly headless CLI/daemon binary (zero GUI crate dependencies) and `modelrelay-tray.exe` into a dedicated `eframe` + `glow` GUI/tray companion host backed by `modelrelay-tray-platform`, `modelrelay-tray-windows`, and headless-testable `modelrelay-ui` — featuring a zero-idle-redraw sleeping event loop, borderless `egui` tray popover, tabbed main companion window (`Overview`, `Projects`, `Settings`, `Diagnostics`), guided 4-step `Initial Setup` wizard, cosmetic `config/ui.json`, and a **mandatory Windows event-loop validation gate** before building out full UI views.

```mermaid
flowchart TD
  CLI["modelrelay.exe (Headless CLI, Daemon, MCP - Zero GUI deps)"]
  TRAY["modelrelay-tray.exe (Standalone eframe + glow Companion)"]
  UI["modelrelay-ui (Pure cross-platform egui views & state machine)"]
  TP["modelrelay-tray-platform + modelrelay-tray-windows (Win32 Shell_NotifyIconW)"]
  OPS["modelrelay-ops (Shared transactions: provider, skills+guard, config, plugins, reports, logs)"]
  CORE["modelrelay-core (Proxy, Scheduler, Supervisor, Plugin Host, allow_remote_backend, JSONL Logger)"]
  MCP["modelrelay-mcp (7 static tools, unified common-repo store, worktree parallel writers)"]
  SDK["modelrelay-plugin-sdk (serve_integration, McpDeliveryMode, settings_schema, discover_models, starter_presets)"]
  LMS["plugins/lmstudio-backend (backend: lifecycle, settings_schema, discover_models, starter_presets)"]
  OC["plugins/opencode-provider (provider: provider, mcp_config ManagedFile, skills_layout, settings_schema)"]
  T3["plugins/t3-code (platform: skill_binding, mcp_config GuidedManual)"]

  CLI --> OPS
  CLI --> CORE
  CLI --> MCP
  TRAY --> UI
  TRAY --> TP
  TRAY --> OPS
  TRAY --> CORE
  OPS --> CORE
  OPS --> MCP
  OPS --> SDK
  CORE --> SDK
  LMS --> SDK
  OC --> SDK
  T3 --> SDK
```

---

## Locked Design Decisions & Scope Boundaries

1. **Wave 2+ worktrees:** `mr_submit` gains `action: "sync_worktree"` (instructed in `dispatch.brief` only when the main checkout has uncommitted settled edits from an earlier wave) so parallel writers work across all waves without mid-batch commits.
2. **Worktree teardown:** `mr_settle` integrates verified deliverables onto the main checkout and leaves T3-created worktrees intact by default (`cleanup_worktree: false`); opt-in `cleanup_worktree: true` safely runs `git worktree remove --force` only after verified settlement on a validated linked worktree.
3. **T3 Code shared MCP:** `plugins/t3-code` (`kind: "platform"`) uses `McpDeliveryMode::GuidedManual` — rendering pinned command/snippet/instructions without mutating `~/.t3/` internal state or databases. `plugins/t3-opencode-binding` is retired; existing `v3.3 (t3-opencode)` and `v3.2` skill receipts upgrade cleanly via `t3-code` with exact 1-step rollback.
4. **UI architecture & crate cache:** All 7 approved UI crates (`egui` `0.33.3`, `eframe` `0.33.3`, `egui_glow` `0.33.3`, `glow` `0.16.0`, `winit` `0.30.13`, `rfd` `0.17.2`, `image` `0.25.10`) have been verified present in the local Cargo cache (`~/.cargo/registry/cache`). Updating `Cargo.lock` for the new UI workspace crates runs strictly `--offline` using only cached versions.
5. **Mandatory Windows Event-Loop Validation Gate (Phase 5 → Phase 6):** Per [`AGENTS.md`](../AGENTS.md) and [`docs/ui-tray-plan.md`](ui-tray-plan.md), after Phase 5 completes the `eframe` + `glow` skeleton and passes offline/headless checks, an isolated interactive Windows desktop validation gate (explicitly approved) verifies zero idle redraws, popover anchoring/dismissal, double-click/hide/second-instance focus, `TaskbarCreated` icon recovery, and job-breakaway before completing Phase 6's full UI views.
6. **Recent baseline fixes preserved across `v3.4` (`42a4f72`, `6426346`, `22e8b36`, `0cfd260`):**
   - **Generated-workspace seal & drift (`42a4f72`):** Worktree sealing, worktree settlement, and `sync_worktree` preserve `scope::seal_snapshot` and `scope::only_generated_drift` so post-submit verification builds inside declared gitignored `generated` workspaces never cause false `post_submission_drift` or `drift`. Two parallel worktree writers may declare the same gitignored `kind: "generated"` workspace path (e.g., `build/` or `target/`) while grant paths remain strictly disjoint from each other and from all sibling workspaces.
   - **Recoverable stray writer creates (`6426346`):** Worktree `mr_submit` and `mr_progress` preserve `contract::scope_finding` so regular non-protected, non-symlink stray `create` files (e.g., `__pycache__/*.pyc`) inside a writer's worktree remain recoverable `error` findings (allowing the worker to delete and resubmit without bricking the batch), while `protected` touches, `readOnly` drift, symlinks, and unexpected `modify`/`delete` remain hard `critical` findings.
   - **Authoritative operator route limits (`22e8b36`, `0cfd260`):** `Route.input_limit`, `ProviderRouteSpec`, `live::provider_routes(base)`, `provider_routes` capability enforcement, and `source_digest` re-verification before commit are already landed on `main` and are preserved verbatim inside `modelrelay-ops::provider` and exposed in the `egui` Settings route editor.
7. **In-batch recovery sequencing (`c01da30`, `034d8ed`):** Both **Architect-authorized scope amendments** (`mr_close(action: "amend_scope")`) and **Coordinator-owned pre-execution dispatch recovery** (`mr_activate_wave(action: "replace_pre_ready")` + pre-reservation hash/route validation) land and pass verification in **Phase 3a BEFORE unlocking parallel worktree writers (`maxConcurrentWriters: 2`) in Phase 3b**, using only the existing 7-tool MCP surface while keeping `s.plan` strictly frozen and immutable.
8. **Validate-all-before-mutate MCP diagnostics:** Every one of the 7 MCP tools runs a complete non-mutating validation pass first and returns **all** schema, argument, precondition, scope, drift, and receipt/attestation blockers together (preserving top-level `code`/`detail`/`hint`/`findings` alongside a typed, content-free `errors: Vec<ValidationIssue>`). Recoverable validation/receipt/attestation errors (including `mr_settle` receipt mismatches like `route`/`skill_hash`/`events`/`pending != 0`) never mutate or permanently brick the batch; genuine integrity violations (`post_submission_drift`, `git_drift`, `read_only_drift`, `protected`, `unexpected` modify/delete/link) still fail closed to `blocked` while disclosing all findings at once; `dispatcher_required` failures never leak permit hashes or sensitive store state.
9. **Observable behavior changes & offline boundary:**
   - **Binary resource ownership swap:** `modelrelay.exe` becomes strictly headless (linking zero GUI/tray crates and embedding only `application.rc`); `modelrelay-tray.exe` becomes the dedicated `eframe` + `glow` host (embedding `tray.rc` with all 5 tray state icons at 7 sizes). `modelrelay tray [--port PORT]` spawns `modelrelay-tray.exe` detached with job-breakaway; launching a second instance focuses the running companion window and exits `0`. `tests/offline/windows_resources.ps1` updates accordingly.
   - **Operator log location & format:** Moves from `<install-dir>/operator-<ms>-<pid>.log` to `<install-dir>/logs/operator-<ts>-<pid>.jsonl`. User-facing error hints and desktop tests (`desktop_windows.py`, `live_cli.py`) update to match.
   - **Store checksum compatibility:** All new fields on `State`, `Task`, and `Record` in `crates/modelrelay-mcp` use `#[serde(default, skip_serializing_if = "...")]` so existing `v3.2` and `v3.3` `current.json` stores load and re-serialize with exact checksum parity.
   - **Offline implementation only:** No live binaries in `local/operator/`, `~/.config/opencode/opencode.json`, LM Studio, or pilot project files are mutated during implementation.

---

## Phased Delivery Plan

Unifying the `v3.4` core/MCP/logging work with the `egui` Tray/UI overhaul eliminates rework by building `modelrelay-plugin-sdk` extensions and the shared `modelrelay-ops` crate upfront before layering MCP, logging, and the `egui` surfaces on top. Implementation proceeds in **7 dependency-ordered, independently verifiable phases**:

---

### Phase 1 — Unified `modelrelay-plugin-sdk`, Capability-Based Host Routing, `allow_remote_backend` & First-Party Plugins

#### `crates/modelrelay-plugin-sdk`
- Modify [`crates/modelrelay-plugin-sdk/src/lib.rs`](../crates/modelrelay-plugin-sdk/src/lib.rs), [`backend.rs`](../crates/modelrelay-plugin-sdk/src/backend.rs), [`provider.rs`](../crates/modelrelay-plugin-sdk/src/provider.rs), [`skill_binding.rs`](../crates/modelrelay-plugin-sdk/src/skill_binding.rs); add `src/integration.rs` and `src/settings.rs`.
- **`settings.rs` (capability `"settings_schema"`):** Typed declarative schema structs matching [`docs/ui-tray-plan.md`](ui-tray-plan.md#81-shared-declarative-settings-schema-types-modelrelay_plugin_sdksettings) (`SettingsSchemaReply`, `SettingsSection`, `SettingField`, tagged `FieldKind::{Text, Integer, Float, Boolean, Enum, SocketAddr, FilePath}`, `EnumOption`, `SettingValue::{String, Int, Float, Bool}`). Strict `#[serde(deny_unknown_fields)]`, zero secret/credential fields.
- **`backend.rs`:**
  - Add `#[serde(default)] pub allow_remote_backend: bool` to `OperatorBeginParams` (defaults to `false`, preserving wire parity).
  - Add `"discover_models"` types: `EndpointParams { endpoint: SocketAddr, #[serde(default)] allow_remote_backend: bool }`, `DiscoveredModel { key, display_name, kind, size_bytes }`, `DiscoverModelsReply { models }`.
  - Add `"starter_presets"` types: `StarterPresetsReply { presets: Vec<StarterPreset> }` (each preset contains `id`, `name`, `description`, `profiles: Vec<StarterProfileSpec>`, `routes: Vec<StarterRouteSpec>`, `roles: Vec<StarterRoleSpec>` with model-key placeholder/template and backend-owned `settings` JSON).
- **`provider.rs`:**
  - Implemented `routes: Option<Vec<ProviderRouteSpec>>` (`{ id, context, input_limit?, output_cap }`) on `ProviderFragmentParams` and `ApplyConfigParams`. Provider rendering requires the `provider_routes` capability and verified routes. MCP-only operations and removal omit them.
  - Add `McpDeliveryParams { relay_url, modelrelay_exe, mcp_role }` and tagged `McpDeliveryMode::{ManagedFile { location }, GuidedManual { title, steps, command_args, snippet_json, cli_command, verify_hint }}`.
  - Update `serve_provider` to optionally dispatch `"mcp_delivery"` (defaulting to `ManagedFile { location }`) and `"settings_schema"` (when capability is advertised).
- **`skill_binding.rs`:**
  - Add backward-compatible `BindingParams { #[serde(default, skip_serializing_if = "Option::is_none")] pub skills_dir: Option<String> }` accepted alongside `{}` by `serve_skill_binding`.
- **`integration.rs`:**
  - Composable `IntegrationPlugin` trait + `serve_integration` stdio runner so any multi-capability plugin (`kind: "platform"`, `"provider"`, `"skill_binding"`) serves only the exact methods advertised in `capabilities()` (`provider`, `mcp_config`, `skills_layout`, `skill_binding`, `settings_schema`) without duplicating framing or handshake code.

#### `crates/modelrelay-core`
- Modify [`crates/modelrelay-core/src/config.rs`](../crates/modelrelay-core/src/config.rs), [`plugin_host.rs`](../crates/modelrelay-core/src/plugin_host.rs), [`supervisor.rs`](../crates/modelrelay-core/src/supervisor.rs), and [`live.rs`](../crates/modelrelay-core/src/live.rs).
- **Plugin `kind: "platform"` & capability routing:**
  - Accept `"backend" | "provider" | "skill_binding" | "platform"` in both `config.rs` (`registry_from_dir`) and `plugin_host.rs` (`load_pins`).
  - Keep `backend_only` / `Supervisor` / `live.rs` strictly requiring `kind == "backend"` + `"lifecycle"`.
  - Add `PluginClient::start_integration(plugins_dir, plugin_id, required_caps)` (enforcing `manifest.kind != "backend"`, `pin.kind == manifest.kind`, SHA-256 manifest + exe pins, reparse-point checks, `hello` capability parity, `required_caps ⊆ capabilities`).
  - Add `PluginClient::start_backend_query(plugins_dir, plugin_id, required_caps)` for short-lived read-only backend RPCs (`settings_schema`, `discover_models`, `starter_presets`, `validate`) without launching a lifecycle session.
  - Add inert helpers: `PinnedPluginInfo`, `list_pinned_plugins(plugins_dir)` (reads pinned manifests without running executables), and `sole_plugin_with_capability(plugins_dir, cap)`.
- **`allow_remote_backend` security contract ([`docs/ui-tray-plan.md`](ui-tray-plan.md#6-security--remote-backend-contract-allow_remote_backend)):**
  - Extend `Pins` in `live.rs` with `#[serde(default)] allow_remote_backend: bool`.
  - Add `Config::load_with_options(root, registry, allow_remote_backend)` and `Supervisor::open_with_options(...)` (defaulting existing `Config::load` / `Supervisor::open` to `allow_remote_backend = false`):
    - When `false`: require `backend.endpoint.ip().is_loopback() && port != 0`.
    - When `true`: require `!backend.endpoint.ip().is_unspecified() && port != 0` AND fail closed (`Error::Config`) if `pins.desktop.is_some()`.
  - Forward `allow_remote_backend` inside `OperatorBeginParams` to the backend plugin.
  - Surface `remote backend (unencrypted)` visibly in `modelrelay doctor`, `modelrelay status`, and tray/UI status helpers whenever `!backend.ip().is_loopback()`.
  - Keep proxy listener unconditionally bound to `127.0.0.1:<port>`.

#### First-Party Plugins (`plugins/`)
- Add `plugins/t3-code/` (`Cargo.toml`, `Cargo.lock`, `plugin.json`, `src/main.rs`) and retire `plugins/t3-opencode-binding/`; update [`Cargo.toml`](../Cargo.toml) `exclude`.
- **`plugins/t3-code` (`kind: "platform"`, `capabilities: ["skill_binding", "mcp_config"]`):**
  - Uses `serve_integration`.
  - `skill_binding` (`binding`): `id: "t3-code"`, `WORKER_MD` parameterized over `{{skills_dir}}` (checking `ModelRelay v3.4` header, worktree skill-path fallback, strict sequential `READY` handshake), `DISPATCHER_MD` consuming `mr_plan.workflow`, `mr_status.researchRouting`, and `mr_activate_wave.assignments[].dispatch` (`isolation`, `route`, `skill`, `skillHash`, `override` → `target.providerInstanceId`/`model`/`options`, `sync_worktree`, `mode: "async"`, zero same-turn post-delegate calls).
  - `mcp_config` (`mcp_delivery`): validates optional loopback `relay_url`, `modelrelay_exe`, `mcp_role`; returns `McpDeliveryMode::GuidedManual` with exact pinned `["<abs-modelrelay.exe>", "mcp", ...]` command args, JSON server snippet, T3 Code Settings steps, and verification hint (never mutating `~/.t3/`).
- **`plugins/opencode-provider` (`capabilities: ["provider", "provider_routes", "mcp_config", "skills_layout", "settings_schema"]`):**
  - Use verified routes in `provider_fragment` and provider install/update via `apply_config`. Reject empty or missing routes during rendering to keep the operator preset authoritative.
  - Implement `settings_schema` (target `provider | mcp | all`, loopback `relay_url`, optional `mcp_role`) and explicit `mcp_delivery` (`ManagedFile`).
- **`plugins/lmstudio-backend` (`capabilities: ["validate", "inspect", "lifecycle", "settings_schema", "discover_models", "starter_presets"]`):**
  - Update `Adapter::hello()` to advertise all 6 capabilities.
  - Handle `"settings_schema"`, `"discover_models"` (strictly read-only `system` namespace `listDownloadedModels`, never loading/unloading/downloading, respecting `allow_remote_backend` loopback guard), and `"starter_presets"` (emitting reviewed Dual-Profile Architect + Developer starter preset parameterized by model key, matching `architect-sdk-native.json` / `developer-sdk-native.json` + 9 prediction fields so it passes both `validate` and `operator_begin`) cleanly in `bridge.rs` pre-`setup` loop.
  - Allow non-loopback `SocketAddr` in `Adapter::setup` only when `OperatorBeginParams.allow_remote_backend == true` (while enforcing `!ip.is_unspecified()`).

---

### Phase 2 — Shared `modelrelay-ops` Transactional Engine, `v3.4` Skills & Active-Batch Guard

#### `crates/modelrelay-skills`
- Bump `modelrelay_skills::VERSION` from `"v3.3"` to `"v3.4"`.
- Add `safe_skills_dir(rel)` and `render_with_binding_in(binding, skills_dir)` substituting `{{skills_dir}}` cleanly before hashing.
- Update the 5 generic templates under [`crates/modelrelay-skills/templates/`](../crates/modelrelay-skills/templates/) (`shared.md`, `architect.md`, `coordinator.md`, `developer.md`, `dispatch.md`, `README.md`), preserving zero vendor/platform references:
  - `shared.md`: document `isolation: "worktree"` (`maxConcurrentWriters = 2` disjoint writers) vs `isolation: "shared"` (`maxConcurrentWriters = 1`), plus local-first / explicit-user-authorized cloud override policy.
  - `architect.md`: follow `mr_plan.workflow` and `mr_status.researchRouting` verbatim (`prefer_direct`, `research_tasks`, optional user-requested `override`); document Architect-only `mr_close(action: "amend_scope")` recovery when a Coordinator escalates an omitted `research`/`generated` workspace or workspace op.
  - `coordinator.md`: follow `mr_activate_wave.assignments[].dispatch` verbatim; note mixed reader + worktree-writer settlement order (`mr_settle` waits for reader before integrating onto main checkout); document Coordinator-owned `mr_activate_wave(action: "replace_pre_ready")` for pre-`READY` dispatch failures (without Architect intervention) and pausing/escalating to Architect on omitted-workspace scope findings; keep Coordinators local by default.
  - `developer.md`: distinguish `isolation: "worktree"` (call `mr_submit(action: "sync_worktree")` once after `READY` if `syncWorktreeRequired`, edit strictly inside worktree, submit from worktree) vs `isolation: "shared"` (preserve `v3.3` reader deferral gate).
  - `dispatch.md`: follow `dispatch.isolation`, `dispatch.route`, `dispatch.skill`, `dispatch.skillHash`, and `dispatch.override` verbatim; default `cleanup_worktree: false`.

#### Active-Batch Guard & Shared `crates/modelrelay-ops`
- **Active-batch guard ([`crates/modelrelay-mcp/src/store.rs`](../crates/modelrelay-mcp/src/store.rs)):**
  - Export `BatchGuard::{None, Closed { batch, state }, Active { batch, state }, CorruptOrUnverified { reason }}` and `pub fn inspect_active_batch(project: &Path) -> BatchGuard` (resolving common main Git repo root, checking `pending.json` and `current.json` checksum/binding integrity, failing closed on active or corrupt state, returning `None` for non-Git directories).
- **New workspace crate `crates/modelrelay-ops`** (`Cargo.toml`, `src/lib.rs`, `src/provider.rs`, `src/skills.rs`, `src/config_mgr.rs`, `src/plugins.rs`, `src/diagnostics_report.rs`, `src/logs.rs`; pure typed library APIs consumed identically by `modelrelay-cli` and `modelrelay-ui`, zero UI dependencies):
  - **`ops::provider` (capability-routed integration manager):**
    - Routes by capability (`provider` / `mcp_config`) via `PluginClient::start_integration`; auto-scopes default `all` → `mcp` on `mcp_config`-only platform plugins like `t3-code`.
    - Handles both `McpDeliveryMode::ManagedFile` (full transactional plan/diff/backup/receipt/drift/link/apply/rollback, preserving `0cfd260`'s authoritative `live::provider_routes(base)` lookup, `provider_routes` capability check, and `source_digest` re-verification before commit) and `McpDeliveryMode::GuidedManual` (read-only plan/status rendering with zero writes/receipts; write refusal with actionable message).
    - Emits structured **duplicate-MCP advisory** whenever a `provider` plugin targets `mcp` while a pinned `platform` plugin also advertises `mcp_config` (recommending `--target provider`).
  - **`ops::skills` (skills manager + active-batch guard + receipt enumeration):**
    - Uses `sole_plugin_with_capability` / `start_integration` (`skills_layout` + `skill_binding`), passes `BindingParams { skills_dir }`, renders via `render_with_binding_in`, and supports seamless `t3-opencode` → `t3-code` upgrade + byte-identical 1-step rollback.
    - Adds `list_managed_projects(install_dir)` scanning `<install-dir>/skill-state/` (zero private DB) returning typed per-project summaries (`project`, `version`, `binding`, `provider`, `skills_dir`, `drift_state`, `batch_guard`, `reversible`).
    - Enforces `inspect_active_batch`: `plan`/`status` always succeed and report `BatchGuard`; `install`/`update`/`uninstall`/`rollback` fail closed before confirmation AND immediately prior to commit whenever `Active` or `CorruptOrUnverified`.
  - **`ops::config_mgr` (transactional operator config & 1-step rollback):**
    - Read/write typed `config/relay.json` + `config/pins.json` (including `allow_remote_backend`, desktop policy SHA-256 computation, live backend `validate` RPC check, exact JSON diff preview, timestamped backup under `<install-dir>/config-backups/<ts>/` with `manifest.json` + hashes, atomic write + re-pin, rollback receipt, drift-checked 1-step rollback).
    - Enforces relay-stopped requirement before mutating live `config/` files (refusing mutation while busy/draining).
  - **`ops::plugins` (inert directory scanner & `plugins/pins.json` manager):**
    - Scans `<install-dir>/plugins/*/plugin.json` without executing any plugin binary; computes actual manifest & executable SHA-256 digests; compares against `plugins/pins.json` (`PinnedAndVerified`, `Unpinned`, `HashMismatch`, `Missing`); provides transactional pin / re-pin / unpin with backup + atomic write.
  - **`ops::diagnostics_report`:** Moves the structured offline `Report` analyzer out of `modelrelay-cli` into `modelrelay-ops` so both `modelrelay diagnostics report` and the `Diagnostics` UI tab share identical metrics.
- **Thin `modelrelay-cli` wrappers:**
  - Add `#[command(alias = "integration")]` on `Command::Provider`.
  - Delegate `provider`, `skills`, and `diagnostics report` directly to `modelrelay-ops`, preserving byte-identical CLI flags, `APPLY` confirmation prompts, and exit codes.

---

### Phase 3 — MCP Recovery, Deterministic Dispatch, Cloud-Assist, Validate-All & Worktree Parallel Writers (`modelrelay-mcp`)

Modify [`crates/modelrelay-mcp/src/lib.rs`](../crates/modelrelay-mcp/src/lib.rs), [`store.rs`](../crates/modelrelay-mcp/src/store.rs), [`capacity.rs`](../crates/modelrelay-mcp/src/capacity.rs), [`contract.rs`](../crates/modelrelay-mcp/src/contract.rs), [`scope.rs`](../crates/modelrelay-mcp/src/scope.rs), [`engine.rs`](../crates/modelrelay-mcp/src/engine.rs), and [`mcp.rs`](../crates/modelrelay-mcp/src/mcp.rs).

Per [`docs/roadmap.md`](roadmap.md), Phase 3 lands in **two gated sub-phases** so in-batch scope and pre-execution dispatch recovery are verified **before** unlocking `maxConcurrentWriters: 2`:

#### Phase 3a — Deterministic Dispatch, Cloud-Assist, Validate-All & In-Batch Recovery (Before Enabling Parallel Writers)
- **Contract additions (100% `v3.2`/`v3.3` store checksum-compatible via `#[serde(default, skip_serializing_if = "...")]`):**
  - Typed `RouteOverride { provider, model, options, reason }` with `canonical_route()` and strict `validate_override` bounds (`Task.override`, `State::expected_route(i)` replacing hardcoded `"modelrelay/developer"` in `receipt_findings`).
  - Immutable `ScopeAmendment` audit records on `State.amendments` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`): `{ plan_hash, batch, task_id, revision, timestamp, reason, findings, workspaces, paths, operations, file_hashes, revalidation_outcome }`. `s.plan` itself is **never** mutated.
  - Immutable `FailedAttempt` audit records on `Record.failed_attempts` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`): `{ attempt, native_id, child_id, permit_digest, events, reason, timestamp, revoked_at }` (surfaced in `mr_review` with `permit_digest` redacted at compile time).
  - Effective-scope helpers (`scope::effective_task(&s, i)` / `scope::effective_workspaces(&s, i)`) combining frozen `s.plan.tasks[i]` with approved `ScopeAmendment`s for assignment `i` during delta/seal/revalidation/settlement checks while keeping `s.plan` untouched.
- **Deterministic dispatch & route selection (exact 7-tool surface preserved):**
  - `detect_installed_skills(project)` verifies all 3 role files (`architect`, `coordinator`, `developer`) against `<exe_dir>/skill-state/<hash(P)>/receipt.json`.
  - **`mr_status`:** Optional `research_tasks: Option<u32>` and `research_override: Option<RouteOverride>` → emits typed `researchRouting` (`direct` on `modelrelay/architect` for `1`; `coordinated` with `modelrelay-coordinator` on `modelrelay/architect` + `leafSkill`/`leafRoute`/`leafOverride`/`readyLine`/`brief` for `>= 2`).
  - **`mr_plan`:** Optional `prefer_direct: bool` and per-task `override`; stores `head_base = tracked_only(&base)`; returns typed `workflow` (`mode`, `role`, `skill`, `skillHash`, `route`, `isolation`, optional `override`, plus `readyLine` + coordinator `brief` for coordinated mode) on both validation and freeze responses.
  - **`mr_activate_wave` (pre-reservation validation + enriched `dispatch`):**
    - Resolves the worker skill hash from the verified Developer role receipt (`detect_installed_skills`) and the route from `State::expected_route(i)`.
    - Rejects malformed activation arguments, conflicting explicit `skill_hash` (e.g., passing Coordinator's skill hash instead of Developer's — S34's mix-up), or conflicting explicit `route` **before** reserving work, returning a clear corrective hint with zero state mutation.
    - Emits `DispatchBrief { role, skill, skill_hash, route, isolation, override, sync_worktree_required, brief }` with `READY v3.4` line.
- **Architect-authorized scope amendments (`mr_close(action: "amend_scope", ...)` — `c01da30`):**
  - Strictly Architect-only (`--role coordinator` and `--role developer` fail closed with `role_denied`).
  - Accepts typed `{ action: "amend_scope", batch?, assignment, plan_hash, revision, scope_reviewed: true, reason, workspaces: [{ path, kind: "generated" | "research", ops }], file_hashes: { path: hash } }`.
  - Validates completely before mutating: `plan_hash == s.plan_hash`, `revision == expected_revision` (rejects stale/replayed approvals), `scope_reviewed == true`, non-empty `reason`, no Git drift (`HEAD == s.head`, `!staged`), zero protected paths, zero symlinks, zero unrelated source-code changes outside the approved `generated`/`research` workspace artifacts, and exact match between `file_hashes` and current on-disk hashes of the reviewed artifacts.
  - Preserves `s.plan` frozen and untouched; appends `ScopeAmendment` to `State.amendments`; re-evaluates the assignment's submission and snapshot under the effective scope (re-sealing the reviewed snapshot if the valid Developer submission was previously blocked/rejected solely by the omitted workspace/op); clears `s.blocked` only when revalidation passes with zero remaining critical/error findings.
  - Coordinator then resumes normal `mr_settle` in the same batch (verifying original permit, native identity, completion evidence, and snapshot against the effective scope), preserving completed work and dependencies without redispatching a valid Developer task.
- **Coordinator-owned pre-execution dispatch recovery (`mr_activate_wave(action: "replace_pre_ready", ...)` — `034d8ed`):**
  - Accessible to `--role coordinator` (and Architect) with zero Architect intervention required; denied to `--role developer` with `role_denied`.
  - Accepts typed `{ action: "replace_pre_ready", assignment, permit | permit_file, native_id, child_id, events, settled, pending, reason, permit_dir? }`.
  - Validates completely before mutating:
    - Assignment is active, not settled, has zero submissions (`submitted.is_none()`), and zero progress milestones (`progress.is_empty()`).
    - Original permit (or `permit_file`) matches `s.records[i].permit_digest` (rejects stale/invalid permits with `dispatcher_required`).
    - Original child identity (`native_id`, `child_id`) passes strict `native_identity` checks and matches any previously recorded identity.
    - Terminal pre-`READY` failure verified: `settled == true && pending == 0`, AND `events` contains **none** of `"READY"`, `"WORK"`, `"DONE"` (rejects ambiguous execution/cancellation and any attempt that reached `READY`).
    - Unchanged checkout verified: `HEAD == s.head`, `!staged`, snapshot matches `s.base` (allowing only prior `42a4f72` generated drift on settled tasks), protected files untouched, and active sibling `reader_seal` / sibling work completely preserved.
  - Records immutable `FailedAttempt` on `Record.failed_attempts`, revokes the old permit (overwriting `permit_digest` and deleting old `permit_file` if used), and issues a fresh one-use permit (inline or in `permit_dir`) plus refreshed `dispatch` with the verified Developer skill hash and approved route. Old revoked permits are rejected permanently by `mr_settle` and subsequent `replace_pre_ready`.
- **Validate-all-before-mutate error aggregation across all 7 tools (`mcp.rs`, `scope.rs`, `engine.rs`):**
  - Define typed, content-free `ValidationIssue { code, severity, field?, task?, path?, detail?, hint?, recoverable }` and attach `errors: Vec<ValidationIssue>` (skip-if-empty) on `AgentError` / MCP error envelopes while keeping top-level `code`, `detail`, `hint`, and `findings` 100% backward-compatible.
  - **`mcp.rs` (`parse_tool_args` & argument checks):** Inspect all missing required fields, unknown fields, type/enum errors, and mutually exclusive/dependent parameter conflicts (e.g., `permit` + `permit_file`, `diff_filter`, `action`, `research_tasks`) in one pass before returning.
  - **`mr_plan` (`scope::validate_in`):** Collect all plan/task/path/baseline/protected/workspace/grant/override/dependency/overlap errors across the entire plan in one pass instead of stopping at the first `?`.
  - **`mr_activate_wave`:** Validate `action`, `max_slots`, `isolation`, `skill_hash`, `route`, `permit_dir`, checkout drift, grant preconditions, eligibility (and `replace_pre_ready` checks) together before mutating anything.
  - **`mr_submit`:** Aggregate all argument, worktree/sync preconditions, drift, scope (preserving `6426346` recoverable stray regular `create`), check, deliverable, predicate, and unchanged blockers together; never mutate or block on recoverable argument/submission errors (blocking only on genuine `critical` findings).
  - **`mr_settle`:** Aggregate all argument, permit, receipt (`native_id`, `child_id`, `skill_hash`, `route`, `events`, `settled`/`pending`), drift, seal, and `inspect` (with effective amended scope) blockers together. Write `s.records[i].receipt = Some(receipt)` **only** when `ok == true` and compute `s.blocked = f.iter().any(Finding::is_critical)` so recoverable receipt errors (`route`, `skill_hash`, `events`, `unsettled`, etc.) return `ok: false` with all blockers and zero permanent batch lock, while genuine integrity violations (`post_submission_drift`, `git_drift`, `unexpected` modify/delete/link, `protected`) still fail closed to `blocked`. When `dispatcher_required` fails, return all non-sensitive schema/argument blockers alongside `dispatcher_required` without disclosing permit hashes or store secrets.
  - **`mr_close`:** Validate drift, staged files, `head_ok`, `approval_check` (`native_settled`, `pending`, `reason`), `checks_passed`, `scope_reviewed`, target assignment/batch (and `amend_scope` fields) together in one pass before mutating state.
  - **`mr_review` / `mr_status`:** Aggregate all input validation errors (`diff_filter`, `research_tasks`, `research_override`, `relay_url`, target resolution) together in one pass; surface recorded `amendments` and `failedAttempts` (permit-redacted) in `mr_review`.

#### Phase 3b — Worktree-Isolated Parallel Writers (`maxConcurrentWriters: 2`, Unlocked After Phase 3a Passes)
- **Unified common-repo & worktree validation (`lib.rs`, `store.rs`):**
  - `resolve_git_roots(path)` uses `git rev-parse --show-toplevel`, `--show-prefix`, and `git worktree list --porcelain` to resolve `(main_repo, Option<linked_worktree>)`, rejecting symlinks/reparse points and unregistered paths.
  - `verify_linked_worktree(main_repo, candidate)` validates any explicit worktree path against `worktree list --porcelain` and guarantees `candidate != main_repo`.
  - `store_dir_in(project)` always hashes `main_repo` so `P`, `W1`, and `W2` share one `agent-v3/<hash(P)>/` store and `owner.lock`.
- **Capacity (`capacity.rs`):**
  - Set `max_concurrent_writers: route.max_parallel.min(2)` when relay capacity is verified (failing closed to `1` when `max_parallel == 1` or relay unreachable/blocked/draining).
- **Contract & Scope (`contract.rs`, `scope.rs`):**
  - Backward-compatible optional fields (`#[serde(default, skip_serializing_if = "...")]`): `State.head_base`, `Record.{isolation, worktree_path, worktree_base, worktree_synced}`.
  - `State::eligible_for(local_slots, allow_worktree)`:
    - Counts only local tasks (`r#override.is_none()`) against `local_slots` (cloud overrides consume 0 local GPU slots); caps wave size at `2`.
    - Under `allow_worktree`: allows up to 2 writers concurrently when `allow_pair == true` and `scope::tasks_disjoint(a, b)` holds (zero grant-path overlap, zero parent/child path-prefix collision, zero grant-vs-workspace collision; note that two worktree writers MAY share the same gitignored `kind: "generated"` workspace path such as `build/` or `target/` because each runs in its own linked worktree and `generated` files are never integrated onto `P`). Under `shared`: preserves `v3.3` `maxConcurrentWriters = 1`.
  - `scope::apply_tracked_deltas(src_root, dst_root, base, target, allowed_paths)`: pre-validates every destination path (no symlinks/reparse points, strict hash conflict check against `base` → fails closed with `integration_conflict` before ANY write), applies atomically via temp+sync+rename with rollback on I/O failure. Shared by both `sync_worktree` and `mr_settle`.
- **Worktree engine flows (`engine.rs`, `mcp.rs`) — preserving `42a4f72`, `6426346`, `c01da30`, and `034d8ed` in worktree mode:**
  - **`mr_activate_wave`:** Optional `isolation: "auto" | "shared" | "worktree"` (default `"auto"`). Single-task waves default to `"shared"`; 2-task waves containing any writer assign `"worktree"` to writers (never 2 writers on `"shared"`). Sets `sync_worktree_required = tracked_only(&s.base) != s.head_base` with explicit `sync_worktree` instruction in `dispatch.brief`.
  - **`mr_submit`:** Adds `action: "sync_worktree"` and optional `worktree: Option<String>`.
    - `sync_worktree`: verifies clean linked worktree `W` at `s.head`, verifies `P` matches `s.base` (allowing `scope::only_generated_drift` on `P` per `42a4f72` since only tracked deltas `head_base -> base` are copied), applies `head_base -> base` tracked deltas into `W`, records `worktree_base` + `before`, marks `worktree_synced = true`.
    - `submit`/`progress` on worktree assignment: requires valid linked `W != P`, enforces `worktree_sync_required` if uncommitted settled edits exist on `P`, diffs strictly against `W` (preserving `6426346` recoverable stray regular `create` via `scope_finding`, leaving `P` untouched), and seals `W` via `digest_in(W, &scope::seal_snapshot(&s.plan, &effective_task, &wt_files))` so post-submit verification builds inside `W`'s declared `generated` workspace do not cause false `post_submission_drift`.
  - **`mr_settle`:** Adds optional `cleanup_worktree: bool` (default `false`).
    - For worktree assignments: refuses non-destructively with `reader_active` if a `readOnly` sibling is still active on `P`; re-verifies `W` seal via `scope::seal_snapshot` (plus raw-snapshot fallback per `42a4f72`, else `post_submission_drift`) and `P` baseline (allowing `scope::only_generated_drift` on `P` per `42a4f72`, else `drift`); validates receipt (`route == expected_route(i)`); atomically integrates ONLY `deliverable` deltas from `W` into `P`; verifies `P` diff; updates `s.base`; deletes `permit_file`; removes `W` via `git worktree remove --force` ONLY when `cleanup_worktree == true` (`worktreeCleaned: true/false`).
  - **`mr_close` (`approve` on `committed` gate & `amend_scope` on worktree assignments):** Refreshes `s.head_base = tracked_only(&files)` when `s.head` advances; `amend_scope` verifies `file_hashes` against `W` (for worktree assignments) or `P` (for shared assignments).
  - **`mr_review`:** Includes optional `isolation`, `worktree_path`, and `route` (when overridden) on `ReviewRecord`; computes live diff from `worktree_path` for active/submitted worktree assignments.

---

### Phase 4 — Structured Operator Logging & `modelrelay logs` CLI

- Add `crates/modelrelay-core/src/logging.rs`; modify [`crates/modelrelay-core/src/lib.rs`](../crates/modelrelay-core/src/lib.rs), [`live/interruption.rs`](../crates/modelrelay-core/src/live/interruption.rs), [`live.rs`](../crates/modelrelay-core/src/live.rs), [`live/desktop.rs`](../crates/modelrelay-core/src/live/desktop.rs), [`proxy.rs`](../crates/modelrelay-core/src/proxy.rs), [`scheduler.rs`](../crates/modelrelay-core/src/scheduler.rs), [`control.rs`](../crates/modelrelay-core/src/control.rs), `crates/modelrelay-ops/src/logs.rs`, [`crates/modelrelay-cli/src/cli.rs`](../crates/modelrelay-cli/src/cli.rs), and [`crates/modelrelay-cli/src/main.rs`](../crates/modelrelay-cli/src/main.rs).
- **Typed JSONL operator logger (`crates/modelrelay-core/src/logging.rs`):**
  - Pure-Rust UTC ISO-8601 timestamp formatter (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
  - Typed `LogLevel` (`debug` | `info` | `warn` | `error`), `LogValue` (`Bool | Int | Uint | Str`), and `LogRecord` (`schema: 1`, `ts`, `level`, `component`, `event`, `pid`, optional `run_id`, `request_id`, `plugin_id`, `reason`, `detail`, `fields`).
  - Content-free sanitization via `crate::ipc::sanitize_detail` on every `detail`/`reason`/`plugin_id`/`Str` value; prompts, responses, tool arguments, permits, and secrets are structurally excluded.
  - Writes to reparse-checked `<install-dir>/logs/operator-<YYYYMMDDTHHMMSSZ>-<pid>.jsonl`, rotates at `4 MiB` (up to `4` rotations per run), and prunes old `operator-*.jsonl` files on `init` to retain at most `16` newest regular files.
  - Panic hook logs `level: Error, component: "panic", event: "panic"` with `file` and `line` only (never panic payload text).
  - Wires `interruption.rs`, `live.rs`, `live/desktop.rs`, `proxy.rs`, `scheduler.rs`, and updates guidance strings in `control.rs` / `live.rs` to reference `logs/operator-*.jsonl` and `modelrelay logs`.
- **Shared read-only log reader (`crates/modelrelay-ops/src/logs.rs`) & `modelrelay logs` CLI:**
  - `modelrelay logs [--tail N] [--level debug|info|warn|error] [--component NAME] [--run ID] [--file PATH] [--json]`.
  - Rejects symlinks/reparse points and files `> 16 MiB`, parses `LogRecord` lines safely (skipping/counting malformed lines), supports filtering + tailing, and is shared by both CLI and the `Diagnostics` UI tab.

---

### Phase 5 — Cross-Platform Tray/UI Skeleton & Mandatory Windows Event-Loop Validation Gate

- Update [`Cargo.toml`](../Cargo.toml) & [`Cargo.lock`](../Cargo.lock) strictly `--offline` from verified cache; create `crates/modelrelay-tray-platform/`, `crates/modelrelay-tray-windows/`, and `crates/modelrelay-ui/`; refactor [`crates/modelrelay-tray/`](../crates/modelrelay-tray/) and [`crates/modelrelay-cli/`](../crates/modelrelay-cli/).
- **Workspace dependencies (`Cargo.toml` — pinned to verified offline cache versions):**
  - Add `egui = "=0.33.3"`, `eframe = { version = "=0.33.3", default-features = false, features = ["glow", "default_fonts", "accesskit"] }`, `image = { version = "=0.25.10", default-features = false, features = ["ico", "png"] }`, `rfd = "=0.17.2"` (verifying exact minimal feature set with `cargo check --offline` so zero network fetches occur).
  - Add workspace members: `crates/modelrelay-ops`, `crates/modelrelay-tray-platform`, `crates/modelrelay-tray-windows`, `crates/modelrelay-ui`.
- **Lean headless `modelrelay.exe`:**
  - Remove `modelrelay-tray` dependency and `Command::TrayHost` from `crates/modelrelay-cli` (`modelrelay.exe` links **zero** `egui`/`eframe`/`winit`/`glow`/`rfd` crates).
  - Remove `tray.rc` from [`crates/modelrelay-cli/build.rs`](../crates/modelrelay-cli/build.rs) (embedding only `application.rc`).
  - Update `live::spawn_tray(port)` to locate sibling `modelrelay-tray.exe` beside `modelrelay.exe` and spawn it detached with `CREATE_BREAKAWAY_FROM_JOB` (`modelrelay-tray.exe --port <port>`).
- **Platform abstraction (`crates/modelrelay-tray-platform`):**
  - Pure cross-platform traits: `PlatformTray` (icon state `Running | Busy | Pending | Error | Stopped`, tooltip update, event channel `LeftClick(Anchor)` / `RightClick(Anchor)` / `DoubleClick` / `TaskbarRestored` / `FocusMainWindow`), `SingleInstance` (`acquire_or_focus_existing`), `HostLifetime` (`verify_independent_host`), `OsTheme` (`is_dark_mode`), `FilePicker` (pick folder / pick file).
- **Windows implementation (`crates/modelrelay-tray-windows`):**
  - Dedicated hidden Win32 message-only/tool window thread owning `Shell_NotifyIconW` (`NOTIFYICON_VERSION_4`, 5 state icons loaded from `modelrelay-tray.exe` resources + non-MSVC fallback), `TaskbarCreated` auto-restore, DPI/monitor-work-area anchor calculation (`Shell_NotifyIconGetRect` with `GetCursorPos` + `MonitorFromPoint`/`GetMonitorInfoW` fallback), `Local\ModelRelay.Tray` single-instance mutex + registered wake message (`WM_MODELRELAY_FOCUS`) so launching a second instance focuses the existing window and exits `0`, and `verify_independent_host()`.
- **`crates/modelrelay-ui` skeleton & `crates/modelrelay-tray` host:**
  - Embed `application.rc` + `tray.rc` into `modelrelay-tray.exe` ([`crates/modelrelay-tray/build.rs`](../crates/modelrelay-tray/build.rs)).
  - Cosmetic `config/ui.json` loader/saver (`schema: 1`, `theme: system | dark | light`, `window_size`, `default_port`; missing/corrupt falls back cleanly).
  - Bounded non-blocking background worker thread (`worker.rs`): single serialized mutation queue + concurrent read-only status/inspect queries, sending typed events back to UI + calling `egui::Context::request_repaint()`.
  - Persistent sleeping `eframe` + `glow` event loop ([`crates/modelrelay-tray/src/main.rs`](../crates/modelrelay-tray/src/main.rs)):
    - Zero continuous redraws when hidden (repaints ONLY on tray events, background poll timer `2s` visible/busy / `5s` hidden+idle, or worker completion messages).
    - Borderless always-on-top non-taskbar `egui` tray popover viewport anchored cleanly to the tray rect/monitor work area, opening on left-click & right-click, dismissing on focus loss / `Esc`.
    - Main companion window (`Overview` shell) opening on double-click / popover navigation / second-instance wake, hiding back to tray on close (`X`) without stopping relay or exiting tray.
- **Mandatory Windows Event-Loop Validation Gate (checkpoint before Phase 6):**
  - Offline checks: verify `cargo tree -p modelrelay-cli` has zero GUI crates; headless `modelrelay-ui` state-machine unit tests pass without display/GPU; `windows_resources.ps1` verifies 5 tray icon groups on `modelrelay-tray.exe`.
  - Interactive Windows desktop gate (explicit user approval required before live execution): verify zero idle redraws, instant popover open/position/dismiss across DPI/taskbar edges, double-click/hide/second-instance focus, `TaskbarCreated` restore, and job-breakaway.

---

### Phase 6 — Full `egui` Companion Surfaces

All views live in pure cross-platform `crates/modelrelay-ui/src/views/` (`overview.rs`, `projects.rs`, `settings.rs`, `schema_form.rs`, `diagnostics.rs`, `setup.rs`) and call ONLY `modelrelay-ops` + `modelrelay-core` (zero Win32 calls, zero vendor hardcoding):

- **Complete Tray Popover (`popover.rs`):**
  - Header (brand badge, actual verified state pill, Refresh, Open Window).
  - Status card (listener, backend + `(owned desktop)` / `(external)` / `(remote)` chip, live load progress bar & phase, active/queued counts, last verified profile, short-residency switch chip).
  - Primary controls (`Start` / `Recover & Start`, `Stop`, `Restart`, locked while pending).
  - Blocked/Recovery high-contrast banner + `Inspect & Recover…` button; Unconfigured setup prompt + `Run Initial Setup…` button.
  - Contextual Diagnostics strip (running & not draining only, legal phase buttons + `Open tab ↗`).
  - Navigation rows (`Overview`, `Projects` with async cached update/drift/active-batch badge, `Settings`) and `Quit tray (leaves relay running)` footer (disabled during lifecycle mutations).
- **Tab 1 — `Overview` (`views/overview.rs`):**
  - Live verified status hero card, load progress bar, active/queued gauges, per-route capacity table, full structured `Blocked details` card + content-free **Copy diagnostics summary** button, and offline `Run Doctor Check` banner.
- **Tab 2 — `Projects` (`views/projects.rs`):**
  - Auto-discovered `skill-state/` project cards via `ops::skills::list_managed_projects`, `+ Add Project…` via `FilePicker` (`rfd`), `Refresh All`, read-only skill-state + `BatchGuard` badges, expandable plan/diff preview, and 2-click inline confirmation for `Install` / `Update` / `Switch Binding…` / `Rollback` / `Uninstall` (disabled whenever active-batch guard fails closed or drift/link checks fail).
- **Tab 3 — `Settings` (`views/settings.rs` + `views/schema_form.rs`):**
  - **Section 1 — Relay & Profiles:** default port (`127.0.0.1`), UI theme (`System` / `Dark` / `Light`), models/profiles/routes (including optional `input_limit` for compaction tuning, synced via `provider_routes`)/roles editor, dynamic declarative `schema_form` renderer driven by backend `settings_schema` RPC + validated raw-JSON fallback.
  - **Section 2 — Backend & Desktop Policy:** backend plugin selector, endpoint `SocketAddr`, explicit `allow_remote_backend` checkbox + unencrypted LAN/VPN warning + one-time **"Resolve hostname → IP"** helper + automatic local desktop policy disablement when remote, local desktop executable/probe pickers with auto SHA-256 computation and policy summary.
  - **Section 3 — Integrations (Providers & MCP):** cleanly split into **LLM Providers (`provider` capability)** (dynamic route limit sync from Relay config, transactional Plan/Install/Update/Rollback/Uninstall) and **MCP Registration (`mcp_config` capability)** (rendering `ManagedFile` transactions OR read-only `GuidedManual` copyable setup card + duplicate-MCP advisory with 1-click switch to `target: provider`).
  - **Section 4 — Plugins & Pins:** inert `plugins/` manifest table with capability chips, SHA-256 verification status, and confirmed Pin / Re-pin / Unpin actions.
  - **Safe Apply & 1-Step Rollback:** backend `validate` RPC check + exact `relay.json`/`pins.json` diff + state-aware actions (`Backup & Apply` when stopped; `Stop Relay, Backup & Apply` with optional restart checkbox when running & idle; disabled when busy/draining) + drift-checked **Rollback Previous Config**.
- **Tab 4 — `Diagnostics` (`views/diagnostics.rs`):**
  - Live capture controls (`Standard`, `Detailed`, `Stop Capture`, `Export`), inline offline `ops::diagnostics_report` viewer (session totals, per-profile latency/TPS medians, hardware VRAM/GPU/power/CPU tables, open any `.jsonl` via `FilePicker`), and read-only recent `ops::logs` structured operator log viewer (level/component filters, content-free).
- **Guided `Initial Setup` Wizard (`views/setup.rs`):**
  - Auto-shown when `config/relay.json` or `config/pins.json` is missing (and re-runnable from Settings):
    1. **Step 1 — Plugins & Backend Connection:** inert plugin review & initial pinning, endpoint (`127.0.0.1:1234` or explicit `allow_remote_backend`), optional desktop launch binary, optional read-only `discover_models` probe with manual model-key fallback.
    2. **Step 2 — Starter Profiles & Routes:** queries backend `starter_presets`, edits high-level knobs, validates live via backend `validate` RPC.
    3. **Step 3 — Integrations (Optional):** LLM provider card + single-select MCP Owner radio (`t3-code` GuidedManual vs standalone provider vs Skip — automatically scoping provider to `target: provider` when a shared platform host owns MCP).
    4. **Step 4 — Review & Apply:** exact diff of `plugins/pins.json`, `config/relay.json`, `config/pins.json`, optional provider config → confirmed atomic write + `doctor` verification → transitions to `Overview` (never auto-loading a model).

---

### Phase 7 — Independent Acceptance Suites, Existing Suite Updates & Living Documentation

- Update [`tools/test.ps1`](../tools/test.ps1) to build/fmt/clippy/test `plugins/t3-code/Cargo.toml` (replacing `plugins/t3-opencode-binding`), check headless `modelrelay-ui` + `modelrelay-ops` unit suites, verify `modelrelay.exe` links zero GUI crates, run updated [`tests/offline/windows_resources.ps1`](../tests/offline/windows_resources.ps1) (checking 5 tray icon states on `modelrelay-tray.exe`), and execute `tests/offline/v34_acceptance.py`.
- Update existing offline & desktop suites ([`skills_cli.py`](../tests/offline/skills_cli.py), [`v33_acceptance.py`](../tests/offline/v33_acceptance.py), [`mcp_contract.py`](../tests/offline/mcp_contract.py), [`concurrency31.py`](../tests/desktop/concurrency31.py), [`desktop_windows.py`](../tests/desktop/desktop_windows.py), [`live_cli.py`](../tests/desktop/live_cli.py)) for `t3-code`, `v3.4` version/header, `maxConcurrentWriters: 2`, `logs/operator-*.jsonl`, and standalone `modelrelay-tray.exe`.
- Build comprehensive independent offline acceptance suite **`tests/offline/v34_acceptance.py`** + Rust headless tests covering every pillar:
  1. **Architect-authorized scope amendments (`c01da30`) & Coordinator pre-execution dispatch recovery (`034d8ed`):**
     - Scope amendment recovery: omitted `research` or `generated` workspace / op escalated by Coordinator → Architect approves exact reviewed artifacts via `mr_close(action: "amend_scope")` (denied to `--role coordinator`/`--role developer`), verifying frozen `s.plan` remains unchanged, audit record preserves plan hash/batch/task/revision/timestamp/reason/findings/paths/ops/file hashes/outcome, and Coordinator resumes normal `mr_settle` in the same batch without redispatching; negative tests proving refusal of stale `plan_hash`/revision approvals, unrelated source edits, protected paths, Git/post-submission drift, and invalid identities/permits.
     - Pre-execution dispatch recovery: reproduces **S34's Coordinator-hash mix-up** (rejecting wrong-role skill hash & conflicting route before reserving work with corrective hint), demonstrates Coordinator recovery via `mr_activate_wave(action: "replace_pre_ready")` **without Architect intervention** (recording `FailedAttempt`, revoking old permit, issuing fresh permit with verified Developer hash & approved route, preserving sibling work & frozen plan), and proves refusal of stale/revoked permits, identity mismatches, checkout/protected drift, ambiguous execution/cancellation (`pending > 0` / `!settled`), and any attempt that reached `READY`.
  2. **Worktree-isolated parallel writers (Wave 1 clean HEAD + Wave 2 `sync_worktree`):** Two disjoint writers activated simultaneously (`waveSize == 2`, `maxConcurrentWriters == 2`, `isolation == "worktree"`), real linked `git worktree add` checkouts, concurrent per-worktree `mr_submit` (verifying isolated `build/` churn stays out of main checkout and preserving both `42a4f72` generated-workspace seal tolerance and `6426346` recoverable stray regular creates), `mr_settle` fail-closed integration (default preserving worktree + `cleanup_worktree: true` removing cleanly), Wave 2 `sync_worktree`, `reader_active` settlement ordering, `post_submission_drift` / `integration_conflict` / `worktree_required` / `worktree_sync_required` fail-closed refusals.
  3. **Deterministic dispatch, route selection & validate-all MCP diagnostics:** 3-role skill receipt lookup, `mr_plan` `workflow` (`direct` vs `coordinated`, `prefer_direct: true`), `mr_activate_wave` `dispatch` (`route`/`skill`/`skillHash`/`isolation`), `mr_status` `research_tasks: 1` vs `3`, and **multi-blocker validate-all checks** across all 7 tools (`mr_plan` returning multiple task/workspace/baseline errors in one call; `mr_close` disclosing drift + all missing attestations together; `mr_settle` disclosing multiple recoverable receipt errors such as bad `route` + bad `skill_hash` + `pending: 1` together WITHOUT permanently blocking the batch so a clean retry succeeds, while `post_submission_drift` still fails closed to `blocked` alongside `native_identity`; `mr_submit` and `mr_activate_wave` disclosing all argument/precondition blockers at once; zero permit disclosure on `dispatcher_required`).
  4. **Cloud-assist override, shared T3 MCP & SDK contracts:** Assignment `override` in `mr_plan`/`mr_status`, per-assignment route validation in `mr_settle`, zero local GPU slot consumption, `plugins/t3-code` (`kind: "platform"`, `serve_integration`, `GuidedManual` zero-mutation `plan` + write refusal, parameterized `skills_dir`), `opencode --target provider` + duplicate-MCP advisory + `provider_routes` (`input_limit` + `source_digest`), `lmstudio-backend` (`settings_schema`, read-only `discover_models` against mock WS peer, `starter_presets` validation parity), synthetic legacy schema-less plugin compatibility, and seamless `v3.3 (t3-opencode)` → `v3.4 (t3-code)` upgrade & rollback.
  5. **Shared `modelrelay-ops`, active-batch guard & `allow_remote_backend`:** Active/closed/corrupt/`pending.json` batch guard behavior; operator config edit/backup/re-pin/1-step rollback + drift refusal; inert plugin pinning; `allow_remote_backend` loopback/remote/desktop-conflict enforcement.
  6. **Structured operator logging & `modelrelay logs`:** ISO-8601 UTC JSONL schema, level/component/run filtering, `--tail` & `--json`, bounded rotation + retention pruning, reparse-point refusal, zero prompts/permits/secrets.
  7. **Headless `modelrelay-ui` & tray contracts:** State-machine & view-model tests (no display/GPU required) covering all tray states, blocked/pending lockouts, active-batch UI blocking, remote-backend warning + desktop disablement, declarative schema form validation, setup wizard progression, config apply/rollback flows, and `v3.2`/`v3.3` store checksum compatibility.
- Refresh living documentation ([`README.md`](../README.md), [`STATUS.md`](../STATUS.md), [`DECISIONS.md`](../DECISIONS.md), [`TESTING.md`](../TESTING.md), [`docs/roadmap.md`](roadmap.md), [`docs/architecture.md`](architecture.md), [`docs/platforms.md`](platforms.md), [`docs/skills-and-agent.md`](skills-and-agent.md), [`docs/operator-cli.md`](operator-cli.md), [`docs/ui-tray-plan.md`](ui-tray-plan.md)).

---

## Verification Plan

### Automated Offline Tests

```powershell
# Full offline regression across root workspace + all independent plugin/fixture manifests:
# cargo fmt --check, cargo check --all-targets, cargo clippy --all-targets -- -D warnings,
# cargo test --locked --offline, offline builds, windows_resources.ps1, and all offline Python suites
./tools/test.ps1

# Verify modelrelay.exe links ZERO GUI/tray crates (egui, eframe, winit, glow, rfd)
cargo tree -p modelrelay-cli --offline

# Verify Python syntax across all offline/desktop/opencode suites
python -B -m py_compile tests/offline/*.py tests/desktop/*.py tests/opencode/*.py

# Verify concurrency contract tests offline
python -B tests/desktop/concurrency31.py Contracts

# Check whitespace and patch hygiene
git diff --check
```

### Gated Interactive Desktop & Live Verification (Held for Separate Explicit Approval)

Not executed automatically — paused for explicit user approval at each gate:
1. **Phase 5 → Phase 6 Mandatory Windows Event-Loop Validation Gate:** Launch standalone `modelrelay-tray.exe` from a job-free interactive Windows desktop terminal to verify zero idle CPU/GPU redraws, instant borderless `egui` popover positioning/dismissal across taskbar edges & DPI scales, double-click open / `X` hide / second-instance focus wake, `TaskbarCreated` Explorer-restart restore, and job-breakaway.
2. **Post-Phase 7 Desktop/Tray Regression & Live Rollout:** Run `./tools/test.ps1 -Desktop -Tray -Lifetime` in an isolated desktop session; upon separate release approval, deploy `v3.4` binaries to `local/operator/` (upgrading `t3-opencode` → `t3-code`), scope global `opencode.json` to `--target provider`, register shared `modelrelay mcp` in T3 Code via `modelrelay integration plan t3-code`, and run a live `v3.4` Taskboard benchmark comparing `v3.4` parallel worktree writers vs. the `v3.3` baseline (`1361.2 s`, `107/107` requests, `2` transitions).
