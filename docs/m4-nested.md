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
