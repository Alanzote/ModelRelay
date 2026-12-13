# M3 supervised routing · 2026-12-13

**The live request-driven routing sequence passed.** The Windows release CLI and the separate native-live plugin at `493e88d` served both profiles through one loopback listener against LM Studio 0.4.31+1. Qualification assumes exclusive operator use, acknowledges identifier-only unload races and uses experimental idle observations. These results do not establish unattended control.

## Recovery and preparation

Two [earlier preflights](m3-supervised-qualification.md) stopped before mutation. The operator independently reported the earlier interrupted session resolved and subsequently authorized clearing the observed Architect instance and continuing M3 tests. An operator-side Node WebSocket check compared the sole resident with the last Architect instance from the [preceding batch](m3-resident-review.md). On one connection it checked model, identifier, instance reference, device, context, all 40 load and nine prediction fields, idle status and zero queued work twice, over a second apart. The second verification was under one second old when the targeted unload was sent. The acknowledgement and two empty reads completed at 11:55:59 UTC. This separate recovery action is excluded from proxy counters. It did not reset the earlier gate or prove native cancellation.

The fresh review used the same 128 schedule, a new directory and a fresh expiry. The pinned observation CLI independently returned two empty lists. The operator runner backed up the original saved settings, persisted restoration instructions, replaced only the checked reasoning budget and verified the temporary digest. The proxy started with empty residency and zero loads. Elapsed time from the empty report to the final restoration record was 174.089 seconds, from 11:56:17.824 to 11:59:11.912 UTC.

## Acceptance

| Gate | Observed result | Limit |
| --- | --- | --- |
| P01 | PASS live. A warm-up loaded Architect. Architect SSE, Developer tool request, Developer follow-up and Architect JSON then produced exactly two switches and two reuses. Both load and base prediction maps were checked by the plugin. | A single physical model and two profiles were exercised. |
| P02 | PASS for live overlap. During an open Architect stream three waiters were observed. Canceling the first Developer waiter left two queued with only six total attempts. Architect reuse then Developer switch completed in order. | Queue overflow and slow-reader pressure were exercised offline. |
| P03 | Live JSON, reasoning, SSE completion, required tool and synthetic result with the observed call ID passed. No real tool ran. The isolated peer verified exact bytes for fragmented arguments, IDs, reasoning, usage, finish, DONE and an HTTP error. | No upstream byte tap on this live listener. Live byte equality, error injection and slow-reader stress remain unmeasured here. |
| P04 | PASS for blocking. The canceled waiter caused no load or inference. Closing the last Architect stream after its first data line left the gate blocked with one failed exchange. | First data need not be a generated token. No proof of engine cancellation or authority to resume. |
| P05 | PASS for isolated faults. Occupied startup also stopped a real preflight. Lost replies, drift, queued work, session loss before a switch, endpoint collision, stale directories and process interruption were tested offline. | No live application restart, destructive fault injection or automatic recovery. |
| P06 | PASS live. Ten metric snapshots reconciled with both histories. The terminal snapshot had no active or queued requests. The host journal ended in serving, while the child retained a verified load. | Zero proxy work after disconnect does not establish engine idleness. |
| P07 | The temporary 128 map was verified after each load. Both routes returned reasoning. The original 8192 file was restored byte-for-byte and its checked value verified. | Configuration and usage observations do not establish causal enforcement of every setting. |

### Whole-window accounting

Ten chat requests yielded nine upstream attempts, eight completed responses, one canceled waiter and one intentional active interruption. The full schedule added overlap and interruption to P01, yielding one startup, four transitions, four reuses and zero same-profile reloads. The plugin history recorded five verified loads and four verified empty unloads. Total verified load time was 113.578 seconds and unload time was 16.566 seconds. These timings include verification. Queue time is cumulative across callers.

### Prediction audit

Architect JSON responses reported 97, 128 and 82 reasoning tokens. Developer reported 51, 53 and 99. The first Architect SSE contained reasoning without a token count. A single count of 128 is consistent with the budget. It does not prove a hard cap or exhaustion behavior. Requests specified high effort and a 512-token output limit. The largest reported completion was 287 tokens. No maximum-length claim follows.

Both profiles configured temperature 1, top K 20, top P 0.95 and min P 0. The load thread-pool field was 8 and the base prediction CPU thread field was 12. These are distinct settings. Effective threads, sampler behavior, repetition and presence penalties and template effects remain unknown.

**Terminal state.** The owned proxy exited and the saved file matched the verified original backup. The last verified resident was Architect with the temporary 128 configuration. No post-disconnect model cleanup or probe followed. A restored file does not change an already-loaded instance. Treat that instance as uncertain.

## Private evidence

The ignored review and evidence directories use run ID `4d27f77c-273e-4301-bf9e-56fcf359349c`. No raw HTTP bodies, tool arguments or guest credentials are included in the report.

| Artifact | SHA-256 |
| --- | --- |
| Plan | `9dc36f6f5c2eb63c416d92a0ac0a8bc5a60e42c81aa95c3994d5a4ad32ce912c` |
| Redacted events | `c7d2d256bab446b5d439697985a460831c6347322019ac106be945281d414784` |
| Host history | `e08683b0788fa1b7d705c43752d3e9c7e6830285964cd98086baa983588a2a6b` |
| Plugin history | `536db31affd55e58e7a23317149d7905a6de4f51c4f0fd705147cdb008e99b77` |
| Restored file | `929c7df681a24af814662924aadaf9112b54dd984c657a701923a555e26ab928` |
