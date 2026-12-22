# ModelRelay

ModelRelay is a Windows local-AI companion and loopback proxy for running coding agents with [OpenCode](docs/platforms.md#opencode-agentic-platform) and [T3 Code](docs/platforms.md#t3-code-skill-platform) backed by [LM Studio](docs/lmstudio-backend.md). It attaches to an existing verified backend or launches an authorized one on demand, switches hardware profiles safely under single-model residency, supports opt-in same-profile concurrency (`max_parallel`), and keeps OpenCode and T3 Code in control of conversations, tools, and native async delegation.

## Quick start

```powershell
# Review preset, history, and loopback bind offline
modelrelay doctor

# Start the background relay (or launch the Windows tray with `modelrelay tray` / `modelrelay-tray.exe`)
modelrelay start
modelrelay status
modelrelay watch
modelrelay stop

# Install or update project-local v3.2 role skills (embedded in modelrelay.exe)
modelrelay skills plan C:\Path\To\Project
modelrelay skills install C:\Path\To\Project

# Install or verify modelrelay-agent.exe on user PATH
modelrelay agent status
modelrelay agent plan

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
| Running the Windows CLI, tray & desktop lifecycle | [Operator CLI & Tray](docs/operator-cli.md) |
| Embedded v3.2 skills & `modelrelay-agent` workflow | [Skills & Agent](docs/skills-and-agent.md) |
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
| Core proxy, CLI & tray | [`src/`](src/) | Validate routes, manage FIFO + opt-in same-profile concurrency, stream raw HTTP/SSE, host tray & diagnostics |
| Shared contracts | [`contracts/monitor`](contracts/monitor/), [`contracts/skills`](contracts/skills/) | Hardware monitor trait and compile-time embedded v3.2 role bundle (`roles/`) |
| First-party plugins | [`plugins/lmstudio-backend`](plugins/lmstudio-backend/), [`plugins/windows-monitor`](plugins/windows-monitor/) | Native LM Studio WebSocket lifecycle/inspection and Windows CPU/RAM/NVML sampling |
| Platform integrations | [`integrations/agent`](integrations/agent/), [`integrations/opencode`](integrations/opencode/) | `modelrelay-agent` batch/scope/permit CLI and reviewed OpenCode provider fragment |
| Verification & benchmarks | [`tests/`](tests/), [`benchmarks/`](benchmarks/), [`tools/test.ps1`](tools/test.ps1) | Offline, isolated-desktop, OpenCode, and standalone `llama-server` verification suites |

Offline tests use synthetic loopback fixtures and require no live backend, models, or application changes. Live runs, deployments, and application configuration updates require explicit approval as described in [AGENTS.md](AGENTS.md) and [TESTING.md](TESTING.md).
