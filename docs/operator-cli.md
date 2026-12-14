# Run and stop the Windows CLI

Open PowerShell at the repository root. Build the CLI and the disposable backend from the approved Cargo cache.

```powershell
cargo build --locked --offline
cargo build --locked --offline --manifest-path fixtures/mock-backend/Cargo.toml --target-dir local/mock-build
$relay = (Resolve-Path .\target\debug\modelrelay.exe).Path
& $relay --help
& $relay help start
```

## Try a simulation

This example creates a fresh directory and pins the synthetic plugin built above. It does not contact LM Studio. Use a trusted local directory and review any replacement plugin before granting execution.

```powershell
$root = "local/demo-$([guid]::NewGuid())"
$dir = "$root/plugins/fixture"
New-Item -ItemType Directory -Path $dir -ErrorAction Stop | Out-Null
Copy-Item fixtures/mock-backend/plugin.json $dir
Copy-Item local/mock-build/debug/mock-backend.exe $dir
$hash = (Get-FileHash "$dir/mock-backend.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
$example = Get-Content fixtures/mock-backend/relay.example.json -Raw
$example.Replace('REPLACE_WITH_REVIEWED_SHA256', $hash) |
    Set-Content "$root/relay.json" -Encoding ascii
& $relay start $root
```

Leave this terminal open. The first URL is the proxy listener for this simulation. The backend uses a separate address in `relay.json`. To select a listener port, use `& $relay start $root --port 8080` instead of the last line. An occupied port is a startup error. Never stop an unknown process to free a port.

## Inspect and stop

Open a second PowerShell terminal in the same repository. Use the same executable for control.

```powershell
$relay = (Resolve-Path .\target\debug\modelrelay.exe).Path
& $relay status
& $relay help stop
```

Check the mode, listener and run identifier. The last verified profile is historical. A queue of zero does not prove that an external model engine is idle.

To stop the foreground proxy from its own terminal, press **Ctrl+C**. From the second terminal, target the run shown by status.

```powershell
& $relay stop --run RUN_ID
```

Replace `RUN_ID` with the exact identifier. A process ID or port can be reused. Do not substitute either one. If exactly one instance is running, `& $relay stop` also works. If several are running, inspect an individual run with `& $relay status --run RUN_ID`. Use `--json` on status for scripts.

`status --json` prints one object for a single run and an array for several. Use `status --run RUN_ID --json` for a single object with `run_id`, `pid`, `mode`, `listener`, `backend`, `last_verified_profile`, `active`, `queued`, `blocked` and `draining`. No matching run returns a nonzero exit code.

The server closes admission, rejects queued work and gives the active response up to ten seconds to finish. A timed-out drain returns an error. The stop command checks that the targeted process exited successfully. A successful stop does not certify external backend idleness. A stale ID, another Windows user or another executable path cannot select the original process.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No running instance | Check the original terminal. A server that already exited has no control pipe. |
| Multiple candidates | Use the run ID from the startup hint. Verify the listener and mode with `status --run RUN_ID`. |
| Unverified or disconnected | Use the same executable path and Windows account that started the server. A copied binary is a separate controller. |
| Blocked after restart | Keep the directory and history intact. Inspect the previous operation before considering recovery. |
| Port in use | Choose a different simulation port or omit `--port` for automatic selection. |

## Live qualification

The [supervised qualification procedure](m3-supervised-qualification.md) still requires a reviewed configuration, explicit operator acknowledgements and a bounded window. Use `modelrelay help qualify` to inspect its syntax. The [M4 launcher](../tools/m4_window.py) can forward a second, public loopback port to the qualification listener. Its ready record identifies both ports. The backend endpoint is a third address.

The updated launcher requires a CLI that emits the run ID at startup. Use the executable path in the reviewed plan. Match the status listener to `upstream_port` and the PID to `pid` in the launcher's ready record. Pass its `run_id` to `stop --run`. The launcher releases its public `port` after the child exits. The separate stop file and absolute expiry remain hard limits that can interrupt a stream. Leave enough time to drain before expiry.

Stopping a proxy does not unload a model or stop external LM Studio. A blocked or interrupted operation needs independent resolution. Preserve the journal and do not replay a request or start a fresh window to clear an uncertain operation.

## Live streaming shutdown

On 2026-12-14 the operator authorized one live test on Windows at revision `a1b5fbe`. The release build and qualification plugin ran from a fresh directory with a two-admission limit, a 360-second deadline and OS-assigned loopback ports. The plan digest was `521003374bfe6b6501af940ebb54bbf69e8cfdeb31f364ac26f5d1c1ca2ab093`. The restarted LM Studio process reported empty residency twice before launch.

| Check | Direct observation |
| --- | --- |
| Startup | The targeted status matched the launcher PID and upstream listener. No requests were active or queued. |
| First admission | The Developer profile loaded once. The JSON response passed the arithmetic check. Unqualified status discovered the same run. |
| Second admission | The client received an SSE event before a separate CLI process issued a targeted stop. Status changed from serving to draining with one active request and zero queued. |
| Stream completion | The client received 160 JSON events, a terminal finish reason and the final `[DONE]` marker. Both serving intervals ended resident in the journal. |
| Shutdown | The stop check completed in 2.5 seconds. The stop command and launcher both exited zero. Both listeners disappeared. Repeating the stop returned exit code 1. |
| External backend | The original LM Studio PID and start time remained unchanged. No unload was recorded. Two read-only observations found the same Developer instance idle with zero queued and all 49 configuration fields matching. The saved settings hash was unchanged. |

This run measured graceful completion of an active stream. It did not establish engine cancellation, atomic exclusion of other clients or the correctness of the streamed text. Ctrl+C and drain timeout were exercised only with isolated fixtures.
