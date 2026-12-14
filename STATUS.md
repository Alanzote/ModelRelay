# ModelRelay status

Reviewed 2026-12-14 after [operator CLI acceptance](docs/operator-cli.md). The regular plugin remains read-only. A separate [supervised executable](docs/m3-supervised-qualification.md) supports bounded request-driven routing under experimental operator assumptions. Unattended switching and the tray remain open.

The [offline regression](TESTING.md) passed 89 tests including six direct startup checks and five launcher checks. A seventh direct check then passed after delaying listen until consent. Formatting, check, Clippy and the Windows release build passed. Earlier separate spike runs covered 72 lifecycle tests and 17 default and 24 experimental transport tests with overlapping coverage.

## Current goal

**Direct CLI project trial before tray work.** The manual launch failed at the legacy launcher's single-link check on Cargo's CLI image. The digest matched and the plan was never consumed. A standalone [operator package](docs/operator-cli.md) now supports direct supervised startup. Release `doctor` verified the local package and port 1236 from outside the repository. Cancelling startup created no run. Direct routing and graceful stop passed with a private peer. Direct live T3 use on an existing project is **NOT RUN**.

**Operator CLI passed offline and in a [live streaming shutdown](docs/operator-cli.md#live-streaming-shutdown).** A second terminal stopped the reviewed qualification run in 2.5 seconds. Both listeners closed and LM Studio retained the Developer resident. The [operator suite](tests/operator_cli.py) covers ownership, queued requests, Ctrl+C, timeouts and blocked recovery. The [launcher suite](tests/m4_window.py) covers second-terminal shutdown through the public port bridge.

**M4 is in progress.** The [first W01 coding pilot](docs/w01-status.md) completed both assignments but failed exact handoffs and first-pass compilation. A separate Architect correction passed both smoke tests and the 24-case matrix. O02 and W01 remain open. Further [platform permission comparisons](docs/m4-restrictions.md#managed-full-access-comparison) are deferred to integration hardening.

**M3 supervised routing passed the live P01 sequence.** The [live report](docs/m3-live-routing.md) separates live results, isolated fault coverage and remaining limits. The supervised CLI is experimental. Live byte-for-byte transport parity and destructive fault behavior on this listener are unmeasured. Engine cancellation remains unverified.

**M1 assessment complete with a PARTIAL verdict.** The [approved live run](docs/m1-live-evidence.md) on the 0.4.31+1 desktop baseline passed all seven completed HTTP exchanges, queued cancellation and active HTTP blocking. The independent checker reconciled all 84 records and all three SDK observations. The fixed schedule produced one startup, two transitions and zero same-profile reloads.

**Last confirmed backend state.** On 2026-12-14 the restarted LM Studio process was empty before the fresh CLI window. After shutdown the same process held one Developer instance with all 40 load and nine prediction fields matching. Two observations showed idle with zero queued. The saved settings hash was unchanged. This does not resolve the historical W01 interruption or authorize reuse of either window.

**Prior checkpoints.** Isolated release replays passed for both prediction maps. Two [preflights](docs/m3-supervised-qualification.md) stopped before the separately authorized targeted recovery and successful supervised window.

**Earlier evidence.** The [loopback simulation](docs/m3-simulation.md), [isolated lifecycle checks](docs/m3-native-lifecycle.md), [process interruption tests](docs/m3-process-recovery.md) and [integrated routing suite](docs/m3-integrated-routing.md) passed offline. The [read-only plugin](docs/m3-native-inspection.md) passed six offline inspection tests, three historical configuration replays, [live empty discovery](docs/m3-observation-plan.md#live-result) and live Architect parity. Developer parity through the regular plugin remains open. Unattended native switching remains blocked.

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
| P01 | PASS [live](docs/m3-live-routing.md). One warm-up, two switches and two reuses for A,D,D,A. Zero same-profile reloads. |
| P02, P03 | Live FIFO, streaming, JSON and tool follow-up passed. Fragmented tool deltas, exact entity comparisons, HTTP errors, queue bounds and slow-reader pressure passed [offline](tests/supervised.py). No live upstream byte comparator on the new listener. |
| P04 | PASS for live queued cancellation and active blocking. No proof of native completion. |
| P05, P06 | Isolated fault tests passed, including [process interruption](docs/m3-process-recovery.md) and session loss. No live restart. Live metrics reconciled with both histories. |
| P07 | Temporary 128 verified on both routes, reasoning counts observed and saved 8192 restored. [Prediction audit](docs/m3-live-routing.md#prediction-audit) records configuration and unknown effects. |
| D01, D02, D03 | NOT RUN. [Service ownership, tray and startup](docs/desktop-installation.md) remain design work. |
| I01, I02, I03 | NOT RUN. Install, update and rollback need ownership and drift tests. |
| I04 | Both routes served live T3 OpenCode reads through the Rust proxy. Catalog and configured limits were checked separately in [standalone OpenCode](docs/m4-opencode.md). |
| I05 | [Standalone skill delivery](docs/m4-role-delivery.md) passed. Nested role delivery failed despite matching receipts. T3 child skill discovery remains open. |
| O01, O02 | [Live asynchronous wake-up](docs/m4-live-receipts.md) passed. Three of four [nested runs](docs/m4-nested.md) completed the terminal tree. No run satisfied every O02 check. |
| O03, O04 | PARTIAL. Incomplete receipt rejected and no retry. Both protected inputs remained unchanged. Ambiguous dispatch and mutating scope enforcement remain open. |
| W01, W02 | [W01 attempt 1](docs/w01-status.md) rejected. Corrected diagnostic passed. Reproducible Windows release NOT RUN. |

## Boundaries that still block deployment

- **UNSUPPORTED in the [inspected SDK scope](docs/idle-identity-evidence.md)** — HTTP-to-native cancellation correlation, atomic drain, restart generation, exclusive access and atomic exact-instance unload. Idle with zero queued is a snapshot. Keep uncertain work blocked without retry, unload or gate reset.
- **Role receipt enforcement.** A worker can repeat a valid digest without receiving the role text. Check the actual handoff against the frozen role and reconcile each result with native identity before granting write access.
