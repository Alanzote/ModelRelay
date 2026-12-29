# Testing ModelRelay

All routine verification runs completely offline against synthetic loopback peers and disposable temporary directories under ignored `local/`. Live backend inference, operator deployments, and application configuration edits are never part of the default test runner and require explicit separate approval.

## Unified cross-platform test runner (`tools/test.py`)

From the repository root (with Rust 1.89+ / 2024 edition, `rustfmt`, `clippy`, Python 3.9+, and on Windows the Windows SDK resource compiler `rc.exe`):

```bash
# Default offline regression: Rust fmt, strict clippy, Rust tests across workspace + all 4
# independent plugin/fixture crates, builds, zero-GUI CLI dep check, version drift check,
# Windows PE resource checks (on Windows), and all 14 suites in tests/offline/
python -B tools/test.py

# Restrict Cargo to a pre-warmed local cache (no network access)
python -B tools/test.py --offline

# Iterate on Python suites without rebuilding Rust targets
python -B tools/test.py --skip-build

# Include isolated-control Windows desktop suites (run from a job-free Windows desktop terminal)
python -B tools/test.py --desktop
python -B tools/test.py --desktop --tray --lifetime

# Include opt-in OpenCode binary suites (requires pinned local OpenCode 2.7.0 executable)
python -B tools/test.py --opencode
```

## Test layout

| Location | Purpose & requirements | Suites |
| --- | --- | --- |
| [`crates/modelrelay-cli/tests/acceptance.rs`](crates/modelrelay-cli/tests/acceptance.rs) | Rust integration & headless tests for plugin discovery, manifest/SHA pinning, `modelrelay plugins` CLI, mock lifecycle recovery, shared `modelrelay-ops`, `modelrelay-bench`, and headless `egui` UI render passes (`cargo test --workspace --locked`). | 10 CLI acceptance tests + unit/integration suites across `modelrelay-bench`, `modelrelay-core`, `modelrelay-ops`, `modelrelay-cli`, `modelrelay-tray-platform`, `modelrelay-ui` (including `tests/headless_ui.rs` + vendor-neutrality check), `modelrelay-mcp`, `modelrelay-skills`, `modelrelay-monitor-windows`, `mock-backend`, `lmstudio-backend`, `opencode-provider`, and `t3-code` |
| [`tests/offline/`](tests/offline/) | Fast, deterministic offline suites with zero live dependencies. Run by default in `python -B tools/test.py`. | `windows_resources.ps1` (Windows only), `simulation.py`, `native_inspection.py`, `native_routing.py`, `supervised.py`, `http_cancel.py`, `cold_catalog.py`, `diagnostics.py`, `skills_cli.py`, `autostart_cli.py`, `mcp_contract.py`, `provider_and_mcp_acceptance.py`, `worktree_acceptance.py`, `benchmark_cli.py`, `migrate_agent_v3_store_test.py` |
| [`tests/desktop/`](tests/desktop/) | Windows control-pipe, deadline, 2-slot concurrency, desktop launch/shutdown, job breakaway, and interactive tray suites. Run via `python -B tools/test.py --desktop` from a job-free Windows desktop terminal so control pipes are isolated from any running production operator. | `isolated_controls.py`, `operator_cli.py`, `live_cli.py`, `operator_deadlines.py`, `concurrency.py`, `desktop_windows.py`, `launcher_lifetime.py`, `tray_windows.py` |
| [`tests/opencode/`](tests/opencode/) | Opt-in tests exercising the pinned local OpenCode 2.7.0 binary in a temporary `APPDATA`/`HOME` against a private synthetic proxy. | `opencode_compat.py`, `opencode_roles.py` |
| [`tests/fixtures/`](tests/fixtures/) | Consolidated test fixtures (not standalone test suites). | `mock-backend/` (incl. `bench-backend`), `skills-pilot/`, `http_request.rs`, `supervised_peer.py`, `opencode_peer.py`, `desktop_fixture.rs` |

## What each offline suite verifies

- **`windows_resources.ps1` (Windows) & `python -B tools/version.py check`:** Enforces workspace/SDK/plugin SemVer consistency and zero legacy version identifiers on all OSes, then on Windows reads PE `VERSIONINFO` metadata on `modelrelay.exe`, `modelrelay-tray.exe`, and first-party plugin executables (`lmstudio-backend.exe`, `lmstudio-observer.exe`, `opencode-provider.exe`, `t3-code.exe`), 9 shell icon sizes on CLI + tray, and 5 distinct tray state icons at 7 sizes on `modelrelay-tray.exe` without launching any executable. `tools/test.py` also verifies `cargo tree -p modelrelay-cli --offline` links zero GUI/tray crates. For Windows release builds, run `./tests/offline/windows_resources.ps1 -Directory target/release`. Regenerate checked-in ICO files with `python -B tools/render_windows_icon.py`.
- **`simulation.py`:** Mock backend routing, 8 MiB request-size limits, SSE/tool/reasoning byte preservation, queue bounds, and process-interruption recovery.
- **`native_inspection.py` / `native_routing.py`:** Read-only `lmstudio-observer` WebSocket inspection, 40-field profile validation, and integrated routing via `--example lmstudio-fixture`.
- **`supervised.py` / `http_cancel.py` / `cold_catalog.py`:** Supervised `lmstudio-backend` (`lifecycle` + `http_cancel` capabilities) qualification peer, admission/expiry, stream fidelity, cancellation (`qualify_wait_idle` multi-poll, pre-start confirmation dwell, fail-closed timeout/drift, observer exclusion), cold catalog polling, and 19/41 128K/2 profile admission. End-to-end loopback proxy/scheduler abort tests live in `crates/modelrelay-core/tests/http_cancel_acceptance.rs`.
- **`diagnostics.py`:** Opt-in `standard`/`detailed` capture, content-free sentinel redaction, storage faults, slot rotation, export byte equality, and offline `diagnostics report` (text & `--json`).
- **`skills_cli.py`:** Pluggable role skill transactions (`--binding t3-code` + `opencode` provider layout), `plan`/`status`/`install`/`update`/`uninstall`/`rollback`, prior receipt upgrade/rollback, active-batch guard refusal, and drift/conflict/hardlink/junction/pending/pin-tamper refusal.
- **`autostart_cli.py`:** Strictly read-only CLI contract verification for `modelrelay autostart` / `startup` (`status`, `status --json`, `plan`, and `doctor` login-companion line) without mutating real `HKCU\...\Run` (live isolated-scratch-subkey Windows Registry lifecycle tests run inside `modelrelay-ops`).
- **`mcp_contract.py`:** Full `modelrelay mcp` workflow contract: dependency gates (`committed`/`verified`), atomic `next: true` settlement chaining, `predicates`, `unchanged`, `previewPaths` patches, protected-file & post-submission & read-only reverted-write drift detection, `accept_settled`, corrupt-state checksum detection, concurrent `owner.lock` serialization, and `short_residency_switches` telemetry.
- **`provider_and_mcp_acceptance.py`:** End-to-end acceptance across MCP stdio framing (newline + `Content-Length`), role scoping (`--role`), multi-project roots, 2-slot wave reservation (`maxConcurrentWriters = 2` on verified `max_parallel = 2`), permit/redaction boundaries, `lmstudio-backend`/`lmstudio-observer`/`lmstudio-fixture` manifest & capability verification, transactional OpenCode `provider` plugin (`providers.modelrelay` + `mcp.servers.modelrelay`) + isolated local OpenCode binary config validation, and synthetic custom `provider` + `skill_binding` plugins proving zero core hardcoding.
- **`worktree_acceptance.py`:** Independent acceptance across Architect-only `mr_close(action: "amend_scope")` (workspaces and file operations, `revalidate` + `resume` modes) + negative gates, Coordinator-hash mix-up pre-reservation refusal + Coordinator-owned `mr_activate_wave(action: "replace_pre_ready")`, 3-role skill receipt lookup + `mr_status.researchRouting` + `mr_plan.workflow` + cloud-assist `override`, validate-all-before-mutate multi-blocker diagnostics across all 7 tools (including non-blocking `mr_settle` retries), worktree-isolated parallel writers (Wave 1 clean HEAD + shared `generated` workspace + Wave 2 `sync_worktree` + `cleanup_worktree` + `reader_active` + `post_submission_drift` + worktree `amend_scope`), and `modelrelay logs` CLI filtering/tail/malformed/size-bound enforcement.
- **`benchmark_cli.py`:** End-to-end offline acceptance for `modelrelay benchmark` (`discover`, preview-by-default vs. `--run`, `verify`, `sweep` backend & `raw` modes against `bench-backend`, `switch`, `report`, `baseline`, `compare --fail-on-regression`, and transactional `promote` preview/apply/rollback).
- **`migrate_agent_v3_store_test.py`:** Unit and end-to-end `modelrelay.exe mcp` parity tests for [`tools/migrate_agent_v3_store.py`](tools/migrate_agent_v3_store.py) (dry-run vs apply, `schema: "v3-alpha"` -> `1`, `v31` removal, `binding`/`amendments.planHash`/outer checksum recomputation, active-batch & tamper refusal).

## Desktop & live testing boundaries

- **Production operator isolation:** Never run `tests/desktop/operator_cli.py` or `live_cli.py` directly while a production operator is running on the desktop; always run them through `tests/desktop/isolated_controls.py` (or `python -B tools/test.py --desktop`), which builds a disposable copy with a unique control pipe namespace while keeping all authentication checks intact.
- **Windows job breakaway:** Nested development shells with restrictive job objects block positive background-launch tests (`operator_deadlines`, `concurrency`, `live_cli`, `desktop_windows`, `launcher_lifetime`). Run `-Desktop` from a normal interactive Windows desktop terminal; never relax job-membership checks.
- **Interactive tray (`-Tray`):** Close any running production tray before running `-Tray`, and do not interact with the test desktop while synthetic menus/dialogs are exercised.
- **Live runs & evidence rules:** Live LM Studio qualification, standalone engine benchmarks ([`docs/benchmarks.md`](docs/benchmarks.md)), release deployments, and project skill upgrades require explicit approval and an exclusive idle window. Reports must distinguish directly measured results, user reports, proposals, and `NOT RUN`, and must never log prompts, outputs, tool arguments, or credentials.

Historical M1–M4 and v2.x testing procedures are preserved under [`docs/history/`](docs/history/README.md).
