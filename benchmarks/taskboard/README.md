# Taskboard — End-to-End Agentic Benchmark Suite

A self-contained, zero-dependency Python project suite ([`benchmark-suite.json`](benchmark-suite.json), [`prompt.md`](prompt.md), [`template/`](template/)) for running repeatable end-to-end live tests of ModelRelay across T3 Code, OpenCode, `modelrelay mcp`, and LM Studio — comparing latency, profile transitions, throughput, request counts, and protocol adherence across ModelRelay versions and hardware profiles.

## Baseline contents (`template/`)

- `taskboard/models.py` — `Task` dataclass (`id`, `title`, `status`, `priority`, `tags`, `depends_on`) with JSON serialization and validation.
- `taskboard/store.py` — JSON file-backed `TaskStore` (`load`, `save`, `add`, `get`, `set_status`, `by_id`).
- `taskboard/cli.py` — Basic `argparse` CLI (`add`, `list --status`, `done`).
- `tests/test_taskboard.py` — 2 baseline `unittest` cases (`python -B -m unittest discover -s tests -v`).

## Running via `modelrelay benchmark agentic` (Recommended)

With the relay running (`modelrelay start`), preview or launch the declarative suite directly via [`modelrelay benchmark`](../../docs/benchmarks.md):

```powershell
# Preview workspace setup, prompt rendering, and assertions (dry run)
.\modelrelay.exe benchmark agentic --suite benchmarks/taskboard --driver guided

# Run in guided host mode (stages disposable Git workspace, installs skills/local MCP,
# starts diagnostics, prints the rendered prompt, watches batches/<hash>/current.json,
# verifies checks + clean Git + zero permits/worktrees, exports diagnostics, and cleans up)
.\modelrelay.exe benchmark agentic --suite benchmarks/taskboard --driver guided --run
```

Pass `--driver cli --run` for unattended headless agent CLI execution, or launch from the Tray UI's **Benchmarks → Agentic** tab.

## Manual disposable setup (alternative)

If you prefer staging a disposable run manually:

1. **Copy the template into an ignored disposable folder and initialize Git:**
   ```powershell
   $dest = ".\local\pilot-taskboard"
   if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
   Copy-Item -Recurse ".\benchmarks\taskboard\template" $dest
   git -C $dest init -b main
   git -C $dest config user.name "ModelRelay Pilot"
   git -C $dest config user.email "pilot@local"
   ```

2. **Install role skills and (optionally) project-local MCP config:**
   - If your global `~/.config/opencode/opencode.json` already registers `mcp.servers.modelrelay`, you only need to install skills.
   - To test a staged `modelrelay.exe` without touching global `~/.config/opencode/opencode.json`, also install a project-local `opencode.json`:
   ```powershell
   $mr = ".\local\operator\modelrelay.exe" # or staged candidate
   & $mr provider install opencode --target mcp --config "$dest\opencode.json"
   & $mr skills install $dest --binding t3-code
   git -C $dest add -A
   git -C $dest commit -m "Initial taskboard benchmark baseline"
   ```

3. **Start ModelRelay from a desktop terminal (or tray) and enable diagnostics:**
   ```powershell
   & $mr doctor
   & $mr start
   & $mr diagnostics start detailed
   ```

4. **Register `$dest` as a project in T3 Code** (default model: `opencode` / `modelrelay/architect`) and launch a top-level Architect thread using [`prompt.md`](prompt.md) with `{{version}}`, `{{dest}}`, and `{{permit_dir}}` filled in.

5. **Verify, export diagnostics, and clean up:**
   ```powershell
   git -C $dest status -sb
   Push-Location $dest; python -B -m unittest discover -s tests -v; Pop-Location

   & $mr diagnostics stop
   Start-Sleep -Milliseconds 300
   & $mr diagnostics export
   & $mr diagnostics report "$env:LOCALAPPDATA\ModelRelay\diagnostics-v1\session-0.export.jsonl"

   & $mr stop
   Remove-Item -Recurse -Force $dest
   ```

## Recorded reference baselines (RTX 4090, `qwen4-35b-a3b`, OpenCode `v2.6.7`, T3 Code)

| Version | Date | Threads | Requests | Transitions / Reloads / Short switches | Duration | Queue | Architect (`524K`) med TTFT / gen | Developer med TTFT / gen | Result |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **`v3.3`** (historical debug build, `session-7.jsonl`) | 2026-12-23 | 6 (1 Arch + 1 Coord + 4 Dev) | `107/107` (`0` failed) | `2` / `0` / `0` (`104` reuse) | `1361.2 s` | `7.10 s` | `1,118.9 ms` / `44.8 tok/s` (`19` req) | `767.2 ms` / `65.5 tok/s` (`88` req, `128K`) | `22/22` tests OK, `0` findings, `0` leftover permits |
