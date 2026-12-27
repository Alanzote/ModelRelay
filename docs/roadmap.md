# Roadmap & Open Gates

Historical pre-reset milestone specifications (`M1`–`M4`, `R01`–`R04`, `v2.x`, `v3.0`–`v3.4`) and their recorded evidence live in [`docs/history/`](history/README.md). Versioning policy is documented in [`docs/versioning.md`](versioning.md) and [`CHANGELOG.md`](../CHANGELOG.md); current deployment and verification status is tracked in [`STATUS.md`](../STATUS.md).

## Completed foundations

- **Core proxy & scheduler:** Generic Rust supervisor, FIFO + opt-in same-profile concurrency (`max_parallel`, unified KV budgeting, bounded `switch_grace_ms`), 8 MiB request limit, raw HTTP/SSE + tool/reasoning passthrough, and fail-closed recovery journals.
- **LM Studio backend plugin (`plugins/lmstudio-backend`):** Independently versioned `lmstudio-backend.exe` (`id: "lmstudio"`, capability `"lifecycle"`, staged under `plugins/<plugin-id>/`), separate read-only `lmstudio-observer.exe`, and offline `lmstudio-fixture.exe`, with 40-field config validation, declarative `ProfileFieldBinding`, live `0–100%` load progress, and cold-catalog readiness polling.
- **Windows CLI & tray companion (`modelrelay`, `modelrelay-tray`):** Lean headless `modelrelay.exe` (automated zero-GUI dependency check) + standalone lazy `winit` + `egui_glow` + `glutin` `modelrelay-tray.exe` with 5 tray state icons, borderless tray popover, 4-tab main window, 4-step Initial Setup wizard, shared authenticated named-pipe supervisor, job-breakaway launcher, on-demand desktop/service startup and verified owned shutdown, embedded Windows icons/PE `VERSIONINFO` resources (including first-party plugins), structured JSONL operator logs (`modelrelay logs`), and opt-in `diagnostics` capture + offline `diagnostics report`.
- **Unified `modelrelay mcp`, shared typed SDK, pluggable integrations & two-layer project settings:** Pure virtual Cargo workspace under `crates/` with `[workspace.dependencies]`, target-gated Windows dependencies, typed `serde` serialization across all production wire surfaces (zero `json!()`), strict JSON-RPC 2.0 `modelrelay mcp` (7 static typed tools, `schema: 1`, worktree-isolated parallel writers, `amend_scope`, `replace_pre_ready`, structural Coordinator guard, `.modelrelay/project.json` + local overrides), dedicated `opencode-provider` & `t3-code` plugins, shared `modelrelay-ops` transactional engine, unified SemVer `0.1.0` versioning + drift checks (`tools/version.ps1`), and reusable end-to-end agentic benchmark template in [`benchmarks/taskboard/`](../benchmarks/taskboard/README.md).

## Open gates & next milestones

| Area | Open work / acceptance gate |
| --- | --- |
| **`0.1.0` live rollout & pilot project migration** | Offline verification green. Upon separate explicit approval between closed batches: deploy `0.1.0` release binaries & first-party plugins (`lmstudio`, `opencode`, `t3-code`) to `local/operator/`, refresh `plugins/pins.json`, run `tools/migrate_agent_v3_store.py --project <pilot-project> --apply` to convert `agent-v3` -> `batches` (`schema: 1`), and run `modelrelay skills update <pilot-project> --binding t3-code`. |
| **Native HTTP cancellation** | Replacing HTTP-disconnect FIFO draining with true mid-prefill/mid-generation cancellation requires a parity-qualified native prediction transport with verified idle/terminal proof (separate design & live qualification gate). |
| **Generic benchmark module** | Replace the machine-specific Python harnesses in [`benchmarks/`](../benchmarks/) with a hardware-agnostic `modelrelay benchmark` workflow (no hardcoded GPU/model paths). |
| **Optional Windows login companion (`D03`)** | Deferred reversible Windows login startup companion with explicit consent and clean uninstall. |
| **Release packaging (`W02`)** | Reproducible clean-machine setup, documented supported versions, release artifact hashes, and full desktop/tray/OpenCode sign-off. |
