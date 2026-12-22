# Testing ModelRelay

All routine verification runs completely offline against synthetic loopback peers and disposable temporary directories under ignored `local/`. Live backend inference, operator deployments, and application configuration edits are never part of the default test runner and require explicit separate approval.

## Unified test runner (`tools/test.ps1`)

From the Windows repository root (with Rust 2024, `rustfmt`, `clippy`, the Windows SDK resource compiler `rc.exe`, Python 3.9+, and the approved offline Cargo cache):

```powershell
# Default offline regression: Rust fmt, strict clippy, Rust tests, offline builds,
# Windows resource checks, and all 11 deterministic suites in tests/offline/
./tools/test.ps1

# Iterate on Python suites without rebuilding Rust targets
./tools/test.ps1 -SkipBuild

# Include offline benchmark harness tests (benchmarks/tests/)
./tools/test.ps1 -Benchmarks

# Include isolated-control Windows desktop suites (run from a job-free interactive desktop terminal)
./tools/test.ps1 -Desktop
./tools/test.ps1 -Desktop -Tray -Lifetime

# Include opt-in OpenCode binary suites (requires pinned local OpenCode 2.5.1 executable)
./tools/test.ps1 -OpenCode
```

## Test layout

| Location | Purpose & requirements | Suites |
| --- | --- | --- |
| [`tests/acceptance.rs`](tests/acceptance.rs) | Rust integration tests for plugin discovery, manifest/SHA pinning, and mock lifecycle recovery (`cargo test --workspace --offline --locked`). | 9 integration tests (+ unit tests across `modelrelay`, `modelrelay-agent`, `modelrelay-skills`, `modelrelay-windows-monitor`, `mock-backend`, and `lmstudio-backend`) |
| [`tests/offline/`](tests/offline/) | Fast, deterministic offline suites with zero live dependencies. Run by default in `./tools/test.ps1`. | `windows_resources.ps1`, `simulation.py`, `native_inspection.py`, `native_routing.py`, `supervised.py`, `cold_catalog.py`, `diagnostics.py`, `skills_cli.py`, `agent_install.py`, `agent3.py`, `agent31.py`, `agent32.py` |
| [`tests/desktop/`](tests/desktop/) | Windows control-pipe, deadline, 2-slot concurrency, desktop launch/shutdown, job breakaway, and interactive tray suites. Run via `./tools/test.ps1 -Desktop` from a job-free desktop terminal so control pipes are isolated from any running production operator. | `isolated_controls.py`, `operator_cli.py`, `live_cli.py`, `operator_deadlines.py`, `concurrency31.py`, `desktop_windows.py`, `launcher_lifetime.py`, `tray_windows.py` |
| [`tests/opencode/`](tests/opencode/) | Opt-in tests exercising the pinned local OpenCode 2.5.1 binary in a temporary `APPDATA`/`HOME` against a private synthetic proxy. | `opencode_compat.py`, `opencode_roles.py` |
| [`tests/fixtures/`](tests/fixtures/) | Shared synthetic test peers (not standalone test suites). | `supervised_peer.py`, `opencode_peer.py`, `desktop_fixture.rs` |
| [`benchmarks/tests/`](benchmarks/tests/) | Offline unit/matrix checks for the standalone `llama-server` benchmark harnesses. | `prefill_offline.py`, `parallel_compare_offline.py` |

## What each offline suite verifies

- **`windows_resources.ps1`:** Reads `modelrelay.exe` and `modelrelay-tray.exe` version metadata, 9 shell icon sizes, and 5 distinct tray state icons at 7 sizes without launching either executable. For release builds, run `./tests/offline/windows_resources.ps1 -Directory target/release`. Regenerate checked-in ICO files with `python -B tools/render_windows_icon.py`.
- **`simulation.py`:** Mock backend routing, 8 MiB request-size limits, SSE/tool/reasoning byte preservation, queue bounds, and process-interruption recovery.
- **`native_inspection.py` / `native_routing.py`:** Read-only `lmstudio-backend` WebSocket inspection, 40-field profile validation, and integrated routing via `--example native-fixture`.
- **`supervised.py` / `cold_catalog.py`:** Supervised `native-live` qualification peer, admission/expiry, stream fidelity, cancellation, cold catalog polling, and 19/41 128K/2 profile admission.
- **`diagnostics.py`:** Opt-in `standard`/`detailed` capture, content-free sentinel redaction, storage faults, slot rotation, export byte equality, and offline `diagnostics report` (text & `--json`).
- **`skills_cli.py`:** Embedded v3.2 `SKILL.md` hashes and contract clauses, `plan`/`status`/`install`/`update`/`uninstall`/`rollback`, drift/conflict refusal, hardlink/junction/interrupted-state safety.
- **`agent_install.py`:** `modelrelay agent plan|status|install|remove`, SHA-256 receipts, off-`PATH`/shadowing/unowned-file/drift refusal, and interactive `APPLY` confirmation.
- **`agent3.py` / `agent31.py` / `agent32.py`:** `modelrelay-agent` v3.0–v3.2 contract, historical snapshot backward compatibility (compiling commits `a76e137` and `b5566b5` offline), 2-slot mixed/read-only coordination, `--permit-file`, `plan --validate`, `accept-settled`, structured content-free errors, and `short_residency_switches` telemetry.

## Desktop & live testing boundaries

- **Production operator isolation:** Never run `tests/desktop/operator_cli.py` or `live_cli.py` directly while a production operator is running on the desktop; always run them through `tests/desktop/isolated_controls.py` (or `./tools/test.ps1 -Desktop`), which builds a disposable copy with a unique control pipe namespace while keeping all authentication checks intact.
- **Windows job breakaway:** Nested development shells with restrictive job objects block positive background-launch tests (`operator_deadlines`, `concurrency31`, `live_cli`, `desktop_windows`, `launcher_lifetime`). Run `-Desktop` from a normal interactive Windows desktop terminal; never relax job-membership checks.
- **Interactive tray (`-Tray`):** Close any running production tray before running `-Tray`, and do not interact with the test desktop while synthetic menus/dialogs are exercised.
- **Live runs & evidence rules:** Live LM Studio qualification, standalone engine benchmarks ([`docs/benchmarks.md`](docs/benchmarks.md)), release deployments, and project skill upgrades require explicit approval and an exclusive idle window. Reports must distinguish directly measured results, user reports, proposals, and `NOT RUN`, and must never log prompts, outputs, tool arguments, or credentials.

Historical M1–M4 and v2.x testing procedures are preserved under [`docs/history/`](docs/history/README.md).
