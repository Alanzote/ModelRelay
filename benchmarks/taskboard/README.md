# Taskboard — End-to-End Agentic Benchmark Template

A self-contained, zero-dependency Python project template (`template/`) for running repeatable end-to-end live tests of ModelRelay across T3 Code, OpenCode, `modelrelay mcp`, and LM Studio (comparing latency, profile transitions, throughput, request counts, and protocol adherence across ModelRelay versions such as `v3.3` vs. `v3.4`).

## Baseline contents (`template/`)

- `taskboard/models.py` — `Task` dataclass (`id`, `title`, `status`, `priority`, `tags`, `depends_on`) with JSON serialization and validation.
- `taskboard/store.py` — JSON file-backed `TaskStore` (`load`, `save`, `add`, `get`, `set_status`, `by_id`).
- `taskboard/cli.py` — Basic `argparse` CLI (`add`, `list --status`, `done`).
- `tests/test_taskboard.py` — 2 baseline `unittest` cases (`python -B -m unittest discover -s tests -v`).

## How to set up a disposable test run

1. **Copy the template into an ignored disposable folder and initialize Git:**
   ```powershell
   $dest = "<repo-root>\local\pilot-taskboard"
   if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
   Copy-Item -Recurse "<repo-root>\benchmarks\taskboard\template" $dest
   git -C $dest init -b main
   git -C $dest config user.name "ModelRelay Pilot"
   git -C $dest config user.email "pilot@local"
   ```

2. **Install role skills and (optionally) project-local MCP config:**
   - If your global `~/.config/opencode/opencode.json` already registers `mcp.servers.modelrelay`, you only need to install skills.
   - To test a staged `modelrelay.exe` without touching global `~/.config/opencode/opencode.json`, also install a project-local `opencode.json`:
   ```powershell
   $mr = "<repo-root>\local\operator\modelrelay.exe" # or staged candidate
   & $mr provider install opencode --target mcp --config "$dest\opencode.json"
   & $mr skills install $dest --binding t3-opencode
   git -C $dest add -A
   git -C $dest commit -m "Initial taskboard benchmark baseline"
   ```

3. **Start ModelRelay from a desktop terminal (or tray) and enable diagnostics:**
   ```powershell
   & $mr doctor
   & $mr start
   & $mr diagnostics start
   ```

4. **Register `$dest` as a project in T3 Code** (default model: `opencode` / `modelrelay/architect`) and launch a top-level Architect thread with the benchmark prompt below.

## Standard benchmark prompt (Batch `B1`)

```text
Follow the ModelRelay v3.3 Architect workflow on this project (`<DEST>`):

1. Load skill `modelrelay-architect`, verify its SHA-256 and `ModelRelay v3.3` header, and emit `READY Architect v3.3`.
2. Run preflight (`mr_status`, clean Git baseline check, inspect `taskboard/` and `tests/`).
3. Validate (`validate_only: true`) and freeze (`validate_only: false`) a multi-task batch `B1` via `mr_plan` to implement the following features:
   - **Read-only audit (`T1`, `readOnly: true`):** inspect `taskboard/models.py`, `taskboard/store.py`, `taskboard/cli.py`, and `tests/test_taskboard.py`, run `python -B -m unittest discover -s tests -v`, and report the exact integration points (using `python -B` so no `__pycache__` files are created).
   - **Dependency graph module (`taskboard/graph.py`):** implement `CycleError(ValueError)`, `topological_order(tasks)` (deterministic Kahn/DFS order raising `CycleError` on cycles and `KeyError` on unknown dependency IDs), and `ready_tasks(tasks)` (returns `"todo"` tasks whose dependencies are all `"done"`, sorted by priority `high > medium > low` then `id`).
   - **Store & CLI enhancements (`taskboard/store.py`, `taskboard/cli.py`):** add `--priority`, `--tag`, and `--json` flags to `list`, add a `ready` subcommand (with `--priority`, `--tag`, `--json`) using `taskboard.graph.ready_tasks`, and ensure `CycleError`/`KeyError`/`ValueError` print a concise error to stderr and exit non-zero cleanly.
   - **Test coverage (`tests/test_graph.py`, `tests/test_cli.py`):** add comprehensive unit and CLI tests covering linear & diamond DAGs, cycles, unknown dependencies, `ready` ordering/filtering, `--json` output, and error exit codes. (Put `Run python -B -m unittest discover -s tests -v` in task `facts`.)
4. Dispatch batch `B1` through one **Implementation Coordinator** (`modelrelay-coordinator` on `modelrelay/developer`) so all implementation waves run through the Coordinator → Developer delegation tree (using a private `permit_dir` outside the repo/store, e.g., `<repo-root>\local\pilot-permits`).
5. Once the Coordinator returns `DONE`, perform full independent Architect review (`mr_review`, inspect `git diff`, independently run `python -B -m unittest discover -s tests -v`), close batch `B1` via `mr_close` (`action: "accept"` with explicit attestations) BEFORE committing, and commit cleanly on `main`.
```

## Post-run verification & cleanup

```powershell
# 1. Verify repository & tests independently
git -C $dest status -sb
git -C $dest log --oneline -n 3
Push-Location $dest; python -B -m unittest discover -s tests -v; Pop-Location

# 2. Seal & report relay diagnostics
& $mr diagnostics stop
Start-Sleep -Milliseconds 300
& $mr diagnostics export
& $mr diagnostics report <exported-session.jsonl>

# 3. Stop relay & remove disposable folder (and remove project from T3 Code)
& $mr stop
Remove-Item -Recurse -Force $dest
```

## Recorded reference baselines (RTX 4090, `qwen4-35b-a3b`, OpenCode `v2.6.7`, T3 Code)

| Version | Date | Threads | Requests | Transitions / Reloads / Short switches | Duration | Queue | Architect (`524K`) med TTFT / gen | Developer (`128K`) med TTFT / gen | Result |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **`v3.3`** (debug build, `session-7.jsonl`) | 2026-12-23 | 6 (1 Arch + 1 Coord + 4 Dev) | `107/107` (`0` failed) | `2` / `0` / `0` (`104` reuse) | `1361.2 s` | `7.10 s` | `1,118.9 ms` / `44.8 tok/s` (`19` req) | `767.2 ms` / `65.5 tok/s` (`88` req) | `22/22` tests OK, `0` findings, `0` leftover permits |
