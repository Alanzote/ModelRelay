# ModelRelay

ModelRelay is a Windows companion for running local coding agents. The goal is to open T3 Code, select Architect or Developer and start working. ModelRelay will attach to an existing backend or start an authorized one, load the requested hardware profile on demand and keep concurrent requests in order. OpenCode and T3 Code retain control of conversations, tools and delegation.

**Development status** — The Windows CLI can [discover and validate a plugin](docs/m2-contract.md) and [route loopback HTTP requests through a stateful simulation](docs/m3-simulation.md). The [read-only LM Studio plugin](docs/m3-native-inspection.md) and [integrated routing simulation](docs/m3-integrated-routing.md) passed offline tests. Native model loading and streaming have separate [experimental evidence](docs/r04-feasibility.md). A separate [supervised qualification command](docs/m3-supervised-qualification.md) exercises request-driven routing. Unattended routing and installation remain open. See [current evidence and blockers](STATUS.md).

## Start here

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
