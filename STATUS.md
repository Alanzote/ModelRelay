# ModelRelay status

Reviewed 2026-12-12 at `ca5d2f6`. The repository contains Rust feasibility spikes and qualification harnesses. Production routing, plugins and the Windows companion remain unimplemented.

The [offline regression commands](TESTING.md) passed on this baseline. The lifecycle suite ran 67 tests. Transport ran 17 in default mode and 21 with the experimental feature, with overlapping coverage. Formatting, check, Clippy and three source-only Node checks passed. No live run was performed for this review.

## Current goal

Establish trustworthy measurements and a generic core while keeping experimental backend assumptions isolated. Two tracks can proceed in parallel.

1. **Correct batch reporting offline before any live run.** The [batch executor](spikes/lmstudio-readonly/src/qualification_batch.rs) hardcodes efficiency PASS and schedule totals (3 loads, 2 unloads, 3 SDK observations, 9 local requests, 8 upstream) in its completed summary. Derive actual counts from events and compare them with targets. Keep incomplete or unexercised outcomes explicit. It also reports final residency unconditionally even when the [post-cancel snapshot](spikes/lmstudio-readonly/src/r02_executor.rs) is unavailable. Report observed state or unknown separately from the policy to leave the model alone. Test these distinctions offline.
2. **Start the offline [core and plugin foundation](docs/architecture.md).** Validate generic configuration with a second synthetic model, negotiate the public protocol with an independently built mock executable and exercise faults through shared CLI/state interfaces. Keep backend schemas in the adapter.

The [consolidated batch](docs/consolidated-qualification-batch.md) has mock coverage only. **Live batch NOT RUN.** It starts empty and fixes each phase's profile in advance. Grouped Architect → Developer → Developer → Architect targets one startup, two transitions and zero reloads. P01 requires request-driven selection starting with verified Architect residency. A future live window requires fresh explicit approval of the exact plan and separate consent. Final disconnect precludes automatic cleanup.

## Evidence by gate

The [roadmap](docs/roadmap.md) defines acceptance. Update this table when new evidence changes a gate. PASS below applies only to the stated observation. PARTIAL identifies limited evidence. NOT RUN refers to the new implementation.

| Gate | Strongest evidence and remaining gap |
| --- | --- |
| R01 | [Bounded live PASS](docs/r01-readonly-evidence.md) for Rust and SDK resident/config parity. Sequential reads are non-atomic. |
| R02 | [Controlled live PASS](docs/r02-sdk-live-evidence.md) for both exact profiles, SDK parity and verified empty cleanup under operator assumptions. Hardware effectiveness remains open. |
| R03 | PARTIAL. [Live v3](docs/r03-v3-live-evidence.md) accepted 4/5 including SSE and the fixture tool. Exact followup failed. [Focused v4](docs/r03-followup-live-evidence.md) accepted 2/2 separately. Live cancellation and full error coverage remain open. |
| R04 | PARTIAL. [Discovery](docs/phase0-discovery.md) and [protocol findings](docs/protocol-notes.md) leave production authority, license, maintenance and overhead review open. No runtime bridge approved. |
| C01, C02, C03 | NOT RUN. Adapter fixtures do not exercise generic config, plugin discovery or supervision. |
| P01 | NOT RUN for request-driven routing. See the fixed schedule above. |
| P02, P03 | PARTIAL. [Transport tests](docs/r03-offline-transport.md), mock FIFO and limited live SSE cover parts of serialization and parity. Full routed concurrency remains open. |
| P04 | PARTIAL. [Disconnect harness](docs/r03-cancellation-harness.md) and mock queued cancellation only. Live abort NOT RUN. |
| P05, P06 | PARTIAL. [Mock lifecycle faults](docs/mock-lifecycle-evidence.md) and batch diagnostics leave restart safety and measured routing counters open. |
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
