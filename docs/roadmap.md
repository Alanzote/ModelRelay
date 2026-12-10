# Roadmap, acceptance tests and open questions

All new implementation tests are NOT RUN. Historical functional proof does not qualify new Rust/plugin/UI code. Stop synthetic arithmetic experiments on existing proxy; use focused regression for new implementation only.

## Phases

0. **Discovery and decision**: inspect original JS proxy, local SDK and exact versions, current ModelRelay/Rust feasibility and Track B artifacts. Reconcile actual evidence, investigate native service APIs, platform skill mechanisms and existing working config. Preserve original. Report plan and feasibility verdict; Rust core preferred, pure Rust backend conditional. No full rewrite before decision. If separate Rust spike already exists, reuse. Ask before disruptive live operations or Node bridge.
1. **Core/plugin foundation**: minimal protocol schema, handshake, SDK, independently compiled mock plugin, host supervision, validated registry/preset, CLI and state; FIFO proxy streaming tests. LM Studio plugin native lifecycle (after feasibility), actual exact-profile regression, reconnect/ownership. No extra real backends.
2. **Desktop companion**: service ownership/start/stop/recovery, tray and responsive settings, startup registration; safe install/update/rollback foundation. Begin CLI first so UI shares commands. Test on Windows.
3. **Platform integrations**: OpenCode agentic plugin (provider registration and actual catalog), T3 skill plugin (native skill/instructions and delegation contract), separate manifests and dependency binding. Reuse Track B findings, no prior host implementation. Install/update ownership and versioning end-to-end. Real tool and nested regression on new proxy if necessary.
4. **Practical development and release**: first disposable repo pilot; use actual code and independent tests. Diagnose quality and efficiency issues; no speculative scheduler. Package reproducible Windows release, verify user setup and recovery. Matched benchmarks afterward. No cloud/private repo without authorization.

## Acceptance matrix

| ID | Gate | Evidence / pass criterion |
|---|---|---|
| R01 | Rust read-only discovery | same resident list/config as official SDK; no load side effect |
| R02 | Exact lifecycle | both complete profiles, custom IDs, effective config equality including template and all critical fields; one resident |
| R03 | Rust transport | real streaming and nonstream, tools, follow-up, reasoning, upstream errors, cancellation |
| R04 | Feasibility report | PASS/PARTIAL/FAIL; protocol/version/license/maintenance surface, binary/runtime, overhead, limitations; user decision if bridge |
| C01 | Config | reject invalid refs/caps/paths/versions/unknown adapters before mutation; synthetic different model works without core change |
| C02 | Plugin discovery | independent executable fixture, manifest/version/capabilities/handshake, unknown disabled, duplicate rejected, no static concrete dependency |
| C03 | Plugin faults | timeout, crash, malformed frame, incompatible version, restart and reinspection; no uncertain mutation replay |
| P01 | Routing | verified starting A, A,D,D,A → two transitions, no unnecessary reload, exact config, one resident |
| P02 | FIFO | concurrent requests serialized through whole response, queue bounds, no wrong-profile inference |
| P03 | SSE parity | fragments, reasoning/tool deltas and IDs, usage, finish, DONE, nonstream, errors, backpressure preserved |
| P04 | Cancellation | queued canceled no load; active abort gate held until verified idle or blocked |
| P05 | Faults | load/unload/inspect failure, unknown resident, backend restart, port conflict; no unowned eviction or blind replay |
| P06 | Observability | initial loads/true transitions/reloads distinct, consistent deltas, redacted logs, zero active/queued when done |
| P07 | Prediction | temporary saved budget 128 after each route reload, actual reasoning evidence; restore 8192; audit sampler/threads/output/reasoning, report unknowns |
| D01 | Service ownership | managed startup/stop, external attach/exit preservation, stale identity and unknown busy state safe |
| D02 | Tray | responsive state/errors, single instance, start/stop/restart/drain, no auto weight loading |
| D03 | Windows startup | manual/companion/always-ready, correct logon registration and uninstall, restart policy verified |
| I01 | Install | generated provider and skill registration correct, unrelated data preserved, repeat no-op |
| I02 | Update | ownership/hashes, drift and stale plan conflicts, safe migration, no mid-batch changes |
| I03 | Rollback/uninstall | partial recovery, pending native approvals, preserve user modifications and history/models |
| I04 | Actual OpenCode | both model IDs listed, correct caps, provider package works, local tool and stream round-trip |
| I05 | Actual T3 skill | native supported install/verification, child full role contract, explicit runtime binding, no overlapping subagent mechanism |
| O01 | Async regression | T3.3-like long task, native auto wake, correct result, no polling, two transitions target |
| O02 | Nested regression | one Coordinator, three workers, full terminal tree, correct results, optimal A→D→A, zero failures; report deviations separately |
| O03 | Recovery | duplicate/ambiguous dispatch, malformed/truncated result, blocked task, dependency cycle, premature completion, no blind retries or false accept |
| O04 | Scope/version | contract/release consistency, model role mapping from config, independent tests protected, no unauthorized edits |
| W01 | Real repository | two/three tasks and dependency, scope/diff verification, independent actual tests pass; one mutable worker at a time |
| W02 | Release | reproducible clean setup, documented version/platform support, known limitations, acceptance evidence and rollback |

For each record PASS/FAIL/NOT RUN, exact versions, commands, setup, timestamps and evidence. Functional pass separate from efficiency. P01 hard routing gate; O02 two transitions target may fail due platform scheduling, diagnose trace before policy changes. No release claim if critical gates unmet; explicitly agreed waivers only. Mock tests do not substitute for live Windows/LM Studio/T3 tests.

## Open questions (resolve explicitly)

- Rust feasibility verdict unknown: existing report? Which native RPC calls, schema and compatibility risks? Can pure Rust match complete configs and safely detect idle after abort? Is newer REST/CLI equivalent? If not, user approval for small official SDK plugin bridge; no assumption.
- Exact installed T3/OpenCode/LM Studio versions and config paths; package compatibility and reload/catalog behavior; T3 skill support and permissions/child inheritance; actual Track B progress. Native async nested behavior proven for old proxy, not new implementation.
- Plugin protocol framing/versioning/capability schema, timeout/cancel/recovery semantics, endpoint trust, upgrade workflow; confirm independent compile and execution. Process isolation not sandbox; signing/distribution policy later, no public marketplace now.
- Service startup/shutdown: desktop vs daemon support, whether server ownership distinguishable, actual quiescence API, safe restore after restart. GUI stop may not equal backend stop. Choose default attach/managed policy at setup. UI library/event loop spike and Windows packaging.
- Whether every sampler and 8 threads effective in REST; 128 cap verified only as user report without per-route outputs. 8192 is desired saved value. Penalty/exhaustion message not all in snapshot. Do not silently mutate.
- Final prior host regression 3 switches unknown cause; historical only. T3.4 optimal loads user-confirmed but raw count/duration trace absent; no exact request count. No need to diagnose unless new issue.
- Profile context reduction, OpenCode compaction, role effort choices, actual repo concurrency/acceptance quality, retries and recovery; evaluate Track B. No evidence multi-agent outperforms single agent yet.
- Stable route rename vs preserving working IDs; choose explicit migration with old sessions in mind. Config format TOML/JSON and crate boundaries are proposed, not user-fixed. Optional hardware telemetry, headless mode, tray polish, idle unload after MVP.

## Comparative evaluation (Track B)

Matched starting repo, task, acceptance tests, role reasoning and budgets, retry limits, permissions. Compare Developer64K, Architect512K, multi-profile, same-profile multi-agent, cloud GPT/Codex only if authorized. Track first-pass/final correctness, regressions, code quality/architecture, scope violations, total wall time including tools/switches, requests/tokens, human interventions. Report mismatched settings; do not assume superiority. New model onboarding: benchmark quality/context/hardware, verify template/tool/stream/reasoning, create preset and change role mapping, test lifecycle and real tools/orchestration. No new backend implementation required. Existing long-context TTFT data may estimate reconstruction, not proven checkpoint restoration; no full synthetic benchmark rerun by default.
