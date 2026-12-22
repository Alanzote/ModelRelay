# Roadmap & Open Gates

Historical milestone specifications (M1–M4, R01–R04, v2.x, v3.0 Alpha) and their recorded evidence live in [`docs/history/`](history/README.md). Current deployment and verification status is tracked in [`STATUS.md`](../STATUS.md).

## Completed foundations

- **Core proxy & scheduler (M2–M3, v3.1):** Generic Rust supervisor, FIFO + opt-in same-profile concurrency (`max_parallel`, unified KV budgeting, bounded `switch_grace_ms`), 8 MiB request limit, raw HTTP/SSE + tool/reasoning passthrough, and fail-closed recovery journals.
- **LM Studio backend plugin (`plugins/lmstudio-backend`):** Read-only inspection + supervised `native-live` lifecycle adapter with 40-field config validation, live `0–100%` load progress, and cold-catalog readiness polling.
- **Windows CLI & tray companion (`modelrelay`, `modelrelay-tray`):** Shared authenticated named-pipe supervisor, job-breakaway launcher, on-demand desktop/service startup and verified owned shutdown, embedded Windows icons/version resources, and opt-in `diagnostics` capture + offline `diagnostics report`.
- **Embedded skills & agent contract (`contracts/skills`, `modelrelay-agent`):** Compile-time embedded v3.2 role bundle (`modelrelay skills`), native PATH installer (`modelrelay agent`), capacity-aware 2-slot mixed/read-only coordination, fail-closed `--permit-file`, `plan --validate`, `accept-settled`, and `short_residency_switches` telemetry.

## Open gates & next milestones

| Area | Open work / acceptance gate |
| --- | --- |
| **v3.2 live pilot project validation** | Run live pilot project batches (`S16+`) on the deployed v3.2 binaries/skills; verify `--permit-file`, `plan --validate`, `short_residency_switches`, and optional `architect` `switch_grace_ms` tuning. |
| **Native HTTP cancellation** | Replacing HTTP-disconnect FIFO draining with true mid-prefill/mid-generation cancellation requires a parity-qualified native prediction transport with verified idle/terminal proof (separate design & live qualification gate). |
| **Generic benchmark module** | Replace the machine-specific Python harnesses in [`benchmarks/`](../benchmarks/) with a hardware-agnostic `modelrelay benchmark` workflow (no hardcoded GPU/model paths). |
| **Reversible setup & provider installer** | Automated, consented OpenCode provider fragment plan/merge/rollback and optional Windows login companion (`D03`, deferred) with clean uninstall. |
| **Release packaging (`W02`)** | Reproducible clean-machine setup, documented supported versions, release artifact hashes, and full desktop/tray/OpenCode sign-off. |
