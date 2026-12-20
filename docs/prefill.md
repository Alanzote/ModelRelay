# Windows cold prefill comparison

This is a manual, machine-specific engine experiment. It uses the installed LM Studio
llama-server executables directly with the local Unsloth Qwen4 Q6_K_XL shards and
projector under <models-dir>. It does not measure ModelRelay routing, prior host,
chat rendering, agent history, or live LM Studio profile switching. No SDK, downloads,
saved settings changes or extra Python packages are needed.

From the repository root in PowerShell, preview the plan with no model load.

```powershell
python -B tools/prefill.py
```

Let agent work finish, stop the relay normally, then fully exit LM Studio and prior host,
including any background server. Reserve the GPU for the test. The harness refuses
to start an arm while a recognized backend or relay is running. It cannot lock out
other applications. Keep them closed until the final report appears.

```powershell
python -B tools/prefill.py --run
```

This command authorizes loading one model at a time for the Developer 64K profile.
Use --profile architect for a separate 512K allocation with 31 CPU expert layers.
Both profiles use the same prompt lengths. Use --rounds 1 for a single pass.
The default is two passes in opposite orders. The second pass starts with a fresh
server even for the repeated last runtime. Wait for the completion message.
Ctrl+C interrupts the experiment and terminates only its own temporary child.
To resume, repeat the original command with --resume followed by the printed numeric
run ID. Keep the same script, installed runtimes, profile, rounds, driver and files.
A partially measured pair is repeated. A completed pair is never replayed.

## What to compare

Each runtime runs a loopback-only authenticated server with offline mode, fitting
disabled and the observed hardware flags. The local server and its credentials are
temporary. The harness checks loaded CUDA DLL paths before sending synthetic tokens.
It tests 2.89.0, 2.86.0 and 2.87.1 on CUDA 11, then 2.89.0 on CUDA 12 and 13 if
installed. Missing packages are explicitly skipped. CUDA package comparisons also
vary compiler versions. This experiment does not isolate the CUDA toolkit alone.

At 4096, 16384 and 32768 tokens, the native completion endpoint receives a cold
request with prompt reuse disabled, followed by the same prefix plus 64 tokens with
reuse enabled. Each requests 32 generated tokens. Cold refers to the prompt cache,
not OS file caching or a fresh model load. Tokenization runs before timing. A
different token ID digest, incomplete generation or partial cold evaluation stops
the run. Inspect warm evaluated counts for checkpoint replay or cache misses.

## Reports

The ignored local/prefill/RUN_ID directory contains plan.json, status.json,
summary.json and one JSON file per completed cold/warm pair. No prompt text,
generated text, raw token IDs, server logs or credentials are saved.
The summary gives medians and pair counts. Compare cold prompt tokens/s at equal
lengths first, then first visible text latency, decode rate and warm evaluated counts.
Load time includes startup to health readiness and is shared by pairs in one server.
Engine timings exclude client overhead. First text timing includes request encoding
and local HTTP. Time offsets in each pair are seconds from that server's monitor start.

The gpu array includes whole-machine CPU use, GPU and memory utilization percentages,
VRAM MiB, power W, temperature C, SM MHz, PCIe link generation and width, and optional
NVML PCIe throughput snapshots in kB/s. Samples are roughly half a second apart
plus query overhead. Missing values are null. Short requests may have no samples.
GPU zero counts cover request start through first text. These counters cannot prove
a transfer stall. Compare repeated runs and keep the machine otherwise idle.

Offline validation uses `python -B tests/prefill_offline.py -v`.
