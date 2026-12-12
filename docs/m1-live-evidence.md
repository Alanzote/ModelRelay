# M1 consolidated live qualification · 2026-12-12

**Normal HTTP, FIFO, queued cancellation and active HTTP blocking passed. Efficiency passed for the fixed schedule. R03 and R04 remain PARTIAL.** The [approved v2 window](consolidated-qualification-batch.md) ran once on clean `main` at `5725b6e` with the release harness from `e869921`. No retry, cleanup or service stop followed.

**Last observation.** After the intentional disconnect, the final Architect instance still matched its full configuration. The processing snapshot did **not** satisfy the idle and zero-queued predicate. Its precise status was not recorded. The harness retained the block and exited without unloading. No later probe was made. The journal grants no recovery authority. Any recovery requires a new, separately authorized exact-instance decision.

## Scope and preflight

The installed desktop file at the running process path matched LM Studio 0.4.31+1 and the [R04 hash](r04-feasibility.md). Node 26.13.0, SDK 2.1.0, the release binary, 16 source and lockfile bindings, both profile references and the observer script matched. The pure plan reproduced the approved bytes exactly. No refresh was needed. The local backend port was listening and the spare listener port 1237 was free.

One read-only SDK list from 12:25:00.093 to 12:25:00.427 UTC found zero residents. A separate consent assertion bound the reviewed plan after that check. The executor bound 1237, required empty native residency before each load and used loopback 1234. Operator exclusivity was an assumption. Identifier-only unload still has a race between inspection and mutation. No engine version or exclusive lease was established.

The single execution ran from 12:25:16.609 to 12:26:58.713 UTC. Monotonic elapsed time was **102.089 s**, exit 0, empty stderr. The printed result matched the durable result. The [independent verifier](../spikes/lmstudio-readonly/tools/verify_batch.py) reconciled all 84 ordered events and the summary. Each of the three separate SDK files also matched its journal entry, before/after identity, expected 40-field profile and nine base prediction fields. This establishes observed configuration parity. Effective hardware behavior remains unmeasured.

## Lifecycle and efficiency

| Verified load | Context | Load to clean close | Config check | SDK parity check | Unload to acknowledgement | Empty check |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Initial Architect | 524,288 | 33.132 s | 1.421 ms | 271.243 ms | 4.223 s | 0.341 ms |
| Developer | 65,536 | 23.192 s | 3.070 ms | 257.680 ms | 4.275 s | 0.354 ms |
| Final Architect | 524,288 | 22.094 s | 1.517 ms | 276.045 ms | Skipped by design | No unload |

The three load intents led to three verified loads. Two unload intents had acknowledgements followed by verified empty residency. Comparing consecutive full configurations gave one startup, two profile transitions and zero same-profile reloads. The second Architect load used a distinct temporary identifier. This fixed sequence began empty and selected each profile before accepting its requests. P01 still requires a request-driven scheduler starting from verified Architect residency.

Load and unload intervals summed to **86.916 s**, or **85.1%** of the process time. These intervals include journal I/O and exclude separate verification. The workload used short synthetic outputs. No general latency or throughput claim follows from this proportion.

## HTTP observations

| Exchange | HTTP | Entity bytes | Completion tokens | Response duration |
| --- | ---: | ---: | ---: | ---: |
| Architect nonstream | 200 | 1,036 | 69 | 3.181 s |
| Developer nonstream | 200 | 1,061 | 84 | 1.945 s |
| Developer SSE | 200 | 17,754 | 49 | 0.748 s |
| Required fixture tool | 200 | 1,058 | 49 | 1.651 s |
| Mapped follow-up | 200 | 722 | 10 | 0.712 s |
| FIFO first | 200 | 1,266 | 132 | 2.018 s |
| FIFO second | 200 | 1,634 | 201 | 2.974 s |

All seven completed entities matched the bytes of their own upstream exchanges. All acceptance predicates passed. SSE had nonempty reasoning, stop, usage and DONE. The single required call had a valid ID and exact fixture arguments. The follow-up used that ID and returned the expected literal. No actual tool ran. Response times cover dispatch through downstream socket completion. They do not measure time to first token or isolated proxy overhead.

Nine admissions produced eight upstream attempts. While the first FIFO completion permit was retained, the third FIFO client left the queue after 0.607 ms without a load or upstream attempt. The second acquired the permit after 6.981 ms and completed. This measured contention during verification, with the first HTTP body already complete.

The eighth upstream exchange intentionally disconnected during an incomplete Architect stream. The harness observed first nonempty data and an active gate, then recorded interruption after 690.108 ms. The trigger was exercised, with no clean completion race. The last snapshot took 5.704 ms. No subsequent request, lifecycle mutation or automatic release occurred. HTTP disconnect cannot establish engine cancellation or quiescence.

## Reconciliation records

The [runbook](consolidated-qualification-batch.md) gives the commands and limits. The execution used the reviewed manifest and a fresh local consent assertion. The journal, SDK observations, manifest, consent and verifier output remain under ignored `local/`. No live prompt, response body, tool arguments or credentials appear in this report.

| Artifact | SHA-256 |
| --- | --- |
| Reviewed manifest | `96c8075c7f12a3ab73b8b82e0586ee7e695ade57b3d3ba389a4667290775521c` |
| Journal | `0e0e9544086cc167136767bc55be4932fef1d3f3956bfb696ec6b0910f336f52` |
| Result | `c3ba2b3aee71bc21fed7fae82babed81877380b4c3a62948172ce20746b8cb0c` |
