# ModelRelay status

Reviewed 2026-12-12 at M2 checkpoint `baceff1`. The Windows CLI supports offline discovery and validation. Production routing, real plugins and the tray remain unimplemented.

The [offline Rust regression](TESTING.md) passed with nine M2 acceptance tests. The lifecycle suite ran 72 tests. Transport ran 17 in default mode and 24 with the experimental feature, with overlapping coverage. Formatting, check and Clippy passed. The three separate source-only Node checks passed at M1 and were not rerun for M2.

## Current goal

**M1 assessment complete with a PARTIAL verdict.** The [approved live run](docs/m1-live-evidence.md) on the 0.4.31+1 desktop baseline passed all seven completed HTTP exchanges, queued cancellation and active HTTP blocking. The independent checker reconciled all 84 records and all three SDK observations. The fixed schedule produced one startup, two transitions and zero same-profile reloads.

**Last known backend state.** The final Architect instance was left resident by design. The last snapshot did not establish idle. No automatic release or cleanup occurred. The single-run approval is spent. Recovery requires fresh authorization and exact-instance checks.

**M2 passed offline.** The [version 1 contract](docs/m2-contract.md) supports one backend and a synthetic probe. Next is M3, starting with request-driven scheduling against a stateful mock. No live authorization is implied.

## Evidence by gate

The [roadmap](docs/roadmap.md) defines acceptance. Update this table when new evidence changes a gate. PASS below applies only to the stated observation. PARTIAL identifies limited evidence. NOT RUN refers to the new implementation.

| Gate | Strongest evidence and remaining gap |
| --- | --- |
| R01 | [Bounded live PASS](docs/r01-readonly-evidence.md) for Rust and SDK resident/config parity. Sequential reads are non-atomic. |
| R02 | [Controlled live PASS](docs/r02-sdk-live-evidence.md) for both exact profiles, SDK parity and verified empty cleanup under operator assumptions. Hardware effectiveness remains open. |
| R03 | PARTIAL. [M1](docs/m1-live-evidence.md) passed nonstream, SSE, required tool, follow-up and fail-closed disconnect. Engine cancellation correlation and full live error coverage remain open. |
| R04 | PARTIAL. [Feasibility report](docs/r04-feasibility.md) includes the release harness, version review, measured overhead and live evidence. Production authority and redistribution review remain open. No runtime bridge approved. |
| C01 | PASS offline. [CLI and configuration tests](tests/acceptance.rs) cover two synthetic models, shared roles, invalid references, caps, paths and settings. |
| C02 | PASS offline. [Separate executable](fixtures/mock-backend/Cargo.toml), inert discovery, disabled and duplicate plugins, image pin and incompatible handshakes checked. |
| C03 | PASS for the [synthetic probe](docs/m2-contract.md). Seven fault modes blocked further calls across child restart, failed inspection and supervisor recreation. No automatic replay. |
| P01 | NOT RUN for request-driven routing. See the fixed schedule above. |
| P02, P03 | PARTIAL. [Transport tests](docs/r03-offline-transport.md) and [live FIFO and SSE](docs/m1-live-evidence.md) cover retained-lease contention and byte parity. Full routed concurrency remains open. |
| P04 | PARTIAL for the product. [Live harness PASS](docs/m1-live-evidence.md) for zero queued-cancel work and an active disconnect that stayed blocked. No native completion proof. |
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
