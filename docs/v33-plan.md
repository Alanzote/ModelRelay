# ModelRelay v3.3 Specification (Plugin Decoupling, Typed SDK & Unified `modelrelay mcp`)

This document specifies the implemented **v3.3** contracts. `v3.4` (worktree-isolated parallel writers, `maxConcurrentWriters: 2`) is explicitly out of scope; `maxConcurrentWriters` remains `1`.

---

## Pillar 1: Unified `modelrelay.exe` and Typed `modelrelay mcp`

### Library Boundary & Typed Serialization
- [`crates/modelrelay-mcp`](../crates/modelrelay-mcp/) (`modelrelay-mcp` crate, `version = "3.3.0"`) is a **strictly decoupled workspace library crate** (`src/lib.rs`, no standalone binary target), folded into [`crates/modelrelay-cli`](../crates/modelrelay-cli/) (`modelrelay.exe`).
- `modelrelay-mcp` depends only on `modelrelay-skills`, `serde`, `serde_json`, and target-gated `windows-sys` (CNG RNG). It has **zero** imports or coupling into `crates/modelrelay-core` (`scheduler.rs`, `proxy.rs`, or hardware supervisor internals).
- Relay capacity continues to be queried strictly over loopback HTTP `GET /status`, failing closed to `maxConcurrentInference = 1`, `maxConcurrentWriters = 1`, `recommendedParallelTasks = 1` whenever unreachable, blocked, or draining.
- Standalone `modelrelay-agent.exe`, legacy `modelrelay-agent` CLI commands, and `agent_install.rs` are completely retired and replaced by `modelrelay mcp`.
- All production JSON serialization across `crates/` and `plugins/` uses typed `#[derive(Serialize, Deserialize)]` structs (zero hand-constructed `json!()`).

### Multi-Project Root Resolution
- Every agent operation resolves an explicit project root (canonical Git work-tree root, `rev-parse --show-prefix == ""` and `--is-inside-work-tree == "true"`):
  - Explicit `project` argument on a tool call takes precedence; otherwise unambiguous single MCP root (from `initialize.params.roots`) or unambiguous `cwd` (failing closed with `code: "project_root"` if multiple roots exist and `project` is omitted, or if the path is not a Git root).
- External state lives in `MODELRELAY_AGENT_HOME` (or `%TEMP%\ModelRelay\agent-v3`), keyed by Git hash of canonical repo root, protected by `owner.lock` (OS file lock), atomic write-and-rename (`pending.json` -> `current.json`), and binding checksum.
- All Git and filesystem operations execute against the resolved `project` root without mutating process-global `cwd`.

### `modelrelay mcp [--role architect|coordinator|developer] [--relay-url URL]`
- **Transport:** Strict MCP JSON-RPC 2.0 over stdio (supporting both newline-delimited JSON-RPC frames and `Content-Length:` headers, replying in the matching framing mode; default newline-delimited JSON per MCP stdio spec).
- **Zero stdout pollution:** Only valid JSON-RPC 2.0 messages are written to stdout; internal diagnostics go to stderr only.
- **Process isolation:** Runs as an isolated child process spawned by the MCP client (independent of the background `modelrelay` hardware operator daemon) and coordinates solely via the OS-locked external store (`current.json`) and loopback `GET /status`.
- **Protocol methods:** `initialize` (returns `protocolVersion`, `capabilities: { tools: {} }`, `serverInfo`), `notifications/initialized`, `notifications/roots/list_changed`, `ping`, `tools/list`, `tools/call`.
- **Static, KV-cache-friendly typed tool surface (7 tools):**
  1. `mr_status` — Store readiness (`none` or active/closed batch summary), loopback relay `capacity` (`verified`, `maxResidentProfiles`, `maxConcurrentInference`, `maxConcurrentWriters: 1`, `recommendedParallelTasks`, `sharedContextTokens`, `unifiedKvCache`, `routes`), and top-level `roleRoutes` (emitted once, not duplicated inside `capacity`). Optional `project`, `batch`, `relay_url`.
  2. `mr_plan` — Accepts a typed `plan` object directly (with full nested `Plan`/`Task`/`Grant`/`Workspace` JSON Schema advertised in `tools/list`, no temp `plan.json` required) plus `validate_only: bool` (default `false`) and optional `project`. Runs full baseline/grant/workspace validation, content-free missing/unknown structural field diagnostics, and `undeclared_ignored_dirs` warnings.
  3. `mr_activate_wave` — Queries loopback relay capacity internally (unless explicit `max_slots` `1|2` is given, capped to `<= 2`, `maxConcurrentWriters = 1`), reserves 1–2 compatible tasks in a single transaction, and returns `waveSize`, `maxSlots`, `maxConcurrentWriters`, `capacityVerified`, and `assignments` (`assignment`, `readOnly`, `activated`, `skillHash`, `scratch`, compact `dispatch: { role, brief }`, plus private `permit` or external `permitFile` when `permit_dir` is set). Permits are **never** placed inside `dispatch.brief`, `review`, `status`, or error messages (enforced statically by `DispatchBrief` and `ReviewRecord`). Optional `skill_hash` override or automatic detection from the project's external skill receipt.
  4. `mr_submit` — Worker submission and recovery: supports `action: "submit" | "task" | "resume" | "progress"` (default `"submit"`). For `"submit"`, accepts typed `{ assignment, outcome, checks, deliverables, predicates, unchanged }` where `checks` maps check names to numeric process exit codes (`0` = passed) and `deliverables` maps deliverable names to concise results. For `"progress"`, accepts `{ assignment, milestone }`. For `"task"`/`"resume"`, returns frozen scope details.
  5. `mr_settle` — Dispatcher settlement: typed `{ assignment, permit | permit_file, native_id, child_id, skill_hash, route?, events?, settled?, pending?, next? }`. Auto-deletes `permit_file` on verified settlement (`permitFileDeleted: true`). Supports atomic `next: true` single-slot chaining; when settling via `permit_file` with `next: true`, automatically writes the chained task's one-use permit into the same private directory without exposing plaintext permits in transcripts.
  6. `mr_review` — Compact review + `settledSummary` + optional scoped diff (`diff_assignment`, `diff_filter: "all" | "unexpected" | "research"`, `include_patches: bool`). `ReviewRecord` omits `permit_digest`, `before`, and `after` at compile time.
  7. `mr_close` — Explicit root transitions: `action: "approve" | "accept" | "accept_settled" | "block" | "abandon"`, target `batch` or `assignment`, and required typed boolean attestations (`native_settled`, `scope_reviewed`, `checks_passed`, `pending`, `reason`). Never silently defaults attestations to `true`.
- **Optional `--role` scoping:**
  - Unscoped (default) or `--role architect`: exposes all 7 tools.
  - `--role coordinator`: `mr_status`, `mr_activate_wave`, `mr_settle`, `mr_close` (only `action: "block"` permitted; other actions fail closed with `code: "role_denied"`).
  - `--role developer`: `mr_status`, `mr_submit` (other tools fail closed with `code: "role_denied"`).
- **Content-free structured errors:** Tool execution errors return `isError: true` with compact JSON `{ ok: false, schema: "v3-alpha", code, detail?, hint?, next, unevaluated }` (never echoing permits, file contents, or raw plan values).
- **Skill hash pinning:** `mr_activate_wave` automatically detects and verifies the installed Developer skill SHA-256 from the project's external skill receipt (or accepts explicit `skill_hash`), failing closed with `code: "skill_not_installed"` if neither is present (zero hardcoded historical hashes or `.opencode/skills/` paths).

---

## Pillar 2: LM Studio Backend Plugin Reorganization

### Binary & Manifest Layout (`plugins/lmstudio-backend`)
- Primary `[[bin]]` **`lmstudio-backend`** (`src/main.rs` -> live supervised lifecycle adapter, formerly `--example native-live`):
  - Manifest `plugins/lmstudio-backend/plugin.json`:
    ```json
    {
      "schema": 1, "host": 1, "kind": "backend", "id": "lmstudio",
      "executable": "lmstudio-backend.exe", "min": 1, "max": 1,
      "capabilities": ["validate", "inspect", "lifecycle"]
    }
    ```
  - `hello` reply: `{"plugin":"lmstudio","version":1,"capabilities":["validate","inspect","lifecycle"]}`.
- Separate read-only `[[bin]]` **`lmstudio-observer`** (`src/observer.rs`, implements `modelrelay_plugin_sdk::backend::ObserverPlugin` + `serve_observer`):
  - Manifest `plugins/lmstudio-backend/observer.json`:
    ```json
    {
      "schema": 1, "host": 1, "kind": "backend", "id": "lmstudio-observer",
      "executable": "lmstudio-observer.exe", "min": 1, "max": 1,
      "capabilities": ["validate", "inspect", "observation"]
    }
    ```
  - Compiled-out zero-mutation safety intact: no load/unload/lifecycle code linked.
- Separate offline test stub `[[example]]` **`lmstudio-fixture`** (`src/fixture.rs`, formerly `--example native-fixture`):
  - Manifest `plugins/lmstudio-backend/fixture.json`:
    ```json
    {
      "schema": 1, "host": 1, "kind": "backend", "id": "lmstudio-fixture",
      "executable": "lmstudio-fixture.exe", "min": 1, "max": 1,
      "capabilities": ["validate", "inspect", "simulation"]
    }
    ```

### Host Capability & Staging (`crates/modelrelay-core/src/{live.rs,scheduler.rs}`)
- `live.rs` and `scheduler.rs` require capability `"lifecycle"` (replacing `"qualification"` on backend plugin manifests). `"qualification"` now refers solely to bounded `modelrelay qualify` runs (`mode: "qualification"`, `QualificationLimit`).
- `Preset::stage` in `live.rs` stages into `plugins/<plugin-id>/` (using `self.host.plugin.manifest.id`, e.g. `plugins/lmstudio/`) instead of hardcoded `plugins/native/`.

---

## Pillar 3: Dedicated OpenCode `provider` Plugin (`plugins/opencode-provider`)

### Generic Core Contract & Shared SDK (`crates/modelrelay-plugin-sdk`, `crates/modelrelay-core/src/plugin_host.rs`, `crates/modelrelay-cli/src/provider.rs`)
- Core crates contain **zero** OpenCode schemas, provider JSON, MCP server JSON formats, or `.opencode/skills/` path assumptions.
- Shared [`crates/modelrelay-plugin-sdk`](../crates/modelrelay-plugin-sdk/) provides typed length-prefixed stdio framing (`framing`), manifest/pinning structs (`manifest`), and trait-based runners (`ProviderPlugin` + `serve_provider`, `SkillBindingPlugin` + `serve_skill_binding`, `ObserverPlugin` + `serve_observer`).
- Manifest discovery (`crates/modelrelay-core/src/config.rs` / `plugin_host.rs`) supports `kind` in `{"backend", "provider", "skill_binding"}` while keeping `modelrelay discover` 100% inert (no plugin execution).
- Explicit enablement & pinning via `<plugins-dir>/pins.json` (`schema: 1`, mapping `id` -> `{ kind, manifest_sha256, executable_sha256 }`). Unpinned, mismatched, symlinked, or reparse-point plugins fail closed without execution.
- `provider` plugin RPC methods (`capabilities: ["provider", "mcp_config", "skills_layout"]`):
  - `skills_layout` `{}` -> `SkillsLayoutReply { skills_dir }` (validated safe relative path).
  - `config_location` `{}` -> `ConfigLocationReply { env_root, fallback_home_rel, rel_path }`.
  - `provider_fragment` `{ relay_url? }` -> standalone provider JSON fragment.
  - `apply_config` `ApplyConfigParams { current_json, mode, target, relay_url, modelrelay_exe, mcp_role }` -> `ApplyConfigReply { desired_json, managed_keys }`.
- Generic `crates/modelrelay-cli/src/provider.rs` owns canonical ancestor path normalization (consistent across missing vs. existing parent directories), link/reparse/hardlink checks, external receipts (`<home>/provider-state/<target-hash>/receipt.json`), `pending.json` crash lock, full file backup, SHA-256 drift/conflict refusal, explicit `APPLY` confirmation (stripping PowerShell UTF-8 BOM), atomic staging & rename, and exact 1-step `rollback`.

### OpenCode `provider` Plugin Implementation (`plugins/opencode-provider`)
- Standalone Cargo package (`plugins/opencode-provider/Cargo.toml` + `Cargo.lock`, excluded from root workspace, depending only on `modelrelay-plugin-sdk`, `serde`, and `serde_json`).
- Manifest `plugins/opencode-provider/plugin.json`:
  ```json
  {
    "schema": 1, "host": 1, "kind": "provider", "id": "opencode",
    "executable": "opencode-provider.exe", "min": 1, "max": 1,
    "capabilities": ["provider", "mcp_config", "skills_layout"]
  }
  ```
- Owns:
  1. `providers.modelrelay` fragment (`architect` 524,288 / 32,768; `developer` 131,072 / 16,384; `reasoning_effort: "high"`; `input: ["text", "image"]`; `tools: true`; `reasoningField: "reasoning_content"`).
  2. Local stdio MCP server registration under `mcp.servers.modelrelay`:
     ```json
     {
       "type": "local",
       "command": ["<abs-path-to-modelrelay.exe>", "mcp"]
     }
     ```
     When configured with a non-default loopback `--relay-url`, appends `["--relay-url", "<origin>"]` so `modelrelay mcp` queries the matching relay port.
  3. OpenCode skill target directory layout: `.opencode/skills`.
- CLI surface in `modelrelay`:
  - `modelrelay provider plan|status|install|update|uninstall|rollback <PLUGIN_ID> [--target provider|mcp|all] [--config PATH] [--relay-url URL] [--mcp-role ROLE] [--plugins-dir DIR]`

---

## Pillar 4: Pluggable Skill Platform Bindings (`--binding`) & MCP-Native `v3.3` Roles

### Generic Core & `crates/modelrelay-skills`
- [`crates/modelrelay-skills`](../crates/modelrelay-skills/) (`VERSION = "v3.3"`) compiles only the 100% platform-agnostic generic role templates in [`crates/modelrelay-skills/templates/`](../crates/modelrelay-skills/templates/) (`shared.md`, `architect.md`, `coordinator.md`, `developer.md`, `dispatch.md`, `routes.json`).
- `modelrelay_skills::render_with_binding(binding: &SkillBinding)` accepts a typed generic `SkillBinding { id, worker_md, dispatcher_md }` supplied at runtime by the enabled `skill_binding` plugin and renders all 3 self-contained `SKILL.md` files + typed `SkillManifest`.
- Role templates are MCP-native (`mr_status`, `mr_plan`, `mr_activate_wave`, `mr_submit`, `mr_settle`, `mr_review`, `mr_close`) and recommend private `permit_dir` / `permit_file` settlement chaining so plaintext permits stay out of transcripts.

### Skill Binding Plugin (`plugins/t3-opencode-binding`)
- Standalone Cargo package (`plugins/t3-opencode-binding/Cargo.toml` + `Cargo.lock`, excluded from root workspace, depending only on `modelrelay-plugin-sdk`, `serde`, and `serde_json`).
- Implements `SkillBindingPlugin` + `serve_skill_binding` from `modelrelay-plugin-sdk`.
- Manifest `plugins/t3-opencode-binding/plugin.json`:
  ```json
  {
    "schema": 1, "host": 1, "kind": "skill_binding", "id": "t3-opencode",
    "executable": "t3-opencode-binding.exe", "min": 1, "max": 1,
    "capabilities": ["skill_binding"]
  }
  ```
- Owns all T3 Code delegation details (`orchestrator_capabilities`, `delegate_task`, `task_status`, `childThreadId`, `providerInstanceId: opencode`, and sequential `skill` -> SHA-256 hash -> `READY` handshake).

### `modelrelay skills` Transactions (`crates/modelrelay-cli/src/skills.rs`)
- `modelrelay skills plan|status|install|update|uninstall|rollback [PROJECT] [--binding NAME] [--provider NAME] [--plugins-dir DIR]`:
  - Resolves `provider` plugin (`skills_layout` -> e.g. `.opencode/skills`) and `skill_binding` plugin (`binding` -> `SkillBinding`) via the pinned plugin host.
  - Records `binding`, `provider`, and `skills_dir` in the external skill receipt (`receipt.json`), preserving backward compatibility for upgrading/rolling back existing `v3.2` receipts.
  - `modelrelay mcp` automatically reads the project's external skill receipt (verified on disk) to pin the exact installed `modelrelay-developer/SKILL.md` SHA-256 without hardcoding `.opencode/skills/` or `t3-opencode`.
