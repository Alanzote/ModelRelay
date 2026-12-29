# ModelRelay

ModelRelay is a Windows local-AI companion and loopback proxy for running coding agents with [OpenCode](docs/platforms.md#opencode-agentic-platform) and [T3 Code](docs/platforms.md#t3-code-skill-platform) backed by [LM Studio](docs/lmstudio-backend.md). It attaches to an existing verified backend or launches an authorized one on demand, switches hardware profiles safely under single-model residency, supports opt-in same-profile concurrency (`max_parallel`), exposes a typed stdio MCP server (`modelrelay mcp`), and keeps OpenCode and T3 Code in control of conversations, tools, and native async delegation.

## Quick start

```powershell
# Review preset, history, and loopback bind offline
modelrelay doctor

# Start the background relay (or launch the Windows tray with `modelrelay tray` / `modelrelay-tray.exe`)
modelrelay start
modelrelay status
modelrelay watch
modelrelay stop

# Inspect installed plugins and approve/revoke plugin pins inertly
modelrelay plugins
modelrelay plugins approve lmstudio

# Configure OpenCode provider + MCP or inspect T3 Code guided MCP instructions
modelrelay provider plan opencode
modelrelay provider install opencode
modelrelay integration plan t3-code

# Install or update project-local role skills via pinned provider & platform plugins
modelrelay skills plan C:\Path\To\Project --binding t3-code
modelrelay skills install C:\Path\To\Project --binding t3-code

# Inspect structured content-free operator JSONL logs (`logs/operator-*.jsonl`)
modelrelay logs --tail 50 --level info

# Run the typed MCP JSON-RPC 2.0 stdio server (spawned by OpenCode/MCP clients)
modelrelay mcp

# Capture and summarize opt-in content-free local diagnostics
modelrelay diagnostics start detailed
modelrelay diagnostics stop
modelrelay diagnostics export
modelrelay diagnostics report path\to\session-0.export.jsonl
# Run hardware-agnostic profile, runtime, and agentic benchmarks (preview by default; --run executes)
modelrelay benchmark discover
modelrelay benchmark verify --suite quick --run
modelrelay benchmark compare baseline-a run-b --fail-on-regression 5
modelrelay benchmark promote run-b --profile developer
```

## Documentation

| Topic | Guide |
| --- | --- |
| Architecture, workspace layout & plugin contracts | [Architecture](docs/architecture.md) |
| Versioning policy, build metadata & release workflow | [Versioning](docs/versioning.md), [Release & Auto-Update Design](docs/release-and-update.md), [Changelog](CHANGELOG.md) |
| Cross-platform `egui` tray & desktop UI specification | [Tray & UI Plan](docs/ui-tray-plan.md) |
| Running the Windows CLI, tray & desktop lifecycle | [Operator CLI & Tray](docs/operator-cli.md) |
| Pluggable role skills & `modelrelay mcp` workflow | [Skills & MCP](docs/skills-and-agent.md) |
| Same-profile concurrency & switch grace | [Concurrency](docs/concurrency.md) |
| Local performance diagnostics & offline reports | [Diagnostics](docs/diagnostics.md) |
| LM Studio backend plugin & hardware profiles | [LM Studio Backend](docs/lmstudio-backend.md) |
| OpenCode & T3 Code platform integration | [Platforms](docs/platforms.md) |
| Hardware-agnostic `modelrelay benchmark` module | [Benchmarks](docs/benchmarks.md) |
| Offline & desktop test suites (`tools/test.ps1`) | [Testing Guide](TESTING.md) |
| Current deployment status, decisions & open gates | [Status](STATUS.md), [Decisions](DECISIONS.md), [Roadmap](docs/roadmap.md) |
| Chronological research, milestone & pilot archive | [Historical Archive](docs/history/README.md) |

## Repository components

| Component | Path | Responsibility |
| --- | --- | --- |
| Workspace crates | [`crates/`](crates/) | Pure virtual Cargo workspace with centralized `[workspace.dependencies]` and target-gated OS deps: `modelrelay-core` (proxy, scheduler, supervisor, IPC, plugin host, JSONL logger), `modelrelay-ops` (shared transactional engine + active-batch guard + log reader), `modelrelay-bench` (hardware-agnostic engine, profile, runtime & agentic benchmark engine), `modelrelay-cli` (lean headless `modelrelay.exe`, zero GUI deps), `modelrelay-tray` (standalone `winit` + `egui_glow` `modelrelay-tray.exe`), `modelrelay-tray-platform` + `modelrelay-tray-windows` (OS tray/instance/theme/picker traits & Win32 impl), `modelrelay-ui` (pure cross-platform `egui` views & headless-testable state machine), `modelrelay-mcp` (stdio JSON-RPC 2.0 MCP server with worktree parallel writers), `modelrelay-skills` (platform-agnostic role renderer + `templates/`), `modelrelay-plugin-sdk` (shared typed plugin contracts & stdio trait runners), `modelrelay-monitor`, `modelrelay-monitor-windows` |
| First-party plugins | [`plugins/`](plugins/) | Independently compiled out-of-process plugins (`lmstudio-backend`, `opencode-provider`, `t3-code`) |
| Verification & benchmarks | [`tests/`](tests/), [`benchmarks/`](benchmarks/), [`tools/test.ps1`](tools/test.ps1) | Offline, isolated-desktop, OpenCode, consolidated `tests/fixtures/` (including `mock-backend`), and standalone `llama-server` suites |

Offline tests use synthetic loopback fixtures and require no live backend, models, or application changes. Live runs, deployments, and application configuration updates require explicit approval as described in [AGENTS.md](AGENTS.md) and [TESTING.md](TESTING.md).
