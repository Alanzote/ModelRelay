# Developer parallel prediction benchmark

From the repository root, preview without inference.

```powershell
python -B tools/parallel_compare.py
```

This uses the same local RTX 4090, Q6_K_XL shards, projector and installed LM Studio 2.89.0 CUDA 11 llama-server as the [prefill experiment](prefill.md). The preview checks files, GPU and runtime version only. It never loads weights. No downloads or settings edits.

## Run during an approved exclusive GPU window

Finish pilot project work first. Stop the relay normally and fully exit LM Studio, its background service and other inference clients. The harness checks for recognized processes before loading each profile. It cannot prevent other applications from starting. It launches one temporary authenticated loopback server at a time, verifies CUDA DLL paths and cleans up only its own child. An allocation failure stops the run. There is no automatic fitting or retry.

```powershell
# First smoke test, one load per slot count and ten requests total
python -B tools/parallel_compare.py --run --contexts 64 --rounds 1

# Recommended quick comparison, 12 loads and 60 requests
python -B tools/parallel_compare.py --run

# Longer sequences and asymmetric requests, 232 requests
python -B tools/parallel_compare.py --run --suite full

# Optional separate CPU expert offload comparison if memory is tight
python -B tools/parallel_compare.py --run --contexts 128 --layers 19 21 23
```

Add the same options without `--run` to preview any matrix. Use `--rounds 1` through `5` (default 2) and `--output 128`, `256` (default), `512` or `1024`. Even rounds reverse both profile and case order. The 64K selection always includes 17 CPU expert layers as the reference. Multiple layer values add loads. No inference on the production relay or change to its single-request gate occurs.

Quick runs compare 64K, 96K and 128K unified context with one and two prediction slots. Each profile runs a single 16K input, two distinct 16K inputs in sequence, then the same two inputs submitted together on separate connections. One slot with simultaneous submission is the queueing control. Full adds 8K, 30K, 32K and 48K pairs, 80K + 16K where both outputs fit, and one input 8K below each total allocation. That last request checks whether one client can exceed half the allocation. K means 1,024 tokens. All inputs are synthetic, cold and deterministic. The harness rejects incomplete, truncated or unexpectedly cached results. A long single-request failure warrants investigation before proceeding.

## Results and recovery

The console prints the ignored `local/parallel/RUN_ID` directory. After each completed case, inspect `summary.csv` or `summary.json`. Each row reports medians and counts. For interrupted runs, repeat the original command with `--resume RUN_ID` using the printed digits. The plan must match including scripts, files, hardware, runtime and flags. Completed case files are reused. An unfinished pair is repeated together. Use a new run for different options.

* Compare `vs_64k_serial` for equal sizes. It divides the same round's 64K one-slot sequential time (single time for single cases) by the candidate's elapsed time. Above 1 is faster. Missing matching baselines stay blank.
* `speedup` compares serial to simultaneous submission **within the same profile**. Check paired counts before comparing partial results. Look for a gain against both baselines and check the single-client penalty.
* `makespan_s` spans first submission to last completion including queue and prefill. `output_per_wall_s` divides all generated tokens by that span. Never add per-request engine rates to estimate wall throughput. `output_overlap_s` measures overlap after both first visible outputs until the first stream ends. It is a client observation, not GPU scheduling proof.
* Per-client `ttft_ms`, `prompt_tps` and `predicted_tps` separate first visible text latency and engine rates. Compare slower clients as well as totals. `peak_vram_mib` is the highest sampled whole-GPU usage during those cases. Sampling may miss peaks.
* Case JSON includes load time, launch skew, token counts, timing and available GPU, CPU and PCIe samples. Plan and status files identify the environment and last stage. No credentials, prompts, generated text or raw token IDs are saved.

These measurements isolate engine capacity. They do not measure warm agent histories, OpenCode limits, native cancellation, concurrent writes or task-level speedups. Production concurrency requires separate approval and qualification.
