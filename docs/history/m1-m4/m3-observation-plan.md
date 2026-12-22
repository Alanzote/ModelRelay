# M3 single live observation review

**Executed once on 2026-12-13. Approval spent.** The [read-only plugin](m3-native-inspection.md) passed live empty-list discovery. Resident configuration parity was **NOT EXERCISED**. The review below is historical and grants no further access.

## Live result

The separate user approval covered the exact plan digest below. Preflight confirmed the clean source and lockfiles, unexpired plan, exact package inventory and four artifact hashes. Windows showed one listener on 127.0.0.1 port 1234, owned by the expected LM Studio desktop image. Its version and digest matched the review. No established client connection was visible on that port at preflight.

The operator recorded consumption exclusively at 11:31:42.061 UTC (08:31:42 in São Paulo). The CLI returned successfully at 11:31:42.167 UTC. Monotonic process time was 94 ms, excluding the preceding consumption write. The response reported empty residency, zero load fields, zero prediction fields and no matching profile IDs. The reviewed reader requires two empty list results for this outcome and skips both configuration RPCs. No raw frames were retained.

The [M1 window](m1-live-evidence.md) left Architect loaded. This later observation does not establish when or why residency changed, whether the earlier prediction completed, or whether any instance is safe to manage. No retry, load, unload, inference, service action or application configuration change occurred. Keep the existing block. Another observation requires a new review and approval.

## Reviewed package

The private plan is `local/m3-observe-45eab6f7-f46d-4a0c-8aa9-2e7d529a4407/plan.json`. Its SHA-256 is `ba744faa39c4b99daa915a2ec7a754a6cd5a4b2d80984eba384775359a4d9b73`. It expires at **2026-12-14 00:32:08 UTC**, or **2026-12-13 21:32:08 in São Paulo**. Expiry or drift requires a fresh review. No automatic refresh or retry.

The CLI and regular LM Studio plugin were built from `148490f` with Rust 1.95.0 using locked offline release builds. The plan pins both images, the sole plugin manifest and the isolated relay configuration. No qualification example, HTTP proxy, SDK or model download participates. These files stay outside Git.

Windows reported the owner of the 127.0.0.1 port 1234 listener as the LM Studio desktop executable. The file on disk matched the [M1 desktop hash](r04-feasibility.md), file version 0.4.31+1 and product version 0.4.31.0. The engine version and current residency remain unknown. This was a passive OS check.

The [M1 plan and journal](m1-live-evidence.md) matched their recorded digests. All three observed 40-field load maps matched their intended profiles by unique key, including the explicit eight-thread supplement. The three nine-field base prediction maps matched. The staged release executables passed the six [inspection checks](../tests/native_inspection.py) and three additional offline WebSocket replays using these historical values and synthetic identities. The replays used temporary configuration copies with only the endpoint changed to an owned loopback listener. Each returned the expected single profile. These results do not establish present backend compatibility.

## One permitted operation after approval

1. Confirm fresh explicit user approval for this plan, its unexpired digest and one attempt. Keep other clients idle. Do not stop any existing client, proxy or service.
2. Before launch, recheck the source and lockfiles against the reviewed code, the exact staged artifacts and hashes, and the loopback listener owner, version and executable hash. Reject extra plugins, links, changed files, ambiguous ownership or prior consumption. Documentation-only commits do not change the reviewed binaries.
3. Record consumption with exclusive file creation in the private run directory before launching the exact argument vector from the plan. The plan is a review record. The CLI does not enforce expiry, approval or single use. The operator must enforce them. Never execute arbitrary commands from a changed plan.
4. Allow one CLI process and its pinned child, one WebSocket connection to `ws://127.0.0.1:1234/llm`, one guest handshake and at most four read RPCs. The native deadline is five seconds, each IPC exchange has seven seconds, and the outer limit is 20 seconds. On timeout end only the owned probe. A failed launch also spends the attempt.
5. Read the resident list. If empty, read it again. For one valid resident, read the complete load and base prediction maps by exact observed instance reference, then read the list again. Reject multiple residents, identity instability, malformed or uncorrelated replies and timeouts. No fallback.

## Verdicts and stop conditions

| Observation | Report |
| --- | --- |
| Two empty lists | Discovery succeeded. Resident configuration parity was not exercised. |
| Stable single resident, 40 load and nine prediction fields, exactly one expected profile match | Observed configuration matches that historical profile. |
| Stable single resident without a unique complete match | Report discrepancy. Do not infer ownership, correct the configuration or retry. |
| Failure, timeout or ambiguous response | Unknown. Stop and preserve the block. |

Keep only the review reference, timing, exit category, state, counts and matching logical profile IDs. Discard raw replies, stderr and guest material. No inference, processing-state request, model load, unload, adoption, configuration change, cleanup or service control. The sequential reads cannot prove continuous identity, effective hardware behavior, ownership, idleness or prediction completion. **Every outcome leaves the M1 recovery and live switching restrictions unchanged.**
