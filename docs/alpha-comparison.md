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

Both temporary T3 project registrations were deleted (`t3_project_delete`). Both temp fixture directories and the disposable Alpha agent state directory were removed. Stopping the owned test operator drained cleanly (`drain_complete`, `exit_DesktopClose`, exit 3 because the pre-existing LM Studio server-only listener on `127.0.0.1:1234` remained open). Port `127.0.0.1:1236` closed, zero `modelrelay` processes remained and `lms ps` reported no loaded models. pilot project and all installed releases remained unchanged on v2.7.
