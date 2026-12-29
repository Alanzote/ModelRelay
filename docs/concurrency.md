# Same-Profile Concurrency & Switch Grace

ModelRelay enforces strict **single-model residency** (`max_resident_profiles = 1`) while supporting opt-in **same-profile concurrency** (`max_parallel: 1..=4`) and bounded **profile switch grace** (`switch_grace_ms: 0..=15_000`) inside [`crates/modelrelay-core/src/scheduler.rs`](../crates/modelrelay-core/src/scheduler.rs).

> **Historical origin & evidence:** The original `v3.1` concurrency design and RTX 4090 simulations are preserved verbatim in [`docs/history/v2-v3-alpha/v31-concurrency-plan.md`](history/v2-v3-alpha/v31-concurrency-plan.md) and [`docs/history/v2-v3-alpha/v31-live.md`](history/v2-v3-alpha/v31-live.md).

---

## 1. Hard Safety Invariants

- **Single-model residency (`max_resident_profiles = 1`):** Only one hardware profile is ever loaded at a time (e.g., `architect` or `developer`, never both simultaneously).
- **Vendor-neutral core:** `modelrelay-core` never hardcodes vendor load keys. Backend plugins validate concurrency settings over the public `validate` RPC and may declaratively bind mirrored load fields via `ProfileFieldBinding` (`context`, `max_parallel`, `unified_kv_cache`) in `modelrelay-plugin-sdk`.
- **Fail-closed ownership & recovery:** Any ambiguous failure, malformed stream, timeout, or unverified cancellation immediately sets `blocked = true` (closing new admissions while letting surviving sibling slots finish or hit their own deadlines) and requires verified recovery before resuming.
- **Zero content logging:** Prompts, responses, reasoning, and tool arguments are never logged or inspected for admission heuristics beyond raw ingress byte length and message counts.

---

## 2. Profile Configuration (`config/relay.json`)

Each profile in `config/relay.json` accepts three optional, backward-compatible concurrency fields:

| Field | Default | Valid Range | Meaning |
| --- | --- | --- | --- |
| `max_parallel` | `1` | `1..=4` | Maximum concurrent in-flight requests allowed on this verified resident profile. |
| `unified_kv_cache` | `false` | `bool` | Required to be `true` whenever `max_parallel > 1` so all active slots share one unified KV pool. |
| `switch_grace_ms` | `0` | `0..=15_000` | Bounded per-profile debounce window before evicting this warm resident for a waiting cross-profile request. |

In the Tray UI (**Settings → Relay & Profiles**), setting `Max Parallel Slots > 1` automatically enables `unified_kv_cache` and syncs any plugin-declared `ProfileFieldBinding` fields.

---

## 3. Scheduler Mechanics

### `0 <-> 1` vs. `1 <-> N` Backend & Journal Boundary
- **First entrant (`active: 0 → 1`):** Runs `Backend::prepare()` (verifies idle, switches profiles if needed, and records `Stage::Serving` in the recovery journal).
- **Concurrent same-profile entrant (`active: 1 → N`, `< max_parallel`):** Joins the verified `Serving` resident directly without re-running `verify_idle` or writing an intermediate journal stage, increments `reused`, and reserves KV budget atomically.
- **Non-final completion (`active: N → N-1`, `N > 1`):** Validates that connection's completion, releases its slot and KV reservation, and keeps `Stage::Serving`.
- **Final completion (`active: 1 → 0`):** Verifies backend idleness (`status == "idle"`, `queued == 0`) and records `Stage::Resident` before admitting the next wave or profile transition.

### Conservative Fail-Closed KV Budgeting
- Estimates each request's KV footprint conservatively from ingress byte size, message count, `effective_output_cap`, and safety margin (content-free).
- When `active == 0`, a single request is admitted up to the profile's full context window.
- When `active >= 1`, the next same-profile FIFO waiter is admitted only if `reserved_kv + req_kv <= safe_kv_budget`; otherwise it waits with `queue_reason = "kv_budget"` while preserving strict intra-profile FIFO order.

### Starvation-Free Drain Barrier & Bounded `switch_grace_ms`
- When a cross-profile request reaches the front of the queue:
  - If the warm resident has `switch_grace_ms > 0` and has not exceeded its grace window or fixed per-cycle coalesce cap (at most `2` coalesced same-profile turns), an immediate same-profile follow-up can reuse the warm resident — preventing short-residency ping-pong evictions.
  - Once the grace window expires, the coalesce cap is reached, or `switch_grace_ms == 0`, the **drain barrier closes**: new same-profile admissions queue behind the cross-profile request, active slots drain `N → 0`, backend idle is verified, and the profile switches once.

### Per-Slot Client Disconnect & Cancellation
- **Default (`cancel_mode: "drain"`):** If Slot 1 disconnects mid-stream, ModelRelay drains Slot 1 upstream (`canceled_active += 1`) without disturbing Slot 2; final `1 → 0` verifies idle normally.
- **Opt-in (`cancel_mode: "abort"`, requires backend capability `"http_cancel"`):** Disconnecting Slot 1 immediately drops Slot 1's upstream HTTP connection (ending GPU contention for Slot 2), holds Slot 1's slot/KV reservation, and blocks new admissions (`pending_aborts > 0`) until all surviving non-aborted slots finish. A single elected leader then runs bounded `wait_idle` (checking idle + full config/identity parity; `15 s` / `1` check post-progress, or `90 s` / `2` checks + `250 ms` dwell pre-headers/pre-progress) and records `Stage::Resident`. Any timeout or drift latches `BlockReason::CancellationUnverified` fail-closed.

---

## 4. Capacity Exposure & Parallel Agent Writers

ModelRelay publishes a factual read-only `capacity` object on `GET /status`, `GET /metrics`, and named-pipe `control::Status` (`max_resident_profiles: 1`, `resident_profile`, `active`, `peak_active`, `queued`, `reserved_kv_tokens`, and per-route `profile`, `context`, `max_parallel`, `unified_kv_cache`, `switch_grace_ms`, `output_cap`).

[`modelrelay mcp`](skills-and-agent.md) reads `GET /status` over loopback (failing closed to `1` if unreachable):
- **Shared checkout (`isolation: "shared"`):** Enforces `maxConcurrentWriters = 1` (at most 1 writer + 1 independent `readOnly` task, or 2 `readOnly` tasks on the same route).
- **Linked Git worktrees (`isolation: "worktree"`):** Unlocks `maxConcurrentWriters = route.max_parallel.min(2)` for disjoint writers when `max_parallel >= 2` is verified live, integrating verified worktree deltas atomically on `mr_settle`.

---

## 5. Measured Highlights (RTX 4090 Reference)

- **Multi-slot Developer throughput (`128K / 2` vs. serial `64K–128K / 1`):** `+34.2%` to `+40.6%` aggregate throughput, `-25.5%` to `-28.9%` makespan, and `~95%` lower worst-case follow-up TTFT (`2.16–3.05 s` vs. `57.8–60.6 s`) with `93.7–94.8%` warm prompt reuse.
- **Combo C (`196K / p2 / 21/41 / mmproj ON / draftMtp`) & live `http_cancel` (`2026-12-28`, LM Studio `0.4.31+1`):** Passed `6/6` live cancellation scenarios including `p = 2` dual-slot abort barrier (median settle `62.4 ms`, max `365.0 ms`, `0` reloads, `0` failures). See [`STATUS.md`](../STATUS.md) for full records.
