# Bounded R02 official SDK live evidence

**R02 lifecycle/config parity PASS under operator assumptions.** On 2026-12-10, one approved v2 executor attempt completed Architect then Developer load/inspect/official-SDK-observe/unload cycles against the existing loopback backend. No inference was performed.

## Directly measured

The run used committed baseline `1870d0d`, following the reviewed Windows entropy correction described below. Source and installed bytes were rechecked; an offline locked executable build succeeded. The previous v2 manifest was expired, so a fresh UUID and 1800-second expiry were generated with the same model, profiles, operations, limits, script and installed-code hashes. A separate local trusted operator consent assertion bound that complete manifest after the corrected preflight established empty residency. No token or raw model identity is included here.

The corrected bounded official SDK list-only preflight completed successfully at `2026-12-10T20:01:14.810Z` with **zero residents**; process duration was 156 ms. The executor independently required empty residency before both loads.

The sole actual executor process ran from `2026-12-10T20:01:35.8060030Z` to `20:02:31.7476989Z`: **55,941 ms**, native exit **0**, empty stderr. Its safe summary reported two profiles completed, SDK parity PASS and backend left running.

| Ordered cycle | Requested context | Rust native load fields | SDK native load fields | Base prediction parity | Identity stability | Before unload | After unload |
| --- | ---: | ---: | ---: | --- | --- | --- | --- |
| Architect | 524288 | 40/40 exact | 40/40 exact | 9/9 exact | Same instance before/after | idle, queued 0 | verified empty |
| Developer | 65536 | 40/40 exact | 40/40 exact | 9/9 exact | Same instance before/after | idle, queued 0 | verified empty |

An independent offline parser inspected all 15 journal records and both separately saved SDK JSON outputs. It compared complete key/value maps against the manifest and Rust captures; checked type, model key, identifier, instance reference and local device across Rust verification, SDK before/after, parity record, unload intent, final empty verification and completed result; and confirmed both idle/queued-zero snapshots. Each cycle reached clean load close, full Rust config verification, SDK parity, post-SDK Rust stability checks, immediate unload reinspection and verified empty. The final record was completed. At the last observation no run-created resident remained; no cleanup was needed. The external backend stayed running.

These are two R02 qualification loads. Per-cycle and per-operation durations were **not measured**: journal entries do not have event timestamps. The overall process duration is not a load/unload timing claim.

## Versions and provenance

Installed Node was `v26.13.0`, SDK package `2.1.0`, Rust and Cargo `1.95.0`. A read-only listener inspection identified installed LM Studio ProductVersion `0.4.29.0`; engine version was not queried.

| Artifact | Rechecked SHA-256 |
| --- | --- |
| Node executable | `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5` |
| Installed SDK `dist/index.mjs` | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Architect reference | `9f71a9a133f9d84bd9586beb39427d5e0057f94f3bb5642976b36d80de949345` |
| Developer reference | `30374e0aed351172fd7cc5735167e29e8e2a3feed55044b8e7d498831529d322` |
| Spike `Cargo.lock` | `c353605b8343338fd0eb0876525a6d6b5c4fb606eaaddd8bd887eb212980cd1d` |
| `src/r02_executor.rs` | `24c2ea2b0ffeda6ebd310f4ad6969fb507dd31d86f15339fdba8a1c3621a5d9d` |
| Corrected `src/r02_observer.rs` | `ec9aab5e86d886aa40ab593bf485e730ac9ac77e42e3982d1439ff8c34bb2ac3` |
| Observer script | `10dab4ffbd83f67ce6ea720006d7e6ee2409923636cde685dc38dc886234559e` |
| Executed binary | `0af30b3dd0485cc5e0e6dec7c6b97dd63ebf07c7b79d632926d6495709174cd0` |

## Preflight discrepancy and correction

Before any consent or lifecycle execution, the first list-only preflight exited 1 in 149 ms with only a fixed redacted error, without producing residency evidence. A separately authorized diagnostic attempt also exited 1 in 173 ms. Its stage label was set before constructor argument evaluation: subsequent offline diagnosis established that fresh guest credential generation via Node `randomBytes(18)` failed **before the SDK constructor or any list/connect call**. Sanitized stack functions were `randomFillSync` and `randomBytes`; Node/OpenSSL reason was `entropy source strength too weak` under a completely cleared child environment.

Read-only diagnostics found the loopback listener and one bounded HTTP GET `/v1/models` returned 200, with payload suppressed. That HTTP result was not used to infer residency. Offline import plus disabled-connection SDK construction succeeded. Standalone no-SDK/no-network entropy probes failed under an empty environment and succeeded when only OS-reported `SystemRoot` was restored.

The parent reviewed, independently tested, committed and pushed correction `1870d0d` before live execution resumed. A shared Rust helper now clears the environment and, on Windows, restores only `SystemRoot` obtained from `GetWindowsDirectoryW`, after validating an absolute existing directory and canonicalizing it. No inherited credential variables, `NODE_OPTIONS` or other environment are passed. The Windows synthetic child fixture exercises real 18-byte cryptographic randomness and asserts that only `SystemRoot` exists in its environment. No weak/predictable credentials were substituted. Observer script/SDK hashes and fixed lifecycle semantics stayed unchanged.

After this change, fmt, offline locked clippy with `-D warnings`, and all **45 Rust tests** passed; parent independent reruns confirmed them. Existing profile/golden provenance, installed SDK declaration and R01 comparator checks also passed. No dependencies or lockfile changed. An incidental read-only `Get-Date -AsUTC` metadata command was unsupported by Windows PowerShell; UTC timestamps used `[DateTime]::UtcNow`. A first local diagnostic stack parser overescaped its newline/regex and was corrected offline. Neither issue caused lifecycle execution. There was **one actual executor attempt**, with no lifecycle retry, reconnect or cleanup replay.

## Commands and local evidence

Sanitized commands:

```text
cargo build --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r02-executor
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <installed-sdk-dist/index.mjs>
node spikes/lmstudio-readonly/tools/test-r02-declarations.mjs <installed-sdk-dist/index.mjs>
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
<absolute-node-exe> local/r02-sdk-diagnostic-list.mjs
local/protocol-spike/target/debug/r02-executor.exe plan <fresh UUID> <approved installed model> <fresh expiry> <absolute Node> <absolute SDK> <Node hash> <SDK hash>
local/protocol-spike/target/debug/r02-executor.exe execute local/r02-sdk-manifest.json local/r02-sdk-consent.json <local operator assertion token>
node local/r02-sdk-verify-journal.mjs
```

Direct executables used `System.Diagnostics.ProcessStartInfo` with repository working directory, no shell/window, redirected stdout/stderr and captured native exit codes. Corrected SDK probes used the same minimal OS-root environment allowance. Raw manifest, consent, SDK output, execution timestamps and journal remain ignored under `local/`. The exact run directory is retained in `local/r02-sdk-refresh.json` and `local/r02-sdk-independent-summary.json`; journal location is `local/r02-executor/<approved run UUID>/journal.jsonl`. Saved evidence never grants later unload authority.

## Limits and NOT RUN

Operator exclusive use remains an accepted assumption, not a native lease. The identifier-only unload TOCTOU remains despite idle/config checks and subsecond freshness; neither atomic quiescence nor backend generation was established. Full config equality proves observed representation, not that hardware settings were effective. SDK omission of resident engine metadata remains disclosed.

Effective hardware behavior, inference/SSE/tool preservation, cancellation, R03 startup/transition/reload metrics, recovery, service management, application integration and production qualification are **NOT RUN**. No model downloads, application configuration changes, dependency installation, service start/stop or unrelated-project edits occurred. No prompts, responses, tool arguments or credentials were logged.
