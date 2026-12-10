# Phase 0 discovery — 2026-12-10

## Verdict

**PARTIAL: offline profile serialization established; pure Rust backend lifecycle feasibility remains unresolved.** Begin with a bounded native-protocol investigation, then small offline core/plugin slices. Do not start a full rewrite or adopt a Node runtime bridge on this evidence.

This report records local inspection and one offline test run. No model was loaded/unloaded, inference sent, backend service started/stopped, integration changed, or dependency installed. Historical observations in evidence.md remain historical. No production acceptance gate is declared passed.

## Baseline directly observed

- Repository started clean at `2046e3ace105544669702a516aa0f008e13b48b8`, with documentation and four reference JSON files, no application implementation. Read AGENTS.md, README and all seven existing docs; inspected reference JSONs.
- Original proxy exists at `<prototype-dir>\proxy.mjs`; package and lockfile resolve installed `@lmstudio/sdk` **2.1.0** (MIT), with `@lmstudio/lms-isomorphic` **0.5.0** (Apache-2.0 in lockfile). Source remains unchanged.
- Suggested `<rust-spike-dir>` does not exist. Actual project is `<rust-spike-dir>` (spelling intentional). It contains Cargo.lock, source, six integration tests, profiles, serialization fixtures and compiled binaries; no feasibility report or protocol notes were found there.
- Installed command output: Rust **1.95.0**, Cargo **1.95.0**, Node **26.13.0**, npm **11.11.0**, OpenCode **2.5.1**. `lms --version` reports only CLI commit **138dcff**, not a semantic version; historical 1.3.3.0 is not reverified.
- Windows executable metadata: LM Studio ProductVersion **0.4.29.0**, FileVersion **0.4.29+2**; T3 Code ProductVersion **0.1.15.0**, FileVersion **0.1.15**. Both have running processes; they are external and unowned by ModelRelay. Readiness, engine version and resident state were not probed.
- `lms server --help` lists start/stop/status; `lms daemon --help` lists up/down/status/update. Help establishes command availability only, not ownership-safe lifecycle behavior. No mutation command was invoked.

## Existing Rust spike: what it actually proves

Cargo.toml has only serde_json as a dependency; src/main.rs offers `native-config` and `compare`. There is no WebSocket client, backend discovery, lifecycle, HTTP proxy or cancellation implementation. The stored provenance explicitly says **offline SDK serialization oracle; NOT live backend configuration evidence**.

The converter maps supplied public profiles to native KV configuration. Each supplied profile has 31 public fields and the stored SDK output has 39 native fields. Both profile byte hashes match repository references; installed SDK source hash matches recorded provenance. Existing comparison reports show matching serialized fields, not loaded effective backend settings.

Executed from ModelRelay with exit code 0:

```powershell
cargo test --offline --locked --manifest-path <rust-spike-dir>/Cargo.toml --target-dir <repo-root>/.local/phase0-target
```

**PASS: 6 integration tests**, 0 failures; library/binary/doc suites contain 0 tests. No packages downloaded. Build artifacts were subsequently moved into ignored `local/phase0-target`; future runs should use that destination. The original spike and lockfile were not edited.

Tests cover two SDK fixture comparisons, unknown top-level/nested GPU fields, mismatched backend values and missing/duplicate/additional KV fields. Limitations: recognized values lack complete semantic/type validation; the comparison's success flag allows additional unclassified fields; profile conversion does not establish runtime defaults, eight CPU threads, prediction settings, identity, idle state or effective configuration. Reuse as an adapter-local fixture oracle, not as a generic core schema or lifecycle pass.

## Original proxy findings

Direct source inspection confirms loopback 1236, SDK control plane on 1234, raw HTTP body streaming through pipeline, two fixed route IDs, config inspection before reuse, and a promise FIFO encompassing forwarding. It refuses multiple residents or identifiers outside an allowlist.

Requirements the new implementation must strengthen:

- Allowlisted identifier is not ownership evidence. The physical model key is also allowlisted, and unload is permitted without a receipt or explicit adoption.
- Client disconnect aborts fetch, then the FIFO can advance without proving backend inference quiescent. Unknown idle must retain a blocked gate.
- Queue has no configured depth bound; request body alone has a 64 MiB cap. No comprehensive timeout/backpressure fault suite was found.
- A single switches counter includes startup loads, true profile transitions and same-profile reloads.
- Health returns ok without backend readiness; cached activeProfile can become stale. Header forwarding is limited; byte streaming alone is not full HTTP parity evidence.

Preserve the working prototype. Do not patch it in place or rerun historical arithmetic benchmarks.

## Native protocol boundary

Installed SDK `dist/index.mjs` supplies concrete starting points: authenticated transport sends authVersion 1; base model backend declares loadModel channel with modelKey/identifier/deviceIdentifier/loadConfigStack, unloadModel RPC, listLoaded RPC and getLoadConfig RPC. Load-channel cancel exists. These source declarations do not prove HTTP inference cancellation quiescence or a stable supported public protocol.

Next investigation must trace namespace URL construction, authentication, RPC/channel framing, errors, instance identity and reconnect against this exact source. Keep all such code inside the LM Studio plugin. Audit license notices before copying or distributing code. No third-party Rust library was evaluated in this run; maintenance/license suitability and installed REST parity remain open. Do not infer that REST can express every required setting.

## OpenCode, T3 and Track B

The existing global `%USERPROFILE%\.config\opencode\opencode.json` has a modelrelay provider with the expected loopback endpoint, route IDs, context/output limits and high effort. Only that provider subtree was inspected; no unrelated provider data is recorded here.

**Discrepancy:** its package is `@opencode/ai/providers/openai-compatible`; the reference uses the historically successful `aisdk:@ai-sdk/openai-compatible`. This may reflect a stale global file or another active configuration source. Do not auto-correct or assume either is active. Resolve config precedence and catalog read-only before planning an explicit owned change.

No Track B role/skill deliverables were found in this repository, the prototype or Rust spike inventory. `<local-test-dir>` had no listed contents; the inspected OpenCode config directory had no skill directory, and the local Codex skill directory exposed only system and fusion-cad-master directories. This is a bounded search, not proof of absence elsewhere or in another thread. No private T3 database was opened. Supported T3/OpenCode skill installation, child contract delivery, active configuration and any separate Track B location remain unresolved. Historical async native delegation remains user-reported evidence from the handoff, not a new execution result.

## Concrete next slices

1. **Close the read-only feasibility boundary.** Extend/reuse the existing spike after reviewing its source provenance. Specify exact protocol fixtures and typed errors; implement only read-only resident/config discovery first. Compare with official SDK without loading. Deliver protocol notes, supported version range and R01 evidence. Missing protocol/capability fails closed. Dependency additions require approval before installation.
2. **Prepare a reviewable live test plan.** Record current residency/configuration and explicit ownership/adoption policy, spare-port check, exact profile fields, expected mutations and recovery. Obtain approval before lifecycle or inference experiments. Then evaluate complete R02/R03, including disconnect and proven idle or blocked behavior. Capture effective threads/prediction defaults separately. If native lifecycle is insufficient, present the precise gap and an isolated SDK plugin bridge proposal for approval.
3. **Build the smallest offline foundation.** Proposed initial crates: protocol, core and CLI, plus a separately compiled synthetic plugin fixture. Use versioned bounded framed JSON, handshake, capabilities, disabled unknown plugins, path containment and typed uncertainty. Generic contracts separate model/role/profile/backend/runtime/skill platform. Prove C01–C03 with mocks; no concrete backend dependency in core.
4. **Add proxy and ownership state machine.** FIFO lease across load/response/quiescence; bounded bodies/queue, raw SSE/HTTP tests, receipt-based residency and restart reconciliation. Validate P01–P06 offline, then approved live regressions. Distinct startup/transition/reload/adoption metrics; no payload logging or automatic replay.
5. **Proceed through the existing roadmap.** Shared CLI/supervisor before tray; tray/event-loop spike before choosing UI dependencies. Transactional plan/hash/receipt/rollback before separate OpenCode and T3 installers. Preserve route IDs initially. Real Windows tests and disposable repository pilot precede release claims.

R01–R03, live P/D/I/O/W gates: **NOT RUN**. R04: **PARTIAL**, missing live protocol, full license/maintenance review, size/memory/overhead and lifecycle evidence. Offline serialization tests cannot substitute for these gates. Phase 0 has identified the existing work and an implementation sequence; live feasibility and Track B discovery remain open.

## Reproducibility fingerprints (SHA-256)

| Inspected source | Hash |
|---|---|
| Original proxy.mjs | `fd19bb4191c07da761f5f1c72a4780be7975f52f9a8cf3af3e69a383eb2dbe82` |
| Original package-lock.json | `2e100ded4d124a9a1d5220f0459d8558d1c3f08914c97511510c7bd04c92fd27` |
| Installed SDK dist/index.mjs | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Rust spike Cargo.lock | `e2ad532c9a24a382e1839cf767132bf55fed6c3fe9c0b895e04428fde9d6db16` |

All three repository LM Studio reference hashes were rechecked and match [validation.md](validation.md). Both spike profile hashes match their corresponding reference load snapshots.

