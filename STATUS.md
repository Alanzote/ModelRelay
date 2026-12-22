# ModelRelay status

## v3.2 deployed for pilot project testing | 2026-12-22

`S15` was accepted (`9c7f511`) with a clean pilot project Git tree and both the ModelRelay operator and tray stopped before upgrade. Built locked offline release binaries from `d1382de` and passed `./tests/windows_resources.ps1 -Directory target/release` (9 shell sizes, 5 tray states at 7 sizes). Deployed release `modelrelay.exe` (`105f9f494bcd45a1199bf4f4f65c79bbfacdbfdeee92091e948830252c8748c4`), `modelrelay-tray.exe` (`92d1f9bba70f66684aedf9fe5c784115ee5e46c4862faed7ad3f91d77af52d87`), and `modelrelay-agent.exe` (`25cdd563acd3edad49d3673a9a6df80ba06c8d4f6f184b8bb123e86d24e8bcd5`) to `local/operator/` and `modelrelay-agent.exe` (with updated ownership receipt) to `~/.local/bin/`. Rendered `local/operator/skills-v3.2` (`aeb4d1e11ec8706e8c7ed2a96c147cb3c16e80aa1b8b6a6f2b6ffc31913ea7ff`). Left `local/operator/live/relay.json`, `pins.json`, `native-live.exe`, `modelrelay-verify.exe`, and OpenCode provider settings unchanged.

`modelrelay doctor` passed offline. pilot project skill transaction 15 upgraded Architect (`125e022f...`), Coordinator (`938ad7a8...`), and Developer (`b0e33694...`) from `v3.1` to `v3.2`; verified all three SHA-256 digests, all 9 unrelated skill files unchanged, a clean pilot project Git tree, and installed `modelrelay-agent status` reading `S15 accepted` (`activeAssignments: []`).

Rollback materials are in the ignored `local/backup-before-v32-d1382de` directory (`manifest.json` + binary backups + pilot project skills snapshot). Between closed batches, stop the operator and tray, run `modelrelay skills rollback --v3-2 <pilot-project>` for transaction 15, verify hashes against `manifest.json`, and restore backed-up binaries. **NOT RUN** — starting the newly deployed v3.2 operator/tray from an independent desktop terminal and running a live pilot project batch on v3.2. Reload the installed Architect skill in pilot project before starting `S16`.

## v3.2 offline & non-disruptive live verification | 2026-12-22

Implemented and hardened in `<repo-root>` following the pilot project v3.1 pilot investigation (`TSTA`, `S12`, `S13`, `S14` permit loss, and `S15` recovery). Added content-free structured error diagnostics (`detail`/`hint`, including usage and archive-aware `reference` errors), read-only `plan --validate FILE` and 0-arg `status`, `undeclared_ignored_dirs` warnings, concrete batch IDs in `inline_brief` and `verified` action hints, closed-batch `summary()` fix (`activeAssignments: []`, `current: null` on `abandoned`/`partially_accepted`), fail-closed `--permit-file PATH` on `activate-next` and `settle` (rejecting repo/AG-store paths, keeping raw permits off stdout, auto-deleting on successful `settle`), fail-closed `accept-settled` for drift-free settled prefixes on blocked batches, `review` `settledSummary`, immutable `roles/v3.2` (`aeb4d1e11ec8706e8c7ed2a96c147cb3c16e80aa1b8b6a6f2b6ffc31913ea7ff`) with explicit AG role boundaries, workflows, output-cap scratch discipline, and numbered fail-closed recovery paths (`--v3-2` upgrade/rollback and auto-detected `v3.2` Developer pin `b0e33694...`), and content-free `short_residency_switches` telemetry on `/status`, `/metrics`, named-pipe `Status`, and CLI `status`/`watch`. Historical `roles/v1`–`roles/v3.1` verified untouched.

**Directly measured offline on Windows**

- `cargo fmt --check`, strict `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, `cargo test --workspace --offline --locked` (27/27 passed), locked offline workspace build, `git diff --check`, and immutability check on `roles/v1`–`roles/v3.1` passed.
- [v3.2 agent & telemetry acceptance](tests/agent32.py) passed **9/9** (pre-change `b5566b5` `v3.1` snapshot compatibility, content-free structured errors with sentinel redaction, read-only `plan --validate` + `undeclared_ignored_dirs` warnings, concrete batch ID in `inline_brief` + `v3.2` skill auto-pin and wrong-hash rejection, `accept-settled` happy path + subsequent batch archival, fail-closed `accept-settled` drift/state/review gates, `--permit-file` safety/auto-delete lifecycle, closed-batch `summary()` + 0-arg `status` + archive-aware `reference`, and `short_residency_switches` `<= 2` request threshold on simulation).
- [v3.2 skills acceptance](tests/skills32.py) passed **2/2** (exact manifest/output SHA-256 verification, AG role boundaries/workflows/recovery-path clause checks across all three roles, `v3.1` → `v3.2` upgrade, unrelated skill preservation, downgrade rejection, and exact rollback back to `v3.1`).
- Existing regression suites passed: `agent3` (**18/18**), `agent31` (**13/13**), `skills3` (**1/1**), `skills_cli` (**27/27**), `verifier26` (**11/11**), `verifier27` (**4/4**), `simulation` (**19/19**), `native_routing` (**6/6**), `supervised` (**12/12**), `diagnostics` (**2/2**), `role_contracts` (**4/4**), `cold_catalog` (**4/4**), `receipts` (**8/8**), and isolated-control `operator_cli` (**12/12**).

**Directly measured live (non-disruptive) on Windows**

- Read-only compatibility & live capacity check of the newly built `v3.2` `modelrelay-agent` against the running production operator (`http://127.0.0.1:1236`) and live `<pilot-project>` AG store (`S15` accepted): `capacity` verified `maxConcurrentInference=2`, `recommendedParallelTasks=2`, `maxConcurrentWriters=1`; 0-arg `status` reported `S15 accepted` with `activeAssignments=[]` and `current=null`; `status S14` returned archive-aware `reference` detail; `review S15` reported `settledCount=1`; `plan --validate` on `<pilot-project>` detected `build-windows` in `undeclared_ignored_dirs`; `current.json` SHA-256 and `<pilot-project>` `git status` verified byte-identical before and after.
- Live disposable-repo end-to-end check against `http://127.0.0.1:1236` using the newly built `v3.2` `modelrelay` and `modelrelay-agent`: verified `v3.1` → `v3.2` → rollback → `v3.2` skill install, `capacity`, normal `--permit-file` workflow with `V32` Developer auto-pin (`b0e33694...`) and auto-deletion, Recovery Path 1 (`accept-settled` on clean settled prefix), and Recovery Path 2/3 (`block` + `abandon` on submitted batch with archive-aware `reference` after fresh reissue).

**NOT RUN** — Job-free desktop background-launch suites (`operator_deadlines`, `concurrency31`, `live_cli`, `desktop_windows` — blocked by the nested Windows shell job without relaxing launcher checks), `tray_windows` (live production tray active on desktop and preserved untouched), exclusive-operator cancellation (`cancel_queue`), release binary deployment to `local/operator/` and `~/.local/bin/`, pilot project `--v3-2` skill upgrade, and live inference on a newly deployed v3.2 relay binary. No installed binaries, live operator, or pilot project files were modified.

## v3.1 deployed for pilot project testing | 2026-12-21

S11 was accepted with no pending work before and after the upgrade. With the operator stopped, installed the exact qualified CLI and native-live plugin, the 19/41 Developer preset, the release tray launcher and the v3.1 agent in the operator and user bin. The separate legacy verifier was left in place. Only the ModelRelay Developer context changed in the user OpenCode provider, from 65,536 to 131,072. pilot project skill transaction 14 upgraded Architect, Coordinator and Developer from alpha6 to v3.1. Verified all three against the pinned bundle, all unrelated skill bytes unchanged and a clean pilot project Git tree.

Defender reported no threats in staging. Doctor, backup and deployment hashes passed. The installed operator and tray started on the desktop. The pilot project agent verified two Developer slots, one writer, one resident and a shared 131,072 context with 1,500 ms Developer grace. Architect remains serial at 524,288. Initial state was idle, empty, unblocked and diagnostics off. The user reported opening a browser and a related app during qualification. The GPU measurements are whole-device and cannot establish per-process attribution.

Rollback materials are in the ignored local/backup-before-v31-a352808 directory. Between closed batches, stop the operator and tray, use the current CLI's skills rollback with `--v3-1` for transaction 14, and check installed hashes against the backup manifest before restoring owned files. Preserve run journals and skill receipts. **NOT RUN** — a pilot project task or diagnostic capture on this deployment. Reload the installed Architect skill in a fresh session before starting work.

## v3.1 repeated startup and sustained qualification | 2026-12-21

**19/41 selected.** Four fresh application launches produced immediate-request output in 19.188–20.313 seconds from launch, including one verified recovery. The [live qualification report](docs/v31-live.md#repeat-launches-and-sustained-traffic-on-1941) records a 12-minute 19-second mixed workload, ten switches, 51 complete streams and five intentional cancellations across the successful run. Final drain, empty inventory and history hashes verified.

**Limits.** Direct free VRAM fell to 748 MiB. The earlier 2,438 MiB figure was total minus used during a shorter run. A separate oversized input in the first sustained attempt exceeded context and blocked the operator. Recovery verified before the fresh in-context trial. Native agent dispatch and deployment remain NOT RUN. No installed files changed.

## v3.1 cold startup and 19/41 live qualification | 2026-12-21

**Passed one cold process launch and a 14-request disposable operator run.** The native plugin now waits for a unique local model catalog entry before readiness. With the [19/41 map](reference/lmstudio/qwen4-q6-128k-p2-cpu19.load.json), immediate inference succeeded without a harness delay. Peak sampled GPU usage was 22,126 of 24,564 MiB, leaving 2,438 MiB. See the [live report](docs/v31-live.md#cold-start-with-1941-cpu-expert-layers) for timing, concurrency and cleanup evidence.

**Offline** — Four catalog tests and 12 concurrency tests passed, along with native inspection, routing, supervised, diagnostics, CLI, desktop and tray regressions. Workspace and plugin formatting, strict Clippy and locked offline Rust tests passed.

**NOT RUN** — Repeated cold-start reliability, sustained mixed workloads, native agent dispatch and deployment. Installed profiles, binaries and integrations are unchanged.

## v3.1 live qualification and VRAM comparison | 2026-12-21

**Directly measured on d364e94.** The [live report](docs/v31-live.md) records 30 isolated engine requests and a disposable 14-request operator run with 13 completed SSE responses and one independently drained disconnect. The first cold-start attempt failed before inference with a missing-model error. Native recovery and the subsequent indexed run both verified. Cold-start model availability remains a rollout risk.

The 19-layer configuration saved 1,260 MiB at peak across all three long-input cases with 6-8% longer elapsed times in one cold comparison. Only 17 layers ran through the actual relay. No installed operator, provider or project changes. The test-owned runtime exited normally. Native agent dispatch, rollout and live qualification of a 19-layer operator profile remain NOT RUN.

## v3.1 offline implementation and acceptance | 2026-12-21

Implemented on `a76e137`. The relay defaults to serial admission. Opt-in same-profile slots share one resident and a conservative context budget. FIFO switching supports bounded grace. HTTP and pipe status expose capacity, and the tray and CLI report aggregate activity. The staged Developer preset is 128K with two predictions and 17/41 CPU expert layers. The provider fragment is repository-only. The alpha6 upgrade and rollback use the explicit `--v3-1` package selector.

**Directly measured offline on Windows**

- Locked offline workspace build, formatting, strict all-target Clippy, 27 Rust tests, and the separately built native plugin (9 tests) and mock (1 test) passed. Git whitespace checks passed.
- [Stream and packaging acceptance](tests/concurrency31.py) passed 12/12 with synthetic peers. Coverage includes concurrent SSE byte isolation, admission during load, slot and KV queueing, verified journal boundaries, disconnect, malformed response and timeout isolation, drain ordering, grace expiry and cap, two-slot shutdown, diagnostics, plugin parity, config bounds and exact role rollback.
- [Agent acceptance](tests/agent31.py) passed 13/13, including an alpha6 snapshot produced by the original binary, serial and mixed assignments, independent settlement, permits, observed file drift, preserved slot ceilings and loopback fallback. Mixed workers can overlap analysis. A writer must wait for reader settlement before edits. File and metadata snapshots are not continuous monitoring.
- All 14 required regression suites passed. Simulation 19, native routing 6, supervised 12, diagnostics 2, operator CLI 12, operator deadlines 6, tray 1, agent3 18, skills3 1, skills CLI 27, verifier26 11, verifier27 4, OpenCode roles 7 and compatibility 3. The isolated desktop run also passed live_cli 18 and desktop_windows 9 against disposable peers. One repeat simulation run saw WinError 10053 on a partial upload. The unchanged case passed separately and the full rerun passed 19/19.
- The initial nested Windows job prevented operator launch. Desktop reruns used a verified job-free parent and isolated control namespaces without relaxing launcher checks. The tray menu now keeps the Busy state label stable and shows phase separately. Installed OpenCode 2.6.6 failed the existing executable pin. Both suites ran with the exact pinned 2.5.1 binary from the local cache in temporary APPDATA. The original installation was unchanged.

**NOT RUN** Live LM Studio inference, GPU headroom and 17-vs-19 layer comparison, live concurrency or cancellation qualification, native T3 dispatch and deferred-writer resumption, deployment, live provider changes and pilot project rollout. These require separate approval. See [decisions](DECISIONS.md) and [reproduction](TESTING.md#v31-offline-acceptance).

## v3.1 concurrency plan & evidence consolidation | 2026-12-21

Recorded the [v3.1 full concurrency plan](docs/v31-concurrency.md) and ADR in [DECISIONS.md](DECISIONS.md) following two verified multi-turn pilot project simulations and tonight's live pilot project diagnostics capture. Offline implementation thread ready to launch; live qualification, deployment, and pilot project upgrades remain held for separate approval.

**Directly measured — pilot project multi-turn simulations (2026-12-21, RTX 4090, 2.89.0 CUDA 11, 17 CPU expert layers, 288 requests, 328,704 generated tokens):**
- `20261221134031255744` (two 6-turn histories growing `16K → ~28K`): `128K / 2` concurrent finished in `159.83 s` (`85.69 t/s`) vs. `224.69 s` (`60.96 t/s`) for `64K / 1` serial (**+40.6% throughput**, **−28.9% elapsed time**). Worst follow-up TTFT fell from `59.94–60.55 s` (1 slot) to `2.16–3.00 s` (2 slots); warm reuse stayed `91.9–94.8%` with zero cold follow-ups.
- `20261221144043334591` (two 6-turn histories growing `32K → ~44K`): `128K / 2` concurrent finished in `169.20 s` (`80.94 t/s`, `96K / 2` `168.67 s` / `81.20 t/s`) vs. `226.05 s` (`62.40 t/s`) for `128K / 1` serial (**+34.2% throughput**, **−25.5% elapsed time**). Worst follow-up TTFT fell from `57.80–57.92 s` to `2.91–3.05 s`; warm reuse stayed `94.3–94.8%`. With 1 slot, concurrent dispatch delayed first completion by `103.2 s` (`217.81 s` vs. `114.58 s`) for only `7.6 s` total savings. Peak observed whole-GPU VRAM reached `23,908 MiB` (`656 MiB` nominal headroom) on `128K / 2` vs. `23,292 MiB` (`1,272 MiB` headroom) on `96K / 2`.

**Directly measured — live pilot project diagnostics (`session-2.jsonl`, 2026-12-20 20:48–23:04, 136.3 min, 234/234 matched requests, 21,028 hardware samples):**
- **Wall-clock budget (`8,179.4 s`, 0 execution overlaps):** generation `5,189.4 s` (`63.4%`), inter-request idle `1,560.0 s` (`19.1%`), cold engine prefill `823.3 s` (`10.1%`, of which `809.1 s` was four cold Architect prefills at `234K–317K`), reuse engine prefill `353.0 s` (`4.3%`), model load/unload `195.8 s` (`2.4%`, 1 startup + 6 transitions), LM Studio pre-eval CPU prep `57.2 s` (`0.7%`), and ModelRelay forwarding `0.547 s` (`~2.3 ms/req`).
- **GPU utilization & 0% drops:** Active cold Architect prefill (`234K–317K`, 2,573 samples) averaged `73.9%` GPU (`p10=68%`, `p50=77%`, `p90=81%`, `22.6 GB/s` PCIe RX, steady `~2,714 MHz` SM clock, `50–63 °C`) with only `10` (`0.4%`) 0%-GPU samples (9 in the first `1.01 s`). Zero-GPU readings clustered in `prepare` (`80–85%` zero) and warm `reuse` pre-eval CPU preparation (`21.9%` zero on Architect, `134/138` inside the `TTFT − engine_eval` window, which rose `10×` from `0.06 s` median `<100K` to `0.62 s` median / `1.93 s` max at `≥200K` tokens). Active generation had `0.0%` zeros (`37.8%` mean GPU Architect at `43.6 t/s` median; `47.4%` mean GPU Developer at `68.1 t/s` median, `156.8 W`).
- **Long-context scaling through 317K:** Four cold Architect prefills (`234,519`, `259,570`, `316,097`, `317,272` tokens) held flat at `1,384`, `1,394`, `1,417`, and `1,377 t/s` (mild `14–15%` Q1→Q4 attention drag; no cliff).
- **Queueing & ping-pong:** `19/25` queued requests (`971.8 s` of `1,316.4 s` total wait) were Developer-behind-Developer; combined prompt+output footprints fit `64K` in `3/19` actual (`0/19` with 8K output reserve each), `96K` in `18/19` actual (`17/19` reserved), and `128K` in `19/19` (`100%`, max `100,402` reserved). A `#113 → #116` strict-FIFO ping-pong evicted a `315K` Architect resident `0.16 s` before `#115` arrived, burning ~`4.6 min` on two extra reloads plus a `223.1 s` cold `316K` prefill.

**NOT RUN:** v3.1 implementation, independent concurrent cancellation, `128K / 2` with `19` CPU expert layers, live relay concurrency, and native OpenCode/T3 parallel dispatch.

## Developer extended output comparison | 2026-12-21

User run `20261221131127730532` on RTX 4090, 2.89.0 CUDA 11, 17 CPU expert layers. Verified script hashes, matching token digest and full prompt counts across all 60 requests. Recomputed the summary from 36 cases in a temporary directory and matched exactly. Three rounds with two cold 16K inputs and 1,024 output tokens each. Median pair completion was 38.860 s for 64K one-slot serial, 30.860 s for 64K two-slot simultaneous and 30.609 s for 128K two-slot simultaneous. The corresponding 128K single-client two-slot time was 19.578 s vs 19.531 s for 64K one slot. All six simultaneous two-slot pairs overlapped output. None of the six one-slot pairs did. This does not measure native delegation.

[pilot project synthetic suite](docs/parallel-comparison.md#pilot-project-multi-turn-comparison) added after the run. Offline tests and previews only. Live history reuse and staggered inference NOT RUN. Use commit 840db30 to reproduce the original script hash.

## Developer parallel benchmark prepared | 2026-12-21

[Isolated comparison](docs/parallel-comparison.md) previews produced 60 quick and 232 full requests at default settings. Five offline parallel tests and twelve existing chat and prefill tests passed. Live concurrency, memory fit and long single-client capacity NOT RUN. Existing prefill reports retain their original script hash and require the matching historical script to resume.

## Installed diagnostics release | 2026-12-20

At user request, built the locked offline release from `b0320c9`. Windows resource checks, pinned preset doctor and Defender custom scan passed. Backed up the two replaced binaries and recorded the hash plan and receipt in `local/diagnostics-update-b0320c9/`. The prior operator verified empty on graceful stop. Updated the installed CLI and tray launcher and added a forwarding `modelrelay.cmd` with a receipt in the existing user bin directory. Verified unchanged live preset bytes. Agent, verifier and skills unchanged.

The new operator started on port 1236, idle and unblocked without a loaded profile. Verified `modelrelay diagnostics status` reports off through the user launcher. The tray was closed and remains closed. No inference or recording during the update.

## Disposable live diagnostics | 2026-12-20

User-approved exclusive six-request window with the debug build at `0e154b7` and a disposable copy of the reviewed operator preset. Both graceful stops verified empty. Restored the installed executable on port 1236 with zero attempts, idle, unblocked and no startup resident. No deployment. Local evidence under `local/diag-live-a60cebf3/`. The test used loopback HTTP with synthetic code messages, streaming usage and 32 output tokens maximum. No agent or pilot project workload was run.

**Measured.** Six completions, zero failures, one startup, four reuses and one profile transition. Detailed exported four requests and 323 hardware samples, all within request windows. Standard exported one request and zero samples. Both summaries showed zero drops and no incomplete records. Both exports matched their source bytes and reported usage matched independent client reads. Capture remained stopped for the last request. The last two Developer requests took 2.438 s with Standard and 2.437 s with recording stopped. One pair cannot establish overhead.

| Detailed request | Input tokens | Client to first output | Upstream send to first output | Samples before output | Median GPU utilization | Median PCIe RX kB/s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Architect startup | 48,046 | 48.500 s | 23.317 s | 74 | 75.5% | 22,282,593 |
| Identical repeat | 48,046 | 0.141 s | 0.104 s | 1 | 0% | 372,216 |
| Early marker changed | 48,046 | 22.875 s | 22.849 s | 73 | 76% | 21,637,451 |
| Developer transition | 6,796 | 29.922 s | 2.583 s | 9 | 72% | 18,840,380 |

**Limitations.** Median sample spacing was 315.7 ms versus the 250 ms target. The sampler sleeps after reading sensors. A separate synthetic peer with physical sensors produced four samples before first reasoning and five during a deliberate 1.5 s stall on each of two queued requests. The real backend supplied neither cache counts nor engine throughput. Dividing total input tokens by send-to-output time gives about 2,061 and 2,103 tokens/s for the two long Architect intervals. Those are apparent rates only. The identical repeat is consistent with caching. The evidence cannot explain the earlier pilot project gap.

## Local diagnostics offline implementation | 2026-12-20

Implemented in `e0f7670` after the pilot project retrospective. [Usage and interpretation](docs/diagnostics.md). Off is the default. Standard records typed request and lifecycle rows. Detailed enables a built-in monitor through the public Rust sensor contract. Request timestamps and hardware sample timestamps share one monotonic origin. These changes do not establish why the historical cold requests were slower.

**Measured with disposable fixtures.** Formatting, strict workspace Clippy, locked offline Rust tests, fixture/plugin checks, Windows resource tests, simulation, inspection, native routing, supervised routing, diagnostics, operator CLI in an isolated namespace, port bridge, role, verifier, Alpha, skills and receipt suites passed across separate invocations. Independent diagnostics checks used authenticated run IDs, temporary storage and synthetic peers. They verified byte-exact tool and reasoning SSE, numeric usage and cache extraction, absence of sentinels, startup, reuse, transition, storage failure, rotation, export and automatic shutdown summary. Unit tests covered reload, tray action mapping and pending state, CPU deltas, optional sensors, mock active-work sampling and a stalled channel (256 accepted and 9,744 dropped in 10,000 attempts).

**Overhead smoke check.** One debug simulation used a 135,343-byte JSON request with 128 synthetic messages and fixed SSE. Four blocks each discarded the first request and timed 25 more from send through body read. Median times in sequence were Off 16.85 ms, Standard 16.72 ms, Standard 16.49 ms and Off 9.05 ms. Both Standard blocks reported zero drops. Concurrent test activity and changing baseline preclude a reliable overhead estimate.

**Discrepancies.** The first full runner saw Windows error 10053 during the pre-admission upload timeout test. The individual test and subsequent full simulation runs passed without relaxing checks. The shared control namespace also contained a different installed executable, so global status correctly refused verification. The development job prevented independent background launch. With the disposable control prefix and a verified independent desktop process, all 2 diagnostics, 12 operator CLI, 18 synthetic background launch, 9 desktop and 6 scaled deadline tests passed. No existing operator was stopped.

**NOT RUN.** Live inference, live capture, NVML on physical hardware, production cadence and overhead, interactive tray menu acceptance, deployment and live configuration changes. Detailed targets device zero and cannot attribute system load to an individual request. Backend timings or cache data absent from the original response remain unavailable.

## pilot project v3-alpha5 retrospective engine timings | 2026-12-20

Matched 929 chat starts in the existing LM Studio logs to the operator window (11:52:39–18:14:50 local request starts), nine verified loads and 929 serving entries. Each request had a matching task ID across prompt evaluation, generation and release, with no truncation flags. Alternating 524288/65536 slot contexts identified 123 Architect and 806 Developer requests. Machine-local numeric extract in `local/pilot-project-alpha5-prefill/engine-timings.json`. No new inference.

| Architect first request | Messages | Evaluated tokens | Prompt seconds | Tokens/s |
| --- | ---: | ---: | ---: | ---: |
| 11:52 | 223 | 210675 | 150.43 | 1400 |
| 12:46 | 51 | 69703 | 46.70 | 1492 |
| 13:15 | 123 | 110856 | 73.29 | 1513 |
| 14:22 | 178 | 153671 | 115.88 | 1326 |
| 18:09 | 242 | 187977 | 136.79 | 1374 |

First requests consumed 523.09 of 685.37 Architect prompt seconds (76.3%). Subsequent 118 calls had a 1.14 s median and 113 took under 2 s. The extended synthetic run's four 122926-token evaluations took 59.02–59.72 s (2058–2083 tokens/s) by the same engine counter. Median elapsed time between progress records spaced exactly 2560 tokens apart was 1.22 s synthetic versus 1.54–1.75 s across the five Architect starts. These are progress intervals, not kernel traces. The gap exists inside evaluation. Workload, runtime state and system load were not experimentally matched. No synchronized historical GPU or PCIe trace was found. Native direct versus relayed replay NOT RUN.

## Extended Architect chat comparison | 2026-12-20

The first attempt stopped at preflight with zero requests. User run `20261220193511357049` completed all 41 scheduled requests in the [paired harness](docs/chat-comparison.md). Script and observer hashes matched and the recomputed summary agreed exactly. RTX 4090, driver 621.47, runtime 2.89.0 CUDA 11. Verified load took 23.36 s, excluded from comparisons.

Fresh first-text totals for ten requests per route were 230.001 s direct and 230.843 s relayed (+0.37%). Relayed times at 30,766, 61,486 and 122,926 tokens were 15.336, 29.789 and 59.773 s. At 122,926 tokens the two relay-minus-direct differences were +515 and -329 ms. Repeats averaged 93.5 ms direct and 171.5 ms relayed at that size. Cache counts were absent. All nine zero readings among 740 fresh pre-text GPU samples were first samples within 438 ms. No sustained stalls or disproportionate long-input penalty reproduced. Two synthetic passes per route cannot establish native agent behavior, sub-sample utilization or scaling beyond 122,926 tokens.

## Direct and relayed chat comparison | 2026-12-20

User ran the [paired HTTP harness](docs/chat-comparison.md), local run `20261220192301701912`. All 50 reports matched the schedule. Script and observer hashes matched, and recomputing the summary gave identical results. Both profiles used LM Studio runtime 2.89.0 CUDA 11 on RTX 4090, driver 621.47. Developer setup took 24.72 s in preparation. Architect transition preparation took 26.29 s including 2.84 s unload and 23.44 s load.

Fresh first-text latency across 12 requests per route totaled 80.156 s direct and 80.421 s relayed (+0.33%). Median relay preparation was 11.49 ms with no measured queue time. At 30,766 tokens the two-pass mean relay deltas were +78.5 ms Developer and +109 ms Architect. Repeated prompts had a 94 ms median on each route. Cache counts were absent. All 12 zero readings in 259 fresh pre-text GPU samples were first samples within 313 ms of sending (7 direct, 5 relayed).

No sustained relay-specific slowdown reproduced. Two passes, coarse sampling and synthetic chat limit inference. Native OpenCode history, tool payloads and inputs over 30,766 tokens were NOT RUN.

## Manual end-to-end chat comparison prepared | 2026-12-20

[Run instructions](docs/chat-comparison.md) cover direct and relayed SSE timings on the same operator-loaded profile. The default plan has 50 requests across two profiles. The optional extended Architect plan has 41. Six isolated HTTP tests and six prefill tests passed. Node syntax and the local SDK digest were checked. Live SDK inspection, runtime verification and chat measurements with this harness **NOT RUN**.

## Isolated Q6_K_XL prefill comparison | 2026-12-20

User executed the [Windows harness](docs/prefill.md) on an RTX 4090 with driver 621.47. Recomputed both summaries from 48 cold/warm pairs (96 requests). Developer run `20261220185607194224` and Architect run `20261220190230062335` matched on harness, input digest, model file metadata and runtime binaries. Only context allocation (64K vs 512K) and CPU expert layers (17 vs 31) differed in flags. CUDA 13 was unavailable.

Cold engine prompt tokens/s, median of two passes in opposite runtime orders.

| LM Studio runtime | Developer 4K | 16K | 32K | Architect 4K | 16K | 32K |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 2.86.0 CUDA 11 | 2205 | 3490 | 3530 | 1557 | 2193 | 2251 |
| 2.87.1 CUDA 11 | 2255 | 3563 | 3729 | 1567 | 2236 | 2371 |
| 2.89.0 CUDA 11 | 2409 | 3616 | 3711 | 1569 | 2185 | 2349 |
| 2.89.0 CUDA 12 | 2754 | 3723 | 3846 | 1832 | 2293 | 2401 |

No large cold prefill regression reproduced. All six zero GPU readings were first samples of the initial 4K request after load. None occurred in 446 cold samples at 16K/32K. Sampling can miss short stalls. Warm requests evaluated 33 tokens each after a 64-token extension. The deterministic continuation could overlap previously generated tokens. At 32K, CUDA 12 saved 0.30/0.32 s to first text versus current CUDA 11, with slower generation (69.4/49.2 vs 72.3/50.6 tokens/s). Compiler versions differ. No runtime change recommended from two passes. The harness bypasses live chat rendering and ModelRelay, and did not test prior host or prompts above 32K.

## pilot project v3-alpha6 deployed & live watch/accept verified | 2026-12-20

Added verified-tree post-commit `AG accept` (`cb17492`, still requiring `files == s.base`, `!staged`, clean tree, and `is_ancestor(s.head, HEAD)`) and `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]` on `Submission.unchanged` (`a8db60d`) so `alpha5`-era `current.json` checksums verify byte-for-byte identically. Offline `agent3` passed 18/18 with both regressions added.

Backed up the prior `v3-alpha5` operator executables, `skill-state/`, `live/`, user-bin `modelrelay-agent.exe`, and pilot project `v3-alpha5` skills to `local/backup-before-v3-alpha6-cb17492`. Windows Defender (`MpCmdRun.exe -Scan -ScanType 3`) reported no threats on both `local/staging-v3-alpha6-cb17492` (`modelrelay.exe` `c2f994e2...`, `modelrelay-tray.exe` `d15ec37e...`, `modelrelay-verify.exe` `f9d4d115...`) and `local/staging-agent-v3-alpha6-a8db60d` (`modelrelay-agent.exe` `c3c9e7b4ad963d1b0d1a60cb1150cbf1e1a2bc76fb78bbf23392eb582c66f056`). Gracefully stopped old operator `12096` (verified empty at shutdown, external LM Studio left running), installed the new binaries into `local/operator/` and `modelrelay-agent.exe` on `PATH` with receipt, rendered `local/operator/skills-v3-alpha6`, and launched the new operator (`24616`, `127.0.0.1:1236`) and Windows tray (`16052`) via the independent desktop launcher.

Live verification in pilot project (runs 154–156, 26/26 completed relay requests, 0 failed, 0 blocked, 1 startup + 25 warm reuses):
- **Concurrent `watch` + tray & live chunk telemetry**: Ran `local\operator\modelrelay.exe watch` continuously for ~6.5 minutes alongside the running Windows tray (`16052`) — captured 389 live lines with **0 `blocked (Disconnected)` errors**, streaming `loading architect 5%` → `77% (23s)`, `prompt processing architect`, and `generating architect (2 chunks)` → `generating architect (1856 chunks, 42s)`.
- **`v3-alpha6` reload & S8 closure**: pilot project Architect reloaded `modelrelay-architect` as `READY Architect v3 Alpha 6`, verified both child digests and `modelrelay-agent help`, caught the `alpha5` checksum mismatch (fixed in `a8db60d`), and caught mid-batch `.opencode/` skill-file drift (confirming skill upgrades belong strictly between closed batches). After a temporary exact rollback (transaction 12), Architect closed `S8` via flag-based `AG accept S8` (`state: "accepted"`, `next: "none"`), and transaction 13 cleanly re-applied `v3-alpha6` (`30ff67f4d67097fd05235d7ad01925a0b28eae4d81aec2edd3d1ea004571527e`). Independent SHA-256 checks matched all three installed skills (`modelrelay-architect` `694bbc77...`, `modelrelay-coordinator` `ab8e56ec...`, `modelrelay-developer` `10e046f8...`), unrelated pilot project skills remained unchanged, and `<pilot-project>` stayed clean on `main...origin/main`. Operator and tray remain running idle for S9+. First live pilot project `v3-alpha6` implementation batch (exercising `--unchanged` / `needs: []` with a Developer child) **NOT RUN**.

## Alpha 6 offline candidate, pilot project live review & prefill telemetry boundary | 2026-12-20

Reviewed pilot project's live `v3-alpha5` session (read-only): four full production batches (`S5`, `S6`, `S7` direct; `S8` 7-task sequential compliance sweep across 99 files via one Coordinator on `modelrelay/developer`) completed **929/929** relay requests with **0 failed**, **0 blocked**, **0 reloads**, **920 warm reuses**, **1 startup + 8 model transitions**, **0 user exceptions** (vs. 3/3 under `v2.7`), and **16–40 s** per Coordinator handoff. Three real-world gaps were identified: (1) `missing_change` forced cosmetic edits on already-compliant files in S8, (2) Architect committed S8 after independent verification without closing `current.json` via `AG accept S8`, and (3) `modelrelay watch` exited with `blocked (Disconnected)` on Windows named-pipe contention with the tray.

Implemented offline `v3-alpha6` across two local checkpoints (`3f8194d`, `294fbb1`):
- **Control pipe, `watch`, and live chunk telemetry (`3f8194d`)**: Decoupled named-pipe `exchange` from the accept loop (bounded concurrency 8), added bounded `ERROR_PIPE_BUSY` retry in `control::request`, handled transient pipe errors and clean operator stop in `modelrelay watch`, and added content-free `phase_chunks` counting in `proxy.rs` / `scheduler.rs` / `control.rs` (`generating <profile> (N chunks, Xs)` in `status`, `watch`, `GET /metrics`, and tray). Read-only inspection of LM Studio 0.4.31 confirmed `getInstanceProcessingState` does not expose prefill `%`, `diagnostics.streamLogs` is unfiltered and carries raw prompt/output payloads, and `/api/v1/chat` breaks raw OpenAI HTTP/SSE passthrough—so raw `/v1/chat/completions` passthrough is preserved.
- **`modelrelay-agent` CLI & `roles/v3-alpha6` (`294fbb1`)**: Allowed `needs: []` when `operations` is non-empty for verify-or-fix tasks, added repeatable `--unchanged PATH=REASON` (cross-checked against scope and disk state, emitting non-blocking `unchanged_claimed` `info` findings for Architect review while continuing to fail closed with `missing_change` on undeclared omissions), added explicit flag-based `approve`/`accept`/`abandon` alongside `FILE`/`-` JSON, added an `action` reminder to run `AG accept BATCH` before committing when `state == "verified"`, and pinned `roles/v3-alpha6` (`30ff67f4d67097fd05235d7ad01925a0b28eae4d81aec2edd3d1ea004571527e`; immutable `v3-alpha5` preserved).

Offline validation passed: `cargo fmt --check`, strict `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (20/20), `cargo build --release --workspace`, `agent3` (18/18), `skills3` (1/1), `skills_cli` (27/27), `verifier26` (11/11), `verifier27` (4/4), `supervised` (12/12), `opencode_roles` (7/7), and `opencode_compat` (3/3). Live `v3-alpha6` deployment to pilot project and live `watch`/tray run on `3f8194d` **NOT RUN**; pilot project remains on `v3-alpha5` with operator running idle.

## pilot project v3-alpha5 deployed | 2026-12-20

Deployed local release `207475a` (`v3-alpha5` with live request phase telemetry and `modelrelay-agent` CLI) to `<pilot-project>` using the two-stage compact-before-switch gate. Verified all 117 pilot project native threads/subagents had zero active or pending work and `<pilot-project>` was clean on `main...origin/main`. Backed up the prior portable executables, `live/`, `skill-state/`, user-bin receipts and pilot project `v2.7` skills to `local/backup-before-v3-alpha5-207475a`. Windows Defender (`MpCmdRun.exe -Scan -ScanType 3`) reported no threats in `local/staging-v3-alpha5-207475a`.

Installed all five verified release executables into `local/operator/` (preserving `skills-v2.7`), rendered `local/operator/skills-v3-alpha5` (manifest `4ff85b10ff4d258f54a5fbb35589e853895e81caf56ce4807a76529085b7d323`), installed `modelrelay-agent.exe` (`b00711e6efd1c1ee7eb550a3e0baf9f3582757ef5d84a660f205817f81a21a0e`) on `PATH` with receipt (retaining the reviewed `v2.7` `modelrelay-verify.exe` on `PATH` for clean rollback), and launched the operator (`127.0.0.1:1236`) and Windows tray via the independent desktop launcher.

After the user compacted pilot project Architect (run 141 settled idle; operator verified `phase: "idle"`, `active: 0`, `queued: 0`, unblocked), applied `modelrelay skills update --alpha <pilot-project>` (**transaction 10**). `skills status --alpha` and independent SHA-256 checks matched all three installed skills (`modelrelay-architect` `241baf0a1e90dcaacd71a1af8b7776d711988d05b80b0f468d109588320aed73`, `modelrelay-coordinator` `a2666d109bfd4d7a07619127f61fb30843bac487d56434aedcf6da7683d1ba9a`, `modelrelay-developer` `daf85610ba5a8dd6bde64085915dba1c0b9696fc2f293b5e761eed1702d9fceb`), left unrelated pilot project skills (`cpp-coding-standards`, `reverse-engineer-anything`) unchanged, kept the pilot project Git working tree clean, and confirmed `modelrelay-agent.exe` resolves from `<pilot-project>`.

In run 142 (idle reload, 4 warm `architect` reuses, 0 transitions, 0 failures), pilot project Architect reloaded `modelrelay-architect` via its native `skill` tool, verified all three on-disk SHA-256 hashes against the loaded body, ran `modelrelay-agent help` (exit `0`), confirmed `READY Architect v3 Alpha 5`, summarized the `v3-alpha5` workflow changes, and preserved its project state with zero checkout edits. Operator and tray remain running idle for pilot project testing; rollback available via `local\operator\modelrelay.exe skills rollback --alpha <pilot-project>`. First live pilot project `v3-alpha5` implementation batch **NOT RUN**.

## Alpha 5 steady-state parity with v2.7 | 2026-12-20

[Round 6](docs/alpha-comparison.md#round-6-optimization--v3-alpha5-inline-frozen-brief--flag-based-submitsettle-vs-v27--2026-12-20) (`6313153`) inlined compact frozen task details into `dispatch.brief` (eliminating normal-path `AG task` calls) and added plain CLI flags to `modelrelay-agent submit` and `settle` (keeping `FILE`/`-` stdin backwards-compatible) under `roles/v3-alpha5`. Offline checks passed (19 Rust tests, strict Clippy, `agent3` 16/16, `skills3` 1/1, `skills_cli` 27/27, `opencode_roles` 7/7, `verifier26` 11/11, `verifier27` 4/4). In the matched warm native T3 sequential trial, Alpha 5 passed with zero findings and **matched v2.7 across the steady-state loop** (**65.56 s** vs **65.66 s**: T1→T2 handoff `36.65 s` vs `36.66 s`, T2 Developer `17.65 s` vs `16.67 s`, final settle+`DONE` `11.26 s` vs `12.33 s`; `26` active requests vs `25`; total `157.07 s` vs `121.26 s` due to Run 1 startup variance and one disposable-fixture path retry on T1). Cleanup verified (`stop` exit 0, port 1236 closed, `lms ps` empty). pilot project remains on v2.7.

## Alpha 4 atomic settle --next & dispatch speedup | 2026-12-20

[Round 5](docs/alpha-comparison.md#round-5-optimization--v3-alpha4-settle---next--concise-dispatch-vs-v27--2026-12-20) (`07bf745`) added atomic `modelrelay-agent settle ASSIGNMENT FILE --next` and `roles/v3-alpha4` (skipping redundant `task_status` on unambiguous wakes, trimming narration, and enforcing numbered `skill → hash → READY → task` startup). Offline validation passed (19 Rust tests, strict Clippy, `agent3` 15/15 including `--next` gate tests, `skills3` 1/1, `skills_cli` 27/27, `opencode_roles` 7/7, `verifier26` 11/11, `verifier27` 4/4). In the matched warm native T3 sequential trial, Alpha 4 ran in **150.86 s / 26 requests** (Accepted, 0 findings; outside-Developer orchestration 93.84 s, T1→T2 handoff 28.11 s) versus v2.7 at **111.70 s / 24 requests** (Accepted, outside-Developer 80.75 s)—cutting Alpha's request overhead to just **+2 requests** over v2.7 and fixing Round 4's event-order slip. Cleanup verified (`stop` exit 0, port 1236 closed, `lms ps` empty). pilot project remains on v2.7.

## Alpha 3 timing validation & variance repeat | 2026-12-20

[Round 4](docs/alpha-comparison.md#round-4-timing-validation--v27-vs-v3-alpha3-reversed-order--variance-pass--2026-12-20) added a reversed-order native T3 sequential trial (`v2.7` 83.51 s / 22 reqs Accepted vs `v3-alpha3` 311.15 s / 32 reqs CLI-Accepted, with Coordinator extra `task_status` calls and a T2 `READY`-before-`HASH` order finding) plus a second 10-trial standalone OpenCode pass (Alpha 3 **10/10** across Rounds 3–4 with zero tool errors; v2.7 8/10, rejecting all generated-artifact trials). Clean happy-path standalone runs average +5.1 s for Alpha 3 (24.76 s vs 19.66 s); Alpha 3's timing advantage comes from avoiding v2.7's build-artifact/budget exception round trips (~54 s unload/load transition plus Architect turnaround). Cleanup verified (`stop` exit 0, port 1236 closed, `lms ps` empty). pilot project remains on v2.7.

## Alpha 3 standalone sweep & live phase telemetry | 2026-12-20

[Alpha 3](docs/alpha-comparison.md#round-3-repeat--alpha-3-v3-alpha3-and-live-progress-telemetry--2026-12-20) (`3c89a89`, `c25b9a5`) tightened the Developer blocker stop rule and skill-only hashing in `roles/v3-alpha3` and added generic live request phase (`unloading`, `loading` with `0–100%` backend IPC progress, `verifying`, `prompt_processing`, `generating`, `draining`) plus elapsed time to `GET /metrics`, `modelrelay status`, `modelrelay watch`, and the Windows tray without altering raw HTTP/SSE.

Offline validation passed: formatting, strict all-target Clippy for both workspace and `plugins/lmstudio-backend`, 19 workspace tests, 8 backend plugin tests, and 78 Python offline tests (`agent3`, `skills3`, `skills_cli`, `verifier26`, `verifier27`, `supervised`, `opencode_compat`, `opencode_roles`). Live on LM Studio 0.4.31, a cold load streamed real `loading developer` progress (`2%` → `79%` over 23.2 s) through `prompt_processing`, `generating`, and `idle`. All five `v3-alpha3` standalone OpenCode trials passed with **zero tool errors** (`blocked` fixed from 123.00 s / 11 reqs / failed to 28.00 s / 5 reqs / passed; `correction` 38.84 s vs v2.7's 41.64 s; `generated` passed while v2.7 rejected). Operator stopped with exit `0`, port 1236 closed, and `lms ps` verified empty. Native T3 sequential repeat for Alpha 3, direct upstream HTTP abort, native T3 Stop, and pilot project deployment **NOT RUN**. pilot project remains on v2.7 awaiting explicit rollout approval.

## Alpha 2 live comparison | 2026-12-20

[Alpha 2](docs/alpha-comparison.md#round-2-repeat--alpha-2-v3-alpha2-vs-v27--2026-12-20) (`1b442c2`, `20d1b64`) bound settlement to a private one-use dispatcher permit, replaced manual timestamps with local CLI timestamps (`activated`, `submitted_at`, `settled_at`), added JSON stdin (`-`) and pinned exact tool call recipes in `roles/v3-alpha2`. Offline checks passed: formatting, strict Clippy, 18 Rust tests (including preparation-disconnect preservation), 13 Alpha CLI tests, Alpha upgrade/rollback, 27 installer tests, 11 v2.6 and 4 v2.7 verifier tests, 12 supervised proxy tests and 10 isolated OpenCode tests (`stdin` closed).

In the matched native T3 sequential trial, Alpha 2 dropped from 636.61 s / 45 requests (Blocked) to **152.15 s / 29 requests (Accepted)** with zero transitions, zero self-settlements and non-Developer overhead within 3.2 s of the v2.7 control (128.17 s / 19 requests, Accepted). In the 10-trial standalone OpenCode comparison, Alpha 2 fixed the injected correction case (37.39 s vs v2.7's 44.12 s) and passed simple and generated-workspace cases, but **failed the missing-operands (`blocked`) case** (123.00 s, 2 tool errors, `correct: false`). Native SDK cancellation with verified idle/identity proof handed off to a same-instance HTTP follow-up through ModelRelay in 219–261 ms (generation) and 1023 ms (prefill at 25.5%), while HTTP disconnect drain remained 3.47–3.69 s. Disposable projects, temp files and agent state were removed, port 1236 closed and `lms ps` verified empty (pre-existing LM Studio service-mode listener on 1234 preserved). **pilot project remains on v2.7**; resolve the standalone `blocked` regression before rollout.

## Alpha live comparison blocked | 2026-12-20

The [disposable trials](docs/alpha-comparison.md) found a Developer could settle its own assignment before DONE. The Coordinator caught it, but the CLI had already advanced. Alpha also failed the injected correction. Both native projects produced correct files. Neither passed independent contract review. No deployment. The native SDK cancelled generation and prompt processing with terminal evidence. The relay continued to drain. Direct upstream abort was excluded by request. Operator shutdown verified empty.

## v3.0 Alpha offline candidate | 2026-12-20

The [agent CLI and migration guide](docs/agent-alpha.md) covers the separate release executable, opt-in pinned skills and managed rollback. No default route, live skills or inference behavior changed.

Passed workspace formatting, strict all-target Clippy, 17 Rust tests, 12 Alpha CLI cases, the Alpha installer migration, 27 existing installer tests, 11 v2.6 and 4 v2.7 verifier cases. The release binary returned valid help. Isolated OpenCode passed 7 role tests including Alpha delivery and 3 compatibility tests. HTTP transport with experimental harness passed 24 tests and the LM Studio spike passed 72 offline tests. The Windows shell job failed launcher independence in the first isolated run. The independent desktop rerun passed all 12 operator, 18 synthetic live CLI and 9 desktop cases.

**NOT RUN** — matched native T3 workload, actual model tokenization or performance comparison, active upstream cancellation, native Stop and live Alpha deployment. Full-tree hashing cost and human/model interpretation need real qualification. Current pilot project skills remain v2.7. Keep [live stages](docs/v3-alpha.md#implementation-and-acceptance-order) separately approved.

## v3.0 Alpha direction approved | 2026-12-20

The [plan and pilot project audit](docs/v3-alpha.md) record three v2.7 implementation batches, three user exceptions and three incorrect reconstructed hash receipts. Keep v2.7 active. Alpha implementation, comparison, HTTP cancellation qualification and rollout are **NOT RUN**. Start with the offline contract fixtures.

## Manual prefill harness prepared | 2026-12-19

[Engine comparison instructions](docs/prefill.md) cover isolated Windows runs, progress, resume and local JSON reports. Both profile plans and six offline tests passed. Four installed binaries advertised the required flags. CUDA 13 was absent. Read-only checks verified process refusal, DLL inspection and CPU, GPU and PCIe sampling. Harness model loading, live requests and performance comparison **NOT RUN**.

## pilot project v2.7 deployed | 2026-12-19

The [comparison report](docs/v27.md#disposable-timing-comparison--2026-12-19) covers 12 live disposable OpenCode trials. Both v2.7 default runs passed each scenario. Initial A and C blocked-task receipt failures are retained. All six warm trials passed. Workspace formatting, strict Clippy, 16 Rust tests, 27 installer tests, 11 legacy and 4 current verifier groups, 6 isolated role tests and 3 compatibility tests passed.

After native settlement, verified empty shutdown and backed up the portable executables, user verifier, receipts and v2.6 package. Defender reported no threats in staging. Installed the new binaries and user command. pilot project transaction 9 verified all three skill hashes against manifest `9bcaa9713446e39962a578344a0a33b67355284be3b7e7776744fc9bfc7c8dc9`. The existing Architect loaded the native v2.7 body, matched both child digests, checked verifier help and confirmed the new schema, observed dispatch timing, outcome evidence and root-only commits. No child role activation or new batch. Full T3 implementation under v2.7 NOT RUN. For future changes compact the existing Architect before switching versions.

## Ignored baseline deployed | 2026-12-18

After pilot project Architect and descendants settled, backed up the previous binaries and user receipt. Updated the user command and portable verifier from 7e4cd47. Both installed hashes and command resolution from pilot project matched SHA-256 `93729995dd7e8b64973690a45e6ee30dd84def44972b3a8c818e74a3cc35fe21`.

Live standalone OpenCode 2.5.1 used the existing local Architect route in a disposable Git project with ignored skills and a build fixture. With permissions limited to the Architect skill and exact preflight command, the model loaded v2.6 and invoked the verifier by name. Shell output and the final reply matched the independently computed plan ID. Two completed requests, two reuses, zero failures and zero transitions. Separate synthetic completion evidence passed before a same-size ignored file change caused rejection. Removed the temporary project. Relay and independent backend checks showed idle, zero queued, unblocked. T3 delegation and live Developer settlement NOT RUN.

## Ignored baseline candidate | 2026-12-18

The staged Windows verifier accepted two read-only synthetic preflights in the existing pilot project checkout, including ignored assets, local tools and build output. They returned the same ID in 2.86 and 2.80 seconds. No dispatch or checkout edits. All 11 verifier groups, 15 Rust tests, formatting and strict Clippy passed. Real agent settlement NOT RUN. User command replacement deferred during active research. See [baseline requirements](docs/v26.md#freeze-before-dispatch).

## pilot project verifier discovery | 2026-12-18

The portable bundle left the executable outside PATH. Installed the [user command](docs/v26.md#make-the-command-discoverable-on-windows) with a matching SHA-256 receipt. PowerShell and Git Bash resolved it from pilot project. The installed release passed a disposable plan and result check. Seven verifier groups and 15 workspace tests passed. The active research batch, project files and original portable release were untouched. Native agent invocation NOT RUN. The main pilot project checkout contains ignored local data that preflight treats as untracked. Implementation requires a clean isolated baseline.

## pilot project v2.6 installed | 2026-12-18

Checked 86 native records including subagents. No active or pending work observed. Updated the three managed project skills from v2.5 with the idle operator running. CLI status reported Installed v2.6 and all three independent SHA-256 checks matched the pinned release. Relay idle and unblocked after update. Existing conversations unchanged. Native reload and workload pilot NOT RUN.

## Live disconnect recovery verified | 2026-12-18

Deployed local release 57e2c8f with the v2.6 bundle and standalone verifier. Installed executable hashes matched staging. Previous CLI and tray backed up. No project skill files changed. The old operator was blocked with no active or queued clients. Verified its exclusive service and sole idle fifth load, stopped the operator, unloaded only that identifier and stopped its listener. After full LM Studio exit, cold startup verified empty and reconciled the preserved journal. Recovery digest matched. The earlier request remains of unknown outcome and was never replayed.

Five synthetic disconnect tests passed from an independent desktop launcher after the initial shell launch failed. Against the real Architect route, closed an HTTP 200 SSE stream after its first choices event. The operator still showed one active request before the next request. Diagnostic events recorded 2.264 seconds from disconnect to settlement. The follow-up returned HTTP 200 with one verified reuse. Final counts were one settled cancellation, one completion, zero failures, zero active or queued and unblocked. Independent backend check showed idle with zero queued. This exercised a client disconnect. Native T3 Stop, the cause of the prior block and the matched workload pilot remain unverified.

## Agent disconnect handling | offline only, 2026-12-18

The installed operator reported `inference_failed_or_cancelled`. That code alone cannot identify a manual stop. No live intervention, deployment, inference or backend reset was performed. The [offline candidate](docs/operator-cli.md#stopping-an-agent) holds the gate while discarding remaining output and requires terminal evidence and fresh idle verification. A stop observed during preparation skips dispatch. Settled cancellations are counted separately. Generation can continue after the client leaves.

Windows offline checks passed including formatting, strict workspace Clippy, 15 Rust tests, 12 operator controls, 17 synthetic live CLI tests plus one separately run established-stream cancellation case, 9 desktop fixture tests, 6 deadline tests, 12 supervised checks and 19 simulations. The initial isolated build omitted the verifier added to the workspace. The source-copy helper now includes it. Existing disconnect refusal checks remain intact. Native manual stops and real backend settlement NOT RUN.

## v2.6 offline candidate | 2026-12-18

[Release and pilot plan](docs/v26.md). Local checkpoints `374c032` and `41f2098`. Measured on Windows with Cargo 1.95.0 and isolated OpenCode v2.5.1. Workspace formatting and strict Clippy passed. 15 Rust tests, 25 installer tests, 6 verifier groups, 3 OpenCode compatibility and 6 role delivery tests passed. Historical role, receipt and M4 window suites passed 4, 8 and 5 tests respectively. An initial verifier fixture used the old Developer digest. The corrected test compares the pinned digest against freshly rendered v2.6 bytes.

T52 and T62 are reported cases represented by synthetic constraints. Native read denial was observed in isolation. T3 enforcement, live compliance, matched timing, deployment, real workload and operator discovery suites NOT RUN. No pilot project or live settings changes. Earlier deployment evidence follows.

Reviewed 2026-12-18 after local deployment of the v2.5 skills release from `7550e96`. The operator and tray were left running on the new build, idle on loopback port 1236 with no model loaded. The regular inspection plugin remains read-only and legacy qualification retains its limits.

## Windows job lifetime deployed 2026-12-18

The recovered operator later disappeared with the tray, plugin and service. Its last journal stage was serving at 18:03:42 local time. There was no recorded stop, panic or exit. The exact cause remains unproven. A probe in the development shell found a kill-on-close job. A breakaway child still belonged to an outer job, and the new release refused startup there.

The [shared launcher](docs/operator-cli.md#windows-launcher-lifetime) now requests breakaway and checks both host processes. A Windows fixture verified restrictive-job refusal, killed a disposable helper by closing its job, then verified the same responsive tray and authenticated operator survived. The first fixture assumed a nonzero kill exit code. Windows returned zero, so the fixture now distinguishes a timed natural exit and checks actual process termination within five seconds.

Formatting, Clippy, 15 root Rust tests and 35 isolated Windows checks passed. Installed through a hash-checked update with prior binaries backed up. Defender found no threats in staging or installed executables. Launched via Explorer. Independent Windows checks confirmed both hosts outside all jobs and the tray window responsive. The pinned service started under the independent operator. Windows reported job membership for the service itself. Its job owner was not determined. Startup recovered the interrupted journal with an unchanged digest and a separate matching receipt. Loopback ports 1236 and 1234 verified, idle and unblocked with zero residents. No live inference, forced live termination or reboot performed.

## Operator recovery deployed 2026-12-18

A later run ended at serving without a completion receipt. The termination cause remains unknown. The user shut down LM Studio during recovery attempts. The [new startup path](docs/operator-cli.md#recovery-after-a-forced-exit) started the pinned service cold and reconciled that journal. The original history SHA-256 was unchanged and matched the recovery receipt. Local lifecycle events confirmed two empty probes, recovery and readiness. Tray reopened, operator idle and unblocked on loopback 1236, backend on loopback 1234, independent inventory empty. Prior binaries backed up, installed hashes matched staging and Defender reported no threats.

Formatting, Clippy, 15 root Rust tests and 34 isolated Windows checks passed, including forced operator termination, surviving service refusal and cold recovery. Earlier fixture runs exposed stale synthetic status and a child exit race. The final suite passed after fixing both. Physical reboot, live inference and interactive tray recovery labels NOT RUN. Recovery occurs on Start. A surviving backend still requires independent resolution.

## Current goal

**[v2.5 bounded assignments](docs/project-skills.md#bound-each-task) | deployed locally, 2026-12-18.** Manifest `adc539a38bd45a2fba3ad68ab8b72c2e24505432aabe0dcbca46eb84310cf3de`. Finite task allowances, evidence checkpoints, reread and loop rules are advisory. pilot project had no active or pending native tasks at update. The CLI and independent file hashes verified all three managed skills after the v2.4 upgrade. Existing conversations were untouched. Reload the Architect skill before new work. Live T3 reload, compliance, timing improvements and pending-work behavior NOT RUN.

The release passed Windows resource checks. Defender reported no threats in staging or either installed executable. Both installed hashes matched staging. Prior binaries, receipt and skills were backed up. The previous relay stopped with listener shutdown unverified. The original LM Studio listener remained open with empty inventory. The new operator attached to it with desktop shutdown disabled. Verified the tray window and idle, unblocked operator on loopback port 1236.

Formatting, Clippy, 135 Rust test executions including spikes, Windows resource checks, 23 installer tests including v2.4 migration and rollback, and six isolated OpenCode delivery tests passed. Simulation, native inspection and routing, supervised peers, role contracts, receipts and M4 window checks passed.

The full offline script stopped at untargeted operator discovery. The running installed operator uses a different executable path. The operator suite failed one check and the separately run synthetic live CLI suite had eleven errors with Unverified status. Targeted stops of the disposable servers reported Blocked after their peers closed. All eleven exited. In an ignored copy changing only the control pipe prefix, all 12 operator and 13 synthetic live CLI checks passed unchanged. This leaves the standard discovery conflict unresolved. No production verification change or installed process shutdown.

**[Local v2.4 pilot](docs/project-skills.md#live-v24-pilot)** completed 25 requests without failures. pilot project's installed skills matched v2.4. The existing conversation was left untouched. Confirm actual pending background work is recognized before treating replacement prevention as proven.

**[Defender investigation](docs/v24-defender-investigation.md#basis-for-closure) closed locally as a suspected false positive.** Defender completed scans of the unchanged-source rebuild and installed copy with real-time protection enabled. No further ModelRelay detections appeared through 18:57 local time. The original files remain quarantined. Their digest and a vendor verdict are unavailable. Wider release remains on hold.

**[Independent source review](docs/v24-defender-investigation.md#independent-review-and-advisory-check)** found no suspicious change in the v2.4 source delta. Three RustSec advisory ranges include the existing `serde_json` 1.0.154 pin. Address these separately before release. The review did not establish a cause for the Defender detection.

**[Windows application identity](docs/roadmap.md#windows-application-identity)** deployed from `8b754d6`. Both MSVC binaries carry version 0.1.0, distinct descriptions and the M artwork at nine sizes. The CLI uses the same two-tone M for [five tray states](docs/operator-cli.md#windows-tray). Debug and release shell extraction passed at seven tray sizes. Live menu controls and inference passed. Error handling was checked offline only. Non-MSVC builds remain untested.

## First v2.4 deployment

**Windows Defender blocked the original build.** pilot project's three [skills](docs/project-skills.md#choose-the-v25-path) were upgraded and independently verified against manifest `62ef46abf332c0466e0bbcdf742cb4481e15ff40e609cf5f71651625370ac952`. The operator started and the tray window was present. Defender recorded detection `Trojan:Win32/Bearfoos.B!ml` for the deployed `modelrelay.exe` at 15:27:10 local time and successful quarantine at 15:27:38. No exclusion or restore was used.

The direct research pilot was cancelled. Coordinated research and live deadline validation were NOT RUN. The relay, plugin and tray exited. Both interrupted run directories were archived intact after separate cancellation, slot release, identity and idle checks, targeted unload and repeated empty inventories. Temporary pilot skills were removed. The pilot project conversation was not reloaded.

Offline evidence still holds for the [operator timeouts](docs/operator-cli.md#operator-timeouts-and-recovery). Six scaled loopback cases, 21 skill tests and both isolated OpenCode delivery cases passed. These checks do not establish binary safety or live agent compliance.

**Previous [Skills v2.3 pilot](docs/project-skills.md#live-v23-pilot).** One research question goes to a read-only Architect. Multiple assignments use a Coordinator on the Architect route and serial Architect researchers. Implementation routing is unchanged. The isolated OpenCode research sequence delivered all four requested skill bodies with one startup load, seven reuses and zero transitions over eight mock requests. This measured explicit routing and delivery. The live T3 pilot verified delivery and serial research routing over 21 requests with zero transitions. Strict coordinated reporting failed.

All 19 skill management tests, six isolated OpenCode tests and four historical role checks passed. A disposable installation created by the released v2.2 CLI upgraded, rolled back byte-for-byte and upgraded again. The portable operator and three pilot project skill files were subsequently upgraded and verified. Temporary pilot skills were removed.

## Installed operator

**Direct operator actions deployed, 2026-12-17.** CLI Start completed with stdin open and no input. Tray Restart changed the run ID on port 1236, Stop released the owned HTTP listener and Start restored the running relay without a confirmation dialog. The original and both test runs had matching completion receipts. The final run was idle with no resident. These checks exercised lifecycle only, with no inference. All 34 isolated checks passed, including draining a held stream. Use [doctor](docs/operator-cli.md) for the offline startup plan. Skill changes still require APPLY.

**Server-only preset deployed, 2026-12-17.** A cold `lms server start` on the installed desktop package created a background runtime with `--run-as-service`, no visible main window and a loopback listener. CLI Stop released the port and left that runtime open. The [deployed tray](docs/operator-cli.md#background-server-control) then started and stopped its HTTP listener twice on that runtime. A third run attached to an independently started listener and preserved it. No visible LM Studio window was observed during tray operation. Cleanup left both ports free and the runtime and tray open.

All 34 isolated tests passed. Exact cold flag delivery, restored and disabled listeners, changed runtime identity and repeat launch were tested with fixtures. A fully cold launch through the deployed tray was not independently repeated because the CLI-created service survived normal window close. No inference was run in this server-only trial. A direct OpenCode connection initially prevented the old operator from closing the desktop. The connection cleared before the approved manual shutdown.

## Previous desktop policy

**Owned desktop shutdown enabled and deployed, 2026-12-17.** The [installed policy](docs/operator-cli.md#graceful-desktop-shutdown) preserved the existing LM Studio process and listener on Stop. After a separate authorized desktop exit, Start launched LM Studio from zero processes. One Developer request returned HTTP 200 with one completion and no failures. Stop unloaded the resident, recorded empty, closed the original desktop and released both listeners. Both histories matched their completion receipts. The tray remained open. No Windows login startup was added.

All 31 isolated tests passed, including an interactive tray scenario and eight owned-shutdown cases. Replacement, active-client, late-resident and ignored-close scenarios used fixtures only. The final check and window close are separate operations, so exclusive use remains required.

## Earlier desktop evidence

**On-demand LM Studio launch deployed, 2026-12-17.** [Start](docs/operator-cli.md#on-demand-desktop-startup) passed both attachment to the running desktop and launch from zero processes and free ports. Closing the main window exited this idle desktop during the authorized test. The new process served loopback port 1234. Both operators started without a resident and stopped with matching history receipts. The existing session survived attachment. Both tests left the backend running after Stop. No inference was requested in these lifecycle checks. All 29 isolated Windows tests passed after fixing the synthetic forwarder's inherited nonblocking socket mode.

This earlier release left every listener open. The current release targets only its own desktop window and never invokes an untargeted HTTP stop.

**Portable tray deployed and live-tested.** On 2026-12-17 the [installed companion](docs/operator-cli.md#live-tray-acceptance) passed both T3 routes, one profile transition, restart with verified cleanup and stop. The external LM Studio listener stayed up with zero residents. Actual Explorer restart remains untested.

**Offline acceptance.** The [native companion](docs/operator-cli.md#windows-tray) passed 25 isolated CLI tests and one interactive desktop scenario using a disposable operator and mock backend. The test exercised both entry points, duplicate launch, cancellation, same-port restart, monitor-only exit, reattachment and a responsive stop during a held stream. The stream finished before the single owned unload. Menu acceptance caught a text encoding regression, corrected before the passing rerun. Release builds and GUI subsystem checks passed.

**Skills v2.2 deployed.** The [live comparison and baseline](docs/project-skills.md#live-v22-pilot) verified upgrade, same-session OpenCode reload, complete skill delivery, vision, 37 coding assertions and two profile switches. Coordinator shell calls after verification fell from three to zero. The Coordinator still narrated its receipt and repeated both Developer receipts. Strict reporting remains open. The real v2.1 project baseline was a research assignment with no Coordinator, so a matched project comparison is pending.

The three role files total 10,129 bytes, down from 11,846 (14.5%). This measures file size only. All 17 installer tests, two isolated OpenCode role checks and 12 historical contract and receipt checks passed. A disposable installation using the released v2.1 binary upgraded, rolled back byte-for-byte and upgraded again. No general speedup claim.

## Previous release

**v2.1 deployed on 2026-12-16.** The operator and three project skills matched the reviewed release. Both OpenCode routes accept images. The [live pilot](docs/project-skills.md#live-v21-pilot) passed visual checks and all 37 coding assertions with two profile transitions. Both standalone attachments exceeded the old 1 MiB limit. The [earlier Config failures](docs/request-size.md) remain probable size rejections.

**v2.1 strict workflow acceptance remains open.** Each child emitted and quoted an acknowledgement, but all combined the task identity and assigned reference into one field. The Coordinator repeated repository checks. The Architect still accepted. No speedup claim.

[Offline checks](TESTING.md#v21-request-and-session-acceptance) passed across separate runs. The default multi-run status test failed closed on an active installation with a different executable path. All 25 Windows operator and background checks passed in a disposable build with only the named pipe prefix isolated. The release uses the original prefix. All five standalone role and transport checks and three OpenCode compatibility checks passed with synthetic peers.

## Earlier trials

**Skills v2 deployed.** [Live reload and T3 pilot](docs/project-skills.md#live-v2-pilot). An existing standalone OpenCode session reloaded the complete upgraded Architect body. A fresh T3 batch delivered all four role bodies, passed 37 checks and used two profile transitions. Strict acceptance failed because the Coordinator omitted its required receipt and the Architect accepted the result. Repeated repository checks remain. Direct dispatch and matched speed measurements are outstanding.

Offline migration retained the three names and routes. A disposable v1 install upgraded, rolled back byte-for-byte and upgraded again. All 14 skill management checks, 12 historical contract and receipt checks and three focused CLI checks passed.

**[Manual T3 trial](docs/project-skills.md#trial-result) passed functional checks.** Native delegation, complete role delivery and a single autonomous edit improved the result from 1/32 to 32/32. Strict acceptance remains open because the Developer supplied the wrong worker reference and the parents accepted the discrepancy.

**M4 is in progress.** The [first W01 coding pilot](docs/w01-status.md) completed both assignments but failed exact handoffs and first-pass compilation. A separate Architect correction passed both smoke tests and the 24-case matrix. O02 and W01 remain open. Further [platform permission comparisons](docs/m4-restrictions.md#managed-full-access-comparison) are deferred to integration hardening.

**M3 supervised routing passed the live P01 sequence.** The [live report](docs/m3-live-routing.md) separates live results, isolated fault coverage and remaining limits. The supervised CLI is experimental. Live byte-for-byte transport parity and destructive fault behavior on this listener are unmeasured. Engine cancellation remains unverified.

**M1 assessment complete with a PARTIAL verdict.** The [approved live run](docs/m1-live-evidence.md) on the 0.4.31+1 desktop baseline passed all seven completed HTTP exchanges, queued cancellation and active HTTP blocking. The independent checker reconciled all 84 records and all three SDK observations. The fixed schedule produced one startup, two transitions and zero same-profile reloads.

**Last confirmed backend state.** On 2026-12-14 the restarted LM Studio process was empty before the fresh CLI window. After shutdown the same process held one Developer instance with all 40 load and nine prediction fields matching. Two observations showed idle with zero queued. The saved settings hash was unchanged. This does not resolve the historical W01 interruption or authorize reuse of either window.

**Prior checkpoints.** Isolated release replays passed for both prediction maps. Two [preflights](docs/m3-supervised-qualification.md) stopped before the separately authorized targeted recovery and successful supervised window.

**Earlier evidence.** The [loopback simulation](docs/m3-simulation.md), [isolated lifecycle checks](docs/m3-native-lifecycle.md), [process interruption tests](docs/m3-process-recovery.md) and [integrated routing suite](docs/m3-integrated-routing.md) passed offline. The [read-only plugin](docs/m3-native-inspection.md) passed six offline inspection tests, three historical configuration replays, [live empty discovery](docs/m3-observation-plan.md#live-result) and live Architect parity. Developer parity through the regular plugin remains open. Unattended native switching remains blocked.

## Evidence by gate

The [roadmap](docs/roadmap.md) defines acceptance. Update this table when new evidence changes a gate. PASS below applies only to the stated observation. PARTIAL identifies limited evidence. NOT RUN refers to the new implementation.

| Gate | Strongest evidence and remaining gap |
| --- | --- |
| R01 | [Bounded live PASS](docs/r01-readonly-evidence.md) for Rust and SDK resident/config parity. Sequential reads are non-atomic. |
| R02 | [Controlled live PASS](docs/r02-sdk-live-evidence.md) for both exact profiles, SDK parity and verified empty cleanup under operator assumptions. Hardware effectiveness remains open. |
| R03 | PARTIAL. [M1](docs/m1-live-evidence.md) passed nonstream, SSE, required tool, follow-up and fail-closed disconnect. Engine cancellation correlation and full live error coverage remain open. |
| R04 | PARTIAL. [Feasibility report](docs/r04-feasibility.md) includes the release harness, version review, measured overhead and live evidence. Production authority and redistribution review remain open. No runtime bridge approved. |
| C01 | PASS offline. [CLI and configuration tests](tests/acceptance.rs) cover two synthetic models, shared roles, invalid references, caps, paths and settings. |
| C02 | PASS offline. [Separate executable](fixtures/mock-backend/Cargo.toml), inert discovery, disabled and duplicate plugins, image pin and incompatible handshakes checked. |
| C03 | PASS for the [synthetic probe](docs/m2-contract.md). Seven fault modes blocked further calls across child restart, failed inspection and supervisor recreation. No automatic replay. |
| P01 | PASS [live](docs/m3-live-routing.md). One warm-up, two switches and two reuses for A,D,D,A. Zero same-profile reloads. |
| P02, P03 | Live FIFO, streaming, JSON and tool follow-up passed. Fragmented tool deltas, exact entity comparisons, HTTP errors, queue bounds and slow-reader pressure passed [offline](tests/supervised.py). No live upstream byte comparator on the new listener. |
| P04 | PASS for live queued cancellation and active blocking. No proof of native completion. |
| P05, P06 | Isolated fault tests passed, including [process interruption](docs/m3-process-recovery.md) and session loss. No live restart. Live metrics reconciled with both histories. |
| P07 | Temporary 128 verified on both routes, reasoning counts observed and saved 8192 restored. [Prediction audit](docs/m3-live-routing.md#prediction-audit) records configuration and unknown effects. |
| D02 | Partial. [Portable tray](docs/desktop-installation.md) passed interactive mock and live Windows acceptance. Actual Explorer restart pending. |
| D01 | Live external preservation, cold launch and graceful owned shutdown passed. Server-only listener lifecycle passed with an existing runtime. Cold service launch through the tray has fixture coverage. |
| D03 | Deferred by operator preference. |
| I01, I02, I03 | Partial. [Project skills](tests/skills_cli.py) passed install, simulated upgrade, rollback, removal and drift checks. General setup, service ownership and provider integration remain open. |
| I04 | Both routes served live T3 OpenCode reads through the Rust proxy. Catalog and configured limits were checked separately in [standalone OpenCode](docs/m4-opencode.md). |
| I05 | [Standalone skill delivery](docs/m4-role-delivery.md) passed. Nested role delivery failed despite matching receipts. T3 child skill discovery remains open. |
| O01, O02 | [Live asynchronous wake-up](docs/m4-live-receipts.md) passed. Three of four [nested runs](docs/m4-nested.md) completed the terminal tree. No run satisfied every O02 check. |
| O03, O04 | PARTIAL. Incomplete receipt rejected and no retry. Both protected inputs remained unchanged. Ambiguous dispatch and mutating scope enforcement remain open. |
| W01, W02 | [W01 attempt 1](docs/w01-status.md) rejected. Corrected diagnostic passed. Reproducible Windows release NOT RUN. |

## Boundaries that still block deployment

- **UNSUPPORTED in the [inspected SDK scope](docs/idle-identity-evidence.md)** â€” HTTP-to-native cancellation correlation, atomic drain, restart generation, exclusive access and atomic exact-instance unload. Idle with zero queued is a snapshot. Keep uncertain work blocked without retry, unload or gate reset.
- **Role receipt enforcement.** A worker can repeat a valid digest without receiving the role text. Check the actual handoff against the frozen role and reconcile each result with native identity before granting write access.
