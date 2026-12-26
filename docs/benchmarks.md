# Engine Benchmarks

The [`benchmarks/`](../benchmarks/) directory holds standalone local `llama-server.exe` benchmark harnesses used to evaluate hardware parameter combinations directly on the GPU (outside ModelRelay's relay path):

- [`benchmarks/prefill.py`](../benchmarks/prefill.py) — Compares cold and warm prompt evaluation across installed LM Studio `llama.cpp` CUDA runtime builds (`--profile developer|architect`, `--rounds N`, preview by default, `--run` for live execution).
- [`benchmarks/parallel_compare.py`](../benchmarks/parallel_compare.py) — Sweeps context sizes (`64K`–`512K`), prediction slots (`--slots 1 2`), CPU MoE layer splits (`--layers`), loading modes (`--load-modes mmap+mlock none ...`), CPU thread counts (`--threads`), multimodal projector toggle (`--mmproj on off`), native MTP speculative decoding (`--mtp off on --draft-max N`), runtime version (`--runtime VERSION:CUDA`), and synthetic workloads (`--suite quick|full|pilot project|single`), saving paired CSV and JSON summaries (including `load_s` and `peak_vram_mib`) under ignored `local/parallel/`.
- [`benchmarks/taskboard/`](../benchmarks/taskboard/README.md) — Reusable end-to-end agentic benchmark project template (`template/`) and setup/verification guide for comparing live T3 Code + OpenCode + ModelRelay multi-thread runs across versions (`v3.3` baseline recorded).

## Relationship to `modelrelay diagnostics`

- Use **`modelrelay diagnostics`** ([`docs/diagnostics.md`](diagnostics.md)) to measure **live relay workloads** (queueing, profile switching, TTFT, generation stalls, and GPU/PCIe/VRAM samples on real agent traffic).
- Use **`benchmarks/`** only during an exclusive GPU window (with ModelRelay and LM Studio stopped) to evaluate raw engine flags or runtime upgrades.

## Offline tests

```powershell
./tools/test.ps1 -Benchmarks -SkipBuild
# or directly:
python -B benchmarks/tests/prefill_offline.py -v
python -B benchmarks/tests/parallel_compare_offline.py -v
```

## Notes & future direction

The current Python scripts are machine-specific references (targeting local RTX 4090 / Qwen4 GGUF paths). Historical benchmark design notes and recorded runs are archived in [`docs/history/v2-v3-alpha/prefill.md`](history/v2-v3-alpha/prefill.md) and [`docs/history/v2-v3-alpha/parallel-comparison.md`](history/v2-v3-alpha/parallel-comparison.md). A future hardware-agnostic `modelrelay benchmark` module is planned to replace hardcoded paths and model names.
