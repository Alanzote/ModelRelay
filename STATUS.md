# ModelRelay status

Reviewed 2026-12-12 at `e869921`. The repository contains Rust feasibility spikes and qualification harnesses. Production routing, plugins and the Windows companion remain unimplemented.

The [offline regression commands](TESTING.md) passed on this baseline. The lifecycle suite ran 72 tests. Transport ran 17 in default mode and 24 with the experimental feature, with overlapping coverage. Formatting, check, Clippy and three source-only Node checks passed. No live run was performed for this review.

## Current goal

**M1 offline checks complete. Live qualification awaits approval.** The [R04 assessment](docs/r04-feasibility.md) recommends continuing with Rust and records the installed desktop update from 0.4.29+2 at discovery to 0.4.31+1 on disk. The new baseline needs live verification. The SDK source hash is unchanged.

The [v2 reporter](spikes/lmstudio-readonly/src/batch_report.rs) now counts observed attempts and verified lifecycle events. An [independent checker](spikes/lmstudio-readonly/tools/verify_batch.py) reconciled the full mock run and rejected missing and duplicated evidence. Unknown final residency stays unknown. The next M1 step is one authorized, isolated qualification window.

**M2 can proceed offline.** Start the [core and plugin foundation](docs/architecture.md) with generic configuration, an independently built mock executable and fault checks through shared CLI/state interfaces.

The [consolidated batch](docs/consolidated-qualification-batch.md) has mock coverage only. **Live batch NOT RUN.** It starts empty and fixes each phase's profile in advance. Grouped Architect → Developer → Developer → Architect targets one startup, two transitions and zero reloads. P01 requires request-driven selection starting with verified Architect residency. A future live window requires fresh explicit approval of the exact plan and separate consent. Final disconnect precludes automatic cleanup.

## Evidence by gate

The [roadmap](docs/roadmap.md) defines acceptance. Update this table when new evidence changes a gate. PASS below applies only to the stated observation. PARTIAL identifies limited evidence. NOT RUN refers to the new implementation.

| Gate | Strongest evidence and remaining gap |
| --- | --- |
| R01 | [Bounded live PASS](docs/r01-readonly-evidence.md) for Rust and SDK resident/config parity. Sequential reads are non-atomic. |
| R02 | [Controlled live PASS](docs/r02-sdk-live-evidence.md) for both exact profiles, SDK parity and verified empty cleanup under operator assumptions. Hardware effectiveness remains open. |
| R03 | PARTIAL. [Live v3](docs/r03-v3-live-evidence.md) accepted 4/5 including SSE and the fixture tool. Exact followup failed. [Focused v4](docs/r03-followup-live-evidence.md) accepted 2/2 separately. Live cancellation and full error coverage remain open. |
| R04 | PARTIAL. [Feasibility report](docs/r04-feasibility.md) includes the release harness, dependency inventory and mock overhead. Current live compatibility, production authority and redistribution review remain open. No runtime bridge approved. |
| C01, C02, C03 | NOT RUN. Adapter fixtures do not exercise generic config, plugin discovery or supervision. |
| P01 | NOT RUN for request-driven routing. See the fixed schedule above. |
| P02, P03 | PARTIAL. [Transport tests](docs/r03-offline-transport.md), mock FIFO and limited live SSE cover parts of serialization and parity. Full routed concurrency remains open. |
| P04 | PARTIAL. [Disconnect harness](docs/r03-cancellation-harness.md) and mock queued cancellation only. Live abort NOT RUN. |
| P05, P06 | PARTIAL. [Mock lifecycle faults](docs/mock-lifecycle-evidence.md) and [verified batch counters](docs/r04-feasibility.md) leave actual restart recovery and dynamic routing metrics open. |
| P07 | NOT RUN. [Historical 128 budget](docs/lmstudio-rust.md) was user-reported. Saved configuration parity cannot verify per-route reasoning or effective sampler/thread settings. |
| D01, D02, D03 | NOT RUN. [Service ownership, tray and startup](docs/desktop-installation.md) remain design work. |
| I01, I02, I03 | NOT RUN. Install, update and rollback need ownership and drift tests. |
| I04, I05 | NOT RUN. [OpenCode catalog and T3 skill binding](docs/platforms.md) need actual verification. |
| O01, O02 | NOT RUN on the new stack. [T3.3 and T3.4](docs/evidence.md) used the old proxy. Transition outcomes were user-reported. |
| O03, O04 | NOT RUN. Recovery and role/version/scope controls remain open. |
| W01, W02 | NOT RUN. No qualifying repository pilot or reproducible Windows release. |

## Boundaries that still block deployment

- **UNSUPPORTED in the [inspected SDK scope](docs/idle-identity-evidence.md)** — HTTP-to-native cancellation correlation, atomic drain, restart generation, exclusive access and atomic exact-instance unload. Idle with zero queued is a snapshot. Keep uncertain work blocked without retry, unload or gate reset.
- **Provider precedence unresolved.** [Discovery](docs/phase0-discovery.md) found `@opencode/ai/providers/openai-compatible` in the global file. The historically working reference uses `aisdk:@ai-sdk/openai-compatible`. Verify active configuration and catalog read-only before proposing changes.
