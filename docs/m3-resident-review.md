# M3 single-resident review

**Executed once on 2026-12-13. Approval spent.** The regular plugin matched Architect on LM Studio 0.4.31+1.

## Live result

The user authorized full LM Studio tests and reported an empty backend. The [v2 batch](consolidated-qualification-batch.md) supplied the expected Architect resident. Its schedule matched the previously reviewed run after replacing the UUID, temporary identifiers and expiry. The SDK independently confirmed empty residency before loading. The Windows listener owner and desktop hash matched the [version review](r04-feasibility.md). No other client connection was visible at preflight. Exclusive use remained an operator assumption.

The release executor ran from 11:36:21.324 to 11:37:53.391 UTC, about 92.07 seconds of wall time. It exited successfully with empty stderr and its output matched the durable result. The [independent verifier](../spikes/lmstudio-readonly/tools/verify_batch.py) reconciled 84 journal entries. All three SDK files matched the journal and the staged M3 expectations for Architect, Developer and Architect, including all 40 load and nine base prediction fields.

| Check | Measured result |
| --- | --- |
| Normal requests and FIFO | PASS. Seven complete responses, including SSE and the synthetic tool sequence. |
| Queued cancellation | PASS. One of nine local requests abandoned before upstream dispatch. Eight upstream inferences total. |
| Fixed schedule | PASS. One startup, two profile transitions, zero same-profile reloads. Three loads took 33.271, 17.105 and 22.112 seconds. Two verified unloads took 3.999 and 4.071 seconds. |
| Final disconnect | HTTP blocking passed. The idle predicate was false. Engine cancellation remains unverified and the functional verdict is PARTIAL. |

At 11:38:01.127 UTC the separate pinned M3 CLI observed Architect in 94 ms. Exactly one profile matched all 40 load and nine base prediction fields. The batch result established the expected profile before inspection. No other client connection was visible at the second preflight. The reader retained no instance identifier, so continuity between processes is unproven. Developer was checked by the SDK during the batch and remains untested live through the regular plugin.

Architect was left loaded. No recovery, retry, service stop or settings change followed. This scripted batch does not qualify live request-driven routing. The read-only result grants no ownership or permission to release the blocked gate.

### Private evidence digests

Run `6d350b1e-1cd3-423f-9524-eda874ac90ad` used the release harness pinned in R04. SHA-256 digests for the ignored evidence follow.

- Plan `1093613ec8112df40d8ccafb3a56d17ea45645f8d0b2bd05b091cf92c5a3b318`
- Journal `383944275fc291a3a6554a1d6aa680dd1d369657ffbf3d89f55fe28cd8591abd`
- Result `c3ba2b3aee71bc21fed7fae82babed81877380b4c3a62948172ce20746b8cb0c`

## Historical review

**Prepared 2026-12-13.** This review covers one read-only observation of an already-loaded Architect or Developer profile. The [empty discovery](m3-observation-plan.md#live-result) used a separate, spent approval.

The private plan is `local/m3-observe-0f217aa5-1ae0-486a-aead-4f56575af5ed/plan.json`. Its SHA-256 is `d0176ef6f99e36a79ae1feec3a1a5924027217dd8063783c6ef5b995156353eb`. It expires on **2026-12-14 at 11:33:56 UTC (08:33:56 São Paulo)**. Expiry or drift requires a new review.

The four staged files are byte-identical to the [tested release package](m3-observation-plan.md#reviewed-package). The M1 plan and journal hashes matched. Passive Windows inspection confirmed the loopback listener and LM Studio 0.4.31+1 desktop digest. An established connection was present during preparation and later closed. Current residency and idleness remain unknown.

Apply the [operator checks, limits and verdicts](m3-observation-plan.md#one-permitted-operation-after-approval) to this new plan and directory only. Require fresh explicit consent, confirmation of the expected profile and idle clients. Defer before consumption if any client remains connected on port 1234. Never disconnect a client or arrange a load. Recheck all pins before recording consumption exclusively.

Allow one CLI and child, one guest WebSocket connection, up to four reads and 20 seconds total. Require stable identity and a unique match to the declared profile across 40 load and nine base prediction fields. An empty result spends the attempt without exercising parity. Report any unexpected match or mismatch. No retries, inference, mutation, service control or recovery. Live switching stays blocked regardless of outcome.
