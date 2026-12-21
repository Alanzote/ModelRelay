# ModelRelay

[v3.1 concurrency](docs/v31-concurrency.md) defaults to one slot and no switch grace. The [19/41 two-slot Developer profile](reference/lmstudio/qwen4-q6-128k-p2-cpu19.load.json) passed [disposable live qualification](docs/v31-live.md#repeat-launches-and-sustained-traffic-on-1941) with limited VRAM headroom. Deployment and integrated agent testing remain separate. See [offline acceptance](TESTING.md#v31-offline-acceptance).

[Developer parallel benchmark](docs/parallel-comparison.md) compares one and two prediction slots in an isolated engine and saves paired CSV and JSON reports.

[Local performance diagnostics](docs/diagnostics.md) are off by default. Use the CLI or operator tray to capture content-free timings and optional hardware samples on an existing workload. No extra inference is needed.

[v3.0 Alpha offline guide](docs/agent-alpha.md) covers the experimental JSON agent CLI and opt-in skill package. The default contract remains v2.7. See the [design and live qualification gates](docs/v3-alpha.md).

[v2.7 implementation assignments](docs/v27.md) use outcome evidence, native dispatch times and a standalone budget command. The Architect verifies unstaged changes before committing.

**Windows tray companion** ? Double-click `modelrelay-tray.exe` beside the matching CLI or run `modelrelay tray`. Click the M icon to inspect, start, stop or restart the operator. Opening the tray leaves the relay state unchanged. Start, Stop and Restart act immediately. Use `modelrelay doctor` to review the plan offline. The [server-only preset](docs/operator-cli.md#background-server-control) starts the local server without opening the LM Studio GUI. Stop preserves an existing listener and leaves the background runtime open. [Controls and setup](docs/operator-cli.md#windows-tray)

ModelRelay is a Windows companion for running local coding agents. The goal is to open T3 Code, select Architect or Developer and start working. ModelRelay will attach to an existing backend or start an authorized one, load the requested hardware profile on demand and keep concurrent requests in order. OpenCode and T3 Code retain control of conversations, tools and delegation.

**Development status** — The Windows CLI supports [plugin discovery](docs/m2-contract.md) and [loopback simulation](docs/m3-simulation.md). The regular LM Studio plugin is [read-only](docs/m3-native-inspection.md). A [separate supervised command](docs/m3-supervised-qualification.md) passed [live request-driven routing](docs/m3-live-routing.md) on LM Studio 0.4.31+1. Unattended switching and installation remain open. See [current evidence and blockers](STATUS.md).

## Start here

For [v2.5 task limits and routing](docs/project-skills.md#choose-the-v25-path) and project-local Architect, Coordinator and Developer skills, see [Install skills and run the T3 trial](docs/project-skills.md). Use `modelrelay skills plan PROJECT` for a read-only preview.

With a [prepared operator package](docs/operator-cli.md), run `modelrelay doctor` for offline checks, then `modelrelay start` to launch the background relay. Use `modelrelay status` for a snapshot or `modelrelay watch` to follow changes. Ctrl+C exits the monitor. Run `modelrelay stop` to drain and unload the verified owned model. Supplying a directory to `start` selects simulation.

| If you want to… | Read |
|---|---|
| Pick up the next task | [Contributor instructions](AGENTS.md), [status](STATUS.md) and [milestones and acceptance criteria](docs/roadmap.md) |
| Understand the technical choices | [Decision record](DECISIONS.md) and [architecture](docs/architecture.md) |
| Run offline regression | [Testing guide](TESTING.md) |
| Review the completed M1 window | [Live results and limitations](docs/m1-live-evidence.md) and [qualification runbook](docs/consolidated-qualification-batch.md) |

## Initial product scope

| Component | First implementation | Responsibility |
|---|---|---|
| Core and proxy | Rust | Validate routes, serialize requests across profile changes and stream HTTP responses |
| Inference backend plugin | [LM Studio](docs/lmstudio-rust.md) | Model lifecycle, configuration inspection and inference endpoint |
| Agentic platform plugin | [OpenCode](docs/platforms.md) | Register the provider and verify the model catalog and native coding tools |
| Skill platform plugin | [T3 Code](docs/platforms.md) | Install role instructions and verify native delegation through the selected runtime |
| [Windows companion](docs/desktop-installation.md) | Tray and CLI | Share one supervisor, show actual state and manage only owned services |

The initial preset uses the same physical model with two hardware profiles. Architect uses a 524,288-token context. Developer and Coordinator share a 65,536-token profile. The model, role, route, profile and platform bindings remain independently configurable. prior host is historical only.

## What exists today

- [Native lifecycle experiment](spikes/lmstudio-readonly/) covers protocol inspection, profile conversion, controlled lifecycle tests and qualification harnesses.
- [HTTP transport experiment](spikes/http-transport/) covers bounded loopback HTTP, streamed response preservation and queue behavior.
- [Reference snapshots](reference/) are inputs for verification. [Reference integrity](docs/validation.md), [original discovery](docs/phase0-discovery.md) and [historical experiments](docs/evidence.md) explain their provenance.

Keep the existing JavaScript proxy and live integrations intact while developing the replacement. Offline tests use mocks. Live runs, application changes and downloads require the approvals described in [the testing guide](TESTING.md).
