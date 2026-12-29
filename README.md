# ModelRelay

ModelRelay is a local-AI companion, loopback OpenAI-compatible proxy, and typed MCP workflow server for running coding agents with [OpenCode](docs/platforms.md#opencode-agentic-platform--pluginsopencode-provider) and [T3 Code](docs/platforms.md#t3-code-skill--shared-mcp-platform--pluginst3-code) backed by [LM Studio](docs/lmstudio-backend.md).

> **Platform status:** Windows 10/11 x64 is fully supported today (CLI, tray companion, hardware monitor, login startup, and desktop supervision). Core runtime, CLI, MCP server, plugin SDK, `egui` views, and offline test suites already sit behind OS abstraction seams—contributions adding Linux or macOS adapters are welcome (see [`docs/porting.md`](docs/porting.md)).

It manages single-GPU hardware profiles cleanly without replacing your inference engine or agent runtime: OpenCode and T3 Code stay in full control of conversations, tools, permissions, and native async delegation, while ModelRelay handles verified profile switching, opt-in same-profile concurrency, client disconnect cancellation, local diagnostics, benchmarking, and transactional project/provider setup.

## Key Capabilities

- **Safe single-model residency & profile switching:** Keeps at most one hardware profile loaded at a time (e.g., long-context `architect` vs. multi-slot `developer`), attaches to an existing verified backend or launches an authorized local desktop/service on demand, and fails closed on unknown residency or drift.
- **Same-profile concurrency & switch grace:** Supports opt-in `max_parallel` (`1..=4`) with unified KV budgeting, starvation-free drain barriers, and bounded `switch_grace_ms` to prevent profile ping-pong evictions.
- **Raw HTTP/SSE fidelity & capability-gated HTTP cancellation:** Proxies `/v1/chat/completions` directly to the loopback backend preserving SSE chunks, tool call IDs, reasoning deltas, and multimodal `image_url` payloads byte-for-byte. Supports both default `drain` and opt-in `abort` (`cancel_mode: "abort"` + bounded `wait_idle` quiescence verification).
- **Lean CLI + dedicated Windows Tray & Desktop Companion:** `modelrelay.exe` is strictly headless (zero GUI crate dependencies). `modelrelay-tray.exe` runs a sleeping, zero-idle-redraw `winit` + `egui_glow` tray icon, borderless status popover, 5-tab companion window (**Overview**, **Projects**, **Settings**, **Benchmarks**, **Diagnostics**), 5-step **Initial Setup** wizard, and optional per-user login startup (`modelrelay autostart`).
- **Independently compiled, SHA-256-pinned plugins:** Core and UI contain zero vendor/model/platform hardcoding. First-party plugins (`lmstudio-backend`, `opencode-provider`, `t3-code`) communicate over a shared typed SDK (`modelrelay-plugin-sdk`) and require explicit SHA-256 approval in `plugins/pins.json`.
- **Typed stdio MCP server & pluggable role skills (`modelrelay mcp`, `modelrelay skills`, `modelrelay project`):** Exposes a static 7-tool JSON-RPC 2.0 MCP surface (`mr_status`, `mr_plan`, `mr_activate_wave`, `mr_submit`, `mr_settle`, `mr_review`, `mr_close`) with worktree-isolated parallel writers, file-operation `amend_scope`, two-layer `.modelrelay/project.json` settings, and transactional skill installation guarded against active batches.
- **Content-free diagnostics & hardware-agnostic benchmarks:** Opt-in local diagnostics (`modelrelay diagnostics`) with native Windows NVML/CPU/RAM sampling and offline reports, plus `modelrelay benchmark` (`discover`, `verify`, `prefill`, `sweep`, `switch`, `agentic`, `compare`, `promote`) with VRAM/WDDM `spill_risk` guardrails.

## Screenshots

<table>
  <tr>
    <td width="73%" valign="top">
      <a href="docs/assets/overview.png"><img src="docs/assets/overview.png" alt="ModelRelay Overview — live relay status, GPU telemetry, and configured routes" /></a>
      <br />
      <sub><b>Overview:</b> Live relay status, Doctor health badge, native GPU/VRAM telemetry, and configured routes &amp; parallel slot limits.</sub>
    </td>
    <td width="27%" valign="top">
      <a href="docs/assets/popover.png"><img src="docs/assets/popover.png" alt="ModelRelay Tray Popover — compact status and start/stop controls" /></a>
      <br />
      <sub><b>Tray Popover:</b> Sleeping, zero-idle-redraw system tray menu with live profile status and one-click lifecycle controls.</sub>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/assets/setup-wizard.png"><img src="docs/assets/setup-wizard.png" alt="ModelRelay Initial Setup Wizard — model discovery and GPU-tier starter profiles" /></a>
      <br />
      <sub><b>Initial Setup Wizard:</b> Guided 5-step setup with plugin SHA-256 approval, model discovery, GPU-VRAM-aware starter profiles, and optional app/update preferences.</sub>
    </td>
    <td width="50%" valign="top">
      <a href="docs/assets/benchmarks.png"><img src="docs/assets/benchmarks.png" alt="ModelRelay Benchmarks — sweep candidate ranking and VRAM spill guardrails" /></a>
      <br />
      <sub><b>Benchmarks &amp; Spill Guardrails:</b> Multi-objective sweep ranking with automatic VRAM <code>Spill Risk</code> detection and transactional promotion.</sub>
    </td>
  </tr>
</table>

## Safety & Design Principles

- **Loopback only by default:** Proxy listens strictly on `127.0.0.1` (default port `1236`). Non-loopback backend endpoints require explicit `allow_remote_backend: true` opt-in with pinned `IP:port`.
- **Zero content logging & zero telemetry:** Prompts, responses, reasoning, tool arguments, permits, and credentials are never written to logs, journals, diagnostics, or benchmark bundles.
- **Fail-closed ownership:** ModelRelay never evicts unrelated models, stops pre-existing external backends, runs `lms unload --all`, mutates private app databases, or replays ambiguous requests.
- **Transactional configuration changes:** Provider configs, project skills, project settings, autostart entries, and benchmark promotions all use preview/diff, explicit consent (`APPLY` in CLI or 2-click confirm in Tray UI), SHA-256 ownership receipts, backups, conflict detection, and 1-step rollback.

---

## Prerequisites

**To build from source (Windows 10/11 x64):**
- Stable Rust 1.89+ (2024 edition) with `rustfmt` and `clippy`
- Windows SDK resource compiler (`rc.exe`, included with Visual Studio Build Tools / Windows SDK)
- Python 3.9+ (for running offline test suites in `tests/offline/`)
- Git

**For live local-AI operation:**
- [LM Studio](docs/lmstudio-backend.md) with local server enabled on loopback (e.g., `127.0.0.1:1234`)
- [OpenCode](docs/platforms.md#opencode-agentic-platform--pluginsopencode-provider) and/or [T3 Code](docs/platforms.md#t3-code-skill--shared-mcp-platform--pluginst3-code)

---

## Building & Staging a Portable Package

ModelRelay runs from a self-contained, user-writable directory containing `modelrelay.exe`, `modelrelay-tray.exe`, `config/`, and `plugins/` (no installer or administrator elevation required).

From the repository root in PowerShell:

```powershell
# 1. Build release workspace binaries (modelrelay.exe + modelrelay-tray.exe)
cargo build --release --locked --workspace

# 2. Build first-party out-of-process plugins
cargo build --release --locked --manifest-path plugins/lmstudio-backend/Cargo.toml --target-dir local/lmstudio-plugin --bins
cargo build --release --locked --manifest-path plugins/opencode-provider/Cargo.toml --target-dir local/opencode-provider-build
cargo build --release --locked --manifest-path plugins/t3-code/Cargo.toml --target-dir local/t3-code-build

# 3. Stage a portable directory (example: .\local\my-relay)
$stage = ".\local\my-relay"
New-Item -ItemType Directory -Force -Path "$stage\plugins\lmstudio", "$stage\plugins\opencode", "$stage\plugins\t3-code" | Out-Null

Copy-Item target\release\modelrelay.exe, target\release\modelrelay-tray.exe $stage
Copy-Item local\lmstudio-plugin\release\lmstudio-backend.exe, local\lmstudio-plugin\release\lmstudio-observer.exe, plugins\lmstudio-backend\plugin.json, plugins\lmstudio-backend\observer.json "$stage\plugins\lmstudio"
Copy-Item local\opencode-provider-build\release\opencode-provider.exe, plugins\opencode-provider\plugin.json "$stage\plugins\opencode"
Copy-Item local\t3-code-build\release\t3-code.exe, plugins\t3-code\plugin.json "$stage\plugins\t3-code"
```

*(Add `--offline` to Cargo commands if building from a pre-warmed or air-gapped cache. Release packaging into pre-built `.zip` archives is tracked under deferred gate [`W02`](docs/release-and-update.md).)*

---

## Getting Started

### 1. First-Time Setup (Tray Wizard or CLI)

**Recommended (GUI):** Double-click `modelrelay-tray.exe` (or run `.\modelrelay.exe tray`) inside your staged directory. When `config/relay.json` is not yet configured, ModelRelay opens the 5-step **Initial Setup** wizard to:
1. Inspect and approve installed plugins (`plugins/pins.json`).
2. Configure your backend endpoint, discover local models, and pick starter hardware profiles & routes (`config/relay.json` + `config/pins.json`).
3. Configure integrations (**OpenCode** provider/MCP and **T3 Code** guided MCP instructions).
4. Review and verify the setup offline (`doctor`).

**CLI plugin approval & preflight:**

```powershell
cd .\local\my-relay

# Inspect installed plugins inertly (never executes plugin binaries)
.\modelrelay.exe plugins

# Review SHA-256 digests and approve each plugin (requires typing APPLY)
.\modelrelay.exe plugins approve lmstudio
.\modelrelay.exe plugins approve opencode
.\modelrelay.exe plugins approve t3-code

# Verify configuration, pins, run history, and loopback port offline
.\modelrelay.exe doctor
```

### 2. Connect OpenCode & T3 Code

```powershell
# Preview and apply OpenCode provider + local MCP registration in opencode.json
.\modelrelay.exe provider plan opencode
.\modelrelay.exe provider install opencode
.\modelrelay.exe provider status opencode

# View guided MCP registration instructions for T3 Code (never touches ~/.t3 private DBs)
.\modelrelay.exe integration plan t3-code
```

> If T3 Code owns shared `modelrelay` MCP across providers, scope OpenCode to provider-only updates with `--target provider` so MCP is not registered twice.

### 3. Enable a Project for Role Skills & MCP Workflows

```powershell
# Preview and install project-local Architect / Coordinator / Developer skills (between closed batches)
.\modelrelay.exe skills plan C:\Path\To\Project --binding t3-code
.\modelrelay.exe skills install C:\Path\To\Project --binding t3-code

# Inspect or configure portable .modelrelay/project.json protected paths and workspaces
.\modelrelay.exe project status C:\Path\To\Project
.\modelrelay.exe project add-protected assets --project C:\Path\To\Project
.\modelrelay.exe project add-workspace build --kind generated --roles developer --project C:\Path\To\Project
```

### 4. Daily Operation

```powershell
# Start, monitor, and stop the background relay
.\modelrelay.exe start
.\modelrelay.exe status
.\modelrelay.exe watch
.\modelrelay.exe stop

# Or run the Windows tray companion (left/right-click for popover, double-click for main window)
.\modelrelay.exe tray

# Optional: register per-user Windows login startup (tray only by default; reversible)
.\modelrelay.exe autostart plan
.\modelrelay.exe autostart install
.\modelrelay.exe autostart status

# Inspect structured content-free JSONL operator logs
.\modelrelay.exe logs --tail 50 --level info

# Capture opt-in local performance diagnostics and print an offline summary
.\modelrelay.exe diagnostics start detailed
.\modelrelay.exe diagnostics stop
.\modelrelay.exe diagnostics export
.\modelrelay.exe diagnostics report "$env:LOCALAPPDATA\ModelRelay\diagnostics-v1\session-0.export.jsonl"

# Run hardware-agnostic profile, runtime, or agentic benchmarks (preview by default; --run executes)
.\modelrelay.exe benchmark discover
.\modelrelay.exe benchmark verify --suite quick --run
.\modelrelay.exe benchmark sweep --engine raw --profile developer --context 131072,196608 --slots 2 --run
.\modelrelay.exe benchmark compare baseline-a run-b --fail-on-regression 5
.\modelrelay.exe benchmark promote run-b --profile developer
```

---

## CLI Command Reference

Run `modelrelay --help` or `modelrelay help <command>` for full flag documentation.

| Command | Alias | Purpose |
| --- | --- | --- |
| `modelrelay doctor` | — | Verify config, SHA-256 pins, run history, login companion status, and loopback port offline. |
| `modelrelay start [DIR]` | — | Start the background relay (`local/operator` layout) or run a foreground simulation from `DIR`. |
| `modelrelay status` | — | Show listener, backend, phase, active/queued counts, last verified profile, and capacity (`--json`, `--run ID`). |
| `modelrelay watch` | — | Stream live status changes once per second (`Ctrl+C` leaves the relay running). |
| `modelrelay stop` | — | Drain active work, verify and unload owned model, verify empty, and stop owned desktop/listener if configured. |
| `modelrelay tray` | — | Launch or focus the standalone `modelrelay-tray.exe` Windows companion without starting a relay. |
| `modelrelay plugins` | `plugin` | Inertly `list` installed plugins (metadata, friendly capabilities, SHA-256) and `approve`/`revoke` pins. |
| `modelrelay provider` | `integration` | `plan`, `status`, `install`, `update`, `rollback`, `uninstall` provider/MCP configs via pinned plugins (`opencode`, `t3-code`). |
| `modelrelay skills` | — | `plan`, `status`, `install`, `update`, `rollback`, `uninstall` project-local role skills with active-batch guard. |
| `modelrelay project` | — | Manage two-layer project settings (`status`, `add-protected`, `remove-protected`, `add-workspace`, `remove-workspace`, `set`). |
| `modelrelay mcp` | — | Run the typed stdio JSON-RPC 2.0 MCP server (`--role architect\|coordinator\|developer`, `--relay-url`). |
| `modelrelay autostart` | `startup` | Manage optional per-user login startup (`status`, `plan`, `install`, `update`, `rollback`, `uninstall`). |
| `modelrelay logs` | — | Filter and inspect structured JSONL operator logs (`logs/operator-*.jsonl`, `--tail`, `--level`, `--component`, `--run`, `--json`). |
| `modelrelay diagnostics` | — | Control opt-in capture (`start [standard\|detailed]`, `status`, `stop`, `export`) and summarize captures offline (`report`). |
| `modelrelay benchmark` | `bench` | Run and analyze benchmarks (`discover`, `verify`, `prefill`, `sweep`, `switch`, `agentic`, `list`, `report`, `baseline`, `compare`, `promote`). |
| `modelrelay simulate` / `discover` / `check` / `observe` / `qualify` | — | Offline simulation, inert directory plugin scan, preflight check, read-only observation, and bounded qualification. |

---

## Portable Package Layout

```text
<install-dir>/
├── modelrelay.exe               # Headless CLI, daemon host & stdio MCP server (zero GUI deps)
├── modelrelay-tray.exe          # Standalone Windows tray & 5-tab egui companion
├── config/
│   ├── relay.json               # Backends, hardware profiles, logical routes & role defaults
│   ├── pins.json                # relay_sha256, optional cancel_mode, allow_remote_backend, desktop policy
│   └── ui.json                  # Optional unpinned cosmetic UI preferences (theme, window size, default port)
├── plugins/
│   ├── pins.json                # Approved SHA-256 registry for enabled plugins (schema: 1)
│   ├── lmstudio/                # lmstudio-backend.exe, lmstudio-observer.exe, plugin.json, observer.json
│   ├── opencode/                # opencode-provider.exe, plugin.json
│   └── t3-code/                 # t3-code.exe, plugin.json
├── logs/                        # Structured content-free JSONL operator logs (operator-*.jsonl)
├── runs/                        # Per-run recovery journals and sealed receipts
├── benchmarks/                  # Saved benchmark run bundles & baselines.json
└── {provider,skill,project,autostart}-state/   # External ownership receipts, locks & backups
```

---

## Repository Layout

| Area | Path | Responsibility |
| --- | --- | --- |
| **Workspace crates** | [`crates/`](crates/) | Pure virtual Cargo workspace (`version = "0.1.0"`) with centralized `[workspace.dependencies]` and target-gated Windows deps: `modelrelay-core` (proxy, scheduler, supervisor, IPC, plugin host, JSONL logger), `modelrelay-ops` (shared transactional engine: provider/skills/config/plugins/project settings/autostart/reports/logs + active-batch guard), `modelrelay-bench` (hardware-agnostic benchmark engine), `modelrelay-cli` (`modelrelay.exe`, zero GUI deps), `modelrelay-tray` (`modelrelay-tray.exe`, lazy `winit` + `egui_glow` + `glutin`), `modelrelay-tray-platform` + `modelrelay-tray-windows`, `modelrelay-ui` (pure cross-platform `egui` views + headless tests), `modelrelay-mcp` (7-tool stdio MCP server + worktree parallel writers), `modelrelay-skills` (role templates + renderer), `modelrelay-plugin-sdk` (shared typed plugin contracts, descriptor catalog & stdio runners), `modelrelay-monitor` + `modelrelay-monitor-windows`. |
| **First-party plugins** | [`plugins/`](plugins/) | Independently compiled out-of-process plugins with independent SemVer and own `Cargo.lock`: [`lmstudio-backend`](plugins/lmstudio-backend/), [`opencode-provider`](plugins/opencode-provider/), [`t3-code`](plugins/t3-code/). |
| **Tests & fixtures** | [`tests/`](tests/), [`tools/`](tools/) | Cross-platform [`tools/test.py`](tools/test.py) runner, [`tools/version.py`](tools/version.py) SemVer/drift verifier, [`tools/migrate_agent_v3_store.py`](tools/migrate_agent_v3_store.py), shared [`tests/_platform.py`](tests/_platform.py) helper, 14 deterministic offline Python suites (`tests/offline/`), isolated Windows desktop/tray suites (`tests/desktop/`), opt-in OpenCode binary suites (`tests/opencode/`), and consolidated fixtures (`tests/fixtures/` including `mock-backend` & `bench-backend`). |
| **Agentic benchmarks** | [`benchmarks/`](benchmarks/) | Declarative end-to-end agentic benchmark suites (`benchmarks/taskboard/benchmark-suite.json`). |
| **Documentation** | [`docs/`](docs/README.md) | Living user/operator guides, architecture & versioning specs, roadmap, and chronological historical archive (`docs/history/`). |

---

## Testing & Verification

All default tests run completely offline against synthetic loopback peers and disposable directories under ignored `local/` without touching live backends, models, or application configs:

```bash
# Default full offline regression: rustfmt, strict clippy (-D warnings), Rust tests across
# workspace + all 4 plugin/fixture manifests, zero-GUI CLI check, version check, Windows PE
# resources (on Windows), and all 14 tests/offline/ suites
python -B tools/test.py

# Same suite using a pre-warmed local Cargo cache without network access
python -B tools/test.py --offline

# Iterate on Python offline suites without rebuilding Rust targets
python -B tools/test.py --skip-build

# Run isolated Windows desktop / tray / job-lifetime suites (from a job-free Windows desktop terminal)
python -B tools/test.py --desktop --tray --lifetime

# Run opt-in OpenCode binary compatibility suites
python -B tools/test.py --opencode
```

See [TESTING.md](TESTING.md) for full details and live-run safety boundaries.

---

## Documentation

Browse the full documentation index in [`docs/README.md`](docs/README.md):

- **User & Operator Guides:** [Operator CLI & Tray](docs/operator-cli.md) · [LM Studio Backend](docs/lmstudio-backend.md) · [OpenCode & T3 Code Platforms](docs/platforms.md) · [Project Skills, Settings & MCP](docs/skills-and-agent.md) · [Concurrency & Switch Grace](docs/concurrency.md) · [Local Diagnostics](docs/diagnostics.md) · [Benchmarks](docs/benchmarks.md)
- **Architecture & Engineering:** [Architecture & Contracts](docs/architecture.md) · [Building a Plugin](docs/plugin-development.md) · [Porting Guide](docs/porting.md) · [Versioning Policy](docs/versioning.md) · [Testing Guide](TESTING.md)
- **Community & Governance:** [Contributing](CONTRIBUTING.md) · [Security Policy](SECURITY.md) · [Code of Conduct](CODE_OF_CONDUCT.md)
- **Project Tracking:** [Roadmap & Open Gates](docs/roadmap.md) · [Release Packaging (`W02`) & Auto-Update Design](docs/release-and-update.md) · [Changelog](CHANGELOG.md) · [Status](STATUS.md) · [Architecture Decisions](DECISIONS.md)
- **Historical Archive:** [Evolution & Dated Evidence (`docs/history/`)](docs/history/README.md)

## Background & How It Was Built

ModelRelay started as a personal project to solve a practical problem: running high-end local AI models for software development on a single GPU, with multiple optimized hardware profiles and guaranteed single-model residency. The codebase was built with AI assistance—specifically **GPT 6.3 Astra** and **Gemini 4 Neon** working together to write code and resolve issues—while I (**Alanzote**) personally oversaw everything that went in. From the CLI and profile-specific role skills to the tray UI, I gave explicit direction, made the design and creative decisions, and manually tested and tuned it for my own workflow.

I'm aware ModelRelay isn't perfect and that better alternatives may exist for some setups, but even if it doesn't go far as an open-source project, building it has been a great learning experience—and I'm sharing it in case it helps someone else working with local models.

## License

ModelRelay is dual-licensed under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your option. See [NOTICE](NOTICE) for third-party notices.
