# M3 loopback simulation

The Windows CLI now runs a request-driven HTTP proxy against a separately compiled synthetic backend. No native model, saved setting, SDK or platform is involved. Use synthetic input only. Both listeners are local and unauthenticated.

## Run it

For a complete PowerShell example with a second-terminal shutdown, see the [operator CLI guide](operator-cli.md). The original `simulate` command is still supported.

From the repository root, run `./tools/test-offline.ps1`. This builds both executables from locked, cached dependencies and runs [the black-box suite](../tests/simulation.py). For an interactive check, run the [M2 example](m2-contract.md#try-it) with the freshly built fixture. Use the directory it creates as the argument to `./target/debug/modelrelay.exe simulate DIRECTORY`. The fixture must be able to bind the example backend port 12345. A conflict fails startup. The CLI prints a separate OS-assigned loopback URL.

- `GET /health` identifies simulation mode. `GET /v1/models` lists configured routes.
- `GET /status` and `GET /metrics` return the same process-local counters and blocked flag. The last loaded profile is historical. It does not assert present residency.
- `POST /v1/chat/completions` with `{"model":"fast","stream":true}` returns fixed synthetic SSE. Omitting stream returns a small JSON observation. The example has one route. The tests add a second profile and route.
- Stop this simulation with Ctrl+C. The fixture exits on pipe closure, but synthetic residency and [host history](m3-process-recovery.md) persist. Restarting with a resident or an unresolved operation leaves the proxy blocked. Use the M2 example to create a separate disposable directory for a new independent experiment. There is no native recovery or cleanup command.

## What the scheduler enforces

The pinned executable must negotiate the additional `simulation` capability over [version 1 IPC](m2-contract.md). After validation, `sim_listen` must bind the configured IPv4 loopback endpoint and report the same address. A fresh `snapshot` must report idle and a nonzero simulation epoch. Only empty history and an empty snapshot permit new work. The mock epoch has no meaning outside this fixture. Startup never loads a profile.

The [proxy](../src/proxy.rs) limits concurrent connections to 32, one request per HTTP/1 connection, 1 MiB per request body, five seconds for body collection and 60 seconds for the whole connection including queue time. Eight waiters may queue behind the active request. FIFO order begins at validated admission. Duplicate top-level fields, missing or unknown routes, invalid output limits and conflicting limit keys fail before selection. The host rewrites the model to the verified instance, limits output to the route cap and retains smaller limits. Other JSON values remain raw. Upstream headers are generated locally. Response status and body bytes pass through Hyper with hop-by-hop headers and cookies removed.

The [scheduler](../src/scheduler.rs) checks epoch, idle state and the complete last verified resident before reuse or switching. On a switch it sends one targeted `sim_unload`, verifies empty, sends one `sim_load` and verifies instance, profile, physical key, context and settings. An acknowledgement alone cannot increment a load counter. A single permit spans preparation, upstream exchange, downstream connection completion and a final same-resident idle check. Dropping a waiter removes it. Dropping an active lease without successful verification closes the gate. Waiting requests receive 503. There is no automatic retry or restart.

Counters classify verified loads by profile history. Reuse is separate. An attempt is counted immediately before sending upstream. Completed counts verified exchanges including HTTP error responses. Queue and preparation microseconds are cumulative for selected work and completed preparation calls respectively. Response time includes final verification. A blocked waiter and a disconnected waiter have separate counters. No request bodies, responses, credentials or tool arguments are logged.

## Offline evidence and limits

The independent Python client starts the actual CLI, computes the pin, uses temporary directories and ephemeral ports, and compares responses and metrics against the child method trace. The mock refuses a model identifier that differs from its resident.

| Check | Observed in simulation |
| --- | --- |
| Dynamic selection | One warm-up request establishes the large profile. With that verified baseline, large → compact → compact → large produced two unload/load pairs, two reuses and zero reloads. Both profiles reference the same model. |
| FIFO and cancellation | A paused SSE exchange held the gate while three callers queued. One disconnected without backend work. The others completed in order. A ninth waiter received 429. An active disconnect blocked all eight queued callers. |
| Transport | The fixed SSE sequence preserved reasoning, tool ID, usage, finish and DONE bytes. A slow reader received a matching digest over more than 8 MiB. Nonstream results, caller caps, extra fields, tool presence and HTTP 429 bytes were checked. |
| Uncertainty | A busy, foreign, unknown, drifted or changed-epoch snapshot prevented eviction. Failed or lost load/unload replies, retained residency, incorrect effective context, HTTP truncation and drift at final verification all blocked continuation. An occupied backend port prevented startup. |

The mock has one persistent synthetic resident, an exclusive listener and deterministic completion semantics. Its generation check, instance IDs and idle reports cannot establish native ownership or correlate an LM Studio prediction with downstream completion. No automatic reconnect, native process lock, production authentication or real sampler verification is claimed. Before native switching, prove safe ownership, exact effective configuration, completion and restart reconciliation or retain the block. P07 requires its own explicit approval and restoration plan.
