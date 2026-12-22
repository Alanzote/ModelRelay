# Bounded R02 live evidence

**PARTIAL, not R02 PASS.** On 2026-12-10, the user-approved Rust executor completed both sequential load/inspect/unload cycles against the existing loopback LM Studio service. Both complete requested native load maps matched exactly, including the explicit eight-thread field. Independent official SDK observation of each same live instance remains **NOT RUN**. No inference was performed.

## Directly measured

Repository baseline was `fed40cd`; source and lockfile were unchanged. The existing reviewed manifest remained valid, so its UUID, expiry and fixed operation scope were preserved. A trusted operator consent assertion was recorded only under ignored `local/`, following the user's approval. Exclusive use remains the user's isolated-window assumption, not a technical lease.

A single bounded official SDK `listLoaded()` read observed **zero residents** at `2026-12-10T17:05:16.525Z` (107 ms). After the launcher failure described below, one further bounded read observed **zero residents** at `17:06:02.531Z` (88 ms). These reads used quiet logging, explicit fresh guest credentials and the fixed loopback endpoint; they made no lifecycle calls. The executor independently required empty residency before each load.

The actual executor ran from `2026-12-10T17:06:32.9827071Z` to `17:07:32.8042828Z`; measured process duration was **59,812 ms**, with native exit code **0**. Its safe summary reported `PARTIAL`, two completed profiles, SDK parity `NOT RUN` and backend left running.

| Ordered cycle | Context requested | Exact native load fields | Base prediction fields captured | Processing snapshot before unload | Final residency |
| --- | ---: | ---: | ---: | --- | --- |
| Architect | 524288 | 40/40 | 9 | idle, queued 0 | empty |
| Developer | 65536 | 40/40 | 9 | idle, queued 0 | empty |

The journal contains 12 ordered records: approved start; load intent, unverified success, verified full config, unload intent and verified empty for each role; completed result. Two temporary run-created instances were loaded and unloaded. Each load reached clean channel close, exact sole-resident identity/config verification and base prediction capture. Unload followed idle/zero observation, immediate identity/config reinspection and the executor's subsecond freshness check. Both unload acknowledgments were followed by empty-residency verification. At the final observation no run-created resident remained and no cleanup was needed. The external backend stayed running.

These are **two R02 qualification loads**, not R03 startup loads, profile-transition or same-profile-reload metrics. Per-load/unload durations were **not measured**: the current journal has no event timestamps. The overall process duration cannot establish individual lifecycle timings.

## Versions and provenance

Installed LM Studio executable metadata was rechecked: ProductVersion `0.4.29.0`, FileVersion `0.4.29+2`; engine version was not queried. Installed official SDK package version was `2.1.0`. Rust and Cargo were `1.95.0`; Node was `v26.13.0` for the read-only SDK probes and offline source checks. No Node lifecycle bridge was used.

| Artifact | Rechecked SHA-256 |
| --- | --- |
| Installed SDK `dist/index.mjs` | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Architect reference load JSON | `9f71a9a133f9d84bd9586beb39427d5e0057f94f3bb5642976b36d80de949345` |
| Developer reference load JSON | `30374e0aed351172fd7cc5735167e29e8e2a3feed55044b8e7d498831529d322` |
| Spike `Cargo.lock` | `c353605b8343338fd0eb0876525a6d6b5c4fb606eaaddd8bd887eb212980cd1d` |
| Executor source `src/r02_executor.rs` | `708ca016063002c7061618162f44ba61780a9d328b350be8c6010e04442bb8e5` |
| Built `r02-executor.exe` | `f3bba87070e58748c8f4109df2daf43a9655c95f0222c1f0a3db51ddda586dc7` |

Installed SDK declaration and reference/profile/golden provenance checks passed offline. The exact reviewed source was rebuilt offline/locked successfully before the actual executor invocation. No dependencies were installed or changed.

## Invocation discrepancy and commands

The first `cargo run` shell invocation failed in Windows PowerShell with shell exit **1**: `$ErrorActionPreference='Stop'` treated Cargo's routine `Finished dev profile ...` stderr as a `NativeCommandError`. No run directory or journal existed afterward; source creates and syncs the journal before any connection, so this launch failure did not enter backend execution. No Cargo/executor process remained. The second bounded read confirmed empty residency. The architect reviewed that structural evidence and authorized correcting the launcher only. There was **one actual executor run**, no lifecycle retry or protocol/source adaptation.

Sanitized commands used for offline checks/build and actual execution:

```text
node spikes/lmstudio-readonly/tools/test-r02-declarations.mjs <installed-sdk-dist/index.mjs>
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <installed-sdk-dist/index.mjs>
cargo build --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r02-executor
local/protocol-spike/target/debug/r02-executor.exe execute local/r02-manifest.json local/r02-operator-consent.json <local-operator-assertion-token>
```

The executable was launched with `System.Diagnostics.ProcessStartInfo`, explicit working directory, no shell/window and redirected stdout/stderr; its exit code was captured directly. The token was neither printed nor committed. Raw manifest/config/identity journal records, consent, probe counts, execution timestamps and output remain ignored under `local/`. The journal location is `local/r02-executor/<approved-run-UUID>/journal.jsonl`. Saved records cannot authorize later unloading.

## Limits and work not run

The accepted identifier-only unload TOCTOU remains: idle/config snapshots and the freshness check do not provide atomic quiescence, a backend generation or exclusive authority. This experiment used the operator isolated-window assumption. Native field equality proves round-trip configuration representation, not that the engine honored eight threads or other hardware settings. The nine prediction fields were captured, not exercised.

Independent same-instance SDK parity, effective hardware behavior, inference/SSE/tool preservation, R03, cancellation, reconnect/recovery, service management, application integration and production readiness are **NOT RUN**. No services were started/stopped; no application configuration, model downloads or unrelated project edits occurred. No prompts, responses, tool arguments or credentials were logged. This report introduces no production claim.
