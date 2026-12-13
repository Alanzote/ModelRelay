# M3 single-resident review

**Prepared 2026-12-13, NOT RUN.** This review covers one read-only observation of an already-loaded Architect or Developer profile. The [empty discovery](m3-observation-plan.md#live-result) used a separate, spent approval.

The private plan is `local/m3-observe-0f217aa5-1ae0-486a-aead-4f56575af5ed/plan.json`. Its SHA-256 is `d0176ef6f99e36a79ae1feec3a1a5924027217dd8063783c6ef5b995156353eb`. It expires on **2026-12-14 at 11:33:56 UTC (08:33:56 São Paulo)**. Expiry or drift requires a new review.

The four staged files are byte-identical to the [tested release package](m3-observation-plan.md#reviewed-package). The M1 plan and journal hashes matched. Passive Windows inspection confirmed the loopback listener and LM Studio 0.4.31+1 desktop digest. An established connection was present during preparation and later closed. Current residency and idleness remain unknown.

Apply the [operator checks, limits and verdicts](m3-observation-plan.md#one-permitted-operation-after-approval) to this new plan and directory only. Require fresh explicit consent, confirmation of the expected profile and idle clients. Defer before consumption if any client remains connected on port 1234. Never disconnect a client or arrange a load. Recheck all pins before recording consumption exclusively.

Allow one CLI and child, one guest WebSocket connection, up to four reads and 20 seconds total. Require stable identity and a unique match to the declared profile across 40 load and nine base prediction fields. An empty result spends the attempt without exercising parity. Report any unexpected match or mismatch. No retries, inference, mutation, service control or recovery. Live switching stays blocked regardless of outcome.
