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

# Configure OpenCode provider + `modelrelay mcp` stdio server via the pinned provider plugin
modelrelay provider plan opencode
modelrelay provider install opencode

# Install or update project-local v3.3 role skills via pinned provider & skill binding plugins
modelrelay skills plan C:\Path\To\Project --binding t3-opencode
modelrelay skills install C:\Path\To\Project --binding t3-opencode

# Run the typed MCP JSON-RPC 2.0 stdio server (spawned by OpenCode/MCP clients)
modelrelay mcp

# Capture and summarize opt-in content-free local diagnostics
modelrelay diagnostics start detailed
modelrelay diagnostics stop
modelrelay diagnostics export
modelrelay diagnostics report path\to\session-0.export.jsonl
```

## Documentation

| Topic | Guide |
| --- | --- |
| Architecture, workspace layout & plugin contracts | [Architecture](docs/architecture.md) |
| Unified v3.4 implementation plan (worktrees, dispatch, cloud-assist, logging & UI) | [v3.4 Plan](docs/v34-plan.md) |
| Cross-platform `egui` tray & desktop UI specification | [Tray & UI Plan](docs/ui-tray-plan.md) |
| Running the Windows CLI, tray & desktop lifecycle | [Operator CLI & Tray](docs/operator-cli.md) |
| Pluggable v3.3 skills & `modelrelay mcp` workflow | [Skills & MCP](docs/skills-and-agent.md) |
| Same-profile concurrency & switch grace (`v3.1+`) | [Concurrency](docs/concurrency.md) |
| Local performance diagnostics & offline reports | [Diagnostics](docs/diagnostics.md) |
| LM Studio backend plugin & hardware profiles | [LM Studio Backend](docs/lmstudio-backend.md) |
| OpenCode & T3 Code platform integration | [Platforms](docs/platforms.md) |
| Standalone `llama-server` engine benchmarks | [Benchmarks](docs/benchmarks.md) |
| Offline & desktop test suites (`tools/test.ps1`) | [Testing Guide](TESTING.md) |
| Current deployment status, decisions & open gates | [Status](STATUS.md), [Decisions](DECISIONS.md), [Roadmap](docs/roadmap.md) |
| Chronological research, milestone & pilot archive | [Historical Archive](docs/history/README.md) |

## Repository components

| Component | Path | Responsibility |
| --- | --- | --- |
| Workspace crates | [`crates/`](crates/) | Pure virtual Cargo workspace with centralized `[workspace.dependencies]` and target-gated OS deps: `modelrelay-core` (proxy, scheduler, supervisor, IPC, plugin host), `modelrelay-cli` (`modelrelay.exe`), `modelrelay-tray` (Windows tray host & launcher), `modelrelay-mcp` (stdio JSON-RPC 2.0 MCP server), `modelrelay-skills` (platform-agnostic role renderer + `templates/`), `modelrelay-plugin-sdk` (shared typed plugin contracts & stdio trait runners), `modelrelay-monitor` (cross-platform hardware trait), `modelrelay-monitor-windows` (Windows CPU/RAM/NVML monitor) |
| First-party plugins | [`plugins/`](plugins/) | Independently compiled out-of-process plugins (`lmstudio-backend`, `opencode-provider`, `t3-opencode-binding`) |
| Verification & benchmarks | [`tests/`](tests/), [`benchmarks/`](benchmarks/), [`tools/test.ps1`](tools/test.ps1) | Offline, isolated-desktop, OpenCode, consolidated `tests/fixtures/` (including `mock-backend`), and standalone `llama-server` suites |

Offline tests use synthetic loopback fixtures and require no live backend, models, or application changes. Live runs, deployments, and application configuration updates require explicit approval as described in [AGENTS.md](AGENTS.md) and [TESTING.md](TESTING.md).
