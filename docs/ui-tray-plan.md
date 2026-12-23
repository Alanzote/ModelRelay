# ModelRelay Tray & Desktop UI Specification (`egui`, Cross-Platform Architecture)

This document is the locked architectural and UX specification for overhauling ModelRelay's Windows tray and desktop companion onto a cross-platform `egui` architecture, alongside the shared transactional operations layer (`modelrelay-ops`, including the skill active-batch guard) and declarative plugin settings contracts.

This plan is decoupled from `v3.4` worktree-isolated parallel writers (`maxConcurrentWriters: 2`) and preserves all core invariants in [AGENTS.md](../AGENTS.md): single-supervisor authority, actual-state-only reporting, loopback-by-default security, zero vendor hardcoding in core/UI, zero private app databases, and fail-closed transactional safety.

---

## 1. Hard Invariants & Non-Goals

- **No vendor hardcoding in core or UI:** `modelrelay-core`, `modelrelay-ops`, `modelrelay-ui`, `modelrelay-tray-platform`, and `modelrelay-tray-windows` must contain **zero** LM Studio, Qwen, OpenCode, or T3 Code schemas, field names, or paths. All plugin-specific settings, presets, discovery, and config mutations flow through typed, capability-gated RPCs in `modelrelay-plugin-sdk`.
- **Actual state only — never optimistic:** Tray icons, tooltips, popover badges, and companion window controls reflect verified named-pipe `Status` snapshots and completed operations. Async lifecycle/transaction work runs off the UI thread; controls lock while an operation is pending.
- **No automatic model loads or unauthorized shutdowns:** Opening the tray, popover, Setup, Settings, or Projects never loads a model, stops an external backend, or modifies live files without explicit user review and confirmation. Quitting the tray always leaves a running relay untouched.
- **No private app database:** Managed projects are discovered directly from existing external skill receipts (`<install-dir>/skill-state/`). Cosmetic UI preferences live solely in a tiny, unpinned, schema-validated `config/ui.json` ignored by the relay daemon.
- **Loopback by default:** The ModelRelay proxy listener remains strictly loopback (`127.0.0.1`). Backend endpoints default to loopback; non-loopback endpoints require an explicit `allow_remote_backend: true` opt-in in `config/pins.json` and remain pinned as `SocketAddr` (`IP:port`).
- **Offline & locked builds:** Uses approved Cargo crates already verified in the local cache (`egui` `0.33.3`, `eframe` `0.33.3`, `egui_glow` `0.33.3`, `glow` `0.16.0`, `winit` `0.30.13`, `rfd` `0.17.2`, `image` `0.25.10`) with zero unapproved network fetches or hidden auto-updates.

---

## 2. Binary & Cross-Platform Crate Architecture

### Binary Responsibilities
- **`modelrelay.exe` (`crates/modelrelay-cli`) — Lean, headless CLI & daemon host:**
  - Links **zero** `egui`, `eframe`, `winit`, `glow`, or `rfd` dependencies.
  - Continues to host the CLI, background `__operator`, `qualify`, `diagnostics`, `provider`, `skills`, and `modelrelay mcp`.
  - `modelrelay tray [--port PORT]` spawns `modelrelay-tray.exe` beside `modelrelay.exe` detached with Windows job-breakaway (instead of running `tray-host` inside `modelrelay.exe`).
- **`modelrelay-tray.exe` (`crates/modelrelay-tray`) — Dedicated GUI & tray companion host:**
  - Console-free Windows GUI subsystem binary (`windows_subsystem = "windows"`) that hosts the persistent sleeping `eframe` + `glow` event loop, OS tray integration, borderless `egui` tray popover, and tabbed companion window.
  - Verifies independent host lifetime (`verify_independent_host()`, outside launcher jobs) and enforces single-instance ownership (`Local\ModelRelay.Tray`).
  - **Second-instance behavior:** Launching `modelrelay-tray.exe` (or running `modelrelay tray`) when an instance is already active signals the running instance to bring the main companion window to focus (instead of failing with a duplicate error dialog) and exits cleanly with status `0`.

### Workspace Crate Layout (`crates/`)

| Crate | Platform | Responsibility |
| --- | --- | --- |
| `modelrelay-core` | Cross-platform (target-gated OS) | Proxy, scheduler, supervisor, IPC, diagnostics, recovery, plugin host, `config/relay.json` + `config/pins.json` verification (`allow_remote_backend`). Zero UI dependencies. |
| `modelrelay-ops` *(new)* | Cross-platform (target-gated OS) | Shared transactional engine used identically by `modelrelay-cli` and `modelrelay-ui`: capability-routed integration transactions (`provider` / `mcp_config`, supporting both `ManagedFile` and `GuidedManual` delivery + duplicate-MCP advisories), `skills` transactions + receipt scanning + strict fail-closed `agent-v3` active-batch guard, transactional operator `config` edit/backup/pin/1-step rollback, inert `plugins/` manifest inspection + `plugins/pins.json` pinning, and offline `diagnostics_report` analysis. |
| `modelrelay-plugin-sdk` | Pure cross-platform | Shared typed framing, manifest/pin types (keeping `kind: "backend"` strictly segregated, supporting optional `kind: "platform"` for multi-capability integration hosts), composable `serve_integration` runner, and capability-gated settings schema / discovery / starter-preset / `McpDeliveryMode` / provider route-limit contracts. |
| `modelrelay-tray-platform` *(new)* | Pure cross-platform | OS-agnostic traits: `PlatformTray` (icon state, tooltip, click/double-click events, anchor rect + monitor work area, `TaskbarCreated` restore), `SingleInstance` (acquire + focus-existing signal), `HostLifetime` (independent host check), `OsTheme` (dark/light query), and `FilePicker` (folder/file selection via `rfd` or trait mock). |
| `modelrelay-tray-windows` *(new)* | Windows (`#[cfg(windows)]` + stub) | First platform implementation of `modelrelay-tray-platform`: `Shell_NotifyIconW` (`NOTIFYICON_VERSION_4`, 5 DPI-scaled state ICOs), `TaskbarCreated` re-registration, cursor/tray-rect anchor calculation across multi-monitor/DPI/taskbar edges, `Local\ModelRelay.Tray` mutex + wake message, and `verify_independent_host()`. Future macOS/Linux crates implement the exact same traits. |
| `modelrelay-ui` *(new)* | Pure cross-platform | Pure `egui` presentation, custom theme, tray popover, tabbed main window (`Overview`, `Projects`, `Settings`, `Diagnostics`, `Initial Setup`), async worker message bus, and headless-testable state machine/view models (zero direct Win32 calls). |
| `modelrelay-tray` | Binary host | Thin entry point wiring `eframe` (`glow`), `modelrelay-ui`, `modelrelay-ops`, `modelrelay-core`, and `modelrelay-tray-windows` (with Windows version/icon resources). |
| `modelrelay-cli` | Binary host | Thin CLI entry point delegating `provider`, `skills`, `diagnostics report`, and `tray` launch to `modelrelay-ops` and `modelrelay-core`. |

---

## 3. Event Loop, Rendering & Window Model

### Rendering Backend (`eframe` + `glow`)
- Standardize on `eframe` with the **`glow` (OpenGL)** renderer rather than `wgpu` to minimize GPU VRAM overhead on local-AI workstations (where free VRAM during sustained concurrent inference can dip below 1 GiB), keep binary size lean, and keep offline builds fast.
- **Zero idle redraws:** The persistent event loop stays asleep with zero continuous repainting when all windows are hidden. Repaints are triggered strictly by:
  - Tray icon click / hover / taskbar restore events delivered from `PlatformTray`.
  - Background status-poll ticks (every `2 s` while visible/busy, backed off to `5 s` while hidden & idle/stopped, and immediate refresh on user action or window open).
  - Completion messages from the background async worker thread (status inspect, lifecycle start/stop/restart, diagnostics capture/export, plugin RPCs, project scans, config/skill/provider transactions).
- **Non-blocking worker model:** All named-pipe IPC, plugin spawns, filesystem scans, and transactional commits execute on a dedicated bounded worker runtime (single serialized mutation queue + non-blocking read-only queries) communicating with the `egui` loop via channels + `egui::Context::request_repaint()`. The UI thread never blocks on I/O.

### Window Architecture
1. **Borderless Always-on-Top Tray Popover:**
   - Implemented as a frameless, non-taskbar, always-on-top `egui` viewport (`~300–320 px` wide, auto-height clamped to monitor work area) anchored immediately adjacent to the tray icon / taskbar edge using monitor-aware DPI positioning.
   - **Left-click and right-click** on the tray icon open the same unified `egui` popover (ensuring identical `egui` styling everywhere).
   - **Double-click** on the tray icon opens/focuses the main companion window directly on `Overview`.
   - Dismisses automatically on focus loss (clicking outside), pressing `Esc`, clicking a navigation link into the main window, or selecting `Quit tray`.
2. **One Tabbed Main Companion Window (`ModelRelay`):**
   - Standard decorated OS window (`~920×660` logical px default, resizable, min `760×520`).
   - Closing (`X`) hides the window back to the tray without stopping the relay or exiting the tray host.
   - Left navigation rail (or top tab bar) with 4 tabs: **`Overview`**, **`Projects`**, **`Settings`**, **`Diagnostics`**.
   - When `config/relay.json` or `config/pins.json` is missing/uninitialized, the main window launches in **`Initial Setup` wizard mode** (and can be re-entered anytime via Settings → *Run Initial Setup Wizard*).

### Cosmetic UI Preferences (`config/ui.json`)
- Stored beside `config/relay.json` as `<install-dir>/config/ui.json` (unpinned, ignored by the operator/scheduler/doctor).
- Strictly cosmetic typed schema (`#[serde(deny_unknown_fields)]`):
  - `schema: 1`
  - `theme: "system" | "dark" | "light"` (default `"system"`)
  - `window_size: Option<[f32; 2]>` (clamped to sane bounds on load)
  - `default_port: Option<u16>` (defaults to `1236`)
- Missing or corrupt `ui.json` falls back cleanly to defaults without blocking startup.

---

## 4. Tray Popover Specification

The tray popover provides immediate situational awareness and 1-click daily controls without opening the full window:

```text
┌──────────────────────────────────────────────┐
│ [M] ModelRelay      ● Running     [↻] [↗]   │  ← Brand badge, actual state pill, Refresh, Open Window
├──────────────────────────────────────────────┤
│ Listener  127.0.0.1:1236                     │  ← Actual Verified Status Card
│ Backend   127.0.0.1:1234 (external)          │     • Remote warning chip if allow_remote_backend
│ Activity  Loading developer 64% (12s)        │     • Progress bar while Loading; chunk/phase line
│           [████████████░░░░░░]               │       while Generating / Prompt / Verifying / Draining
│ Slots     1 active · 0 queued                │     • "Last verified: <profile>" when idle
│                                              │     • Short-residency switch chip if > 0
├──────────────────────────────────────────────┤
│  [ Start ]     [ Stop ]     [ Restart ]      │  ← Primary relay controls (locked while pending)
├──────────────────────────────────────────────┤
│ Diagnostics: Off                             │  ← Contextual strip (shown when running & not draining)
│  [ Standard ]  [ Detailed ]    [Open tab ↗]  │     • Swaps to [Stop capture] or [Export] by phase
├──────────────────────────────────────────────┤
│  Overview                                 ›  │  ← Quick navigation into tabbed main window
│  Projects                  [1 update]     ›  │     • Lightweight async cached badge (updates / active batch)
│  Settings                                 ›  │
├──────────────────────────────────────────────┤
│  Quit tray (leaves relay running)            │  ← Footer (disabled while lifecycle op is in flight)
└──────────────────────────────────────────────┘
```

### Popover State Rules
- **Running / Busy / Draining:** Displays verified listener, backend (with `(owned desktop)` / `(external)` / `(remote)` label), active/queued counts, live phase (`Loading <profile> <pct>% (<secs>s)` with progress bar, `Generating`, `Prompt processing`, `Verifying idle`, `Draining`), and last verified profile.
- **Stopped:** Status card displays `Relay stopped · External backend residency unknown.`; only `Start` is enabled.
- **Pending (`Start` / `Stop` / `Restart` / `Diagnostics`):** State pill displays amber `Pending` (`Start pending`, `Recovering`, `Stop pending`, `Restart pending`, `Diagnostics pending`); all conflicting buttons disable until verified status returns.
- **Blocked / Recovery Required:** Replaces the normal activity block with a high-contrast error/warning card showing `BlockReason::label()`, truncated content-free `blocked_detail`, and a primary **`Inspect & Recover…`** button opening the main window on `Overview`. When an interruption journal is pending (`Error::Blocked` with no active run), `Start` relabels to **`Recover & Start`**.
- **Unconfigured (`config/relay.json` or `config/pins.json` missing):** Shows tray icon in `Stopped` / `Setup required` state; popover displays a concise setup prompt and a primary **`Run Initial Setup…`** button.
- **Diagnostics Strip:** Rendered only when running and not draining; displays only actions legal for the current verified diagnostics phase (`Standard` + `Detailed` when `off|stopped|exported|failed|export_failed`; `Stop capture` when `starting|recording`; `Export` when `stopped|export_failed`), plus `Open tab ↗`.
- **Projects Badge:** Refreshed asynchronously from `<install-dir>/skill-state/` when the popover opens (never blocking first paint). Shows a compact neutral/accent badge if any managed project has an available update, drift, or active batch.
- **Quit Tray:** Explicitly labeled `Quit tray (leaves relay running)` and disabled while a non-refresh lifecycle action is executing, preserving exact safety parity with the existing tray.

---

## 5. Main Companion Window & Visual Theme

### Visual Theme
- Follows OS dark/light preference by default (`theme: "system"`), with manual `Dark` / `Light` override in Settings.
- Custom `egui::Visuals` palette tuned for crisp, native-feeling Windows readability:
  - Neutral slate surfaces with subtle card borders, clear typography hierarchy, generous padding, and accessible contrast.
  - Accent/status tokens harmonized directly with the 5 checked-in ModelRelay tray palettes (`Running` green/teal, `Busy` blue, `Pending` amber, `Error/Blocked` red, `Stopped` neutral gray).
  - Full keyboard navigation (`Tab`, `Enter`, `Esc`) and clean DPI scaling.

### Tab 1: `Overview`
- Live verified status hero card (state pill, run ID, PID, listener, backend, ownership mode, `Start` / `Stop` / `Restart` / `Refresh`).
- Live phase, load progress bar, active/queued slot gauges, per-route capacity table (`max_parallel`, `context`, `output_cap`, `switch_grace_ms`), last verified profile, and `short_residency_switches` counter.
- When `Blocked` or `Recovery required`: full structured `Blocked details` panel (`Reason`, `Cause`, `What happened`, `Next step`) plus a **Copy diagnostics summary** button (strictly content-free).
- Offline `doctor` quick-check status banner (config/pins integrity, plugin pin health) with a one-click `Run Doctor Check` button.

### Tab 2: `Projects` (Managed Skills & Active-Batch Guard)
- **Zero-DB Discovery:** Automatically enumerates all receipts in `<install-dir>/skill-state/` (100% synchronized with `modelrelay skills` CLI).
- **Header Actions:** **`+ Add Project…`** (native folder picker via `rfd`, validates local non-symlink Git directory, lets user choose enabled `--binding` and `--provider` plugins, computes read-only `plan`) and **`Refresh All`**.
- **Per-Project Card:**
  - Project name + canonical path, current installed release (`v3.3` / legacy `v3.2`), recorded `binding`, `provider`, and `skills_dir`.
  - Pre-computed read-only status badges:
    - **Skill state:** `Up to date`, `Update available`, `Local drift detected`, `Missing files`, or `Pending crash lock`.
    - **Active-batch guard badge:** `No active batch` (green) vs. `Active batch <ID> (<state>) — writes blocked` (amber/red) or `Agent store unreadable/corrupt — writes blocked` (red).
  - Expandable read-only plan/diff preview (target files, SHA-256 digests, binding/provider metadata).
  - Action buttons: **`Update`** (when clean & outdated), **`Switch Binding…`**, **`Rollback`** (when `reversible == true`), **`Uninstall`**.
  - **2-Click Consent Flow:** Clicking any write action opens a compact inline confirmation bar/modal displaying the exact target paths, action, and SHA-256 summary with an explicit **`Confirm`** button (no typing `APPLY`). Write buttons are disabled whenever the active-batch guard fails closed or local drift/link checks fail.

### Tab 3: `Settings` (4 Sections + Safe Apply & 1-Step Rollback)
Settings allows drafting and live plugin validation at any time, showing an unsaved-changes diff banner.
- **Section 1 — Relay & Profiles:**
  - Default listener port (strictly `127.0.0.1`), cosmetic UI theme (`System` / `Dark` / `Light`).
  - Models list (`id`, `key`), Profiles editor (`id`, `model`, `backend`, `context`, `max_parallel`, `unified_kv_cache`, `switch_grace_ms`), Routes (`id`, `profile`, `output_cap`), and Roles (`id`, `route`).
  - Plugin-specific profile `settings` rendered dynamically from the backend plugin's declarative `settings_schema` RPC (grouped sections, typed controls, inline help), with a toggleable validated raw-JSON fallback.
- **Section 2 — Backend & Desktop Policy:**
  - Select enabled `backend` plugin, configure endpoint `SocketAddr` (`IP:port`).
  - **Remote backend opt-in:** Checkbox *"Allow non-loopback backend endpoint (`allow_remote_backend`)"* (stored in `config/pins.json`). When checked:
    - Displays a prominent warning that backend traffic is unencrypted HTTP/WebSocket and must only be used over a trusted LAN/VPN (e.g. Tailscale/WireGuard), never the public internet.
    - Offers a one-time **"Resolve hostname → IP"** helper button so users can enter a LAN hostname while `relay.json` still pins an exact `SocketAddr` (zero DNS rebinding).
    - Automatically disables and clears local `desktop` launch/close policy (cannot launch or close a process on another host).
  - **Local Desktop Policy (loopback only):** Optional executable path picker (auto-computes pinned SHA-256), `launch_args` flags, and optional `close` policy (service controller / window class / probe binary + SHA-256) with human-readable policy summary matching `Desktop::policy()`.
- **Section 3 — Integrations (Providers & MCP):**
  - Splits cleanly by capability rather than assuming `mcp_config` lives exclusively on `kind: "provider"`:
    - **LLM Providers (`provider` capability):** Lists all enabled `provider`-capable plugins (`plugins/pins.json`), showing live config status (installed/outdated/drifted/unconfigured), target file path, provider-specific options from `settings_schema` (`target: provider | mcp | all`, relay URL, optional `--mcp-role`, custom config path), **"Sync route context/output caps from Relay config"**, and transactional **`Plan`**, **`Install` / `Update`**, **`Rollback`**, **`Uninstall`** via `modelrelay-ops` (diff preview + explicit Confirm click).
    - **MCP Registration (`mcp_config` capability):** Lists enabled `mcp_config`-capable plugins (including multi-capability platform hosts such as `t3-code` that share MCP across multiple agent providers). Renders either transactional `ManagedFile` status/diff/apply/rollback or a read-only `GuidedManual` copyable setup card (exact pinned `["<abs-path-to-modelrelay.exe>", "mcp", ...]` command/snippet, never mutating private app databases). Surfaces a non-blocking **duplicate-MCP advisory** whenever two plugins both manage `modelrelay` MCP (offering a 1-click transactional switch of the standalone provider to `target: provider` so `mcp.servers.modelrelay` is cleanly removed from its config).
- **Section 4 — Plugins & Pins:**
  - Runs inert directory inspection (`plugins/*/plugin.json`, zero plugin execution) and lists all discovered `backend`, `provider`, `skill_binding`, and `platform` plugins alongside current `plugins/pins.json` entries.
  - Displays `id`, `kind`, `executable`, **capability chips** (`backend`, `lifecycle`, `provider`, `mcp_config`, `skills_layout`, `skill_binding`, `settings_schema`, `discover_models`, `starter_presets`), manifest SHA-256, executable SHA-256, and pin status (`Pinned & Verified`, `Unpinned`, `Hash Mismatch`, `Missing`).
  - Lets users explicitly review hashes and **Enable / Pin**, **Re-pin after upgrade**, or **Disable / Unpin** entries in `plugins/pins.json` with backup + confirmation.
- **Safe Apply & 1-Step Operator Config Rollback:**
  - Clicking **Review & Apply** validates all profiles through the backend plugin's `validate` RPC, generates an exact diff of `config/relay.json` and `config/pins.json`, and checks relay state:
    - If **Stopped:** shows diff + explicit **`Backup & Apply`** button. Writes timestamped backup under `<install-dir>/config-backups/<timestamp>/` (with `manifest.json` + previous hashes), atomically writes `relay.json` + updated `pins.json`, updates 1-step rollback receipt, and verifies `doctor` parity.
    - If **Running & Idle:** refuses direct in-place mutation and offers **`Stop Relay, Backup & Apply`** (with optional checkbox *"Start relay after applying"*).
    - If **Busy / Draining:** Apply is disabled with a clear explanation (`Wait for active/queued requests to finish or stop the relay before applying config changes`).
  - **Rollback Previous Config:** Restores the immediately prior `config/relay.json` + `config/pins.json` (when stopped and current disk hashes match the receipt), failing closed on drift.

### Tab 4: `Diagnostics`
- Live capture status badge, **`Start Standard`**, **`Start Detailed`**, **`Stop Capture`**, **`Export`**.
- **Inline Offline Report Viewer:** Automatically loads the latest exported/sealed capture (or any user-selected `.jsonl` file via `rfd`) through `modelrelay-ops::diagnostics_report` and renders structured summary tables:
  - Session totals (wall-clock duration, completed/failed/canceled/dropped counts, startup loads, profile transitions, reloads, reuse count, short-residency switches).
  - Per-profile latency & throughput medians (TTFT, prepare time, generation tok/s, prompt reuse).
  - Hardware telemetry summary when `detailed` samples are present (GPU VRAM peak/free, utilization, power, CPU/RAM).

### Guided `Initial Setup` Wizard
Triggered automatically on first launch when `config/relay.json` or `config/pins.json` is absent, or launched manually from Settings:
1. **Step 1 — Plugins & Backend Connection:**
   - Reviews discovered plugins in `plugins/` (inert manifest inspection); lets the user confirm initial `plugins/pins.json` pins for their backend, provider, and skill binding plugins.
   - Selects the `backend` plugin, enters endpoint (`127.0.0.1:1234` default, or explicit `allow_remote_backend` opt-in + warning), optional local desktop launch binary.
   - Runs an optional **read-only live connection & model discovery probe** via the backend plugin's `discover_models` RPC (with clean manual model-key entry fallback if the backend is currently stopped).
2. **Step 2 — Starter Profiles & Routes:**
   - Queries the backend plugin's `starter_presets` RPC to offer curated, hardware-appropriate starting templates (e.g., *Dual-Profile Architect + Developer* or *Single-Profile Default*) populated with the selected model key and editable high-level knobs (`context`, `max_parallel`, `output_cap`, backend-declared key tuning knobs).
   - Validates the resulting profile set live against the backend plugin's `validate` RPC before advancing.
3. **Step 3 — Integrations: Providers & Shared MCP *(Optional)*:**
   - Presents two clean sub-cards inside Step 3:
     - **LLM Provider (`provider` capability):** Select an enabled provider plugin (if any) to configure local relay routes synced from Step 2.
     - **MCP Owner (`mcp_config` capability):** Single-select radio choice among enabled `mcp_config`-capable plugins (e.g., a shared platform host such as `t3-code`, a standalone provider such as `opencode`, or *Skip for now*). Selecting a shared platform host automatically scopes the LLM provider to `target: provider` (preventing duplicate `modelrelay` MCP server registration) and displays the host's transactional diff (`ManagedFile`) or copyable setup card (`GuidedManual`); selecting the standalone provider uses `target: all`.
4. **Step 4 — Review & Apply:**
   - Displays exact summary/diff of `plugins/pins.json`, `config/relay.json`, `config/pins.json`, and (if opted in) provider config.
   - Explicit **`Apply Setup`** confirmation backs up any existing files, writes atomically, runs offline `doctor` verification, and transitions to `Overview` (never auto-loading a model on idle).

---

## 6. Security & Remote Backend Contract (`allow_remote_backend`)

- **`config/pins.json` schema extension (backward-compatible):**
  ```json
  {
    "relay_sha256": "<64-hex>",
    "allow_remote_backend": false,
    "desktop": { ... }
  }
  ```
  - `allow_remote_backend` defaults to `false` (`#[serde(default)]`) so all existing `config/pins.json` files remain 100% valid and loopback-only.
- **Core enforcement (`crates/modelrelay-core/src/live.rs`):**
  - Listener bind address remains unconditionally `127.0.0.1:<port>` (never exposed to network interfaces).
  - When `allow_remote_backend == false`: `backend.endpoint.ip().is_loopback()` is required (strictly matching existing behavior; IPv4 `127.0.0.1` or IPv6 `::1`).
  - When `allow_remote_backend == true`:
    - Any valid non-unspecified `SocketAddr` is permitted (`!ip.is_unspecified()`).
    - `pins.desktop` **must** be `None` (fails closed with `Error::Config` if local desktop launch/close is configured alongside a non-loopback endpoint).
    - `modelrelay doctor`, `modelrelay status`, tray popover, and `Overview` visibly surface a `remote backend (unencrypted)` indicator so remote routing is never silent.
- **No runtime DNS resolution in core:** `relay.json` keeps `endpoint: SocketAddr`. The UI may offer an explicit user-triggered "Resolve hostname → IP" helper that resolves once during editing and writes the pinned IP address into `relay.json`.

---

## 7. Shared Active-Batch Guard (`modelrelay-ops` Skills Engine)

Applies identically to both `modelrelay skills` CLI and the `egui` Projects window:

- **Detection mechanism:** Given canonical project root `P`, compute the external `agent-v3` store path using the exact shared convention from `modelrelay-mcp` (`MODELRELAY_AGENT_HOME` or `%TEMP%\ModelRelay\agent-v3\<git-hash(canonical_root)>\current.json`).
- **Read-only inspection (`inspect_active_batch(project)`):**
  - If `current.json` does not exist → `BatchGuard::None`.
  - If `current.json` exists and parses + passes checksum/binding verification:
    - If `state.closed == true` (`accepted`, `abandoned`, `partially_accepted`) → `BatchGuard::Closed { batch_id, state }`.
    - If `state.closed == false` → `BatchGuard::Active { batch_id, state }` (**blocks writes**).
  - If `current.json` exists but is unreadable, fails JSON parsing, fails binding/checksum verification, or `pending.json` exists → `BatchGuard::CorruptOrUnverified` (**blocks writes** fail-closed).
- **Enforcement rules:**
  - **Read-only commands (`plan`, `status`):** Always succeed and report the batch guard status prominently (warning with batch ID & state when active or corrupt).
  - **Write commands (`install`, `update`, `uninstall`, `rollback`):** Strictly **fail closed** (zero filesystem writes) whenever `BatchGuard` is `Active` or `CorruptOrUnverified`, returning a structured, actionable error instructing the user to close (`mr_close`) or resolve the open batch before changing project skills.

---

## 8. Plugin SDK Extensions & Capability Routing (`crates/modelrelay-plugin-sdk`)

All new RPC methods are **strictly additive and capability-gated** (`hello.capabilities`), using typed `#[derive(Serialize, Deserialize)]` structs (zero `json!()`). Existing plugins without the new capabilities continue to work unchanged (the UI falls back to generic fields + validated raw JSON).

### 8.0 Capability-Based Integration Routing & Composable Runner
- **Strict `backend` segregation:** `live.rs`, `scheduler.rs`, and `Supervisor` continue to require `kind == "backend"` plus `"lifecycle"` so no non-backend plugin can ever be loaded as a hardware backend.
- **Capability-based routing for non-backend plugins:** `modelrelay-core::plugin_host` adds `PluginClient::start_integration(plugins_dir, plugin_id, required_caps)`, which enforces `pin.kind == manifest.kind`, `manifest.kind != "backend"`, and `required_caps ⊆ manifest.capabilities`. `kind` accepts `"backend" | "provider" | "skill_binding" | "platform"` (preserving 100% backward compatibility with existing `plugins/pins.json` entries while letting multi-capability host plugins such as `t3-code` declare `kind: "platform"` with `["skill_binding", "mcp_config"]` or keep `"skill_binding"` cleanly).
- **Composable SDK runner (`serve_integration`):** Alongside the existing single-role runners (`serve_provider`, `serve_skill_binding`, `serve_observer`), `modelrelay-plugin-sdk` exposes a composable `serve_integration` dispatcher so one plugin executable can implement any subset of typed traits (`ProviderHandler`, `McpConfigHandler`, `SkillsLayoutHandler`, `SkillBindingHandler`, `SettingsSchemaHandler`) without duplicating stdio framing or `hello` negotiation.

### 8.1 Shared Declarative Settings Schema Types (`modelrelay_plugin_sdk::settings`)
- Capability: `"settings_schema"` (supported by `backend`, `provider`, and `skill_binding` plugins).
- Method: `settings_schema` `{}` → `SettingsSchemaReply`:
  - `sections: Vec<SettingsSection>` (`id`, `title`, `description`, `fields: Vec<SettingField>`).
  - `SettingField`:
    - `key: String` (plugin-defined dot/path key, e.g. `llm.load.contextLength` or `target`)
    - `label: String`, `help: Option<String>`, `advanced: bool`, `required: bool`
    - `kind: FieldKind` — tagged enum:
      - `Text { max_len, placeholder }`
      - `Integer { min, max, step, unit }`
      - `Float { min, max, step, unit }`
      - `Boolean`
      - `Enum { options: Vec<EnumOption { value, label }> }`
      - `SocketAddr { default_port }`
      - `FilePath { filters: Vec<String> }`
    - `default_value: Option<SettingValue>` (typed enum `String | Int | Float | Bool`, never arbitrary secret blobs).
- **Content-free / secret-free invariant:** Schema declarations never accept or store credentials/API keys, and UI rendering validates bounds client-side before sending full objects to plugin `validate` / `apply_config`.

### 8.2 Backend Discovery & Starter Presets (`modelrelay_plugin_sdk::backend`)
- **Capability `"discover_models"`:**
  - Method: `discover_models` `EndpointParams { endpoint }` → `DiscoverModelsReply { models: Vec<DiscoveredModel> }` where `DiscoveredModel { key, display_name, kind, size_bytes? }`.
  - Strictly read-only (never loads, unloads, or downloads a model); implemented in `lmstudio-backend` using its existing read-only system catalog query.
- **Capability `"starter_presets"`:**
  - Method: `starter_presets` `{}` → `StarterPresetsReply { presets: Vec<StarterPreset> }` (named templates with description, route/profile skeletons, and default plugin `settings` parameterized by chosen `model_key`, validated through the existing `validate` RPC).
  - Implemented in `lmstudio-backend` to supply ready-to-validate dual-profile (Architect + Developer) and single-profile starter presets without hardcoding LM Studio field names in `modelrelay-ui`.

### 8.3 Provider Dynamic Route Limits & `McpDeliveryMode` (`modelrelay_plugin_sdk::provider`)
- **Dynamic route limits:** Backward-compatible optional field on `ApplyConfigParams` and `ProviderFragmentParams`:
  ```rust
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub routes: Option<Vec<ProviderRouteSpec>>, // { id, context, output_cap }
  ```
  When omitted (`None`), `opencode-provider` preserves its existing defaults (`architect` 524,288 / 32,768; `developer` 131,072 / 16,384). When supplied from `relay.json`, `opencode-provider` mirrors the exact configured route context and output limits so OpenCode and ModelRelay stay synchronized automatically.
- **MCP delivery modes (`McpDeliveryMode`):** To preserve `AGENTS.md`'s strict ban on mutating private app databases or undocumented internal files, plugins advertising `"mcp_config"` declare how MCP registration is delivered via a typed `mcp_delivery` RPC (defaulting to `ManagedFile` for existing `provider` plugins that omit it):
  - `McpDeliveryMode::ManagedFile { location: ConfigLocationReply }` — standard transactional file merge via `apply_config` with receipts, backups, drift/link refusal, and 1-step rollback.
  - `McpDeliveryMode::GuidedManual { title: String, steps: Vec<String>, command_args: Vec<String>, snippet_json: Option<String>, cli_command: Option<String>, verify_hint: Option<String> }` — read-only guided registration for platforms whose MCP registry is managed only through their UI or runtime API. CLI (`plan`) and UI render the exact pinned command/snippet without writing private app storage or fake receipts.

---

## 9. Phased Delivery Plan & Independent Acceptance Gates

Each phase lands as a coherent, independently verified checkpoint (with `cargo fmt --check`, strict `cargo clippy --all-targets -- -D warnings`, offline unit/acceptance suites, and `git diff --check`):

### Phase 1 — Shared `modelrelay-ops` Crate, Active-Batch Guard & `allow_remote_backend`
- Extract `provider`, `skills`, and `diagnostics_report` out of `crates/modelrelay-cli` into `crates/modelrelay-ops` with clean typed library APIs (preserving byte-identical CLI behavior and receipts).
- Relax `modelrelay-core::plugin_host` and `modelrelay provider` (optionally aliased as `modelrelay integration`) so non-backend plugins are routed by capability (`provider` / `mcp_config`) rather than strictly `kind == "provider"`, while keeping `kind == "backend"` strictly segregated for hardware lifecycle; add optional `kind: "platform"` validation and non-blocking duplicate-MCP advisory detection.
- Implement `inspect_active_batch` and strict fail-closed enforcement in `modelrelay-ops` skills transactions (both `plan`/`status` warning + write refusal on unclosed or corrupt `agent-v3` state).
- Implement transactional operator config manager in `modelrelay-ops` (`relay.json` + `config/pins.json` backup, atomic write, SHA-256 re-pinning, 1-step rollback) and inert `plugins/` manifest scanner + `plugins/pins.json` pin manager.
- Add optional `allow_remote_backend: bool` (default `false`) to `config/pins.json` in `modelrelay-core/src/live.rs`, enforcing `desktop.is_none()` when non-loopback.
- **Independent Acceptance Gate:** New offline tests covering capability-based integration routing (including `kind: "platform"` and `kind: "backend"` isolation), duplicate-MCP advisory detection, active-batch blocking (active, closed, corrupt, `pending.json`), config edit/backup/rollback + drift refusal, inert plugin pinning, and `allow_remote_backend` loopback/remote/desktop-conflict rules; all existing `tools/test.ps1` suites pass unchanged.

### Phase 2 — `modelrelay-plugin-sdk` Declarative Settings, Discovery, Presets & Provider Sync
- Add typed `settings`, `discover_models`, `starter_presets`, `McpDeliveryMode::{ManagedFile, GuidedManual}`, composable `serve_integration`, and optional `routes: Option<Vec<ProviderRouteSpec>>` contracts to `crates/modelrelay-plugin-sdk`.
- Implement the new capability-gated RPCs in `plugins/lmstudio-backend` (`settings_schema`, `discover_models`, `starter_presets`) and `plugins/opencode-provider` (`settings_schema`, optional dynamic `routes` sync, `ManagedFile` MCP delivery), and ensure multi-capability platform plugins (such as `t3-code` advertising `skill_binding` + `mcp_config`) compose cleanly over `serve_integration`.
- Add synthetic fixture plugin tests verifying schema-capable, legacy schema-less, `ManagedFile`, and `GuidedManual` plugins (confirming zero vendor hardcoding in host crates).
- **Independent Acceptance Gate:** Plugin unit + host integration tests verifying typed round-trips, capability gating, `serve_integration` multi-capability dispatch, `GuidedManual` zero-mutation rendering, read-only model discovery against mock LM Studio WS peer, starter preset validation parity, and backward compatibility with plugins omitting the new capabilities.

### Phase 3 — Cross-Platform Tray/UI Skeleton & Mandatory Windows Event-Loop Validation Gate
- Create `crates/modelrelay-tray-platform`, `crates/modelrelay-tray-windows`, and `crates/modelrelay-ui`; refactor `crates/modelrelay-tray` into the standalone `eframe` + `glow` `modelrelay-tray.exe` binary and strip all GUI/tray hosting dependencies from `modelrelay.exe` (`modelrelay tray` spawns `modelrelay-tray.exe` detached).
- Implement `PlatformTray` on Windows (`Shell_NotifyIconW`, `TaskbarCreated`, DPI/multi-monitor anchor rect, `Local\ModelRelay.Tray` single-instance wake, job-breakaway) and wire the sleeping `eframe` + `glow` host with the borderless `egui` tray popover and minimal Overview shell.
- **Mandatory Windows Event-Loop Validation Gate (per [AGENTS.md](../AGENTS.md)):** Before building full Setup/Settings/Projects views, verify directly on Windows desktop:
  1. Zero idle CPU/GPU redraw loop when hidden in tray.
  2. Instant borderless `egui` popover open on left-click & right-click, accurate positioning across taskbar edges & DPI scales, clean dismiss on focus loss / `Esc`.
  3. Double-click opens main companion window; closing main window hides back to tray; second launch focuses existing window cleanly.
  4. Explorer restart (`TaskbarCreated`) restores the tray icon cleanly.
  5. Job-breakaway and single-instance checks pass; `modelrelay.exe` links zero GUI crates; headless unit tests verify the `modelrelay-ui` state machine without a display/GPU.

### Phase 4 — Full `egui` Surfaces & Acceptance Suites
- Build out all remaining `modelrelay-ui` views on top of the validated Phase 3 host and Phase 1/2 APIs:
  1. Complete **Tray Popover** (live phase/progress bar, blocked banner, contextual Diagnostics strip, async Projects badge, `Quit tray (leaves relay running)`).
  2. Complete **`Overview`** tab (full blocked details, route capacity table, offline doctor check).
  3. Complete **Guided `Initial Setup` Wizard** (4-step first-run & re-runnable flow).
  4. Complete **4-Section `Settings`** tab (`Relay & Profiles`, `Backend & Desktop Policy`, `Providers & MCP`, `Plugins & Pins`) with dynamic schema form renderer, raw-JSON fallback, hostname-to-IP helper, `Stop → Backup & Apply → Start/Restart`, and 1-step config rollback.
  5. Complete **`Projects`** tab (auto-discovered `skill-state/` cards, `rfd` folder picker, active-batch & drift badges, 2-click inline confirmation).
  6. Complete **`Diagnostics`** tab (capture controls + inline offline report viewer).
- **Independent Acceptance Gate:** Headless `modelrelay-ui` state-machine & view-model tests (covering every state transition, blocked/pending lockouts, active-batch UI blocking, remote-backend warning + desktop disablement, schema form validation, and config apply/rollback flows), `windows_resources.ps1` verification on both `modelrelay.exe` and `modelrelay-tray.exe`, full `tools/test.ps1` offline pass, and explicit-approval isolated desktop/tray sign-off.
