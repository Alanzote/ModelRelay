# M1 offline HTTP overhead

Measured 2026-12-12 on Windows NT 10.0.26300.0, x86_64-pc-windows-msvc, rustc and Cargo 1.95.0, release profile. The [example](../spikes/http-transport/examples/mock_overhead.rs) uses the [transport lockfile](../spikes/http-transport/Cargo.lock), Hyper 1.13.1 and Tokio 1.54.1. Two exploratory runs bracket edits to the experimental transport. The third run uses the final implementation with the completion deadline anchored before the journal flush. The identifiers below are Git blob prefixes for `spikes/http-transport/src/lib.rs` in the working tree based on `e94f97a`.

| Transport blob | Direct p50 / p95 (µs) | Sessions p50 / p95 (µs) | Paired extra p50 / p95 (µs) | Sampled peak working set (bytes) |
| --- | ---: | ---: | ---: | ---: |
| 4a97361dc2d6 | 543.4 / 14556.3 | 1140.1 / 15513.5 | 577.9 / 13261.4 | 6,234,112 |
| 2005f0eb6240 | 537.4 / 10912.6 | 1119.1 / 14398.4 | 579.2 / 1417.9 | 5,836,800 |
| 0bbf47282cbf | 536.3 / 1228.4 | 1115.8 / 2016.3 | 576.3 / 928.9 | 6,258,688 |

All three example builds measured 1,344,512 bytes each. The client, proxy, mock upstream, runtime and sample storage share a single process. The maximum observed Windows peak working set is a lower bound because polling can miss the end of the process. An earlier instrumentation check with continuous polling observed 7,147,520 bytes and a paired median of 602.9 µs. The table uses the lighter 10 ms polling procedure below. The host was shared with other work. Tail variation is large and these runs cannot establish a performance regression or a latency budget.

## Method

Each run discards 50 warm-up pairs and measures 500 serial pairs, alternating which path goes first. Every request opens a fresh HTTP/1 connection. The single-thread Tokio runtime serves both ephemeral IPv4 loopback listeners. One path calls the mock directly. The other uses `Sessions` with one slot, bounded experimental transport, transient response capture and no event sink. The proxy rewrites a same-length synthetic route to the expected model identifier. The mock checks the POST path and exact upstream body on both paths. Both clients must receive HTTP 200 and the same fixed 4,096 bytes, including during warm-up. Failure or a 30 second overall timeout invalidates the run. No payloads are printed.

Monotonic elapsed time starts before TCP connect and ends after collecting the complete response entity. It excludes client request construction and subsequent client validation. Synthetic idle verification returns a fixed binding when the proxy completes an exchange. It may execute during the timed interval depending on task scheduling. The mock has no outstanding inference work. Each signed difference is Sessions time minus direct time for that pair. Percentiles use nearest rank on each series separately.

**NOT RUN** — real backend, model loads, independent idle observations, streaming inference, concurrent queue pressure, standalone proxy memory, production binary size or comparison to the historical proxy.

## Reproduce offline from the repository root in PowerShell

```powershell
cargo build --offline --locked --release --manifest-path spikes/http-transport/Cargo.toml --target-dir local/m1-overhead/target --features experimental-harness --example mock_overhead
if ($LASTEXITCODE -ne 0) { throw "Build failed" }
$exe = Get-Item local/m1-overhead/target/release/examples/mock_overhead.exe
$exe.Length
$p = New-Object System.Diagnostics.Process
$p.StartInfo.FileName = $exe.FullName
$p.StartInfo.UseShellExecute = $false
$p.StartInfo.CreateNoWindow = $true
$p.StartInfo.RedirectStandardOutput = $true
[void]$p.Start()
$peak = 0L
while (!$p.WaitForExit(10)) {
    $p.Refresh()
    $peak = [Math]::Max($peak, $p.PeakWorkingSet64)
}
if ($p.ExitCode -ne 0) { throw "Measurement failed" }
$peak
$p.StandardOutput.ReadToEnd()
$p.Dispose()
```
