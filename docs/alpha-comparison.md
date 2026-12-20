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
