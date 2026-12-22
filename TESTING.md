# Testing ModelRelay

## v3.2 offline hardening acceptance

Build the workspace offline (`cargo build --workspace --locked --offline`) and run `cargo fmt --check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and `cargo test --workspace --offline --locked`. Then run the independent black-box suites:

```powershell
python -B -m unittest discover -s tests -p "agent32.py" -v
python -B -m unittest discover -s tests -p "skills32.py" -v
```

`tests/agent32.py` builds the pre-change `v3.1` `modelrelay-agent` from `b5566b5` to verify snapshot backward compatibility, checks content-free structured CLI errors (including usage hints and archive-aware `reference` errors), read-only `plan --validate` and 0-arg `status`, `undeclared_ignored_dirs` warnings, concrete batch IDs in `inline_brief` and `verified` action hints, `v3.2` Developer skill auto-pinning, fail-closed `--permit-file` safety and auto-deletion on `settle`, closed-batch `summary()` (`activeAssignments: []`, `current: null`), fail-closed `accept-settled` gates (including drift refusal), and `short_residency_switches` telemetry on the simulation listener. `tests/skills32.py` verifies `tools/render_roles_v3_2.py`, manifest/output SHA-256 pins, AG role boundaries/workflows/recovery-path clauses across all three roles, `--v3-2` upgrade from `v3.1`, downgrade refusal, and exact rollback. Keep `operator_cli` inside `tests/isolated_controls.py` when a production operator is active, and run job-free desktop suites (`operator_deadlines`, `concurrency31`, `live_cli`, `desktop_windows`, `tray_windows`) only from an interactive desktop session with no live tray conflict.

## Developer parallel benchmark

Run `python -B tests/parallel_compare_offline.py`, `python -B tests/prefill_offline.py` and `python -B tests/chat_compare_offline.py`. Preview with `python -B tools/parallel_compare.py`. Reserve an approved exclusive GPU window for [live runs](docs/parallel-comparison.md).

## Local diagnostics

Build the workspace and offline mock and native-live fixtures as in `tools/test-offline.ps1`. Run `cargo test --workspace --locked --offline` and `python -B tests/diagnostics.py`. The black-box cases use disposable local data paths and explicitly targeted simulation and synthetic qualification runs. They cover Off, Standard, a storage fault, export, slot rotation, shutdown, lifecycle classification and opaque tool and reasoning bytes. The Rust tests use injected mock sensors, a disconnected or saturated writer queue and synthetic usage fields. Do not run Detailed on a real machine as part of offline validation. Use `tests/isolated_controls.py` from a desktop terminal for the control namespace and launcher checks when a live relay exists.

The [Alpha comparison report](docs/alpha-comparison.md) documents the disposable fixture builders, matched standalone runs, native Coordinator trials and SDK versus relay probes. These are opt-in live tests. Use a fresh exclusive window, pinned local dependencies, isolated projects and an owned Developer resident. Never interleave SDK inference with relay clients. Do not use the direct HTTP abort harness as a cleanup-safe test.

For [Alpha](docs/agent-alpha.md) build the workspace with `cargo build --workspace --locked --offline`. Run `python -B tests/agent3.py` and `python -B tests/skills3.py` alongside the existing installer and both verifier suites. The new tests are included in the offline runner. Use `cargo test --workspace --locked --offline` and workspace-wide Clippy to include integration binaries. The opt-in isolated `tests/opencode_roles.py` now exercises Alpha installation and actual skill delivery with synthetic responses. Use the separate desktop launcher and `tests/isolated_controls.py` for operator checks when a live control namespace exists.

The [v3 Alpha qualification sequence](docs/v3-alpha.md#implementation-and-acceptance-order) defines future offline regressions, matched disposable trials and a separate cancellation experiment. Planning approval does not authorize disruptive live runs.

Start with [current status](STATUS.md), [decisions](DECISIONS.md) and the
[roadmap acceptance matrix](docs/roadmap.md). The two Rust spikes have separate
manifests and lockfiles. Their offline tests use fixtures and local loopback
mocks. They need no running backend, models, credentials or application changes.

## Offline regression on Windows

From the repository root run the [offline entry point](tools/test-offline.ps1)
with Rust 2024, rustfmt, Clippy, the Windows SDK resource compiler, Python 3.9+ and the approved Cargo cache. No dependency
fetch is permitted. The root workspace uses Windows CNG for SHA-256.

```powershell
./tools/test-offline.ps1
```

Check for an existing operator from another executable path before running the operator and synthetic live CLI suites. They use untargeted status discovery and can fail closed with Unverified, leaving disposable servers behind. Use an isolated Windows environment for those suites when an installed operator is active. Keep the live operator running. See the [v2.5 validation caveat](STATUS.md#current-goal).

The [Windows resource check](tests/windows_resources.ps1) reads both binaries without starting them. It checks string and numeric versions, filenames, product and descriptions, nine source frames and matching shell icons at all nine sizes. It also extracts five notification icons from the CLI at seven sizes from 16 to 64 pixels. Each set must retain the two-tone M and transparent corners, have five distinct images and match the application artwork when running idle. For an offline release build, run `./tests/windows_resources.ps1 -Directory target/release` and record both SHA-256 values. Review small and large icons on artwork changes. Regenerate the ICO files with `python -B tools/render_windows_icon.py`. Regular builds use the checked-in [artwork](resources/windows).

This checks formatting, all targets, Clippy with warnings denied and tests
for the host and independent fixture. [Acceptance tests](tests/acceptance.rs)
compile the fixture using its own locked offline build. They create isolated
directories under ignored `local/` and verify method traces across restarts.
The product uses ignored `target/`. See [the example](docs/m2-contract.md)
for a manual CLI check. The [simulation suite](tests/simulation.py) then runs
the actual CLI and mock executable on temporary loopback ports, compares
method traces and metrics, and checks the [M3 fault cases](docs/m3-simulation.md).
Its [process interruption cases](docs/m3-process-recovery.md) terminate only
test-owned CLI processes or trigger exits inside the synthetic child. They
reuse the temporary directory across restarts to check both persisted files.

The same entry point builds the [native plugin](plugins/lmstudio-backend/Cargo.toml)
separately into `local/lmstudio-plugin`. The [inspection tests](tests/native_inspection.py)
start their own temporary WebSocket peer and run the real CLI against it. They
use committed fixtures and synthetic prediction values. No running LM Studio
instance or SDK is needed. See the [evidence and limits](docs/m3-native-inspection.md).

The plugin's Rust test binary also runs [lifecycle acceptance](plugins/lmstudio-backend/src/native/lifecycle/acceptance.rs)
against an isolated WebSocket listener. The controller and peer compile in Rust tests and a separate
qualification example. Temporary journals stay under ignored `local/`. The normal binary
is checked separately for rejection of mutation methods. See the
[fault cases and recovery limits](docs/m3-native-lifecycle.md).

The entry point also builds the `native-fixture` Cargo example and runs
[the integrated routing tests](tests/native_routing.py). The actual CLI starts
the pinned fixture in a fresh directory. Its HTTP and WebSocket endpoints
share a synthetic resident. The normal plugin never receives a mutation.
See [the integrated evidence](docs/m3-integrated-routing.md).

Use `./tools/test-offline.ps1 -IncludeSpikes` for the complete Rust regression,
including both transport modes and the lifecycle suite. The latter requires
the existing `C:/Program Files/nodejs/node.exe` for a synthetic child.
It does not import the SDK. The separate optional checks below are unchanged.

| Suite | What to inspect |
| --- | --- |
| [Protocol](spikes/lmstudio-readonly/tests/protocol.rs) and [offline lifecycle](spikes/lmstudio-readonly/tests/offline_lifecycle.rs) | Authentication, correlation, exact SDK fixtures, ownership, idle proof and unload acknowledgement |
| [Qualification mocks](spikes/lmstudio-readonly/src/qualification_batch.rs) | `actual_native_http_full_batch_and_terminal_no_cleanup` exercises mock native and HTTP services with simulated SDK observations |
| [Network](spikes/http-transport/tests/network.rs) and [session](spikes/http-transport/src/session_tests.rs) | HTTP/SSE bytes, backpressure, disconnects and lease lifetime. Experimental cases include request budgets and listener continuity |

### Optional source-only Node checks

Use existing Node and the pinned local SDK source. Adjust the example path
for the installed copy. The comparator takes no argument. The other checks
read SDK files without importing the SDK or connecting to LM Studio.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $tools = 'spikes/lmstudio-readonly/tools'
    $sdk = '<prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs'
    node "$tools/test-compare-r01.mjs"
    if ($LASTEXITCODE -ne 0) { throw "Comparator exited with $LASTEXITCODE" }
    foreach ($scriptName in 'test-profile-provenance.mjs', 'test-r02-declarations.mjs') {
        node "$tools/$scriptName" $sdk
        if ($LASTEXITCODE -ne 0) { throw "$scriptName exited with $LASTEXITCODE" }
    }
}
```

### Independent M1 journal check

Use Python 3.9+ with the standard library only. The opt-in Rust test exports
fresh synthetic journals and summaries below ignored `local/`. No SDK import,
live target, receipt or model access is involved. The independent verifier
checks four outcomes, removes and duplicates every record in turn and tests
contradictions. The benchmark is a [separate optional offline run](docs/m1-offline-overhead.md).

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $name = 'm1-check-' + [guid]::NewGuid().ToString('N')
    $prior = $env:MODELRELAY_MOCK_BATCH_DIR
    try {
        $env:MODELRELAY_MOCK_BATCH_DIR = $name
        cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/lmstudio-readonly/target --lib qualification_batch::tests::export_mock_journals -- --exact
        if ($LASTEXITCODE -ne 0) { throw 'Mock export failed' }
    } finally {
        $env:MODELRELAY_MOCK_BATCH_DIR = $prior
    }
    python -B spikes/lmstudio-readonly/tools/test_verify_batch.py "local/$name"
    if ($LASTEXITCODE -ne 0) { throw 'Independent journal verification failed' }
}
```

## Acceptance and fault injection

Keep independent acceptance tests, fixtures and thresholds under independent
review. Developer must preserve them and report discrepancies. Exercise faults
with mocks first. The following expectations include future roadmap gates.

| Fault or boundary | Required observation |
| --- | --- |
| Malformed frames, wrong correlation, incompatible plugin, timeout or crash | Reject or block, reinspect before further work, never replay ambiguous operations |
| Occupied port, unknown or extra resident, stale identity, backend restart, profile drift | Stop before unsafe mutation, preserve unrelated listeners and models |
| Load, inspect or unload failure, missing close or acknowledgement | Record intent separately from confirmed outcome, require verified residency before progression |
| Slow reader, fragmented SSE, upstream error or truncation | Preserve status and raw entity bytes including reasoning and tool IDs, bound buffering, block on uncertain completion |
| Queued cancellation or active disconnect | Queued cancellation causes no load or inference. Hold the active gate through verified quiescence or stay blocked |
| Integration drift, interrupted update or external service exit path | Detect conflicts, preserve user changes, verify rollback and leave external services running |

For each gate record revision, exact versions, setup and initial state,
commands with secrets removed, timestamps, expected and observed outcomes,
final state and evidence location. Distinguish direct measurement, user reports,
proposals and NOT RUN. Record PASS or FAIL per exercised criterion and retain
PARTIAL, BLOCKED or NOT_EXERCISED where applicable. Identify skipped phases.

Report functional correctness separately from efficiency. Reconcile actual
upstream attempts, queue and active counts, timings, startup loads, profile
transitions and same-profile reloads against events. Keep diagnostics to counts,
IDs and safe predicates. Exclude prompts, response content, tool arguments,
credentials and consent tokens. Keep local journals and review artifacts private.

## Operator disconnects

Run `python -B tests/isolated_controls.py` and `python -B tests/operator_deadlines.py` from an independent desktop terminal with the offline fixtures available. The disposable builds include the verifier workspace member. The synthetic operator suite covers disconnect during preparation, before headers, during an incomplete SSE fragment and after meaningful progress. Check FIFO exclusion, canceled waiters, dispatch counts, terminal evidence, backend queue rejection, redacted lifecycle events and successful cleanup after settlement. Run `tests/supervised.py` and `tests/simulation.py` separately for the existing stricter disconnect contracts.

## Windows job lifetime

Run `python -B tests/isolated_controls.py --lifetime` from a normal x64 Windows desktop terminal with the installed tray closed. The synthetic test briefly registers a tray icon. It checks refusal in a restrictive job before backend contact. In a second job with breakaway allowed, it verifies both process handles are outside all jobs, closes the only job handle, confirms the helper exits and checks the same tray window and authenticated operator run still respond. The existing isolated operator, CLI and desktop suites follow. A development host with restrictive nested jobs may prevent the positive launch tests. Run from a separate desktop terminal in that case. Do not relax the membership checks.

## Windows operator controls

For an offline v2.5 migration check use `cargo build --locked --offline` and `python -B tests/skills_cli.py`. It renders all seven pinned releases and checks the three stable names, downstream hashes, role separation, v1, v2, v2.1, v2.2, v2.3 and v2.4 upgrades and one-step rollback. The v1 receipt and handoff tools remain historical and cannot establish v2.5 skill delivery. Use the [separate comparison plan](docs/project-skills.md#pending-live-comparison) for the approval-gated live trial.

Run `python -B tests/skills_cli.py -v` after building the debug CLI. The [installer suite](tests/skills_cli.py) uses isolated copies and synthetic project files. It covers preview, cancellation, scope, duplicate names, drift during consent, hard links, junctions, interrupted state, partial failure, simulated prior release upgrade and rollback. The [OpenCode role test](tests/opencode_roles.py) installs through the CLI, checks exact bytes, exercises both routes and all three role bodies through a private peer, and uninstalls. See the [manual trial](docs/project-skills.md) for the separate T3 workflow.

The operator suite checks Clap help for every public command, successful no-argument usage, version output, suggestions and usage exit codes. The supervised suite rejects missing acknowledgements, duplicate flags and out-of-range limits before any backend session or recovery journal is opened. Keep runtime failures distinct from syntax errors.

After building the CLI, simulation fixture and native-live example with the offline suite, run `python -B tests/operator_cli.py -v` for the [operator checks](tests/operator_cli.py). These use disposable directories and loopback peers. The Ctrl+C check creates its own hidden Windows console and verifies that it is private before sending the event. No installed backend, external proxy or model is needed.

Run `python -B tests/live_cli.py -v` for [direct startup acceptance](tests/live_cli.py). This copies the CLI into a disposable package beside a synthetic preset and uses the private supervised peer. Require prompt return with captured handles closed, a separate PID, private-console Ctrl+C monitor detachment, 35 admissions, a route switch and verified cleanup. Check cancelled consent, invalid inputs, occupied ports, unauthorized internal launches, lost replies, interrupted streams, and busy, changed or replaced residents. A failed stop must never report verified empty. The [legacy launcher tests](tests/m4_window.py) also reproduce a matching digest with a hard-linked executable and require actionable rejection before consumption.

## Supervised routing

The [independent acceptance suite](tests/supervised.py) builds a fresh configuration against an [owned single-port HTTP and WebSocket peer](tests/supervised_peer.py). The offline entry point builds the dedicated native-live example. No test selects an installed backend. Coverage includes refusal before contact, cross-directory collision, one-time admission, expiry, startup residency, ordered routing, stream fidelity, cancellation, mismatched maps, lost replies, invalid completion, redaction and a blocked gate.

With the same builds, run `python -B tests/cold_catalog.py` to check delayed indexing, deadline expiry, ambiguous or remote matches and exact 128K dual-slot profile admission. The delayed case requires one load for the first prediction and no load before it.

The [supervised runbook](docs/m3-supervised-qualification.md) covers separate live approval, limits and P07 restoration. Never substitute live endpoints into the offline entry point.

## Optional OpenCode compatibility

The offline regression runs [receipt rejection tests](tests/receipts.py) without a model. For a reviewed v1 bundle use the [receipt verifier](tools/verify_receipt.py) with a separately frozen expected record and one or more actual declarations.

```text
python -B tools/verify_receipt.py BUNDLE MANIFEST_SHA256 EXPECTED_JSON RECEIPT_JSON [RECEIPT_JSON ...]
```

Each record is a flat JSON object with exactly seven string fields. Use `contractVersion` equal to `v1`, `contractSha256` for the assigned rendered skill, `role` in title case, the full model `route`, and the frozen `batchId`, `taskId` and `attemptId`. IDs start with an ASCII letter or digit and contain at most 96 letters, digits, dots, underscores or hyphens. Supply the trusted manifest digest separately. A changed or conflicting receipt blocks verification. Equivalent repetitions count as duplicates. The verifier checks content only. Verify native identity, timing, full handoff and scope independently before accepting work. Never give a worker permission to edit expectations.

### M4 handoff and result checks

Run `python -B tests/receipts.py` for disposable positive and negative cases. For one completed assignment, [verify_handoff.py](tools/verify_handoff.py) also checks the receipt. Supply one UTF-8 JSON object on standard input, at most 2 MiB. Keep message text in memory, out of command arguments, logs and temporary files.

```text
python -B tools/verify_handoff.py BUNDLE MANIFEST_SHA256 EXPECTED_JSON RECEIPT_JSON
```

Before dispatch, assign a unique `clientRequestId` as `workerRef`, include it in the assignment and freeze the assignment's SHA-256 independently. Send the rendered role body without YAML front matter, trimmed at both ends, followed by two LF characters and the exact nonempty assignment. Normalize CRLF to LF before hashing the UTF-8 assignment alone. Preserve all other whitespace.

Supply exactly these five fields from independent sources. Reject missing, ambiguous or truncated records before constructing the input.

| Field | Source and required content |
| --- | --- |
| `delivered` | Complete initial child message from native activity, including the role body and assignment. |
| `assignmentSha256` | Lowercase hex digest frozen before dispatch. Never derive it from the delivered text. |
| `dispatch` | Trusted dispatch record with string fields `batchId`, `taskId`, `attemptId`, `route`, `workerRef` and `nativeId`. Use the native task ID returned for that request. |
| `completion` | Same fields from the corresponding native terminal event and dispatch mapping, plus `status` equal to `completed`. |
| `result` | Worker-reported batch, task, attempt, route and worker reference using the same keys, plus `status` equal to `succeeded`. Omit `nativeId`. Never repair a worker claim using trusted values. |

Only exit zero with `{"verified":true}` passes this comparison. The operator still verifies evidence provenance, receipt timing, actual permissions, terminal ordering, protected hashes and results. Run read-only first. This tool cannot authorize writes or authenticate a fabricated evidence set.

### OpenCode peer and live window

The [restricted-session check](docs/m4-restrictions.md) in `tests/opencode_compat.py` pairs a successful native read with a separate disposable deny policy. The peer deliberately requests the hidden read. Require a matching error event and absence of fixture content, even when the CLI exits successfully. Keep this test isolated from installed provider settings.

For a nested qualification, check both shutdown limits before launch. The earlier of absolute `expires_unix` and launch time plus `seconds` must cover the task deadline and a closing request with verification time. Include warm-up and dispatch preparation in the budget. Never extend a consumed plan.

Run `python -B tests/opencode_compat.py -v` from the Windows repository root after creating the ignored local directory through the offline regression. This separate [M4 check](docs/m4-opencode.md) requires the reviewed OpenCode 2.5.1 executable and Git. It creates disposable configuration and session directories. A synthetic loopback peer requests a native read and a native skill invocation in separate tests. Do not point the peer tests at real services. A changed binary requires review before changing the digest.

The offline entry point also checks the [role bundle](tests/role_contracts.py) without OpenCode. After the offline build, run `python -B tests/opencode_roles.py -v` for [complete skill delivery](docs/m4-role-delivery.md) through the Rust proxy. This second opt-in suite uses the same pinned OpenCode binary, temporary Git project and private configuration. It requires no running LM Studio or T3 service.

## Which tests to batch

The [M4 operator launcher](tools/m4_window.py) is a temporary raw TCP forwarder for the existing OpenCode endpoint. It requires a reviewed JSON file and its independent SHA-256 via `--plan` and `--sha256`. Stage standalone file copies, since Cargo may hard-link images. Only a numeric loopback port of 1236 or an OS-assigned test port of 0 is supported. The host must be isolated and other clients idle. The listener has no client authentication. No existing listener is displaced.

The launcher consumes the plan by appending `.consumed` to its filename before starting the qualification CLI. Adding `.stop` to the original filename signals shutdown. Stop only after checking idle proxy counters or a terminal block. Shutdown ends the owned CLI without unloading or stopping LM Studio. The [offline checks](tests/m4_window.py) use an isolated peer and port 0. Never point them at an installed service.

| Window | Scope and boundary |
| --- | --- |
| Offline regression | Run the checks above together at implementation checkpoints. Add scheduler and process-fault suites as they become available. |
| Backend qualification | Group approved lifecycle and transport scenarios within one exact plan. Run the terminal disconnect last. |
| Recovery and settings | Plan disruptive restart or ownership tests separately. P07 needs explicit consent, a snapshot and verified restoration of saved settings. |
| Platform pilot | Use isolated registrations and an authorized disposable repository. Verify consent, backups and rollback before mutation. |
| Windows and release | Exercise owned startup, tray responsiveness, uninstall and clean setup with approved changes. Preserve external services and user data. |

## Controlled live qualification

The [M3 single observation review](docs/m3-observation-plan.md) covers only the
regular read-only plugin. It has a separate, expiring local plan and requires
explicit single-use approval. It is outside the offline regression and does
not authorize any part of the M1 lifecycle batch.

**The [first v2 run](docs/m1-live-evidence.md) completed on 2026-12-12 and the [repeat with separate M3 inspection](docs/m3-resident-review.md#live-result) on 2026-12-13.**
Any new run needs a version review and explicit approval of a fresh manifest
with separate consent.
See the [bounded runbook](docs/consolidated-qualification-batch.md). Prior
experiments confer no authority for another run. Obtain separate approval for
disruptive tests or application changes. Preserve native platform approvals.

For the complete isolated, initially empty batch, reconcile three verified
loads, two confirmed unloads with empty checks, three SDK observations and
eight upstream attempts. The queued cancellation stays local. One startup,
two transitions and zero reloads are specific to this trace. Never infer these
counts from preparation or award efficiency on a partial run.

Final HTTP disconnect cannot prove native cancellation. A clean completion
race is NOT_EXERCISED. Do not stop the backend or unload the final model.
Report actual final observations or unknown when inspection fails.
Neither candidate idle nor a journal authorizes gate reset, retry or cleanup.
Recovery requires a fresh, separately authorized exact-instance decision.

**Proposed** — A future one-command runner should reproduce the offline checks,
report skipped prerequisites and keep live work outside the default path.

## v2.1 image input acceptance

Run `python -B tests/opencode_roles.py RoleDelivery.test_image_attachment_and_native_read` after the offline build. The pinned client sends a disposable PNG via attachment and native read through both routes. Check for exactly one matching image data URL at the private backend, absence on the initial tool request, and omission in text-only controls. The peer supplies canned responses, so this checks transport only.

## v2.1 request and session acceptance

Run `tools/test-offline.ps1` to rebuild the relay and synthetic peers and exercise the [request boundary](docs/request-size.md). The simulation sends fixed-length and chunked requests across the old and new limits, tests concurrent slow uploads, checks aggregate rejection counters and verifies recovery without backend work on rejected inputs.

With the pinned Windows OpenCode client already installed, run `python -B tests/opencode_roles.py -v` separately. It uses a private standalone home and synthetic backend. One session crosses 1 MiB, receives a synthetic high usage count and resumes after native compaction with a fixture summary. Escaped synthetic input tests the client-visible 413 diagnostic when no valid summary is available. No live backend is needed. Actual summary quality, T3 display and live agent behavior require separate trials.

## Windows tray acceptance

In an interactive Windows session with no other ModelRelay tray, obtain approval for visible menu and dialog tests. From the repository root run

```powershell
cargo build --locked --offline --manifest-path fixtures/mock-backend/Cargo.toml --target-dir local/mock-build
cargo build --locked --offline --manifest-path plugins/lmstudio-backend/Cargo.toml --target-dir local/lmstudio-plugin --example native-live
python -B tests/isolated_controls.py --tray
```

Omit `--tray` for the two CLI suites and desktop policy tests. The latter compile a disposable Rust loopback fixture and check delayed cold launch, reattachment, stop preservation, startup without stdin, offline doctor, pin drift and foreign listener refusal. The harness builds a temporary source copy with a unique control pipe prefix, keeping authentication checks intact. It uses a disposable operator, loopback peer and temporary presets. The interactive test drives native menus and dialogs by window handle, checks duplicate launch, simulated taskbar recreation, direct actions without routine dialogs, same-port restart, launcher reattachment, tray-only exit and drain during a held stream. Do not interact with the test windows. This does not restart Explorer or validate a live model.

The desktop suite also exercises a hidden native window and a pinned fixture probe. The clean path must send exactly one close after two empty lists. An attached session, a same-image replacement, existing or newly appearing residency, malformed probe output and an open TCP client must receive no close. A fixture that ignores close must survive with a single message and an exit-code-3 warning. The fixture uses its own exit marker for teardown.

For a separately authorized live run, verify attachment preserves the original process and listener, then begin with no desktop or backend listener. Confirm owned status, exercise one local model, drain and verify history, process exit and port release. Avoid using CLI probes that may start the backend after it has exited.

For background launch, the desktop fixture requires the exact service flag, checks the offline doctor preview, and verifies graceful shutdown. The negative cases reject malformed flag lists. For an approved Windows cold trial, check whether any top-level application window becomes visible during startup as well as after listener readiness. Verify process ownership and shutdown separately. A running backend process alone does not indicate an open GUI.

The controller fixture separately checks a disabled listener over two cycles, automatic restoration, changed status PID, omitted stop arguments and an external listener. The live server-only trial should distinguish a cold CLI launch from ModelRelay startup on a running runtime. Verify visible windows, listener identity, ownership status and port release separately.


For Skills v2.5 run `python -B tests/opencode_roles.py` against the isolated synthetic backend. The research case explicitly requests Architect, Coordinator, Architect and Architect on the Architect route. It checks the exact returned skill bodies, eight requests, one initial load, seven reuses and zero profile transitions. This exercises delivery and routing. A separately approved native T3 pilot must establish whether the model chooses the intended route, avoids recursion, follows receipt order and produces grounded findings without writes.

## Operator deadline acceptance

Build the private native example as above, then run `python -B tests/operator_deadlines.py -v`. This compiles a disposable copy with a unique control prefix and shortened timers. The test checks source defaults before scaling. It verifies independent FIFO and first-body timing, queue expiry without backend admission, continued use, preparation timeout, first-body and idle heartbeat rejection, and absolute expiry despite progress. It checks blocked reasons through metrics and CLI status, rejects further admission after an active timeout and checks for unexpected unloads. Rust tests check unscaled values and fragmented events.

A live v2.5 comparison requires separate approval and an idle, resolved backend. Verify one research assignment continues past READY, then verify a long calculation with native background completion produces no duplicate attempts. Compare settled attempts, queue duration and blocked reasons. Synthetic delivery alone cannot establish model compliance.

## v2.5 task limits

The installer tests check rendered instructions and release integrity. They cannot enforce task behavior. With separate approval use disposable tasks and the [bounded brief](docs/project-skills.md#bound-each-task). Reject missing or unlimited allowances even with zero retries. Exercise a stalled reread loop, a changed input justifying a targeted reread, expiry after a partial edit and a background completion after expiry. Require preserved edits, no duplicate dispatch, native settlement, explicit skipped checks and terse evidence. Confirm a retry cannot restart the clock. Compare elapsed time to first evidence, longest gap between concrete results, repeated reads and message counts across comparable settled tasks. Track actual inference requests separately only when independently measured.

## v2.6 offline acceptance

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --locked --offline --all-targets -- -D warnings`, `cargo build --workspace --locked --offline` and `cargo test --workspace --locked --offline`. Run `python -B tests/verifier26.py -v` and `python -B tests/skills_cli.py`. The former uses disposable Git roots and external records. Coverage includes a frozen ignored baseline, same-size edits with restored timestamps, additions, renames, deletions, create collisions, ordinary dirt and an opaque Windows junction. Its Windows discovery test also installs into a temporary PATH directory and verifies help, ownership conflicts, changed-file refusal and removal. The latter checks eight releases including consent, tamper rejection and exact restoration. Retain role_contracts.py, receipts.py and m4_window.py as historical checks.

With the isolated synthetic plugin example built as above, run `python -B tests/opencode_compat.py -v` and `python -B tests/opencode_roles.py -v`. These verify native permission denial and scripted skill delivery. See [separate approval gates](docs/v26.md#matched-pilot--not-run) for actual behavior and timing. Keep operator discovery tests isolated as described above.

## v2.7 timing and settlement

Run the v2.6 offline checks plus `python -B tests/verifier27.py -v`. Workspace Rust tests include deterministic expiry and late-wake boundaries. Check legacy compatibility, mixed schemas, changed assignment bytes, future clocks, premature staging or commit, serial dependency ordering and exact v2.6 rollback. The pilot is separate from offline acceptance.

Only with explicit live approval, an idle exclusive loopback operator on port 1236 and the pinned OpenCode build, run `cargo build --release --workspace --locked --offline`, then `python -B tests/timing_pilot.py`. Each standalone Developer trial uses a disposable Git repository, isolated OpenCode environment, a narrow skill and shell allowlist and a fixed arithmetic fixture. Productive runs require a correct file and result verification. Missing-input runs must fail without edits or repeated inspection. Check READY order, tool counts, clock queries, relay request and transition deltas, wall time and correctness. Settlement identifiers are fixture values. This does not test T3 delegation or imply general performance gains. Never compare a model-loading trial directly with warm trials.

## v3.1 offline acceptance

On a Windows desktop outside restrictive nested jobs, run the locked offline workspace build and the mock and native builds from the existing offline instructions, including both native examples. Then run these independent suites from the repository root.

```powershell
python -B tests/concurrency31.py
python -B tests/agent31.py
python -B tests/isolated_controls.py --tray
python -B tests/operator_deadlines.py
```

The stream suite builds disposable binaries with private control pipe names, including a scaled-deadline copy. All model traffic goes to owned synthetic peers. The assignment suite builds the original alpha6 snapshot writer from Git commit `a76e137` offline. Keep that commit available. Run the historical single-slot suites as specified in [the acceptance plan](docs/v31-concurrency.md). OpenCode compatibility and role delivery require the exact pinned executable. Never substitute the installed backend or a real project.

For disposable packaging, render `python -B tools/render_roles_v3_1.py PATH/skills-v3.1` alongside the test CLI. Select the package explicitly with `modelrelay skills plan --v3-1 PROJECT`. The suite checks consented alpha6 upgrade and exact rollback. Keep live upgrades between closed batches and subject to separate approval.
