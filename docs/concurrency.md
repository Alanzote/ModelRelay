# Same-Profile Concurrency & Switch Grace

> **Note:** The scheduler concurrency design and RTX 4090 evidence below originate from the pre-reset `v3.1` milestone (2026-12-21) and remain active in `0.1.0+`. Source paths now live in the virtual Cargo workspace under `crates/modelrelay-core/` and `crates/modelrelay-mcp/` (with `modelrelay mcp` and worktree-isolated parallel writers under `isolation: "worktree"`). See [`docs/architecture.md`](architecture.md) and [`docs/skills-and-agent.md`](skills-and-agent.md) for current paths and contracts.

Approved 2026-12-21 for offline implementation and independent acceptance. Live qualification, VRAM headroom verification (`17` vs. `19` CPU expert layers), installed operator updates, OpenCode provider updates, and pilot project rollouts remain held behind separate explicit approval. Earlier immutable role packages (`v1`–`v2.7`, `v3-alpha`–`v3-alpha6`) and historical hardware presets (`qwen4-q6-64k.load.json`, `qwen4-q6-512k.load.json`) remain untouched for verification and exact rollback.

## 1. Evidence driving v3.1

All measurements below were recorded on the RTX 4090, LM Studio runtime `2.89.0` CUDA 11, Qwen4 Q6_K_XL, `17` CPU expert layers (Developer) / `31` CPU expert layers (Architect), `useUnifiedKvCache: true`, `q8_0` K/V cache:

1. **Multi-turn pilot project simulations (`2026-12-21`, 288 requests, 328,704 generated tokens):**
   - **16K→28K histories** (`local/parallel/20261221134031255744/summary.csv`): `128K / 2` concurrent completed in `159.83 s` (`85.69 t/s`) vs. `224.69 s` (`60.96 t/s`) for `64K / 1` serial — **+40.6% throughput** and **−28.9% makespan**.
   - **32K→44K histories** (`local/parallel/20261221144043334591/summary.csv`): `128K / 2` concurrent completed in `169.20 s` (`80.94 t/s`) vs. `226.05 s` (`62.40 t/s`) for `128K / 1` serial — **+34.2% throughput** and **−25.5% makespan**.
   - **Follow-up tail latency:** Worst observed follow-up TTFT fell from **57.8–60.6 s** (1 slot) to **2.16–3.05 s** (2 slots) — a **~95% reduction**.
   - **Warm cache reuse & single-client parity:** Warm prompt reuse stayed **93.7–94.8%** with zero cold follow-ups. Single-client `128K / 2` showed no meaningful regression vs. `64K / 1` and sustained ~`70.5 t/s` at 120K populated context.
   - **Single-slot parallel dispatch penalty:** With 1 slot, concurrent/alternating dispatch delayed the first completed Developer by **~103 s** (`217.81 s` vs. `114.58 s`) for only ~`8 s` of makespan savings.
   - **VRAM headroom caveat:** Peak whole-GPU VRAM reached `23,908 MiB` on `128K / 2` (`656 MiB` nominal headroom) vs. `23,292 MiB` on `96K / 2` (`1,272 MiB` headroom). Testing `19` CPU expert layers on `128K / 2` remains a separate pre-rollout live check; `96K / 2` remains the lower-memory fallback.
2. **Live pilot project diagnostics (`2026-12-20`, `session-2.jsonl`, 234 requests, 21,028 hardware samples, 136.3 min):**
   - **Developer-behind-Developer queueing:** 19 of 25 queued requests (**971.8 s**, 74% of all queue wait) were Developer requests waiting on another Developer. Combined footprints fit `64K` in only 3/19 actual (0/19 with 8K output reserve each), `96K` in 18/19 actual (17/19 reserved), and `128K` in **19/19 (100%)** even with 8K output reserves on both slots (max `100,402` tokens).
   - **Developer decode headroom:** Generation accounted for `94.5%` of Developer engine time with mean `47.4%` GPU, `28.6%` memory busy, `26.9%` CPU, and `156.8 W`.
   - **Profile ping-pong cascade (`#113 → #116`):** While Architect (`315K` context) was finishing `#113`, Developer `#114` queued `20.1 s` and evicted Architect (`28.6 s` load, `9.3 s` run). Architect `#115` arrived **0.16 s** after `#113` ended, queued `37.8 s`, reloaded Architect (`25.9 s`), and cold-prefilled `316,097` tokens (`223.1 s`, `300.1 s` total). Developer `#116` arrived right after `#114`, sat queued `261.9 s` behind `#115`, and evicted Architect again (`28.5 s` load, `10.2 s` run, `300.6 s` total) — wasting ~`4.6 min` directly.
   - **ModelRelay transport:** `0.547 s` total forwarding overhead across 234 requests (`~2.3 ms/req`); cold Architect prefill held steady at `1,377–1,417 t/s` through `317,272` tokens with `0.4%` GPU=0 samples.

## 2. Hard safety boundaries retained

- **Single-model residency (`max_resident_profiles = 1`):** Never load Architect and Developer simultaneously; never evict unrelated models or stop external services.
- **Generic core contract:** No Qwen, LM Studio, OpenCode, or T3-specific keys or schemas in `src/`. First-party plugins and the standalone `fixtures/mock-backend` enforce the exact same public contract.
- **Fail-closed ownership and recovery:** Uncertain residency, ambiguous cancellation, malformed/incomplete responses, or timeout failures block admissions permanently until verified clean recovery. Never kill sibling streams, replay ambiguous requests, or run `lms unload --all`.
- **Single-writer checkout discipline (`max_concurrent_writers = 1`):** Parallel implementation writers in the same checkout remain forbidden in v3.1. Parallel agent dispatch initially permits at most **1 writer + 1 independent read-only task** or **2 independent read-only tasks** on the same eligible route.
- **Zero content logging:** Never log prompts, responses, reasoning, or tool arguments in core, diagnostics, or `modelrelay-agent`.

## 3. Architecture & component plan

### 3.1 Generic profile config & plugin validation
- **`src/config.rs` & `src/lib.rs`:**
  - Add optional, backward-compatible `Profile` fields:
    - `max_parallel: u32` (default `1`, valid `1..=4`).
    - `unified_kv_cache: bool` (default `false`; required `true` whenever `max_parallel > 1`).
    - `switch_grace_ms: u64` (default `0`, bounded `0..=15_000`) — per-profile bounded debounce before evicting that resident profile.
  - Validate ranges at config load; include `max_parallel` and `unified_kv_cache` in plugin `validate` IPC while keeping existing `max_parallel == 1` configs valid without changes.
- **`plugins/lmstudio-backend/src/profile.rs`:**
  - Validate `llm.load.maxParallelPredictions` equals `max_parallel` (defaulting to `1` when omitted in single-slot profiles) and require `llm.load.useUnifiedKvCache == true` whenever `max_parallel > 1`.
- **`fixtures/mock-backend` & `plugins/lmstudio-backend/src/native/peer.rs`:**
  - Enforce identical `validate` checks and support concurrent in-flight HTTP predictions up to `max_parallel` (tracking live concurrency and rejecting over-slot or non-idle snapshot violations in tests).

### 3.2 Two-level scheduler, `0↔1` idle/journal boundary & bounded switch grace
- **`src/scheduler.rs` & `src/recovery.rs`:**
  - Replace the single-permit `Semaphore(1)` with a synchronized coordinator state machine (`Empty`, `Transitioning`, `Serving { profile, instance, active_slots, max_slots, reserved_kv, safe_kv_budget }`, `VerifyingIdle`, `Blocked`) and explicit FIFO waiter queue (`queued <= 8`).
  - **`0 → 1` vs. `1 → 2` backend & journal boundary:**
    - `Client::verify_idle()` requires `{"status":"idle","queued":0}` and `Journal` permits only `Resident → Serving → Resident`.
    - Only the **first entrant (`active_slots: 0 → 1`)** runs `Backend::prepare()` (`inspect` idle, unload/load on switch, `journal.record(Stage::Serving)`).
    - Subsequent **same-profile concurrent entrants (`active_slots: 1 → 2`, `< max_slots`)** join the verified `Serving` resident directly without calling `verify_idle` or `Journal::record`, incrementing `reused` and reserving KV budget atomically.
    - While a `0 → 1` transition/load is in progress (`Transitioning`), same-profile arrivals wait until `Serving` is established before joining.
  - **Conservative fail-closed unified-KV admission:**
    - Estimate incoming request KV demand conservatively from ingress byte length + message count (without inspecting/logging content, using a safe lower-bound bytes-per-token ceiling) plus `effective_output_cap` + safety margin.
    - When `active_slots == 0`, admit a single request up to the profile's full context (preserving single-request 120K+ capability).
    - When `active_slots >= 1`, admit the next same-profile FIFO waiter only if `reserved_kv + req_kv <= safe_kv_budget`; otherwise keep it queued with `queue_reason = kv_budget` until an active slot completes. Keep intra-profile order strictly FIFO.
  - **Starvation-free drain barrier + bounded `switch_grace_ms`:**
    - When a cross-profile request reaches the head of the queue:
      - If the resident profile has `switch_grace_ms > 0` and has not exhausted its bounded grace window or per-transition coalesce cap (e.g., max `2` coalesced same-profile turns per waiting cross-profile cycle), allow an immediate same-profile arrival within `switch_grace_ms` of the prior turn finishing to reuse the warm resident (preventing `#114 → #115 → #116`-style Architect evictions).
      - Once the grace window expires, the coalesce cap is reached, or `switch_grace_ms == 0`, **close the drain barrier**: block all new same-profile admissions, wait for `active_slots` to drain `N → 0`, verify idle, and execute the profile switch once.
    - Guarantee strict starvation freedom: every cross-profile waiter is bounded by at most one active wave plus at most `switch_grace_ms` / fixed coalesce cap.
  - **`2 → 1` vs. `1 → 0` completion & fail-closed poisoning:**
    - When a non-final slot completes (`active_slots > 1 → active_slots - 1`): validate that request's `Completion`, release its slot and KV reservation, record `completed` / `canceled_active`, and keep `Stage::Serving`.
    - When the final slot completes (`1 → 0`): run `Backend::inspect()` (`verify_idle`) and `journal.record(Stage::Resident)` before waking the next wave or profile transition.
    - On ambiguous failure, malformed stream, or timeout in any slot: immediately set `blocked = true` (closing admissions and preventing transitions), leave surviving sibling slots untouched to finish or hit their own deadlines, and remain permanently blocked after `active_slots == 0`.
  - **Body slots:** Scale `body_slots` to `max_parallel_across_profiles + 8 + 1`.

### 3.3 Per-slot proxy isolation & cancellation (`src/proxy.rs`)
- Pass parsed/clamped `effective_output_cap` and conservative `estimated_prompt_tokens` into `Scheduler::acquire()`.
- Bind `serve_operator` timeout attribution to **that connection's own lease** rather than checking `stats.active != 0` globally.
- Preserve per-connection `Downstream` / `Deadline` / `Completion` / `Driver` isolation so a mid-stream disconnect on Slot 1 drains Slot 1 upstream (`canceled_active += 1`) without disturbing Slot 2.
- Ensure graceful shutdown (`drain`) waits for all active slots to finish within the drain window before verified unload and journal sealing.

### 3.4 Diagnostics race fix & concurrency telemetry (`src/diagnostics.rs`)
- Remove global `Metrics` counter diffing in `Trace::admitted` / `Trace::prepared` (which would race under concurrent admissions). Instead, return exact per-request `(lifecycle, load_us, unload_us, active_slots_at_admit, reserved_kv_at_admit, queue_reason)` directly from `Scheduler` / `Lease`.
- Record typed numeric fields (`active_slots`, `peak_active`, `reserved_kv_tokens`, `queue_reason`: `none | slot_busy | kv_budget | profile_drain`) with zero prompt/response capture and unchanged storage/export bounds.

### 3.5 Factual capacity endpoint, status, CLI & Windows tray (`src/control.rs`, `src/cli.rs`, `src/tray.rs`)
- Track per-phase active counts (`active_prompt_processing`, `active_generating`, `active_draining`), `peak_active`, and `reserved_kv_tokens`; derive aggregate `Phase` deterministically and display `[N active]` in `format_phase` when `active > 1`.
- Expose a read-only `capacity` object on `GET /status`, `GET /metrics`, and named-pipe `Status`:
  - `max_resident_profiles: 1`, `resident_profile`, `active`, `peak_active`, `queued`, `reserved_kv_tokens`, and per-route `{ profile, context, max_parallel, unified_kv_cache, switch_grace_ms, output_cap }`.

### 3.6 Capacity-aware `modelrelay-agent` & pinned `roles/v3.1` skills
- **`integrations/verifier/src/bin/modelrelay-agent/`:**
  - Add optional backward-compatible `readOnly: bool` (default `false`) on `Task` (cross-checked against `operations`: a `readOnly` task must declare zero write/create/delete/modify grants and zero `needs`, and any disk mutation during its active window fails verification).
  - Add a read-only `capacity` subcommand (`modelrelay-agent capacity [--url http://127.0.0.1:1236]`) that queries ModelRelay's loopback `GET /status` and returns compact factual JSON (`maxResidentProfiles`, `maxConcurrentInference`, `sharedContextTokens`, `unifiedKvCache`, `maxConcurrentWriters: 1`, `recommendedParallelTasks`, per-route limits), failing closed to `maxConcurrentInference: 1` when unreachable or unverified.
  - Extend `State` and `activate-next` / `submit` / `settle` cleanly (preserving 100% compatibility with existing `v3-alpha6` `current.json` snapshots and single-cursor plans):
    - Allow up to `N` concurrent active tasks (capped by explicit `--max-slots` / verified capacity, default `1`) **only** when:
      1. All eligible tasks have satisfied dependencies,
      2. All active tasks target the **same profile/route**,
      3. **At most one active writer** exists across the checkout (`active_writers <= 1`: e.g., 1 Developer writer + 1 independent read-only Developer verifier/analyzer, or 2 independent read-only tasks; overlapping writers remain strictly serial),
      4. Each active task holds its own private one-use `permit`, independent `submit`, independent `settle`, and independent pre/post scope checks (a read-only parallel task must never modify tracked, untracked, or ignored paths).
- **`roles/v3.1/`, `tools/render_roles_v3_1.py`, `src/skills.rs`:**
  - Publish a new immutable `roles/v3.1` skill bundle (leaving `v1`–`v2.7` and `v3-alpha`–`v3-alpha6` byte-for-byte immutable) with explicit install/upgrade/rollback support in `src/skills.rs`.
  - **Coordinator (`roles/v3.1/coordinator.md`, `dispatch.md`):**
    - Query `AG capacity` once before planning parallel dispatch; default to `1` if unknown.
    - When `maxConcurrentInference == 1`: dispatch strictly **serially** (avoiding the measured 103 s first-completion regression).
    - When `maxConcurrentInference >= 2`: dispatch up to 2 eligible independent same-profile tasks respecting `maxConcurrentWriters == 1` (1 writer + 1 read-only verifier/analyzer, or 2 read-only tasks); keep dependent tasks, overlapping writers, and cross-profile tasks strictly serial; settle each worker cleanly on wake.
  - **Architect (`roles/v3.1/architect.md`):**
    - Mark read-only investigation/verification tasks explicitly (`readOnly: true`, `needs: []`) when appropriate so Coordinator can overlap them with a Developer writer on the Developer route.
    - Keep Architect research turns cleanly phased from Developer batches to avoid Architect eviction.
    - Retain mandatory independent root verification and `AG accept BATCH` before commit.
  - **Developer (`roles/v3.1/developer.md`):**
    - Preserve strict single-writer compliance and zero-edit enforcement on `readOnly` assignments.

### 3.7 Staged profiles & OpenCode provider fragment (no live mutation)
- Add `reference/lmstudio/qwen4-q6-128k-p2.load.json` (`contextLength: 131072`, `maxParallelPredictions: 2`, `useUnifiedKvCache: true`, `numCpuExpertLayersRatio: 17/41`, `q8_0` K/V), keeping `qwen4-q6-64k.load.json` untouched.
- Update `integrations/opencode/provider-fragment.json` Developer `limit.context` from `65536` to `131072` (staged in repo only; live OpenCode installation stays gated behind explicit user approval after live qualification).

## 4. Independent offline acceptance & validation gates

The implementation thread must pass all of the following **offline** without modifying live operator installations, LM Studio settings, or pilot project files:

1. **Workspace checks:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (locked offline), plus plugin & mock-backend crate builds/tests and `git diff --check`.
2. **Existing regression suites (unchanged behavior for `max_parallel = 1`):** `simulation`, `native_routing`, `supervised`, `diagnostics`, `operator_cli`, `operator_deadlines`, `tray_windows`, `agent3`, `skills3`, `skills_cli`, `verifier26`, `verifier27`, `opencode_roles`, `opencode_compat`.
3. **New independent concurrency acceptance suite:**
   - Simultaneous 2-slot Developer streaming (`active == 2` verified simultaneously, byte-exact interleaved SSE reasoning + tool IDs, zero cross-talk, `verify_idle` invoked only on `0 → 1` and `1 → 0`, `Journal` sequence strictly valid).
   - 3rd same-profile request queues (`queue_reason = slot_busy`) and admits strictly FIFO on Slot 1 completion.
   - KV-budget fail-closed serialization (`queue_reason = kv_budget` when combined estimate exceeds `safe_kv_budget`; single large request runs alone at `active == 0`).
   - Independent mid-stream client disconnect on Slot 1 drains Slot 1 (`canceled_active += 1`) while Slot 2 completes normally and final `1 → 0` `verify_idle` passes.
   - Ambiguous failure / timeout / malformed SSE on Slot 1 immediately blocks new admissions without killing Slot 2, and leaves the supervisor blocked after `active → 0`.
   - Starvation-free drain barrier: Architect arriving during 2 active Developers + 3rd Developer behind Architect drains `2 → 0`, verifies idle, switches to Architect once, then serves the 3rd Developer.
   - Bounded `switch_grace_ms`: immediate same-profile follow-up within grace window reuses warm resident (avoiding eviction); follow-ups beyond grace window or coalesce cap yield cleanly to the waiting cross-profile request with zero starvation.
   - Graceful operator stop (`drain`) with 2 active streams drains both cleanly, verifies empty unload, and seals history.
   - Plugin validation rejects `max_parallel > 1` when `maxParallelPredictions` mismatches or `useUnifiedKvCache != true` on both `lmstudio-backend` and `fixtures/mock-backend`.
   - Diagnostics records exact per-request lifecycle, timings, `active_slots`, `reserved_kv_tokens`, and `queue_reason` with zero race and zero content leakage.
   - `modelrelay-agent` multi-active activation enforces `max_concurrent_writers == 1`, blocks concurrent writers, rejects disk edits from a `readOnly` parallel task, fails closed to capacity `1` when relay is unreachable, preserves `v3-alpha6` snapshot compatibility, and passes `roles/v3.1` upgrade + exact rollback tests.

## 5. Live qualification status

- **Completed (`v3.1` -> `0.1.0`):** `128K / 2` (`19/41` CPU expert layers) live qualification and subsequent `196K / 2` Combo C (`21/41`, `mmproj` ON, `draftMtp`) production rollouts passed and are recorded in [`docs/history/v2-v3-alpha/v31-live.md`](history/v2-v3-alpha/v31-live.md) and [`STATUS.md`](../STATUS.md).
- **Qualified & deployed (`2026-12-28`, Phases 1–3 complete):** Opt-in Native HTTP Cancellation (`cancel_mode: "abort"` / `http_cancel` + `wait_idle`) passed 6/6 live scenarios on LM Studio `0.4.31+1` (`llama.cpp 2.90.0`, Developer Combo C `196K / p2`), including `p=2` dual-slot abort barrier verification (median settle `62.4 ms`, max `365.0 ms`, `0` reloads/failures), tightened for pre-progress streaming disconnects (`e584353`), and deployed to `local/operator/` with `"cancel_mode": "abort"` (see [`STATUS.md`](../STATUS.md)).
