# Roadmap and acceptance criteria

The [approved v3.0 Alpha plan](v3-alpha.md) defines the next agent contract generation and separate backend cancellation work. Retain the existing hardware, installation and safety gates below.

[Status](../STATUS.md) tracks evidence for each gate. [Decisions](../DECISIONS.md) records design choices. [Testing](../TESTING.md) gives the reproducible offline checks and approval boundaries. The original [discovery report](phase0-discovery.md) is a dated baseline.

## Delivery milestones

**M1 and M2 are assessed. The [M3 supervised run](m3-live-routing.md) passed live routing with bounded operator assumptions.** See the [live limitations](m1-live-evidence.md) and [offline foundation](m2-contract.md). Keep the workspace independent of the experiments so changes to product code do not invalidate a reviewed experiment. The first usable proxy is M3.

### M1. Finish the Rust feasibility assessment · R01–R04

First correct the [qualification batch](consolidated-qualification-batch.md) offline. Keep its scope, safety limits and acceptance predicates intact.

- Record distinct request admission, upstream attempt, lifecycle intent, verified load, SDK observation, unload acknowledgement and empty verification events. Count startup, transition and same-profile reload by the verified profile history. Separately record queue, load, unload, verification and response durations using a monotonic clock.
- Compute the summary from those events. Compare observed totals with the plan. Distinguish a decision to leave the backend untouched from a verified final observation. An unavailable inspection yields unknown state.
- Independently reconstruct results from the redacted journal. Test a completed run, an early stop, missing or contradictory events, unavailable final inspection and an EOF race. Preserve partial evidence and never award complete-window efficiency on incomplete counts.
- Rebuild, generate a fresh source-bound plan and obtain explicit approval for one isolated live window. No change here authorizes execution or cleanup. Keep the active disconnect last. Record any unsupported or unexercised behavior.

Publish R04 with a verdict, scope of usable Rust operations, remaining blockers and a version/maintenance assessment. Include license provenance, release binary size, dependencies, memory and proxy overhead where measured. Mark gaps explicitly. A partial verdict can support continued offline development. It cannot authorize unsafe operations.

### M2. Build the offline foundation · C01–C03

1. Create a small Cargo workspace and committed lockfile. Define a versioned configuration with independent route, model, profile, role and backend references. Accept a different synthetic model without core changes. Reject invalid references, paths and versions before launching plugins. Validate opaque adapter settings through the enabled plugin before mutation.
2. Discover manifests without execution. Use a separately built mock executable to negotiate a bounded protocol and capabilities. No concrete vendor dependency in core. Demonstrate disabled, duplicate and incompatible plugins.
3. Expose validated state and diagnostics through a minimal CLI. Inject child crashes, timeouts and malformed frames. Verify that an ambiguous mutation stays blocked across restart until reinspection. Add one offline regression entry point as the workspace becomes runnable.

### M3. Deliver a CLI-operated loopback proxy · P01–P07

Build one [request-driven scheduler](architecture.md) and exercise it against the mock backend before integrating the native plugin. Use M1 findings to constrain real operations. Keep the working JavaScript proxy available during qualification. Start with an externally running backend and a separate listener. Only authorized operations with sufficient ownership evidence may proceed.

For P01 send requests through the same running proxy, starting with verified Architect residency. Observe Architect → Developer → Developer → Architect, two actual transitions and no same-profile reload. Vary the order and overlap requests across routes while streaming. Verify no wrong-profile inference, no work for a canceled waiter, and safe behavior on reconnect, drift and unknown completion. A scripted profile sequence cannot pass P01. P07 changes saved settings and requires its own approved restoration plan.

### M4. Pilot the real coding workflow · I04–I05, O01–O04, W01

Resume O02 with the revised Coordinator in evidence-only mode. The Architect checks actual delivery, activity and results. Then run W01 in a disposable repository with dependent coding tasks and protected acceptance tests. Follow the pilot with the operator CLI before starting the tray.

Defer further platform permission comparisons to integration hardening. Native approvals and scope checks still apply. Treat the disposable workspace as trusted code execution and keep unrelated projects and settings outside the assignment.

Resolve provider precedence and supported skill installation read-only first. Prepare an isolated, reversible registration with ownership checks, backup, consent and rollback before any temporary change. Verify both route IDs, streaming, actual local tools, role delivery and native asynchronous delegation. Use a disposable authorized repository with independent acceptance tests. Record correctness, interventions and switch costs. A pilot does not qualify the general installer.

### Before the tray · Make the CLI usable by an operator

Require a hands-on project trial with the direct CLI before tray implementation. The operator should be able to diagnose setup, start the reviewed live package, make a T3 request, inspect status and stop without writing a launch plan or running a forwarding script.

The operator reported having to force-close a qualification proxy after help failed to explain shutdown. Address this before starting the tray interface. Provide successful top-level and per-command help, clear usage errors, examples, discoverable start, status and graceful stop commands, and a visible shutdown hint at startup. Distinguish the public listener from its upstream and show the active run, resident, queue and any blocked state.

Verify from another terminal that an operator can discover and stop only the intended owned instance. Test Ctrl+C, drain deadlines, stale ownership, an occupied port, interruption and repeated stop. Preserve external LM Studio, unrelated proxies and uncertain residency. Never equate stopping a listener with clearing a cancellation block.

### Before the tray · Install and exercise project skills

Use the [role delivery evidence](m4-role-delivery.md) to stage the three versioned roles in a disposable project. Implement preview, explicit consent, owned file hashes and reversible updates for project-local `.opencode/skills`. Detect existing skills, user edits, stale route mappings and conflicts before writing. Never replace the entire skills directory. Verify the effective T3 catalog and actual role contents independently.

Have the operator initiate a single Architect task manually in T3. Exercise native asynchronous Coordinator and serial Developer delegation, one bounded edit, independent tests and an Architect decision. Require explicit child receipts, protected-file checks and a terminal result for each attempt. Record interventions and profile transitions. Verify rollback without affecting unrelated skills and verify operator stop. Keep global skill installation and tray work separate.

### M5. Add the Windows companion and reversible setup · D01–D04, I01–I03

Share the CLI supervisor with the tray. Test on-demand desktop launch, single-instance behavior, responsiveness, drain and preservation of external services. Windows login startup is deferred. Qualify installation, update, rollback and uninstall against unrelated entries, user edits, partial failures and pending native approvals. Repeat catalog and skill verification through the installed path.

#### Windows application identity

**Notification-area update, 2026-12-17.** Windows loaded and released all five small icons from a data-only mapping of the CLI. The launcher retained its single application icon. Shell extraction verified five distinct backgrounds at seven sizes, and the running artwork matched the unchanged application icon. Visual checks covered all five at 16 and 64 pixels. Both release files completed Defender scans without a new alert. [Live deployment passed on 2026-12-18](operator-cli.md#live-tray-update-2026-12-18).

| Tray update release file | SHA-256 |
| --- | --- |
| `modelrelay.exe` | `bbf1187dde67660f08304c5d998ec418a58a64935b79b0869cf463b7cde7b3ce` |
| `modelrelay-tray.exe` | `efd39d483ac0e84c27a02465592d9948c03e8fff3ae2014a7723a6ae55823ccb` |

**D04 offline acceptance passed 2026-12-17.** The [resource check](../tests/windows_resources.ps1) verified both debug and release builds. Shell images were visually inspected at 16, 32 and 256 pixels. The original installed files served as a negative control. The release test used a target directory containing a space. Defender completed both on-demand scans without a new detection. Interactive Explorer and live deployment were not run.

| Tested release file | SHA-256 |
| --- | --- |
| `modelrelay.exe` | `29efd6e358de28bf25ff2ff20dc24fcfb5f4a82ade31a5e68bb52f55a440e44b` |
| `modelrelay-tray.exe` | `60693c0b34f31f567f5868321d9ec143b5508e9c2cddcd3908493891f77009b4` |

Give the CLI and tray launcher a recognizable ModelRelay icon in File Explorer and accurate Details properties. Use a static version of the M mark for the application files. Preserve the changing colors of the live notification icon so a file never implies a running service.

| Executable | Product name | File description |
| --- | --- | --- |
| `modelrelay.exe` | ModelRelay | ModelRelay command-line interface |
| `modelrelay-tray.exe` | ModelRelay | ModelRelay tray launcher |

Use the original filename for each binary and derive file and product versions from the application release. The separate skills version must not label the executable. Omit unverified publisher claims. Verify the [version information](https://learn.microsoft.com/en-us/windows/win32/menurc/versioninfo-resource) and [icon](https://learn.microsoft.com/en-us/windows/win32/menurc/icon-resource) on both packaged files at small and large Explorer sizes. Record final artifact hashes. File metadata is for user identification. Signature and security review remain separate.

### M6. Qualify a release · W02

Verify a reproducible clean setup, restart and recovery, supported versions and rollback. Review all critical gates against current evidence and document limitations. Compare performance only on matched workloads after functional acceptance.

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
| D03 | Windows startup (deferred) | manual/companion/always-ready, correct logon registration and uninstall, restart policy verified |
| D04 | Windows application identity | Both executables display the M icon, accurate filenames, distinct descriptions and application versions. Tray status colors still reflect the live state. |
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

Record outcomes using the [testing guide](../TESTING.md). Separate functional correctness from efficiency. P01 is a hard routing gate. For O02 diagnose deviations from the transition target using the actual trace before changing policy. Mock evidence cannot replace required live tests. Release requires critical gates to pass or explicit, recorded waivers.

## Questions that affect delivery

- **M1 and M3** — Which backend versions and operations can be supported safely? What can establish quiescence, exclusive use and identity after restart? Does a bounded drain help without relaxing the gate? Which thread, sampler and reasoning settings have observable effects?
- **M2** — [Version 1 decisions](m2-contract.md) cover configuration, framing, negotiation, timeouts, endpoints and manual upgrades. Revisit compatibility before supporting other plugin kinds.
- **M4** — Which OpenCode configuration is active? How are skills installed and full child contracts delivered? Locate any additional Track B work before duplicating it. Preserve existing route IDs unless a migration is explicitly approved.
- **M5** — Determine which desktop or daemon lifecycle operations have adequate ownership evidence. Validate the Windows UI event loop and packaging approach before selecting dependencies.

## Comparative evaluation (Track B)

Matched starting repo, task, acceptance tests, role reasoning and budgets, retry limits, permissions. Compare Developer64K, Architect512K, multi-profile, same-profile multi-agent, cloud GPT/Codex only if authorized. Track first-pass/final correctness, regressions, code quality/architecture, scope violations, total wall time including tools/switches, requests/tokens, human interventions. Report mismatched settings; do not assume superiority. New model onboarding: benchmark quality/context/hardware, verify template/tool/stream/reasoning, create preset and change role mapping, test lifecycle and real tools/orchestration. No new backend implementation required. Existing long-context TTFT data may estimate reconstruction, not proven checkpoint restoration; no full synthetic benchmark rerun by default.
