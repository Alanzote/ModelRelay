# Run and stop the Windows CLI

## Use a prepared package with T3 Code

For this workstation, open PowerShell at the ModelRelay repository root. The staged package lives under `local\operator`. It is private to this machine and excluded from Git.

1. Start the LM Studio server on loopback port 1234. Keep other clients idle. Confirm all previous work has finished and the server is empty. If a previous session left a known idle test model, unload it in LM Studio after confirming it is safe. Stop the old Node proxy if you still have it running on port 1236.
2. Run the two commands below. The first checks the local package and port offline. The second shows the live session details. Review them and type `START` to consent. Wait for `qualification http://127.0.0.1:1236` and leave this terminal open.

```powershell
.\local\operator\modelrelay.exe doctor
.\local\operator\modelrelay.exe start
```

3. In your existing T3 Code project, create a fresh conversation with the OpenCode provider and choose `modelrelay/qwen-developer`. Try “Read the README and summarize how to run the tests. Do not edit files or execute commands.” The first request loads the model. To exercise a profile change, finish that turn and choose `modelrelay/qwen-architect` in another conversation. The existing provider targets `http://127.0.0.1:1236/v1`. Selecting a route chooses a profile. It does not install role skills or configure delegation.
4. Finish the turn and press **Ctrl+C** in the first terminal. Alternatively, run these commands in a second PowerShell at the same repository root.

```powershell
.\local\operator\modelrelay.exe status
.\local\operator\modelrelay.exe stop
```

Allow up to ten seconds to drain. LM Studio stays running and retains the last resident. The live session allows up to 32 admissions over 30 minutes. One agent turn can make several requests. Only use this unauthenticated loopback listener on a trusted machine. The idle check is experimental and unloading by identifier can race other clients. Keep the server exclusive to this session.

### If startup fails

- **Port busy** — run `status` from the same executable. Stop your previous relay if appropriate. If another program owns the port, close it through its own controls.
- **Missing or changed files** — use the prepared executable. A bare Cargo build has no reviewed preset. Do not regenerate hashes to bypass a mismatch.
- **Occupied or uncertain backend** — confirm the server is running, check activity and resolve prior operations independently. Preserve the run history. Never assume that a client disconnect stopped inference.
- **Interrupted run** — check `status` first. Each run under `runs/` keeps a journal. A failed read-only startup check records a separate receipt so you can correct the problem and try again. A missing or mismatched receipt blocks startup. Only after independently resolving outstanding work and confirming the relay has exited, archive the affected run directory intact outside `runs/`. Keep all evidence.

### Package layout for maintainers

Use a trusted, writable directory with a standalone release executable. Beside it, place `live/relay.json`, one `live/plugins/<name>/plugin.json` and the corresponding executable. Preserve the reviewed backend executable SHA-256 in the configuration. In `live/pins.json`, set `relay_sha256` and `manifest_sha256` to the independently reviewed lowercase SHA-256 values for the two JSON inputs. Use only these reviewed inputs from a previous run. Never copy runtime history. These local pins detect drift and depend on a trusted package directory. Protect the directory as you would any executable.

## Build for offline development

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
