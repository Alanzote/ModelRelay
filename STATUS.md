# ModelRelay status

Reviewed 2026-12-13 after live Architect inspection. The Windows CLI supports offline discovery, validation and request-driven routing against a persistent synthetic fixture. The regular plugin remains read-only. A separate [supervised executable](docs/m3-supervised-qualification.md) supports bounded request-driven routing with experimental operator assumptions. Unattended switching and the tray remain open.

The [offline regression](TESTING.md) passed with nine M2 acceptance tests, one scheduler unit test, 15 simulation tests, eight native lifecycle tests, six native executable tests six integrated routing tests and nine supervised CLI tests against an independent loopback peer. The lifecycle spike ran 72 tests. Transport ran 17 in default mode and 24 with the experimental feature, with overlapping coverage. Formatting, check and Clippy passed. The separate source-only Node checks and independent journal verifier were last run at M1.

## Current goal

**Live Architect inspection passed.** The [repeat batch and M3 observation](docs/m3-resident-review.md#live-result) verified both profiles through the SDK and Architect through the regular plugin. The fixed schedule passed again. Engine cancellation remains unverified.

**M1 assessment complete with a PARTIAL verdict.** The [approved live run](docs/m1-live-evidence.md) on the 0.4.31+1 desktop baseline passed all seven completed HTTP exchanges, queued cancellation and active HTTP blocking. The independent checker reconciled all 84 records and all three SDK observations. The fixed schedule produced one startup, two transitions and zero same-profile reloads.

**Last confirmed backend state.** At 08:53:57 São Paulo time on 2026-12-13 the [fresh preflight](docs/m3-supervised-qualification.md#second-preflight-on-2026-12-13) found one resident matching Architect. The approved attempt stopped before starting the proxy. No automatic cleanup or continuing approval.

**M3 is in progress.** The release qualification CLI passed five requests each with 8192 and 128 prediction maps on an isolated peer. Neither replay changed saved settings. The [first supervised preflight](docs/m3-supervised-qualification.md#first-preflight-on-2026-12-13) did not establish empty residency. The proxy never started and saved settings were unchanged.

**Earlier evidence.** The [loopback simulation](docs/m3-simulation.md), [isolated lifecycle checks](docs/m3-native-lifecycle.md), [process interruption tests](docs/m3-process-recovery.md) and [integrated routing suite](docs/m3-integrated-routing.md) passed offline. The [read-only plugin](docs/m3-native-inspection.md) passed six offline inspection tests, three historical configuration replays, [live empty discovery](docs/m3-observation-plan.md#live-result) and live Architect parity. Developer parity through the regular plugin remains open. Native switching remains blocked.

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
| P01 | PASS in [simulation](docs/m3-simulation.md). One verified large-profile warm-up, then four requests through one proxy. Two transitions, two reuses and no reload. The [integrated native protocol simulation](docs/m3-integrated-routing.md) independently confirmed that sequence. Live routing NOT RUN. |
| P02, P03 | PASS for [tested mock cases](tests/simulation.py). FIFO across routes, eight-waiter bound, slow-reader digest, synthetic SSE and nonstream responses, HTTP error bytes. Real routed streams remain open. |
| P04 | Queued cancellation and terminal active blocking passed through both synthetic backends. [Live harness](docs/m1-live-evidence.md) also blocked on disconnect. No native completion proof. |
| P05, P06 | PARTIAL. Synthetic drift, changed epoch, port conflict and counter checks passed. [Process interruption](docs/m3-process-recovery.md) preserved the host block across actual CLI and mock child loss. [Native protocol tests](docs/m3-native-lifecycle.md) separately covered controller recreation. Native process recovery and real metrics remain open. |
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
