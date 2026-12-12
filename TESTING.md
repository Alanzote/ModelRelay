# Testing ModelRelay

Start with [current status](STATUS.md), [decisions](DECISIONS.md) and the
[roadmap acceptance matrix](docs/roadmap.md). The two Rust spikes have separate
manifests and lockfiles. Their offline tests use fixtures and local loopback
mocks. They need no running backend, models, credentials or application changes.

## Offline regression on Windows

Run the whole block from the repository root in PowerShell. Use an existing
Rust 2024-compatible toolchain with rustfmt, Clippy and the approved Cargo
cache. The Windows lifecycle suite runs a synthetic child fixture using the
installed `C:/Program Files/nodejs/node.exe`. It does not import the SDK.
If anything is missing, record the blocker and seek approval before
installing or fetching dependencies. Keep build output under ignored `local/`.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    function Invoke-RelayCargo([string[]] $Options) {
        & cargo @Options
        if ($LASTEXITCODE -ne 0) {
            throw "cargo $($Options -join ' ') exited with $LASTEXITCODE"
        }
    }

    foreach ($spike in 'lmstudio-readonly', 'http-transport') {
        $manifest = "spikes/$spike/Cargo.toml"
        Invoke-RelayCargo @('fmt', '--manifest-path', $manifest, '--', '--check')
        $common = @('--locked', '--offline', '--manifest-path', $manifest,
                    '--target-dir', "local/$spike/target")
        $modes = @('default')
        if ($spike -eq 'http-transport') { $modes += 'experimental-harness' }
        foreach ($mode in $modes) {
            $flags = $common
            if ($mode -ne 'default') { $flags += @('--features', $mode) }
            Invoke-RelayCargo (@('check') + $flags + '--all-targets')
            Invoke-RelayCargo (@('clippy') + $flags + @('--all-targets', '--', '-D', 'warnings'))
            Invoke-RelayCargo (@('test') + $flags)
        }
    }
}
```

The lifecycle spike enables the experimental transport dependency. Run both
transport modes directly to test the default surface and feature-specific code.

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

## Which tests to batch

| Window | Scope and boundary |
| --- | --- |
| Offline regression | Run the checks above together at implementation checkpoints. Add scheduler and process-fault suites as they become available. |
| Backend qualification | Group approved lifecycle and transport scenarios within one exact plan. Run the terminal disconnect last. |
| Recovery and settings | Plan disruptive restart or ownership tests separately. P07 needs explicit consent, a snapshot and verified restoration of saved settings. |
| Platform pilot | Use isolated registrations and an authorized disposable repository. Verify consent, backups and rollback before mutation. |
| Windows and release | Exercise owned startup, tray responsiveness, uninstall and clean setup with approved changes. Preserve external services and user data. |

## Controlled live qualification

**Consolidated live batch NOT RUN.** The v2 report has offline coverage.
Require review of the installed version change and explicit approval of the
complete fresh manifest with separate consent.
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
