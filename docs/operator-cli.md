# Run and stop the Windows CLI

## On-demand desktop startup

Choose **Start** in the tray or run `modelrelay start`. Start runs immediately without reading stdin. Use `modelrelay doctor` before starting to review the application, hashes, routes and shutdown policy offline. ModelRelay attaches to an existing verified listener or launches the desktop once and waits up to 20 seconds for its configured IPv4 loopback server. Enable the local server in LM Studio if it does not resume on launch. An ambiguous running app or unexpected listener blocks startup. Check the desktop and run `modelrelay doctor` before retrying. Opening the tray and running doctor do not start the application.

The optional `desktop` object in `live/pins.json` contains `image`, an absolute local Windows executable path, and `sha256`, its lowercase digest. Keep the existing relay and manifest pins. A desktop update needs a reviewed new digest. For background startup with the reviewed Windows LM Studio package, add `"launch_args": ["--run-as-service"]` inside `desktop`. Doctor lists the launch flags. Omitting the field preserves ordinary desktop startup. There is no Windows service registration or login task.

The installed LM Studio CLI uses this flag to start its desktop runtime in the background. ModelRelay starts the pinned executable directly so it retains the process handle for shutdown. LM Studio background processes and a notification icon can still appear. The service preset also handles an existing runtime with the listener turned off. It verifies the runtime identity before asking the pinned CLI to start the loopback server. A listener already running before Start stays open after Stop. A failed launch does not retry with a visible GUI. An already open session is left as it is.

### Background server control

The optional `desktop.close.service` policy uses the pinned inventory executable for status and listener control. The Windows LM Studio preset uses `daemon status --json` to identify the runtime and `server start --bind 127.0.0.1 --port 1234` to enable the listener when needed. Service mode never sends a window-close request. The background runtime can remain after the HTTP server stops. This is separate from the standalone llmster daemon.

The deployed policy enables `stop_args` with `["server", "stop"]`. Stop drains the relay, verifies model cleanup and checks the runtime identity, listener owner, active connections and two empty inventories before issuing one command. It verifies listener release afterward. A pre-existing listener stays open. Omitting `stop_args` keeps even a newly started listener open. The status field `desktop_close` indicates eligibility for managed shutdown, which applies only to the listener in this mode.

Keep clients idle throughout shutdown. The CLI stop command cannot target a PID. Another client can race the final checks. On a warning, inspect `lms server status` before retrying. If you want the GUI, open LM Studio separately.

### Graceful desktop shutdown

For desktop packages without a service policy, graceful shutdown works as follows. If LM Studio was already open, Stop preserves it. If ModelRelay launched it, Stop drains the relay and verifies model cleanup before checking the desktop. Restart follows the same shutdown policy. Quit tray only closes the monitor.

The optional `desktop.close` object in `live/pins.json` specifies `window_class`, `probe_image`, `probe_sha256` and `probe_args`. The reviewed Windows setup uses `Chrome_WidgetWin_1` and a pinned absolute path to `lms.exe` with arguments `["ps", "--json"]`. These are trusted executable inputs. Review the probe path and hash on updates. Packages without this object keep the desktop open.

The operator checks the original process and listener, client connections, two empty model lists and a unique matching window before sending one normal window close request. It never force-quits or repeats the request. Keep other clients idle until Stop finishes. These checks cannot lock out another client between the last observation and close, or detect unrelated unsaved work in the desktop. If shutdown is uncertain, check relay status and LM Studio before restarting. Exit code 3 means the relay stopped but desktop closure was skipped or could not be verified. The tray warns and cancels Restart. An inventory probe that times out may continue running.

## Windows tray

Windows builds with application resources show a white and cyan M on a blue tile in File Explorer. Both files use the same artwork. **Properties > Details** distinguishes the ModelRelay command-line interface from the ModelRelay tray launcher. Product and file versions follow the application package. Use `modelrelay skills status PROJECT` to check the separate skills release.

In the notification area the M stays white and cyan. The tile behind it changes with relay state. Hover over the icon for the exact status, or open **Details**.

| Tile | Relay status |
| --- | --- |
| Indigo and blue | Running with no active or queued requests |
| Cyan and blue | Busy with active or queued requests |
| Amber | Checking, starting, stopping, restarting or draining |
| Red | Blocked or unable to verify the operator |
| Slate gray | Stopped |

Use a configured portable package with matching `modelrelay.exe` and `modelrelay-tray.exe` in the same directory. Double-click the launcher or run `.\modelrelay.exe tray`. Look for **M** in the notification area, including hidden icons. Only one tray runs per Windows session. Opening it starts monitoring without loading a model.

- **Details** shows a snapshot from the verified operator, including its run ID, listener, backend, counts and last verified profile. Current residency is unknown. Status refreshes about every two seconds. **Refresh** requests an earlier check.
- **Start** begins immediately. Reserve exclusive use of an idle, empty backend first. The default port is 1236. Use `modelrelay tray --port 0` for a Windows-assigned port on a new start.
- **Stop** drains the selected run and checks ownership and idle state before unloading. An attached backend stays open. **Restart** stops first and starts on the same port only after shutdown succeeds. An error or warning interrupts the restart. Routine actions show progress through the icon. Choose Details for a snapshot.
- **Quit tray** removes the icon and leaves the operator running. Reopen the tray or use `modelrelay status` and `modelrelay stop` from the same package.

If status is unknown, run `modelrelay status` from the original executable. Multiple runs, simulations and unverifiable operators disable tray control. Resolve ambiguity before retrying. Use `modelrelay doctor` with the relay stopped to check the package and port.

## Find a command

Use [project skills](project-skills.md) to install or inspect the three roles with `modelrelay skills --help`. Skill management works with the relay stopped.

Run `modelrelay.exe` without arguments for the command list. Use `-h` for a summary, `--help` for full help and `-V` or `--version` for the package version. In PowerShell, prefix the executable with `.\` when running it from its own directory.

```powershell
.\modelrelay.exe --help
.\modelrelay.exe start --help
.\modelrelay.exe help stop
```

Clap checks the command and options before execution. A usage error returns exit code 2. A suggested correction never runs automatically. Plain `start` launches the background relay. Supplying a directory to `start` selects foreground simulation.

## Use a prepared package with T3 Code

From PowerShell, open the prepared package and start the background relay.

```powershell
cd <repo-root>\local\operator
.\modelrelay.exe start
```

For packages without a desktop pin, start the LM Studio server on loopback port 1234 first. Confirm it is empty, any previous requests have finished and other clients will stay idle. Port 1236 must be free. Run `modelrelay start` when ready. Wait for `operator http://127.0.0.1:1236` and the run ID. The command returns to PowerShell. Closing the terminal leaves the relay running.

Open an existing project in T3 Code and select OpenCode. Choose **ModelRelay Developer** (`modelrelay/developer`) or **ModelRelay Architect** (`modelrelay/architect`). Start a new conversation or reselect the model if a saved conversation refers to a retired route. If the old names remain visible, let any active turns finish and reopen T3 Code to refresh the provider. A project override may take precedence over the global configuration. The [provider fragment](../integrations/opencode/provider-fragment.json) keeps numeric limits separate from display names.

Try “Read the README and summarize how to run the tests. Do not edit files or execute commands.” Loading begins on demand. Wait for completion before switching profiles. Selecting a route does not install a role skill.

| Command in the package directory | Result |
| --- | --- |
| `.\modelrelay.exe doctor` | Check the package, history and port offline before starting. |
| `.\modelrelay.exe status` | Show a snapshot of the current run. |
| `.\modelrelay.exe watch` | Show status changes. **Ctrl+C** closes only the monitor. |
| `.\modelrelay.exe stop` | Drain, verify and unload the owned resident, verify empty, then exit. |

Use the same executable from any terminal. With several runs, add `--run ID` to target one. Plain `start` has no session duration or request count cap. Operations still have deadlines, including a ten-second drain for an active response. Wait for a turn to finish before stopping. Verification and unloading take additional time. A successful stop confirms an empty snapshot. [Desktop shutdown](#graceful-desktop-shutdown) depends on launch ownership.

Keep the unauthenticated loopback listener exclusive to trusted clients. Idle checking is experimental. Identifier-only unload can race another client. Lost responses, changes to identity or settings, queued external work and ambiguous cancellation can prevent cleanup. On a failed stop, check status, preserve history and resolve outstanding work independently. Never unload a model solely because its name looks familiar.

### If startup fails

- **Port busy** — run `status` from the same executable. Stop your previous relay if appropriate. If another program owns the port, close it through its own controls.
- **Missing or changed files** — use the prepared executable. A bare Cargo build has no reviewed preset. Do not regenerate hashes to bypass a mismatch.
- **Occupied or uncertain backend** — confirm the server is running, check activity and resolve prior operations independently. Preserve the run history. Never assume that a client disconnect stopped inference.
- **Interrupted run** — check `status` first. Each run under `runs/` keeps a journal. A failed read-only startup check records a separate receipt so you can correct the problem and try again. A missing or mismatched receipt blocks startup. Only after independently resolving outstanding work and confirming the relay has exited, archive the affected run directory intact outside `runs/`. Keep all evidence.

### Package layout for maintainers

Use a trusted, writable directory with a standalone release executable. Beside it, place `live/relay.json`, one `live/plugins/<name>/plugin.json` and the corresponding executable. Preserve the reviewed backend executable SHA-256 in the configuration. In `live/pins.json`, set `relay_sha256` and `manifest_sha256` to the independently reviewed lowercase SHA-256 values for the two JSON inputs. Use only these reviewed inputs from a previous run. Never copy runtime history. These local pins detect drift and depend on a trusted package directory. Protect the directory as you would any executable.

### Image input on the multimodal preset

The v2.1 [OpenCode fragment](../integrations/opencode/provider-fragment.json) advertises text and image input for both routes. The current skill installer and relay startup leave existing OpenCode settings unchanged. At an approved idle upgrade, back up the effective provider file, check project overrides and review only the two `providers.modelrelay.models.<route>.capabilities.input` lists. For a vision-capable backend use `["text", "image"]`. Keep output text-only. Preserve all unrelated settings. Refresh the catalog and verify a new attachment and a native image read. Restore the previous lists on conflict or failed verification if no intervening edits occurred.

For a text-only model keep the input list text-only. Image bytes encoded as base64 count toward the 8 MiB request ceiling together with the rest of the conversation. An attachment that was previously omitted must be sent again.

## Build for offline development

Open PowerShell at the repository root. Windows MSVC builds require the Windows SDK resource compiler (`rc.exe`). The build checks the selected SDK, versioned Windows Kits directories and then PATH. Build the CLI and the disposable backend from the approved Cargo cache.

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

## Inspect and stop the foreground simulation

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

## Windows launcher lifetime

Launch the installed tray from File Explorer. The tray host and background operator request Windows job breakaway and independently verify that they belong to no job before displaying the icon or starting the backend. A nested or restrictive job can prevent this. Start then fails closed. Use File Explorer or a desktop terminal outside the restrictive launcher. Existing status and stop commands still work from the original installation.

The operator log records `outside_launcher_jobs` at startup. This check covers inherited job membership at launch. A later job assignment, sign-out, forced termination or reboot can still end the process.

## Recovery after a forced exit

When the tray shows **Recovery required**, choose **Start** or run `modelrelay start --port 1236`. Opening the tray alone leaves the backend alone. Offline doctor still reports unfinished history.

For one unsealed operator journal matching the reviewed configuration and plugin, startup validates the recorded transitions and requires the pinned service to be fully down. Under the endpoint reservation it starts a fresh process, checks listener ownership, probes twice for empty inventory and idle connections, and runs normal plugin preflight. It rechecks the listener before writing `recovered.sha256` beside the unchanged history. The interrupted request has unknown outcome and is never replayed.

If the service survived, resolve outstanding work and shut it down normally when safe before retrying. Closing its HTTP listener alone is insufficient. Preserve all journals. Multiple unfinished runs, torn records, receipt mismatches and unverified backends require independent review.

After launch authentication, check `operator-<Unix milliseconds>-<PID>.log` beside the executable for timestamped startup, recovery, ready, block, drain, panic location and exit events. Forced termination may leave no exit event. This alone cannot identify the cause. Keep logs private with the run folders.

## Stopping an agent

In the offline candidate, a manual stop that closes the client connection looks like any other disconnect. A queued request leaves the FIFO without a load. An admitted request keeps the gate. If the disconnect is observed before dispatch, ModelRelay finishes any preparation already underway, skips inference and verifies the same resident is idle.

After dispatch, the backend may continue generating and using hardware. ModelRelay discards remaining output, checks the original JSON or SSE response for a valid end and verifies the same instance is idle with no queued backend work. Other requests wait in order. No inference is replayed. The normal time limits below apply. If SSE bytes have arrived without meaningful progress when disconnected, the stream gets at most two seconds to establish progress. Missing evidence, timeout or an unexpected resident keeps the operator blocked.

The operator log records `client_disconnected` and, after successful verification, `cancellation_settled`. The `canceled_active` metric counts settled cancellations separately from delivered completions and failures. This does not repair a previously blocked operator. Simulation and bounded qualification retain their original disconnect behavior.

## Operator timeouts and recovery

The v2.4 operator starts a fresh preparation window at admission. A long queue wait leaves the full inference window available.

| Phase | Limit | Expiry |
| --- | --- | --- |
| FIFO wait | 30 minutes | HTTP 504 with `queue_timeout`. No model work starts for this request. Other clients continue. |
| Profile preparation | 5 minutes | `preparation_timeout` |
| Connect through first meaningful body data | 10 minutes | `first_body_timeout` |
| Gap after progress | 2 minutes | `inactivity_timeout` |
| Total inference from the end of preparation | 60 minutes | `absolute_inference_timeout` |

A nonblank JSON chunk or an SSE event carrying output, reasoning, tool calls or a terminal result counts as progress. Headers, comments and empty deltas do not refresh the timer. The timer also covers a stalled downstream connection. These ceilings do not extend shorter plugin, client, upload, shutdown or qualification limits.

Use `modelrelay status`, tray Details or the `blocked_reason` field in status JSON and metrics. A timeout after admission can interrupt the response. Subsequent requests receive HTTP 503. An interrupted preparation or inference may still be running in the backend. Keep the journal intact, reconcile outstanding work and verify quiescence independently before recovery. Never replay an ambiguous operation. Earlier versions cannot retroactively identify the cause of a block.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No running instance | Check the original terminal. A server that already exited has no control pipe. |
| Multiple candidates | Use the run ID from the startup hint. Verify the listener and mode with `status --run RUN_ID`. |
| Unverified or disconnected | Use the same executable path and Windows account that started the server. A copied binary is a separate controller. |
| Blocked after restart | Keep history intact. See [forced exit recovery](#recovery-after-a-forced-exit). |
| Port in use | Choose a different simulation port or omit `--port` for automatic selection. |

## Live qualification

The [supervised qualification procedure](m3-supervised-qualification.md) still requires a reviewed configuration, explicit operator acknowledgements and a bounded window. Use `modelrelay help qualify` to inspect its syntax. The [M4 launcher](../tools/m4_window.py) can forward a second, public loopback port to the qualification listener. Its ready record identifies both ports. The backend endpoint is a third address.

The updated launcher requires a CLI that emits the run ID at startup. Use the executable path in the reviewed plan. Match the status listener to `upstream_port` and the PID to `pid` in the launcher's ready record. Pass its `run_id` to `stop --run`. The launcher releases its public `port` after the child exits. The separate stop file and absolute expiry remain hard limits that can interrupt a stream. Leave enough time to drain before expiry.

Stopping a legacy qualification run leaves its resident and external LM Studio running. A blocked or interrupted operation needs independent resolution. Preserve the journal and do not replay a request or start a fresh window to clear an uncertain operation.

## Background operator acceptance

On 2026-12-14 the previous foreground CLI passed a user-reported project trial with successful profile switches. A separate approved live check of the new background release began with empty LM Studio, returned the launcher to PowerShell in 0.12 seconds and listed both neutral routes. One short Developer request completed with one startup load and no failed admissions. Independent inspection found one resident before stop. Targeted stop took 4.05 seconds. Native history ended in verified load, unload and empty. Two subsequent checks found zero residents. The original LM Studio process and listener remained and port 1236 was released. This measured local HTTP inference and cleanup. T3 catalog refresh, long-duration use and installed skill automation remain unmeasured.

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

## Live tray update 2026-12-18

The previous run was idle after 187 completed requests and zero failures. Stop verified empty residency. Both prior executables were backed up before installing the [reviewed tray build](roadmap.md#windows-application-identity) at `8b754d6`. Candidate and installed hashes matched. Both sets passed on-demand Defender scans without a new detection. The original v2.4 quarantine remains intact.

The GUI launcher displayed the native tray menu. Refresh, Start and Details showed the expected state and authenticated run. Developer and Architect each completed a live SSE request with the expected answer and terminal evidence. Both showed Busy and returned to Running. Metrics recorded one startup load, one transition, no reloads and zero failures.

Restart displayed Restart pending with Start, Stop and Restart disabled, then returned to the same port with a new run and empty residency. Stop and a fresh Start passed. Quit tray left the operator running. Reopening the launcher showed the same run, and Windows confirmed notification-area registration. The existing LM Studio listener retained its process and pilot project's skills still matched v2.4.

Live verification covered menu labels, controls, shell registration and backend state. Artwork was checked by shell extraction. No live failure was induced to display the red tile.

## Live tray acceptance

On 2026-12-17 the matching CLI and Windows launcher were deployed after backing up the previous CLI. Both installed hashes matched the release build. LM Studio 0.4.31 was opened separately and checked empty on loopback. Launching the notification icon and confirming Start produced an idle operator on port 1236 with no loaded model.

Two sequential T3 Code requests through OpenCode returned the correct arithmetic results on Developer and Architect. The relay recorded two completions, one startup load, one profile transition and zero same-profile reloads. Tray Details showed Architect. Restart removed the resident before the second confirmation and produced a new run on the same port with no model loaded. Stop closed that idle run. Both completion hashes matched their histories. The same external listener remained on port 1234, two final checks found no residents, and doctor verified port 1236 was free. The tray stayed open. Active stream drain was tested with the mock backend only.
