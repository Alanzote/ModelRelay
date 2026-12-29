# ModelRelay Documentation

ModelRelay's documentation is organized into **living guides** (describing current `0.1.0+` behavior), **project tracking & release docs**, and the **historical archive** (preserving pre-reset milestones and superseded plans verbatim).

## User & Operator Guides

| Guide | What it covers |
| --- | --- |
| [Operator CLI & Tray](operator-cli.md) | Starting/stopping the background relay, Windows tray & desktop companion (`modelrelay-tray.exe`), optional login startup (`modelrelay autostart`), plugin pinning (`modelrelay plugins`), structured JSONL logs (`modelrelay logs`), disconnect/cancellation handling (`cancel_mode`), timeouts, recovery, and offline simulations. |
| [LM Studio Backend](lmstudio-backend.md) | `lmstudio-backend`, read-only `lmstudio-observer`, and `lmstudio-fixture` plugins; structural validation, live config-drift checks, reference hardware profiles, cold-catalog startup, and desktop/service ownership. |
| [OpenCode & T3 Code Platforms](platforms.md) | `opencode-provider` (`providers.modelrelay`, `mcp.servers.modelrelay`, route limits) and `t3-code` (`skill_binding`, `GuidedManual` MCP setup, route mapping). |
| [Project Skills, Settings & MCP Workflow](skills-and-agent.md) | Pluggable role skills (`modelrelay skills`), two-layer Project Settings (`.modelrelay/project.json` + `modelrelay project`), and the 7-tool stdio JSON-RPC 2.0 `modelrelay mcp` server with worktree-isolated parallel writers. |
| [Same-Profile Concurrency & Switch Grace](concurrency.md) | Opt-in `max_parallel` slots, unified KV budgeting, bounded `switch_grace_ms`, `0 <-> 1` idle/journal boundaries, dual-slot abort barriers (`cancel_mode: "abort"`), and worktree parallel writers. |
| [Local Performance Diagnostics](diagnostics.md) | Opt-in content-free `standard` and `detailed` capture, rotating JSONL storage, export, and offline `modelrelay diagnostics report`. |
| [Hardware-Agnostic Benchmarks](benchmarks.md) | `modelrelay benchmark` (`discover`, `verify`, `prefill`, `sweep`, `switch`, `agentic`, `compare`, `promote`), the Tray UI **Benchmarks** tab, VRAM/WDDM `spill_risk` guardrails, and [`benchmarks/taskboard/`](../benchmarks/taskboard/README.md). |

## Architecture, Versioning & Testing

| Guide | What it covers |
| --- | --- |
| [Architecture & Public Contracts](architecture.md) | System boundaries, virtual Cargo workspace crate layout (`crates/`), plugin SDK & capability routing, proxy/scheduler invariants, and authenticated control plane. |
| [Building a Plugin](plugin-development.md) | Authoring third-party backend, provider, skill-binding, or platform plugins with `modelrelay-plugin-sdk`, `plugin.json`, `hello` negotiation, and SHA-256 pinning. |
| [Porting Guide](porting.md) | Cross-platform OS abstraction seams (`modelrelay-core::platform`, `AutostartBackend`, `Monitor`, `modelrelay-tray-platform`) and checklist for Linux/macOS adapters. |
| [Versioning Policy](versioning.md) | Unified SemVer `0.1.0` rules, independent plugin SemVer, compile-time build metadata, Git tag convention, `tools/version.py`, and `agent-v3` store migration. |
| [Testing Guide](../TESTING.md) | Unified cross-platform `python -B tools/test.py` runner, all 14 offline acceptance suites, isolated Windows desktop/tray suites (`--desktop --tray --lifetime`), and opt-in OpenCode binary tests (`--opencode`). |

## Project Tracking & Release Planning

| Document | Purpose |
| --- | --- |
| [Roadmap & Open Gates](roadmap.md) | Completed foundations and remaining open gates (`W02` release packaging). |
| [Release Packaging (`W02`) & Auto-Update Design](release-and-update.md) | Deferred design for reproducible portable GitHub Releases and consent-gated self-updates. |
| [Changelog](../CHANGELOG.md) | User-facing release history (Keep a Changelog). |
| [Status](../STATUS.md) | Dated verification records, live qualifications, and production deployments. |
| [Architecture Decisions](../DECISIONS.md) | Chronological architecture decision log (ADRs). |

## Historical Archive

- [`docs/history/`](history/README.md) — Verbatim pre-reset discovery notes (`phase0-r04/`), `M1`–`M4` evidence (`m1-m4/`), `v2.6`–`v3.1` pilot and concurrency plans (`v2-v3-alpha/`), completed implementation plans (`v33-plan.md`, `v34-plan.md`, `ui-tray-plan.md`), and [`status-archive.md`](history/status-archive.md).
