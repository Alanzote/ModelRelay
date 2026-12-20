# Local performance diagnostics

Capture is **off at each relay startup**. Existing counters remain available. No new inference, backend log reader, model load, download or remote service is involved. An intermediate build with no diagnostics support will report unavailable or reject the command. Use matching executables.

## Record an existing workload

Use an approved running relay. Pick the run ID shown by `modelrelay status` when multiple instances exist. The following commands are individual steps.

```powershell
modelrelay diagnostics --run ID start standard
modelrelay diagnostics --run ID status
# Wait for recording, then use the existing client as usual.
# Wait for active and queued work to finish.
modelrelay diagnostics --run ID stop
modelrelay diagnostics --run ID status
# After stopped, export the latest sealed session before restarting capture or exiting.
modelrelay diagnostics --run ID export
modelrelay diagnostics --run ID status --json
```

Omit `--run ID` for a single relay. Start defaults to Standard. Substitute `start detailed` to enable the built-in hardware monitor for that session. The operator tray exposes both starts, stop and export on the same verified control pipe. Use Details for the full status and path. Tray exit leaves the relay and any recording running.

Controls acknowledge acceptance asynchronously. Check status for `recording`, `stopped` or `exported`. Starting, stopping and exporting are pending operations. A failed start or write reports `failed`. Check local storage and start a new session. Export failure reports `export_failed` and retains the source. No HTTP client can turn recording on. No integration files change.

## Read a session

The directory `%LOCALAPPDATA%\ModelRelay\diagnostics-v1` holds eight rotating JSONL session slots, each with one bounded export slot. Export makes a local byte-for-byte snapshot named `session-N.export.jsonl`. Copy a snapshot elsewhere for longer retention. The oldest available session slot is reused. Capture automatically stops at 32 MiB plus the last record and summary. A crash or disk failure can leave partial files. Treat a missing final summary as incomplete. The relay gives capture a short bounded flush window on normal shutdown.

* The first line identifies schema, relay version, parallelism, level and approximate UTC origin in Unix microseconds. All event timestamps use a shared monotonic clock relative to that origin. Queue, preparation, verified load and unload, and maximum frame gap are durations.
* Request rows begin timing after routing and validation, before FIFO acquisition. Profile is the zero-based configuration index. Context and output cap are configured limits. Bytes count the original JSON body. Message count is available on prepared requests. Startup, transition, reload and reuse follow the supervisor's verified history, including work before capture. No profile names, arbitrary settings, credentials, prompts, outputs, arguments, content hashes or raw logs enter the writer.
* For operator and qualification traffic, subtract `sent_us` from the earlier non-null first reasoning or first text timestamp. This includes transport, scheduling and initial output. JSON bodies expose output only at the final frame. Simulation records frame timing without interpreting mock payloads. Frame boundaries depend on transport buffering. `end_us` includes final verification. Incomplete covers unresolved delivery, preparation or admission failures. Canceled means cancellation was verified.
* Numeric usage and cached tokens come from returned usage fields. Engine rates are only reported for numeric `timings.prompt_per_second` and `timings.predicted_per_second`. Missing data is null. No request fields are injected to solicit usage. For successful streams, estimated uncached throughput divides positive prompt minus known cached tokens by time to first reasoning or text. Estimated generation divides completion tokens minus one by the first-to-last reasoning/text span. Batching, tools and hidden tokens can skew both. Neither estimate establishes engine prefill speed.
* Detailed rows timestamp the start of each sensor read. Select `at_us` between send and first output for prefill and from `max_gap_start_us` through that timestamp plus `max_gap_us` for the longest inter-frame stall. Sampling aims for 250 ms plus sensor latency while an admitted request is active, including preparation and verification. Short requests can have zero samples. CPU percentage uses successive system counter deltas and can span idle gaps. RAM is system-wide. NVML targets device 0 only. PCIe RX/TX are kB/s, clocks MHz, power mW, temperature Celsius, memory bytes and utilization percent. These are concurrent system observations, with no process attribution. Missing driver or sensor readings stay null.
* The final line summarizes persisted rows, lifecycle counts, timing totals, maximum frame gap, drops and cutoff. Requests already underway when recording starts are excluded. Stop cuts off unfinished work. Check `active_at_stop`, `capped` and `dropped` before interpreting results. The 256-event channel drops new records under pressure. Storage never owns the FIFO lease.

The public Rust contract is in [modelrelay-monitor](../contracts/monitor/lib.rs). The [Windows implementation](../plugins/windows-monitor/mod.rs) is a separately compiled, statically linked first-party plugin selected only by Detailed. It resolves optional NVML functions from System32 on a separate thread. This release provides no external sensor executable loader. The existing backend plugin approval and pinning rules remain unchanged.
