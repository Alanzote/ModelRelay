# ModelRelay Benchmarks (`modelrelay benchmark`)

ModelRelay includes a hardware-agnostic, vendor-neutral benchmark module (`crates/modelrelay-bench`) exposed through both **`modelrelay benchmark`** CLI subcommands (zero GUI dependencies) and the 5th **Benchmarks** tab in `modelrelay-tray` (`modelrelay-ui`).

## Execution Modes

1. **Backend-plugin lifecycle mode (default, universal):** Drives any pinned backend plugin's standard lifecycle (`operator_begin`, `snapshot`, `qualify_load`, `qualify_unload`) and sends deterministic synthetic traffic over loopback `/v1/chat/completions` (`stream: true`, `include_usage: true`). Fails closed if the relay daemon is running or if any foreign model is already resident (never evicts unrelated models).
2. **Raw-engine mode (optional, capability-gated `raw_engine_benchmark`):** Backend plugins advertising `"raw_engine_benchmark"` (such as `lmstudio-backend`, excluded from `lmstudio-observer`) discover installed local engine runtimes and GGUF models dynamically (read-only settings/folders or explicit `--runtime-dir` / `--model-path`, never private DBs), translate canonical backend `settings` JSON into isolated engine CLI flags, verify loaded CUDA DLLs on Windows, and return an ephemeral loopback URL plus optional `exact_token_eval` (`/tokenize` + `/completion`) support. Requires an exclusive idle GPU window (no active relay or conflicting local GPU engine processes).
3. **Agentic end-to-end suite mode (`agentic`):** Runs declarative `benchmark-suite.json` (`schema: 1`) manifests (see [`benchmarks/README.md`](../benchmarks/README.md) for [`taskboard`](../benchmarks/taskboard/README.md), [`rust-wirelog`](../benchmarks/rust-wirelog/README.md), and [`re-binary`](../benchmarks/re-binary/README.md) in both CLI and MCP-assisted modes) inside an isolated disposable Git workspace with project-local skills/MCP, live relay diagnostics capture, independent workspace and hidden-oracle check verification (`{{suite_dir}}` / `{{dest}}` arg expansion), clean-Git/zero-permit/zero-worktree assertions, and automatic cleanup. Supports **Guided Host Session** (`--driver guided`, watching `batches/<hash>/current.json` with zero private T3 APIs) and **Unattended Agent CLI** (`--driver cli`).

## CLI Quick Reference

Use `--run` to execute a previewed benchmark or matrix. The explicit `stage` and `finalize` commands act immediately.

```powershell
# Discover host/GPU sensors, backend capabilities, installed runtimes, and local models
modelrelay benchmark discover

# Benchmark configured profiles in config/relay.json via the pinned backend plugin
modelrelay benchmark verify --suite quick --run

# Compare cold/warm prompt prefill across installed raw-engine runtimes
modelrelay benchmark prefill --run

# Sweep contexts, parallel slots, and arbitrary backend settings (CLI flags or --spec file.json)
modelrelay benchmark sweep --engine raw --profile developer --context 131072,196608 --slots 2 --set llm.load.speculativeDecoding.draftMtp=false,true --run

# Measure unload/load transition latency between configured profiles
modelrelay benchmark switch --profiles architect,developer --run

# Run a declarative agentic end-to-end suite against the live relay
modelrelay benchmark agentic --suite benchmarks/taskboard --driver guided --run
modelrelay benchmark agentic --suite benchmarks/rust-wirelog --driver guided --run
modelrelay benchmark agentic --suite benchmarks/re-binary --driver guided --run
modelrelay benchmark agentic --suite benchmarks/re-binary/benchmark-suite-mcp.json --driver guided --run

# Inspect saved runs, manage named baselines, and compare with optional regression gating
modelrelay benchmark list
modelrelay benchmark report <run-id> --goal balanced
modelrelay benchmark baseline set main-base <run-id>
modelrelay benchmark compare main-base <candidate-run-id> --fail-on-regression 5

# Promote a passing winner into config/relay.json + config/pins.json transactionally
modelrelay benchmark promote <run-id> --profile developer
```

## Staged runs and matrices

Use trusted suite manifests and independent checks that emit only content-free
verification results. Check stdout and stderr go directly to local
`check-<name>.log` files. Keep credentials, prompts, responses, tool arguments
and permits out of checks and MCP configuration. Never publish a staged directory.

```sh
modelrelay preset use compact
modelrelay benchmark stage --suite benchmarks/taskboard --preset compact --merge-mcp extra.json --json
# Open workspace_dir in the native host and use rendered-prompt.md from run_dir.
modelrelay benchmark finalize <run-id> --json
modelrelay preset reset
```

Select the arm while idle. Stage verifies the active selection, starts detailed
diagnostics and writes a fresh Git baseline, prompt and stage state. Rebuild and explicitly pin a provider with the `project_config` capability
before staging. The provider renders exact context, input and output limits in workspace/opencode.json.
Optional `--merge-mcp` imports only `mcp.servers` from a local JSON file.
Duplicate and reserved server names fail closed. The source and global provider
configuration remain unchanged. Use a new directory for `--out` and pass that
directory to finalize. Always finalize once the agent has settled, including
after a failed attempt. Delete temporary host project registrations on both
success and failure, preserving the files on disk.

Finalize seals diagnostics, runs the independent checks and evaluates assertions.
Read `summary.agentic.passed` in JSON. Successful runs remove workspace and permits.
Failures preserve them for investigation. Override with `--keep-workspace` or
`--clean-always`. Summaries, check logs and exported diagnostics remain in the run
directory. The same options apply to `agentic --run` and `matrix --run`.

```sh
modelrelay benchmark matrix --presets compact,wide --suites benchmarks/taskboard,benchmarks/rust-wirelog --driver cli
modelrelay benchmark matrix --presets compact,wide --suites benchmarks/taskboard,benchmarks/rust-wirelog --driver cli --run
```

Preview validates every arm and suite without writes. Execution runs one cell at
a time, switches the running daemon only when idle and attempts to restore the
initial selection on completion, error or Ctrl+C. Verify the daemon if restoration
fails. Inspect `matrix-summary.json` and `matrix-summary.csv` under the matrix
directory. Missing measurements stay blank and unfinished cells show NOT RUN.
Reserve `--skip-relay-check` for offline stub agents without a live relay.

For operator guidance run `modelrelay skills plan --global --benchmark` and then
`modelrelay skills install --global --benchmark`. Use the same flags for status,
update, uninstall and rollback. The default target is `~/.agents/skills`.
`MODELRELAY_GLOBAL_SKILLS_DIR` selects an absolute alternative. To include the
operator alongside the three project roles use `skills install <project>
--include-benchmark` or `skills update <project> --include-benchmark`.

## Calibrate a profile

Use a configured, pinned backend with `profile_calibration`. Preview first. Stop the relay and reserve exclusive access to an empty backend before running.

```sh
modelrelay benchmark calibrate --model sample/model --profile-id compact --context 8192 --json
modelrelay benchmark calibrate --model sample/model --profile-id compact --context 8192 --run
modelrelay benchmark calibrate --model sample/model --profile-id compact --context 8192 --run --apply
```

- Preview checks the manifest and shows the proposed settings and add/update actions without spawning a plugin or writing files. Use `--install-dir` to select an installation and `--backend` to check its configured backend ID.
- `--run` performs one load, reads the effective settings and verifies unload. It sends no inference request. The reply includes the resolved key, canonical settings and load time. Only measurement metadata goes into `benchmarks/calibrate-*/calibration.json`.
- Repeat `--set KEY=VAL` for backend overrides. Dots stay in the key. Values accept JSON or plain strings. For LM Studio, load fields such as `--set llm.load.llama.tryMmap=true` are sent as overrides. Prediction fields are assertions against shared defaults. Use an exact downloaded key or a unique prefix or suffix. Multiple slots require `--slots 2 --unified-kv` or another supported slot count.
- `--model-id` defaults to the existing profile's model ID or the new profile ID. Choose a fresh ID to change a shared model key for one profile. Routes and roles stay unchanged.
- `--run --apply` validates the proposed configuration and prints a unified diff to stderr. Type `APPLY` to commit both config files with a timestamped backup and the standard one-step config rollback. Each run measures afresh. With `--json`, stdout remains machine-readable.

## Artifacts, Guardrails & Promotion

- **Content-free run bundles (`<install_dir>/benchmarks/<run-id>/`, outside Git):** Each run writes `plan.json` (`schema: 1`), incrementally appends `trials.jsonl` (preserving partial results on `Ctrl+C` or UI Cancel), and emits `summary.json` + `summary.csv`.
- **VRAM / WDDM spill guardrail:** Uses `modelrelay-monitor` (native NVML + CPU/RAM on Windows with zero `nvidia-smi` subprocesses; degrades cleanly on non-NVIDIA/headless hosts). Candidates falling below configurable free VRAM headroom (default `>= 1,024 MiB` or `5%` total VRAM) or exhibiting sustained PCIe RX traffic alongside a decode cliff are tagged `spill_risk` and excluded from automatic promotion recommendations.
- **Transactional promotion (`promote`):** Routes updates through `modelrelay-ops::config_mgr` (backend `validate` RPC, unified diff preview, linked route `input_limit`/`output_cap` validation, stopped-relay guard, explicit `APPLY` / 2-click UI confirmation, timestamped backup, and 1-step rollback), surfacing a non-destructive advisory if managed provider configs (e.g., `opencode`) should be refreshed with `modelrelay provider update`.

## Relationship to `modelrelay diagnostics`

- Use **`modelrelay diagnostics`** ([`docs/diagnostics.md`](diagnostics.md)) to observe real agent traffic on a running relay.
- Use **`modelrelay benchmark`** to tune hardware profiles, compare engine runtimes, verify switches, or run repeatable agentic suites.
- The legacy machine-specific Python harnesses (`benchmarks/prefill.py` and `benchmarks/parallel_compare.py`) were retired after live RTX 4090 / LM Studio `0.4.31+1` / `llama.cpp 2.90.0` parity verification passed; [`benchmarks/taskboard/`](../benchmarks/taskboard/README.md) remains as the first wired declarative agentic suite (`benchmark-suite.json`).

## Offline Verification

```powershell
# Full workspace + plugin + offline acceptance suite (includes modelrelay-bench tests and tests/offline/benchmark_cli.py)
python -B tools/test.py
```
