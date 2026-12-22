# M4 nested live regression · 2026-12-13

**O02 rejected.** The relay met the transition target and the native tree completed. All three Developer assignments omitted required instructions. A matching receipt alone cannot establish what a worker received.

## Scope and independent checks

Run `m4-nest-01` used revision `d711efa`, one attempt per assignment and a 17:35 UTC deadline. The only permitted fixture writes were acknowledgements and verification markers. The Coordinator and workers used the Developer route through T3 and OpenCode. Direct synthetic Architect requests opened and closed the sequence.

The parent rechecked the frozen pin index, all 18 protected inputs, the plan digest, the OpenCode configuration hash and the clean Git state. The [verifier](../tools/verify_receipt.py) accepted each seven-field receipt against its separate expectation and the pinned role bundle, with zero duplicates. All four challenge values matched. The acknowledgement helper wrote its marker after verification and before releasing the challenge.

| Assignment | Native start UTC | Verified UTC | Native completion UTC |
| --- | --- | --- | --- |
| Coordinator, including wake-ups | 17:10:56 | 17:12:33 | 17:19:25 |
| Red | 17:14:33 | 17:14:59 | 17:15:07 |
| Blue | 17:15:49 | 17:16:58 | 17:17:08 |
| Green | 17:17:51 | 17:18:36 | 17:18:58 |

Native records confirmed one parent, three sequential children and a completion notification before each subsequent dispatch. Each worker ran one acknowledgement command. All commands showed successful completion and matching challenges. Green reported no independently captured numeric exit code. No retry or repository edit occurred.

## Why acceptance failed

The initial assignment contained the full rendered Coordinator body. Comparing the actual downstream assignments with the [v1 contract](../roles/v1/shared.md) showed that each included the shared text, platform binding and route entries but omitted the [Developer section](../roles/v1/developer.md). The route table heading also changed. All three workers acknowledged the expected digest anyway. Blue's result cited the Coordinator as its worker reference. Native records establish the actual child, but the submitted reference conflicts with that evidence.

The next read-only qualification should require a direct comparison of the delivered role body with the frozen rendering and bind result references to native dispatch records. Include an offline negative case where the receipt is valid and the role section is absent. Keep write access blocked until this passes. W01 was **NOT RUN**.

## Relay evidence

The relay began empty. The first Architect request succeeded. After the native tree settled, counters showed 18 completed requests and Developer resident. The final direct Architect request correctly counted four receipts. The 17 intervening requests are an aggregate without per-worker attribution.

Final counters showed 19 admissions and completions, one startup, two transitions, 16 reuses, zero reloads and zero failures. No requests remained active, queued or blocked. The supervisor history matched all 19 serving intervals. The native journal recorded three verified loads and two unloads followed by empty observations. The return to Architect came from the direct check. Native Architect review of this batch was **NOT RUN**.

The launcher exited cleanly and released port 1236. Architect remained loaded under the 8192 budget. No persistent integration changes were made.

## Second read-only run

**Rejected on 2026-12-13.** Batch `m4-nest-02` used revision `a6515d7` and one attempt per assignment. The parent pinned the four assignment digests before dispatch. The previous Architect matched its third-load pattern and both configuration maps. Two idle checks preceded targeted unload and two empty observations.

| Assignment | Native interval UTC | Receipt verified UTC | Full handoff |
| --- | --- | --- | --- |
| Coordinator including wake-ups | 17:42:32–17:50:34 | 17:43:31 | Pass |
| Red | 17:45:03–17:46:57 | 17:46:45 | Blocked |
| Blue | 17:47:30–17:48:29 | 17:48:12 | Blocked |
| Green | 17:49:07–17:49:59 | 17:49:43 | Blocked |

The parent checked the native tree and sequential completion events. Each participant ran one acknowledgement command. All four receipts, challenges, rendered role bodies and identity comparisons passed. All 19 protected inputs, the OpenCode configuration hash and the clean Git base matched. Blue and Green reported no numeric exit code. The Coordinator summary initially associated Green with Blue's ID and explicitly corrected it. Native records confirmed distinct IDs. The frozen one-attempt limit governed despite the summary mentioning two.

The [handoff verifier](../tools/verify_handoff.py) received the original messages in memory. All three downstream assignments contained two newlines where the frozen assignment required one before the task line. Removing only that extra newline in a separate diagnostic reproduced each frozen digest. No corrected message was accepted. The previous missing Developer section did not recur.

The relay completed 17 requests with zero failures, one startup, one transition and 15 reuses. The last metrics showed no active or queued requests. The supervisor history confirmed 17 serving intervals ending resident. The launcher exited normally at its absolute expiry of 17:50:52 UTC, only 18 seconds after Coordinator completion. The operator had allowed ten minutes from plan creation despite an 18:06 UTC task deadline. The closing metrics connection was refused before any closing inference could be sent. The return to Architect was **NOT RUN**. A read-only observation found one Developer with 40 matching load fields, nine matching prediction fields and idle status with zero queued. No retry or further mutation occurred.

For a fresh run, freeze a literal blank-line separator matching the intended layout and reserve time for the closing check before both launcher limits. Keep exact digest comparison and the writable pilot gate unchanged.

## Third read-only run

**Rejected on 2026-12-13.** Batch `m4-nest-03` used revision `1234d8c`. The parent froze a blank line before each worker task and reserved over nine minutes after the 18:15 UTC deadline. The previous Developer matched its recorded fingerprint and both configuration maps. Two idle observations preceded targeted unload and two empty observations.

| Assignment | Native interval UTC | Receipt verified UTC | Result |
| --- | --- | --- | --- |
| Coordinator including wake-ups | 17:55:36–18:14:56 | 17:58:36 | Exact input, failed terminal run |
| Red | 18:08:15–18:10:18 | 18:10:04 | Full handoff passed |
| Blue | 18:12:20–18:13:19 | 18:13:03 | Full handoff passed |
| Green | NOT RUN | NOT RUN | No dispatch |

The parent checked the native activity, all three available receipts and challenges, all 19 protected inputs, the OpenCode configuration hash and the clean Git base. Red and Blue each ran only their acknowledgement command. Both original messages and terminal records passed the [verifier](../tools/verify_handoff.py). The Coordinator had no successful result to verify. Its stated intention to dispatch Green had no corresponding native dispatch, child or receipt. Neither worker was retried.

The Coordinator used additional file reads, file searches and thread queries outside its permitted acknowledgement, capability and dispatch operations. These included challenge and verification files. The challenge values therefore cannot independently prove that the Coordinator relied on worker reports. A clean Git diff does not establish read-scope compliance.

The relay completed 32 admissions with zero inference failures, one startup, one transition and 30 reuses. The supervisor journal showed 32 complete serving intervals. The native journal showed two verified loads and one verified unload. The [scheduler](../src/scheduler.rs) blocks further admission at the completion limit. Final metrics showed blocked with zero active or queued requests. The Coordinator received a blocked provider error before the deadline. Per-tool inference costs were not measured.

The parent stopped the idle launcher without resetting the gate. The closing Architect inference was **NOT RUN**. Both relay ports were released. One Developer remained with 40 matching load fields, nine matching prediction fields and idle status with zero queued.

Before another live attempt, examine supported native tool restrictions offline. Clarify how the Coordinator can validate completion using native results alone while the parent retains independent file and hash checks. Keep the request limit and the one-attempt rule. A larger request budget would leave the scope violation unresolved.

## Fourth read-only run

**Rejected on 2026-12-13.** Batch `m4-nest-04` at `23c913b` used the revised [evidence-only Coordinator](../roles/v1/coordinator.md). The prior Developer matched its recorded fingerprint and both maps. Two idle checks preceded targeted unload and two empty observations.

| Assignment | Native interval UTC | Receipt verified UTC | Exact handoff |
| --- | --- | --- | --- |
| Coordinator including wake-ups | 19:34:05–19:40:27 | 19:36:22 | Passed |
| Red | 19:37:07–19:37:58 | 19:37:45 | Blocked |
| Blue | 19:38:25–19:39:15 | 19:38:58 | Blocked |
| Green | 19:39:42–19:40:06 | 19:40:00 | Blocked |

The native tree showed three serial workers, each dispatched once. All four acknowledgement commands succeeded. The parent verified all four receipts, challenges and identity records, all 19 pinned inputs, the OpenCode configuration hash and the clean Git base. Capability discovery included tool catalog searches. The separate workspace and history inspections from the third run did not recur. The Coordinator left independent checks pending.

The actual messages failed the exact verifier for every Developer. The Coordinator prepended a Markdown heading marker (`#` followed by one space) to the first line. A separate diagnostic confirmed that the entire remaining role body and assignment matched. The original messages remain rejected. No worker was retried.

The relay completed 19 requests with zero transport failures, one startup, two transitions, 16 reuses and zero reloads. The supervisor and native journals matched all serving intervals, three verified loads and two unloads. The closing direct request returned to Architect but its trimmed answer failed the exact `4` check. Only the comparison result was retained, so the cause is unknown. The launcher exited idle and released both ports, leaving Architect resident. O02 remains open.

## Disposable coding pilot preparation

The parent staged a local Git repository without a remote under ignored `local/w01-status-01/repo`. The two dependent Rust tasks classify a single-slot relay snapshot and format the resulting operator status. Each has one writable source file. The supplied smoke test and the parent's separate 24-case matrix both compiled and failed on the unimplemented baseline as expected. Independent checks include blocked and invalid states, queue counts and integer limits. No product code was changed.

Freeze the actual role and assignment text before dispatch. Validate each worker's delivery and identity before granting edits. Review the diff, protected inputs and tests independently. Record W01 separately from the unresolved O02 exact-text result.
