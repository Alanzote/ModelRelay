# ModelRelay

**Implementation handoff v2 — 2026-12-10.** Documentation-only initial repository; no working new implementation is claimed. This supersedes the December 8 TypeScript-oriented handoff. Start with [AGENTS.md](AGENTS.md). The existing working JavaScript proxy is a reference, not the intended permanent application.

ModelRelay is a local AI infrastructure manager: a Windows tray companion, model-profile router, service supervisor, and drop-in integration plugin host. Its job is to make optimized local models available to agentic and skill platforms without manual loading or terminal startup. It does not replace those platforms or own their conversations, tools or agent execution.

## Initial scope and product vocabulary (user decision)

| Layer | First implementation | Responsibility |
|---|---|---|
| Inference Backend | LM Studio | Model weights, load/inspect/unload, inference, backend services |
| Agentic Platform | OpenCode | Model provider, agent runtime, coding tools, context management |
| Skill Platform | T3 Code | User-facing threads, native orchestration/delegation, role instructions and skills |
| Historical combined platform | Prior host | Both Agentic Platform and Skill Platform; validated historically, **not an initial implementation target** |

These are ModelRelay's architectural terms, not claims that upstream products describe themselves identically. T3 Code and OpenCode are separate contracts/plugins even when used together. An Agentic Platform may run without a Skill Platform; a product implementing both can advertise both contracts later. No prior host adapter work, alternate inference backends or other platforms in the initial release.

Rust is the preferred core language. Pure Rust LM Studio lifecycle access is a feasibility gate, not a proven result. Independent executable plugins with a versioned local protocol are the proposed extension mechanism; do not expose Rust traits directly across DLL ABI boundaries. A small official-SDK bridge is a fallback requiring user approval, not an automatic choice.

## Desired everyday workflow

Open ModelRelay from the tray or Start menu. It launches the configured LM Studio backend if needed (or attaches to an existing instance), starts its own loopback proxy and verifies the selected OpenCode/T3 integrations. Open T3 Code, select Architect or Developer and start working. ModelRelay loads the correct profile on demand; no manual terminal startup, no automatic weight loading merely because the app is open. Optional start-at-login. Stop/restart owned services from the tray after safe drain. Configuration, skills and integrations are versioned and reversible.

## Read in this order

Local discovery has begun: see [Phase 0 findings and next slices](docs/phase0-discovery.md). The located Rust spike establishes offline serialization only; live Rust lifecycle feasibility remains open.

1. [AGENTS.md](AGENTS.md) — implementation rules and first action.
2. [Architecture](docs/architecture.md) — core, plugin protocol, three separate platform types.
3. [LM Studio and Rust feasibility](docs/lmstudio-rust.md) — exact profiles, native lifecycle and investigation gates.
4. [OpenCode and T3 Code](docs/platforms.md) — working configuration, native delegation contracts and Track B.
5. [Desktop and installation](docs/desktop-installation.md) — tray, service ownership, autostart, updates, safe configuration management.
6. [Roadmap, tests and open questions](docs/roadmap.md) — gates, priorities and outstanding decisions.
7. [Evidence](docs/evidence.md) — historical experiments, limitations and provenance.
8. [Reference validation](docs/validation.md) — integrity checks and scope of validation.

Developer-only consolidated qualification preparation is documented in
[the bounded batch runbook](docs/consolidated-qualification-batch.md).
Its native/HTTP mocks are offline evidence; the live batch is NOT RUN.

Reference snapshots under `reference/` are supplied for reproducibility; not automatically applied. Original prototype: `<prototype-dir>`. Locate existing Rust feasibility and Track B work before duplicating them; their completion was not established at handoff. Keep original prototype and any user projects unchanged. Use this repository as the new implementation workspace.

## Suggested initial Codex instruction

Read AGENTS.md, README.md, all docs and reference files. Start Phase 0: inspect the existing prototype and any Rust feasibility/Track B artifacts, verify local installed versions, reconcile actual evidence with this specification, and report a concrete implementation plan. Preserve the working setup. Do not claim unrun tests passed or start a full rewrite before resolving feasibility and ownership questions.
