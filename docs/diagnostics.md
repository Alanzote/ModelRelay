# Local Performance Diagnostics

Capture is **off at each relay startup**. Existing counters remain available on `/metrics` and `modelrelay status`. No extra inference, backend log reader, model load, download, or remote service is involved.

## Record an existing workload

Use a running relay (omit `--run ID` when only one relay is active):

```powershell
modelrelay diagnostics --run ID start standard
# or include native hardware sampling during active work:
modelrelay diagnostics --run ID start detailed

modelrelay diagnostics --run ID status
# Run your normal workload, wait for active/queued work to finish, then stop:
modelrelay diagnostics --run ID stop
modelrelay diagnostics --run ID export
```

The Windows tray exposes **Start Standard**, **Start Detailed**, **Stop**, and **Export** over the same authenticated control pipe. Controls acknowledge asynchronously; check `status` for `recording`, `stopped`, or `exported`. Quit tray leaves the relay and any recording running.

## Summarize a capture offline (`diagnostics report`)

Analyze any exported or sealed JSONL file offline without a running relay:

```powershell
modelrelay diagnostics report "$env:LOCALAPPDATA\ModelRelay\diagnostics-v1\session-0.export.jsonl"
# Machine-readable JSON summary:
modelrelay diagnostics report path\to\session-0.export.jsonl --json
```

The report prints:
- Session metadata (`schema`, `relay`, `standard`/`detailed`, `sealed`, duration, request outcomes, `dropped`).
- Lifecycle totals (`startup`, `transition`, `reload`, `reuse`, `short_residency_switches`), cancellation settle telemetry (`aborted_cancels`, `median_cancel_settle_ms`, `max_cancel_settle_ms` when `cancel_mode: "abort"` is used), and non-empty `queue_reasons`.
- Wall-clock timing totals (`queue`, `prepare`, `load`, `unload`, `ttft`, `gen`, longest frame gap).
- Per-profile medians (TTFT, generation span, prompt/completion tokens, estimated & engine tok/s).
- Hardware summary when `detailed` samples are present (mean/median/max GPU %, zero-GPU sample count, peak/total VRAM MiB, mean/max power W, max temperature °C, median PCIe RX kB/s, mean CPU %).

> **Tip:** [`modelrelay benchmark agentic`](benchmarks.md) automatically integrates with relay diagnostics capture to summarize end-to-end agentic runs alongside Git/check assertions.

## Storage & interpretation

- `%LOCALAPPDATA%\ModelRelay\diagnostics-v1` holds 8 rotating JSONL session slots (`session-0.jsonl`..`session-7.jsonl`), each capped at 32 MiB plus final summary, with one export slot (`session-N.export.jsonl`) per session. Copy exports elsewhere for long-term retention.
- **Content-free guarantee:** no prompts, outputs, tool arguments, profile names, arbitrary backend settings, content hashes, or credentials enter the writer.
- **Timestamps:** all rows share one monotonic microsecond clock relative to the header's `start_unix_us`.
- **Rates & cache:** `engine_prompt_tps` and `engine_generation_tps` come only from returned numeric `timings` fields; missing values stay `null`. Missing `cached_tokens` cannot prove cold prefill.
- **Hardware samples:** `detailed` uses [`crates/modelrelay-monitor`](../crates/modelrelay-monitor/src/lib.rs) and [`crates/modelrelay-monitor-windows`](../crates/modelrelay-monitor-windows/src/lib.rs), polling ~250 ms during active admitted work. NVML targets device 0 and CPU/RAM are system-wide with no per-process attribution.
- Check `sealed`, `active_at_stop`, `capped`, and `dropped` before interpreting a session.
