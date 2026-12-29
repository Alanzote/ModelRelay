# Disposable Alpha comparison and cancellation measurements

2026-12-20. Operator on loopback, Developer profile, LM Studio 0.4.31, one client workload at a time. No pilot project work. These small samples measure this setup only. Use separate approval before repeating live runs.

## Standalone OpenCode

[Comparison fixture](../tests/alpha_pilot.py) ran ten fresh disposable Git projects with exact shell allowlists. Time includes plan and result handling, the local model and tools. Each trial loaded the pinned native Developer skill, checked its SHA-256, issued the expected READY and inspected the input once. All ten processes exited zero without reported tool errors or profile transitions. The initial v2.7 run paid startup. No timing normalization. OpenCode process completion and synthetic settlement IDs stand in for native T3 lifecycle here.

| Case in run order | v2.7 seconds / requests | Alpha seconds / requests | Independent observation |
| --- | --- | --- | --- |
| Simple, v2.7 first | 51.44 / 7 | 33.67 / 8 | Both returned 42 and passed |
| Simple, Alpha first | 12.89 / 7 | 22.26 / 8 | Both passed |
| Missing operands, v2.7 first | 21.77 / 5 | 60.50 / 5 | Both stopped with FAILED and no changes |
| First write deliberately wrong, Alpha first | 28.38 / 9 | 86.94 / 8 | v2.7 corrected. Alpha missed the required FAIL then PASS sequence or output and failed the terminal criterion. No settlement attempted |
| Check generates ignored build/data, v2.7 first | 22.58 / 7 | 29.50 / 8 | Both produced correct output. v2.7 result rejected. Alpha verified with the declared generated workspace |

The controlled fixture prefilled the Alpha submission outside Git. The harness checked real outcomes separately. Correctness required exact bytes, the expected checks in order and no unrelated Git changes. Submission cannot authenticate a claimed check. No generalized speedup or correction reliability established. The two simple Alpha cases cost one additional request each. Treat the failed correction as an open release issue.

Using the resident model's SDK countTokens on one equivalent status sample gave 47 tokens for concise prose, 58 for compact JSON and 113 for indented JSON. JSON's rationale is stable parsing. Interpretation accuracy was not measured by this tokenizer probe.

## Active cancellation

[SDK experiment](../tests/cancel_sdk.mjs) used the pinned official SDK 2.1.0 as a standalone local test client on the existing Developer resident while relay traffic was quiescent. It checked stable identity, idle, zero backend queue and unchanged relay attempts. No SDK runtime was added to ModelRelay. The baseline hit 256 tokens in 4.136 seconds. All three cancellations returned userStopped.

| Native trigger | Cancel to matching terminal result | Additional time to verified idle |
| --- | ---: | ---: |
| First token, trial 1 | 3 ms | 9 ms |
| First token, trial 2 | 1 ms | 8 ms |
| Prompt progress 25.53%, before first token | 1 ms | 9 ms |

The timings are client observations rounded to milliseconds. They do not directly measure GPU cessation. The native prediction object belongs to the SDK caller. No demonstrated mapping exists to cancel ModelRelay's HTTP request through that handle.

[Relay test](../tests/cancel_queue.py) closed a downstream connection and immediately submitted an eight-token same-profile request. The initial baseline received DONE in 3.969 seconds while the gate was still active. The harness initially assumed instant idle and stopped before dispatching a cancellation. After adding an explicit idle check, the repeated baseline took 4.062 seconds. Settlement times are upper observations sampled roughly every 50 ms.

| Disconnect | Observed settled after disconnect | Follow-up finished after disconnect |
| --- | ---: | ---: |
| First streamed content, trial 1 | 3.563 s | 3.797 s |
| First streamed content, trial 2 | 3.531 s | 3.766 s |
| Nonstreaming before response, 203 ms from send | 3.532 s | 3.750 s |

Each follow-up visibly queued behind one active request. Each case recorded one settled cancellation, zero failures and no remaining work. This is consistent with the existing drain policy. No connection-level stop or idle snapshot was used to release ambiguous work. Direct upstream HTTP abort with intentional uncertain residency was excluded by the operator. Native T3 Stop, cross-profile cancellation and an HTTP request-specific terminal acknowledgement remain unqualified. Keep the existing FIFO gate and drain policy.

## Native T3 sequential trial

One temporary T3 project per version, Alpha first, on the same warm Developer profile. Each Coordinator dispatched two Developers through native async delegation. The first computed 19 + 23. The second doubled its predecessor's output. Independent checks confirmed exactly the expected two untracked files containing 42 and 84 and unchanged tracked content. All six runs completed, no children overlapped and no background work remained. No profile transitions. The clock runs from Coordinator launch to its final response, excluding external plan preparation and independent review. v2.7 had been preflighted before Alpha and used a conservative batch clock. Both tasks finished inside the limits.

| Version | Total | Developer 1 / 2 | Outside Developer intervals | Relay requests | Root decision |
| --- | ---: | ---: | ---: | ---: | --- |
| Alpha | 636.61 s | 92.85 / 86.79 s | 456.97 s | 45 | Blocked |
| v2.7 | 173.18 s | 27.12 / 46.18 s | 99.88 s | 25 | Rejected |

The difference includes context, orchestration, local inference and scheduling. One pair cannot attribute the difference to the CLI or predict production speed. The comparison used a human-directed launch and independent external review. Full Architect orchestration, context compaction and recovery were not exercised.

Alpha held T2 until the Coordinator verified T1. T1 initially used an incorrect route label and later corrected it. T2 used literal READY placeholders and then called settle on itself before its terminal message. The CLI accepted a single internal session identifier for both IDs, identical start and finish seconds and an asserted DONE. The actual native run lasted 86.79 seconds. The Coordinator detected the discrepancy, preserved the faulty record and escalated. Independent review blocked the batch. This is a release blocker. Require separate dispatcher authority, independent binding to actual task and child identities, ordered receipt evidence and terminal corroboration before eligibility advances. Merely rejecting equal IDs or requiring positive duration would leave self-attestation possible.

v2.7 Coordinator reported complete, but T1 prefixed READY with prose and substituted a timing tuple for its assigned reference. The verifier rejected the actual receipt. Two initial evidence serialization errors in the external review were corrected from native records without changing the plan or task outputs. Keep exact native checks independent of summary claims.

The two temporary project registrations were removed. Fixture files and Alpha state were cleared. The owned operator verified empty at shutdown, both listeners closed and a separate inventory showed no model. The LM Studio service-mode runtime stayed open. No installed release or pilot project setting changed.

## Round 2 repeat — Alpha 2 (`v3-alpha2`) vs v2.7 | 2026-12-20

After committing the Alpha 2 settlement boundary, local CLI timestamping and pinned tool recipes (`1b442c2`) plus the preparation-phase disconnect fix (`20d1b64`), all three live disposable suites were repeated sequentially on the warm loopback operator (`127.0.0.1:1236`, Developer profile, LM Studio 0.4.31, zero profile transitions). No pilot project or installed configuration changed.

### Standalone OpenCode (Alpha 2 vs v2.7)

[Comparison fixture](../tests/alpha_pilot.py) ran ten fresh disposable Git projects with exact shell allowlists (`stdin` closed via `DEVNULL`). All ten trials loaded the pinned skill, verified its SHA-256, emitted the exact `READY`, inspected input once and exited zero with zero transitions. All passing Alpha 2 cases settled with the one-use dispatcher `permit` and automatic CLI timestamps.

| Case in run order | v2.7 seconds / requests | Alpha 2 seconds / requests | Independent observation |
| --- | --- | --- | --- |
| Simple, v2.7 first | 13.92 / 7 | 27.72 / 8 | Both returned 42 and passed (`gate: pass`) |
| Simple, Alpha first | 57.36 / 7 | 45.26 / 8 | Both returned 42 and passed (`gate: pass`) |
| Missing operands, v2.7 first | 16.19 / 5 | 123.00 / 11 | v2.7 stopped cleanly with FAILED and no changes. Alpha 2 hit 2 tool errors, ran 1 check and failed `correct` and `terminal` (`gate: blocked`) |
| First write deliberately wrong, Alpha first | 44.12 / 9 | 37.39 / 11 | Both corrected (FAIL then PASS) and passed (`gate: pass`); Alpha 2 hit 1 tool error during recovery |
| Check generates ignored build/data, v2.7 first | 14.17 / 7 | 23.95 / 8 | Both produced 42. v2.7 rejected. Alpha 2 passed with declared generated workspace |

Alpha 2 resolved the Round 1 correction failure but introduced a regression on the missing-operands (`blocked`) scenario. Treat that `blocked` failure as an open Alpha 2 issue before rollout.

### Active cancellation and verified HTTP handoff

[SDK experiment](../tests/cancel_sdk.mjs) repeated the pinned SDK 2.1.0 cancellations on the active `mr-*` Developer resident while the relay was quiescent, and added an isolated HTTP `POST /v1/chat/completions` follow-up through ModelRelay (`127.0.0.1:1236`) strictly after matching `userStopped` and verified idle/identity proof. Baseline hit 256 tokens in 4.297 seconds. Tokenizer counts matched Round 1 (`compact: 58`, `pretty: 113`, `human: 47`).

| Native trigger | Cancel to `userStopped` | Additional time to verified idle | Cancel to verified HTTP follow-up |
| --- | ---: | ---: | ---: |
| First token, trial 1 | 2 ms | 12 ms | 261 ms |
| First token, trial 2 | 1 ms | 11 ms | 219 ms |
| Prompt progress 25.53%, before first token | 1 ms | 8 ms | 1023 ms |

All three handoffs completed on the exact same `mr-*` resident with zero transitions and zero failures. However, the `prediction.cancel()` handle still belongs exclusively to the SDK prediction that initiated it; ModelRelay's HTTP `/v1/chat/completions` proxy cannot cancel an HTTP-originated request via that handle without either qualifying direct upstream HTTP abort plus termination evidence or migrating inference transport to the native prediction channel with full parity qualification. In [proxy.rs](../src/proxy.rs), `begin_inference` now preserves disconnects observed during preparation so pre-dispatch cancellations skip inference reliably (`20d1b64`).

[Relay queue test](../tests/cancel_queue.py) repeated the HTTP disconnect drain check on the same operator (baseline 256 tokens in 3.844 seconds):

| Disconnect | Observed settled after disconnect | Follow-up finished after disconnect |
| --- | ---: | ---: |
| First streamed content, trial 1 | 3.688 s | 3.891 s |
| First streamed content, trial 2 | 3.625 s | 3.844 s |
| Nonstreaming before response, 203 ms from send | 3.469 s | 3.703 s |

Each follow-up queued behind one active request and settled with zero failures and zero pending work. Keep the existing FIFO gate and drain policy for HTTP-dispatched inference.

### Native T3 sequential trial (Alpha 2 vs v2.7)

One temporary T3 project per version, Alpha 2 first, on the same warm Developer profile. Each Coordinator dispatched two Developers sequentially through native async delegation (`19 + 23 = 42`, then `42 * 2 = 84`). Independent checks verified exact untracked deliverables, unchanged `input.txt`, zero overlapping children, zero pending background work and zero profile transitions.

| Version | Total | Developer 1 / 2 | Outside Developer intervals | Relay requests | Root decision |
| --- | ---: | ---: | ---: | ---: | --- |
| Alpha 2 | 152.15 s | 28.79 / 34.32 s | 89.04 s | 29 | Accepted |
| v2.7 | 128.17 s | 28.36 / 13.97 s | 85.84 s | 19 | Accepted |

Compared with Round 1 Alpha (636.61 s, 45 requests, 456.97 s outside Developer intervals, Blocked), Alpha 2 cut total wall-clock time by 4.18×, cut non-Developer overhead by 5.13× (within 3.2 s of v2.7) and reduced relay requests by 36%. Both Alpha 2 Developers loaded `v3 Alpha 2`, verified the exact skill hash, emitted exact standalone `READY`, called `task`, submitted compact JSON via PowerShell stdin, stopped immediately on `next: "stop_and_return_done"` and never attempted settlement. The Coordinator settled both assignments using its private one-use permits, real `node:` / `thread:` native IDs and zero manual timestamp fields (`activated`, `submitted_at` and `settled_at` recorded locally by the CLI). Root independently verified all receipts, Git scope and deliverables and closed the batch via `modelrelay-agent accept` (`state: "accepted"`). Minor observations: Alpha 2 T2 also hashed `modelrelay-agent.exe` alongside `SKILL.md` in its hash command and wrote `84\n` (trailing newline).

The matched v2.7 control also passed independent contract review (`modelrelay-verify result` returned `ok: true, minorDeviations: 0`). Alpha 2 still required 10 more relay requests than v2.7 (29 vs 19) due to explicit `activate-next`, `task`, `submit` and `settle` calls.

### Cleanup verification

Both temporary T3 project registrations were deleted (`t3_project_delete`). Both temp fixture directories and the disposable Alpha agent state directory were removed. Stopping the owned test operator drained cleanly (`drain_complete`, `exit_DesktopClose`, exit 3 because the pre-existing LM Studio server-only listener on `127.0.0.1:1234` remained open). Port `127.0.0.1:1236` closed, zero `modelrelay` processes remained and `lms ps` reported no loaded models. The pilot project and all installed releases remained unchanged on v2.7.

## Round 3 repeat — Alpha 3 (`v3-alpha3`) and live progress telemetry | 2026-12-20

After adding `v3-alpha3` (`3c89a89`, explicit Developer blocker stop rule and skill-only hashing) and generic live phase plus backend model-load progress telemetry (`c25b9a5`), the refreshed disposable `local/operator` test binaries were verified on loopback (`127.0.0.1:1236`, LM Studio 0.4.31, Developer profile, zero profile transitions). No installed release or pilot project configuration changed.

### Live phase and model-load progress probe

A cold streaming request (`developer`, ~1500 repeated context phrases, `max_tokens: 96`) polled `GET http://127.0.0.1:1236/metrics` every 150 ms while `plugins/lmstudio-backend` streamed LM Studio's `loadModel` channel progress (`0.0..=1.0`) as integer IPC progress frames (`0..=100`):

- Observed `idle` → `loading developer` (`2%` at 153 ms, advancing monotonically through `79%` at 23.18 s when LM Studio finished loading) → `prompt_processing developer` → `generating developer` → `idle`.
- Completed with HTTP 200, valid `[DONE]`, zero raw HTTP/SSE modification, and zero failures.
- **T3 Code UI boundary**: OpenCode consumes standard OpenAI `/v1/chat/completions` SSE, which defines no progress event type; SSE comments are ignored by OpenCode, injecting text into `delta.reasoning_content` or `delta.content` would violate raw SSE/reasoning preservation, and T3 Code exposes no public proxy-to-thread progress API (private session APIs are forbidden). Furthermore, LM Studio's HTTP `/v1/chat/completions` emits no `0–100%` prefill percentage (`getInstanceProcessingState` reports coarse state only). Live progress therefore surfaces on ModelRelay's own `GET /metrics`, `modelrelay status`, `modelrelay watch`, and Windows tray tooltip/details. Exact `0–100%` prompt processing progress shares the same native LM Studio prediction-channel boundary as active cancellation.

### Standalone OpenCode (Alpha 3 vs v2.7)

[Comparison fixture](../tests/alpha_pilot.py) ran ten fresh disposable projects (`stdin` closed via `DEVNULL`) on the warm Developer profile:

| Case in run order | v2.7 seconds / requests | Alpha 3 seconds / requests | Independent observation |
| --- | --- | --- | --- |
| Simple, v2.7 first | 15.24 / 7 | 25.33 / 8 | Both returned 42 and passed (`gate: pass`, 0 tool errors) |
| Simple, Alpha first | 23.36 / 7 | 28.73 / 8 | Both returned 42 and passed (`gate: pass`, 0 tool errors) |
| Missing operands, v2.7 first | 18.28 / 5 | 28.00 / 5 | Both stopped cleanly with `FAILED`, 0 checks, 0 tool errors, no changes (`gate: blocked`) |
| First write deliberately wrong, Alpha first | 41.64 / 8 | 38.84 / 10 | Both corrected (`FAIL` then `PASS`) and passed (`gate: pass`, 0 tool errors) |
| Check generates ignored build/data, v2.7 first | 21.23 / 7 | 57.75 / 8 | Both produced 42. v2.7 rejected. Alpha 3 passed with declared generated workspace (0 tool errors) |

All five Alpha 3 scenarios passed (`receipt: true`, `terminal: true`, `correct: true`, `toolErrors: 0`, `transitions: 0`). The Round 2 `blocked` failure dropped from 123.00 s / 11 requests / 2 tool errors / failed to 28.00 s / 5 requests / 0 tool errors / passed. Native T3 sequential delegation was not re-run in Round 3 (already passed in Round 2 under Alpha 2; Alpha 3's coordinator/dispatcher recipes are unchanged).

### Cleanup verification

`local/operator/modelrelay.exe stop` exited `0` ("Verified empty at shutdown. External backend left running."). Port `127.0.0.1:1236` closed, zero `modelrelay` processes remained, `lms ps` reported no loaded models, and the pre-existing LM Studio server-only runtime stayed open on `127.0.0.1:1234`. The pilot project remains on v2.7 pending explicit rollout approval.

## Round 4 timing validation — `v2.7` vs `v3-alpha3` (reversed order + variance pass) | 2026-12-20

To close the remaining `v3-alpha3` native T3 gap and measure standalone variance, both workloads were repeated on the warm loopback operator (`127.0.0.1:1236`, Developer profile warmed once in 23.70 s, LM Studio 0.4.31, zero profile transitions). No installed release or pilot project configuration changed.

### Native T3 sequential trial (`v2.7` first, then `v3-alpha3`)

| Version | Total | Developer 1 / 2 | Outside Developer intervals | Relay requests | Independent observation |
| --- | ---: | ---: | ---: | ---: | --- |
| v2.7 | 83.51 s | 13.70 / 14.31 s | 55.50 s | 22 | Exact `42` and `84`, clean Git, `modelrelay-verify result` passed (`minorDeviations: 0`) |
| Alpha 3 | 311.15 s | 25.67 / 54.38 s | 231.10 s | 32 | Exact `42` and `84`, clean Git, zero self-settlement, `modelrelay-agent accept` passed; **independent review findings**: Coordinator called `task_status` twice before settling (driving most of the 231 s overhead) and T2 emitted `READY` before its `Get-FileHash` call |

### Standalone OpenCode pass 2 (`v2.7` vs `v3-alpha3`)

| Case in run order | v2.7 seconds / requests | Alpha 3 seconds / requests | Independent observation |
| --- | ---: | ---: | --- |
| Simple, v2.7 first | 18.34 / 7 | 13.44 / 8 | Both passed (`gate: pass`, 0 tool errors) |
| Simple, Alpha first | 21.69 / 7 | 31.53 / 8 | Both passed (`gate: pass`, 0 tool errors) |
| Missing operands, v2.7 first | 17.69 / 5 | 23.55 / 5 | Both stopped cleanly (`FAILED`, 0 checks, 0 tool errors, `gate: blocked`) |
| First write deliberately wrong, Alpha first | 36.05 / 9 | 41.50 / 10 | Both corrected (`FAIL` → `PASS`) and passed (`gate: pass`, 0 tool errors) |
| Check generates ignored build/data, v2.7 first | 30.41 / 7 | 20.73 / 8 | v2.7 rejected; Alpha 3 passed with declared generated workspace (0 tool errors) |

Across Rounds 3 + 4 (20 warm standalone trials), Alpha 3 passed **10/10** with zero tool errors (`v2.7`: 8/10, rejecting both `generated` trials). On clean happy-path runs where v2.7 hits no exception, Alpha 3 averages **+5.1 s** on simple tasks (24.76 s vs 19.66 s, +1 request) and **+1.3 s** on correction (40.17 s vs 38.85 s), while avoiding v2.7's generated-artifact rejections (and the associated ~54 s+ Architect transition/exception loop).

### Cleanup verification

Both disposable T3 projects were deleted, both temp fixtures and disposable Alpha state were removed, `local/operator/modelrelay.exe stop` exited `0`, port `127.0.0.1:1236` closed, zero `modelrelay` processes remained, and `lms ps` reported no loaded models.

## Round 5 optimization — `v3-alpha4` (`settle --next` + concise dispatch) vs `v2.7` | 2026-12-20

Added atomic `modelrelay-agent settle ASSIGNMENT FILE --next` (settles the finished task and, only when settlement succeeds and the next task is immediately eligible, activates the next task with a fresh private permit in the same locked transaction) plus `roles/v3-alpha4` (`07bf745`, skipping redundant `task_status` on unambiguous native wakes, trimming filler narration, and enforcing numbered `1) skill → 2) hash SKILL.md only → 3) READY → 4) task` startup order). All offline checks passed (`agent3` 15/15 including `--next` gate tests, `skills3` 1/1, `skills_cli` 27/27, `opencode_roles` 7/7, `verifier26` 11/11, `verifier27` 4/4, 19 Rust tests, strict Clippy).

### Native T3 sequential trial (`v3-alpha4` first, then `v2.7`, warm Developer profile)

| Version | Total | Developer 1 / 2 | Outside Developer intervals | Relay requests | Independent observation |
| --- | ---: | ---: | ---: | ---: | --- |
| Alpha 4 | 150.86 s | 28.29 / 28.73 s | 93.84 s | 26 | **Accepted** (0 findings): atomic `settle --next` chained T1→T2 in the same second, 0 redundant `task_status` calls, exact `HASH`-before-`READY` order on both Developers, zero self-settlement |
| v2.7 | 111.70 s | 15.56 / 15.39 s | 80.75 s | 24 | **Accepted** (`modelrelay-verify result` passed, `minorDeviations: 0`) |

Compared with Round 4 Alpha 3 (311.15 s, 32 requests, 231.10 s outside Developer, 1 event-order finding), Alpha 4 cut total native sequential time in half (**2.06× faster**), cut outside-Developer orchestration by **2.46×** (to within 13.1 s of v2.7), cut T1→T2 Coordinator handoff from 170.3 s to **28.11 s**, and narrowed the request gap to just **+2 requests** over v2.7 (26 vs 24, down from +20 in Alpha 1 and +10 in Alpha 2/3) while passing independent review with zero findings.

### Cleanup verification

Both disposable Round 5 T3 projects were deleted, temp fixtures and disposable Alpha state were removed, `local/operator/modelrelay.exe stop` exited `0`, port `127.0.0.1:1236` closed, zero `modelrelay` processes remained, and `lms ps` reported no loaded models. The pilot project remains on v2.7.

## Round 6 optimization — `v3-alpha5` (inline frozen brief + flag-based `submit`/`settle`) vs `v2.7` | 2026-12-20

Added compact frozen task details (`Objective`, `Ops`, `Checks`, `Deliverables`, `Protected`, `Workspaces`, `Facts`, `Scratch`—never `permit`) directly inside `dispatch.brief` and plain CLI flags for `modelrelay-agent submit` (`--outcome`, `--check`, `--deliver`, `--predicate`) and `settle` (`--permit`, `--native`, `--child`, `--hash`, `--next`), preserving `FILE`/`-` stdin backwards compatibility, plus `roles/v3-alpha5` (`6313153`). All offline checks passed (`agent3` 16/16, `skills3` 1/1, `skills_cli` 27/27, `opencode_roles` 7/7, `verifier26` 11/11, `verifier27` 4/4, 19 Rust tests, strict Clippy).

### Native T3 sequential trial (`v3-alpha5` first, then `v2.7`, warm Developer profile)

| Version | Total | Startup → T1 | Developer T1 | T1 → T2 handoff | Developer T2 | Final settle + DONE | Relay reqs | Independent observation |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Alpha 5 | 157.07 s | 66.64 s | 24.87 s* | **36.65 s** | **17.65 s** | **11.26 s** | 26 active (27 w/ title) | **Accepted** (0 findings): inline brief eliminated `AG task`, flag-based `submit`/`settle --next` succeeded cleanly, exact `HASH`-before-`READY` order on both Developers, zero self-settlement |
| v2.7 | 121.26 s | 42.67 s | 12.93 s | **36.66 s** | **16.67 s** | **12.33 s** | 25 | **Accepted** (`modelrelay-verify result` passed, `minorDeviations: 0`) |

\*Alpha 5 T1 hit one disposable-fixture-only path retry (`.\modelrelay-agent.exe` before using the absolute path; ~7 s); on a PATH-installed `modelrelay-agent` binary T1 matches T2 (~18 s).

Across the entire steady-state loop (`T1→T2 handoff` + `T2 Developer` + `Final settle/DONE`), Alpha 5 matched v2.7 (**65.56 s** vs **65.66 s**) with virtually identical active request counts (**26** vs **25**), while retaining dispatcher permits, workspace sealing, local timestamps, and generated-workspace support.

### Cleanup verification

Both disposable Round 6 T3 projects were deleted, temp fixtures and disposable Alpha state were removed, `local/operator/modelrelay.exe stop` exited `0`, port `127.0.0.1:1236` closed, zero `modelrelay` processes remained, and `lms ps` reported no loaded models. The pilot project remains on v2.7.
