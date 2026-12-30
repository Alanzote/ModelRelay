# Contributing to ModelRelay

Thank you for your interest in contributing to ModelRelay!

## Prerequisites

- **Rust 1.89+** (2024 edition) with `rustfmt` and `clippy`
- **Python 3.9+** (for `tools/test.py`, `tools/version.py`, and `tests/offline/`)
- **Windows SDK resource compiler (`rc.exe`)** when building on Windows 10/11 x64 (included with Visual Studio Build Tools / Windows SDK)
- **Git**

## Quick Verification Workflow

All default regression checks run offline against synthetic loopback peers and disposable directories under ignored `local/` without touching live backends or user application configs:

```bash
# Full check: rustfmt, clippy (-D warnings), Rust unit/integration tests across the
# workspace and all 4 standalone plugin/fixture manifests, zero-GUI CLI dep check,
# version consistency check, Windows PE resource check (on Windows), and all 14 offline suites
python -B tools/test.py

# Use a pre-warmed local Cargo cache without network access
python -B tools/test.py --offline

# Re-run Python offline suites without rebuilding Rust targets
python -B tools/test.py --skip-build
```

On Windows, optional desktop/tray and OpenCode suites can also be run from an interactive, job-free desktop terminal (see [TESTING.md](TESTING.md) for isolation rules):

```bash
python -B tools/test.py --desktop --tray --lifetime
python -B tools/test.py --opencode
```

## Architectural Invariants

Please preserve these core invariants in every pull request:

1. **Zero vendor/model/platform hardcoding in core and UI:** `crates/modelrelay-core`, `crates/modelrelay-ops`, `crates/modelrelay-ui`, `crates/modelrelay-skills`, `crates/modelrelay-cli`, and `crates/modelrelay-bench` must remain vendor-neutral. Vendor-specific logic belongs in independently compiled plugins under `plugins/` communicating strictly through [`modelrelay-plugin-sdk`](crates/modelrelay-plugin-sdk/).
2. **Zero GUI dependencies in the headless CLI:** `modelrelay-cli` (`modelrelay.exe`) must never pull in `egui`, `winit`, `glow`, `rfd`, `modelrelay-tray`, or `modelrelay-ui` (enforced automatically by `tools/test.py`).
3. **Typed wire contracts:** Production IPC, HTTP status/error responses, JSONL logs, diagnostics, MCP payloads, and plugin RPCs use typed `serde` structs rather than ad-hoc JSON maps.
4. **Fail-closed safety:** Never silently drop configuration constraints, evict unrelated models, kill external processes indiscriminately, touch private application databases, or weaken security/path/symlink checks.
5. **Content-free logs and telemetry:** Never write prompts, responses, reasoning, tool arguments, permits, or credentials to logs, error messages, diagnostics, or benchmark bundles.
6. **Lean dependencies & committed lockfiles:** Keep external dependencies minimal, maintain `Cargo.lock` and plugin lockfiles cleanly, and keep formatting (`cargo fmt`) and strict Clippy (`-D warnings`) warning-free.
7. **Versioning discipline:** Follow [docs/versioning.md](docs/versioning.md) and ensure `python -B tools/version.py check` passes.

## Where to Contribute

- **New backend or platform plugins:** See the [Plugin Development Guide](docs/plugin-development.md) and [Architecture & Contracts](docs/architecture.md).
- **Linux and macOS adapters:** See the [Porting Guide](docs/porting.md) for the exact OS abstraction seams (`modelrelay-core::platform`, `AutostartBackend`, `Monitor`, `modelrelay-tray-platform`).
- **Bug fixes, UX, benchmarks, and docs:** Check [docs/roadmap.md](docs/roadmap.md) and open an issue before starting large architectural changes so we can align on design early.

## Pull Request Process

1. Fork the repository and create a focused branch from `main`.
2. Add or update automated tests covering your change (never weaken existing acceptance tests).
3. Run `python -B tools/test.py` and confirm `git diff --check` is clean.
4. Update relevant living documentation under `docs/` and add a concise fragment file under [`docs/changelog.d/`](docs/changelog.d/README.md) (`<slug>.<added|changed|fixed|deprecated|removed|security>.md`) for user-visible changes instead of editing [CHANGELOG.md](CHANGELOG.md) directly.
5. Open a pull request describing the motivation, changes, and exact verification commands you ran (clearly distinguishing directly measured checks from anything not run).
6. Once merged, same-repository PR branches are automatically deleted by [`.github/workflows/cleanup-merged-branch.yml`](.github/workflows/cleanup-merged-branch.yml) (unless another open PR targets the branch or new commits were pushed after merge); prune your local tracking refs with `git fetch --prune` and remove the merged local branch.

## Licensing of Contributions

By submitting a contribution to ModelRelay, you agree that your contribution will be dual-licensed under the [MIT License](LICENSE-MIT) and the [Apache License, Version 2.0](LICENSE-APACHE), as described in Apache-2.0 Section 5, without any additional terms or conditions.

## Code of Conduct

Participation in this project is governed by the [Code of Conduct](CODE_OF_CONDUCT.md).
