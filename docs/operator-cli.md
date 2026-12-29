# Run and stop the Windows CLI

## On-demand desktop startup

Choose **Start** in the tray or run `modelrelay start`. Start runs immediately without reading stdin. Use `modelrelay doctor` before starting to review the application, hashes, routes and shutdown policy offline. ModelRelay attaches to an existing verified listener or launches the desktop once and waits up to 20 seconds for its configured IPv4 loopback server. Enable the local server in LM Studio if it does not resume on launch. An ambiguous running app or unexpected listener blocks startup. Check the desktop and run `modelrelay doctor` before retrying. Opening the tray and running doctor do not start the application.

The optional `desktop` object in `config/pins.json` contains `image`, an absolute local Windows executable path, and `sha256`, its lowercase digest. Keep the existing relay pin. A desktop update needs a reviewed new digest. For background startup with the reviewed Windows LM Studio package, add `"launch_args": ["--run-as-service"]` inside `desktop`. Doctor lists the launch flags. Omitting the field preserves ordinary desktop startup. There is no Windows service registration or login task.

The installed LM Studio CLI uses this flag to start its desktop runtime in the background. ModelRelay starts the pinned executable directly so it retains the process handle for shutdown. LM Studio background processes and a notification icon can still appear. The service preset also handles an existing runtime with the listener turned off. It verifies the runtime identity before asking the pinned CLI to start the loopback server. A listener already running before Start stays open after Stop. A failed launch does not retry with a visible GUI. An already open session is left as it is.

### Background server control

The optional `desktop.close.service` policy uses the pinned inventory executable for status and listener control. The Windows LM Studio preset uses `daemon status --json` to identify the runtime and `server start --bind 127.0.0.1 --port 1234` to enable the listener when needed. Service mode never sends a window-close request. The background runtime can remain after the HTTP server stops. This is separate from the standalone llmster daemon.

The deployed policy enables `stop_args` with `["server", "stop"]`. Stop drains the relay, verifies model cleanup and checks the runtime identity, listener owner, active connections and two empty inventories before issuing one command. It verifies listener release afterward. A pre-existing listener stays open. Omitting `stop_args` keeps even a newly started listener open. The status field `desktop_close` indicates eligibility for managed shutdown, which applies only to the listener in this mode.

Keep clients idle throughout shutdown. The CLI stop command cannot target a PID. Another client can race the final checks. On a warning, inspect `lms server status` before retrying. If you want the GUI, open LM Studio separately.

### Graceful desktop shutdown

For desktop packages without a service policy, graceful shutdown works as follows. If LM Studio was already open, Stop preserves it. If ModelRelay launched it, Stop drains the relay and verifies model cleanup before checking the desktop. Restart follows the same shutdown policy. Quit tray only closes the monitor.

The optional `desktop.close` object in `config/pins.json` specifies `window_class`, `probe_image`, `probe_sha256` and `probe_args`. The reviewed Windows setup uses `Chrome_WidgetWin_1` and a pinned absolute path to `lms.exe` with arguments `["ps", "--json"]`. These are trusted executable inputs. Review the probe path and hash on updates. Packages without this object keep the desktop open.

The operator checks the original process and listener, client connections, two empty model lists and a unique matching window before sending one normal window close request. It never force-quits or repeats the request. Keep other clients idle until Stop finishes. These checks cannot lock out another client between the last observation and close, or detect unrelated unsaved work in the desktop. If shutdown is uncertain, check relay status and LM Studio before restarting. Exit code 3 means the relay stopped but desktop closure was skipped or could not be verified. The tray warns and cancels Restart. An inventory probe that times out may continue running.

## Windows tray & desktop companion (`modelrelay-tray.exe`)

Windows builds with application resources show a white and cyan M on a blue tile in File Explorer. Both files use the same artwork. **Properties > Details** distinguishes the `ModelRelay command-line interface` (`modelrelay.exe`, strictly headless with zero GUI dependencies) from the `ModelRelay tray companion` (`modelrelay-tray.exe`, standalone lazy `winit` + `egui_glow` host embedding all 5 tray state icon palettes). Product and file versions follow the application package. Use `modelrelay skills status PROJECT` to check the separate skills release.

In the notification area the M stays white and cyan. The tile behind it changes with relay state. Left-click or right-click opens the borderless `egui` tray popover; double-click (or launching a second instance) focuses the tabbed main companion window (**Overview**, **Projects**, **Settings**, **Benchmarks**, **Diagnostics**, plus the guided 4-step **Initial Setup** wizard when unconfigured). Closing the main window (`X`) hides it back to the tray without stopping the relay or exiting the tray.

| Tile | Relay status |
| --- | --- |
| Indigo and blue | Running with no active or queued requests |
| Cyan and blue | Busy with active or queued requests |
| Amber | Checking, starting, stopping, restarting or draining |
| Red | Blocked, recovery required, or unable to verify the operator |
| Slate gray | Stopped or setup required |

Use a configured portable package with matching `modelrelay.exe` and `modelrelay-tray.exe` in the same directory. Double-click `modelrelay-tray.exe` or run `.\modelrelay.exe tray [--port PORT]`. Look for **M** in the notification area, including hidden icons. Only one tray runs per Windows session; opening it starts monitoring with zero idle redraws and never loads a model automatically.

- **Tray Popover & Overview** show verified status from the running operator (run ID, listener, backend with `(owned desktop)` / `(external)` / `(remote - unencrypted)` chip, live load progress bar, active/queued counts, last verified profile, structured `Blocked details` + Copy summary, and offline `Run Doctor Check`).
- **Start / Recover & Start** begins immediately. Reserve exclusive use of an idle, empty backend first. The default port is 1236 (configurable in cosmetic `config/ui.json` or via `--port`).
- **Stop / Restart** drain the selected run and check ownership and idle state before unloading. An attached backend stays open. **Quit tray (leaves relay running)** removes the icon and leaves the operator running; it is disabled while a lifecycle mutation is in flight.
- **Structured Operator Logs (`modelrelay logs`):** Operator lifecycle and blocked events are written as content-free JSONL (`schema: 1`, UTC ISO-8601 `ts`) to `logs/operator-<ts>-<pid>.jsonl` with `4 MiB` rotation (up to 4 rotations/run) and `<= 16` file retention. Inspect them via `modelrelay logs [--tail N] [--level debug|info|warn|error] [--component NAME] [--run ID] [--file PATH] [--json]` or in the `Diagnostics` tab.

### Optional Windows login companion (`modelrelay autostart`)

ModelRelay never registers login startup automatically. To optionally launch the sleeping tray companion when you sign into Windows (per-user, zero admin elevation, zero automatic model load), use `modelrelay autostart` (alias `modelrelay startup`) or the **Login Companion** card under **Settings → Backend & Desktop**:

```powershell
# Inspect live OS registration, Windows Startup Apps approval, and receipt ownership
.\modelrelay.exe autostart status
.\modelrelay.exe autostart status --json

# Preview and install tray-only login startup (default: 0 windows, 0 VRAM, no relay start)
.\modelrelay.exe autostart plan
.\modelrelay.exe autostart install

# Opt in to also starting the background relay daemon on sign-in (requires valid config/)
.\modelrelay.exe autostart update --start-relay --delay 5

# Undo the latest transaction or remove completely
.\modelrelay.exe autostart rollback
.\modelrelay.exe autostart uninstall
```

- **Windows registration:** Manages a single per-user `REG_SZ` value at `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ModelRelay` (`"<abs-path-to-modelrelay-tray.exe>" --login [--start-relay] [--port N] [--delay S]`) and performs strictly read-only inspection of `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run\ModelRelay` so disabling ModelRelay in Task Manager / Windows Settings → Apps → Startup is surfaced accurately without mutating Windows' binary approval blob.
- **Sign-in resilience:** Under `--login`, `modelrelay-tray.exe` retries notification-icon registration (`NIM_ADD`) for up to `30 s` while Explorer initializes. When `--start-relay` is enabled, it triggers one normal `Start` (including existing fail-closed recovery when `Stopped` or `RecoveryRequired`) after initial inspection and optional `--delay`, surfaces any error in the tray icon/banner without blocking modal dialogs, and never loads a model automatically.
- **Safety & receipts:** Ownership receipts, serialized entry SHA-256 hashes, crash locks (`pending.json`), and pre-transaction backups live in `<install-dir>/autostart-state/`. External or modified entries fail closed (`ConflictExternal`) rather than being silently overwritten; externally deleted entries report `RemovedExternally` and can be cleared cleanly via `autostart uninstall`. `modelrelay doctor` prints a read-only `Login companion` summary line.

If status is unknown, run `modelrelay status` from the original executable. Multiple runs, simulations and unverifiable operators disable tray control. Resolve ambiguity before retrying. Use `modelrelay doctor` with the relay stopped to check the package and port.

## Find a command

Use [skills and MCP workflow](skills-and-agent.md) to install or inspect the pluggable roles with `modelrelay skills --help`, manage two-layer project settings with `modelrelay project --help`, configure providers/integrations with `modelrelay provider --help` (alias `modelrelay integration`), inspect or approve/revoke plugin pins with `modelrelay plugins --help` (alias `modelrelay plugin`; strictly inert — never executes plugin binaries, with preview + `APPLY` consent and TOCTOU digest re-verification), manage optional login startup with `modelrelay autostart --help` (alias `modelrelay startup`), inspect structured operator logs with `modelrelay logs --help`, run hardware-agnostic benchmarks with `modelrelay benchmark --help` (alias `modelrelay bench`), and run the MCP server with `modelrelay mcp --help`. Use [local performance diagnostics](diagnostics.md) for `modelrelay diagnostics --help` (including offline `diagnostics report`). Skill, project, plugin, autostart, and provider management work with the relay stopped.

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
cd .\local\operator
.\modelrelay.exe start
```

For packages without a desktop pin, start the LM Studio server on loopback port 1234 first. Confirm it is empty, any previous requests have finished and other clients will stay idle. Port 1236 must be free. Run `modelrelay start` when ready. Wait for `operator http://127.0.0.1:1236` and the run ID. The command returns to PowerShell. Closing the terminal leaves the relay running.

Open an existing project in T3 Code and select OpenCode. Choose **ModelRelay Developer** (`modelrelay/developer`) or **ModelRelay Architect** (`modelrelay/architect`). Start a new conversation or reselect the model if a saved conversation refers to a retired route. If the old names remain visible, let any active turns finish and reopen T3 Code to refresh the provider. A project override may take precedence over the global configuration. The [OpenCode provider plugin](../plugins/opencode-provider/) (`modelrelay provider install opencode`) keeps numeric limits separate from display names and registers `modelrelay mcp` cleanly.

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

Use a trusted, writable directory with a standalone release executable. Beside it, place:

- `config/relay.json` — reviewed backend, profile, route, and role configuration referencing the backend plugin ID (e.g., `lmstudio`) and executable SHA-256.
- `config/pins.json` — `relay_sha256` (lowercase SHA-256 of `config/relay.json`), optional `cancel_mode` (`"drain"` default, or `"abort"` when the pinned backend advertises `"http_cancel"`), optional `allow_remote_backend: bool` (defaults to `false`; requires `desktop` omitted when non-loopback), and optional `desktop` launch/close policy.
- `config/ui.json` — optional cosmetic UI preferences (`theme`, `window_size`, `default_port`; unpinned and ignored by the daemon).
- `plugins/<plugin-id>/` — one directory per installed plugin (`backend`, `provider`, `skill_binding`, and `platform`, e.g., `plugins/lmstudio/`, `plugins/opencode/`, `plugins/t3-code/`), each containing its `plugin.json` and executable.
- `plugins/pins.json` — single `schema: 1` pin registry mapping each enabled plugin ID to `{ kind, manifest_sha256, executable_sha256 }`. The live backend plugin referenced by `config/relay.json` must be pinned here with `kind: "backend"`, capability `"lifecycle"`, and matching `executable_sha256`.
- `logs/operator-<ts>-<pid>.jsonl` — structured, content-free operator logs (inspect with `modelrelay logs`).

Use only reviewed inputs from a previous run. Never copy runtime history. These local pins detect drift and depend on a trusted package directory. Protect the directory as you would any executable.

### Image input on the multimodal preset

The [OpenCode provider plugin](../plugins/opencode-provider/) advertises text and image input for each route configured in `config/relay.json` (deriving `limit.context`, optional `limit.input`, and `limit.output` from the verified preset). Skill installation and relay startup leave existing OpenCode settings unchanged; `modelrelay provider` manages `opencode.json` explicitly with receipts, backups, drift detection, and rollback. For a vision-capable backend use `["text", "image"]`. Keep output text-only. Preserve all unrelated settings. Refresh the catalog and verify a new attachment and a native image read. Restore the previous lists on conflict or failed verification if no intervening edits occurred.

For a text-only model keep the input list text-only. Image bytes encoded as base64 count toward the 8 MiB request ceiling together with the rest of the conversation. An attachment that was previously omitted must be sent again.

## Build for offline development

Open PowerShell at the repository root. Windows MSVC builds require the Windows SDK resource compiler (`rc.exe`). The build checks the selected SDK, versioned Windows Kits directories and then PATH. Build the CLI and the disposable backend from the approved Cargo cache.

```powershell
cargo build --locked --offline
cargo build --locked --offline --manifest-path tests/fixtures/mock-backend/Cargo.toml --target-dir local/mock-build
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
Copy-Item tests/fixtures/mock-backend/plugin.json $dir
Copy-Item local/mock-build/debug/mock-backend.exe $dir
$hash = (Get-FileHash "$dir/mock-backend.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
$example = Get-Content tests/fixtures/mock-backend/relay.example.json -Raw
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

After launch authentication, inspect structured operator logs under `logs/operator-<ts>-<pid>.jsonl` (via `modelrelay logs` or the Diagnostics tab) for timestamped startup, recovery, ready, block, drain, panic location, and exit events. Forced termination may leave no exit event. This alone cannot identify the cause. Keep logs private with the run folders.

## Stopping an agent (client disconnect handling)

A manual stop that closes the client connection looks like any other disconnect. A queued request leaves the FIFO without a load. An admitted request keeps the gate; if the disconnect is observed before dispatch, ModelRelay finishes any preparation already underway, skips inference, and verifies the same resident is idle.

After dispatch, behavior is governed by `cancel_mode` in `config/pins.json` (also configurable in **Settings → Backend & Desktop → Client Disconnect Handling**):

- **`"drain"` (default):** ModelRelay discards remaining output, checks the original JSON or SSE response for a valid end, and verifies the same instance is idle with no queued backend work. Other requests wait in order and sibling slots are undisturbed. If SSE bytes have arrived without meaningful progress when disconnected, the stream gets at most two seconds to establish progress.
- **`"abort"` (opt-in, requires backend capability `"http_cancel"`):** ModelRelay drops the upstream HTTP connection immediately (`upstream_abort_sent`), transitions to `Cancelling`, and runs a bounded fail-closed `wait_idle` quiescence barrier (post-progress streaming: `15 s` / `1` idle check; pre-headers or pre-progress streaming before first token: `90 s` / `2` consecutive idle checks separated by `250 ms` dwell) verifying both backend idleness and full config/identity parity before admitting new work. Under `max_parallel >= 2`, dropping Slot 1 ends GPU contention for sibling Slot 2 immediately while holding Slot 1's reservation until active siblings complete and one leader verifies idle. Any timeout or drift latches `BlockReason::CancellationUnverified` without automatic unload.

In both modes, no inference is replayed, and missing evidence, timeout, or an unexpected resident keeps the operator blocked. The operator log records `client_disconnected` (plus `upstream_abort_sent` in abort mode) and, after successful verification, `cancellation_settled`. The `canceled_active` metric counts settled cancellations separately from delivered completions and failures. This does not repair a previously blocked operator. Simulation and bounded qualification retain their original disconnect behavior.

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

## Bounded qualification (`modelrelay qualify`)

For bounded, supervised qualification windows, run `modelrelay help qualify` to inspect its flags and limits. Historical qualification runbooks and dated Dec 2026 live tray/operator acceptance records are archived under [`docs/history/m1-m4/`](history/m1-m4/m3-supervised-qualification.md) and [`docs/history/status-archive.md`](history/status-archive.md).
