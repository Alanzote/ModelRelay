# Changelog

All notable changes to ModelRelay are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and ModelRelay adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html) as specified in [docs/versioning.md](docs/versioning.md).

> **Version reset note:** Prior internal development iterations (`v1`, `v2`, `v3-alpha`, and `v3.1`–`v3.4`) were pre-release milestones archived verbatim in [docs/history/](docs/history/README.md). Starting with `0.1.0`, workspace binaries, first-party plugins, schemas, and skill bundles follow one unified production versioning contract.

## [Unreleased]

### Changed
- Reset ModelRelay to unified SemVer **`0.1.0`** across all 12 lockstep workspace crates (`[workspace.package].version` and `modelrelay-plugin-sdk`) and independent **`0.1.0`** SemVer per first-party plugin (`lmstudio-backend`, `opencode-provider`, `t3-code`).
- Added compile-time SemVer 2.0.0 build metadata (`0.1.0` on exact clean `v0.1.0` tag; `0.1.0+g<shortsha>[.dirty]` otherwise) surfaced across CLI `--version`, Tray UI, HTTP `/status`, named-pipe `control::Status`, MCP `initialize.serverInfo.version`, structured JSONL startup logs, `modelrelay doctor`, and diagnostics headers, while keeping Windows PE `FileVersion`/`ProductVersion` and rendered `SKILL.md` / `READY` headers on clean `X.Y.Z`.
- Added required strict SemVer `"version"` to `plugin.json` manifests (validated by `modelrelay-plugin-sdk`, keeping `HelloReply.version: u32` purely protocol v1), embedded Windows PE `VERSIONINFO` resources in first-party plugin `.exe` binaries, and surfaced plugin versions in `Settings -> Plugins & Pins`, `modelrelay doctor`, and structured operator logs.
- Standardized MCP plan/batch schemas and skill manifests on integer `schema: 1` (removing `"v3-alpha"`, `channel: "preview"`, `generation: 3`, and legacy `Record.v31`), replaced hardcoded `v3.4` strings in `plugins/t3-code` and `modelrelay-mcp` with dynamic `{{version}}` / `modelrelay_skills::VERSION` injection, and renamed the default external batch store folder from `agent-v3` to `batches`.
- Added permanent external batch-store migration script [`tools/migrate_agent_v3_store.py`](tools/migrate_agent_v3_store.py) (with dry-run preview, integrity verification, and offline MCP parity tests), version management & drift-check helper [`tools/version.ps1`](tools/version.ps1), and capability-based test suite names.
- Archived `docs/v34-plan.md` into [`docs/history/v34-plan.md`](docs/history/v34-plan.md) and documented the versioning scheme in [`docs/versioning.md`](docs/versioning.md).

## [0.1.0] — Pre-1.0 Baseline

First unified pre-1.0 baseline consolidating the Rust workspace (`modelrelay.exe` CLI + `modelrelay mcp` stdio server + standalone `modelrelay-tray.exe` `egui` companion), independently compiled out-of-process first-party plugins (`lmstudio-backend`, `opencode-provider`, `t3-code`), same-profile concurrency (`max_parallel`), worktree-isolated parallel writers, extensible two-layer `.modelrelay/project.json` project settings, structured JSONL operator logs, and opt-in content-free local diagnostics.
