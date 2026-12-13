# M3 supervised qualification and restoration

## Scope

The earlier [live window](m3-resident-review.md) exercised a fixed schedule. The next gate requires one running proxy that selects a profile only in response to an incoming request. A supervision window is experimental. It cannot establish an exclusive backend lease or authorize unattended deployment.

**Live P01–P07 on the new proxy are NOT RUN.** Do not clear an earlier block from a journal, elapsed time, a later idle snapshot, or a new process. Leave unrelated and pre-existing models alone. Stop before starting a new window unless the operator has independently resolved the earlier session and an approved fresh inspection confirms an empty backend.

## Command and evidence

The [CLI](../src/main.rs) accepts the following arguments only for a reviewed operator window. The [dedicated executable](../plugins/lmstudio-backend/src/live.rs) is built as the native-live example with its [own manifest](../plugins/lmstudio-backend/live.json).

```text
modelrelay qualify DIRECTORY RELAY_SHA256 MAX_REQUESTS SECONDS --exclusive-use --accept-identifier-unload-race --accept-experimental-idle
```

The digest pins relay.json, which pins the plugin image. The operator separately verifies the CLI, manifest and exact package inventory. The CLI binds an ephemeral loopback port. A named Windows mutex excludes other participating supervisors for the configured backend port. A fresh directory is mandatory. The request budget counts admissions after FIFO acquisition, up to 32. The outer deadline is at most 1,800 seconds. Expiry ends the window without unloading. The listener has no client authentication, so use only an isolated, trusted machine. Review expiry, exact request selection and approval consumption remain operator responsibilities.

On 2026-12-13 the [independent tests](../tests/supervised.py) passed all nine cases. A bare DONE and a JSON response with an empty choice initially passed the completion check. Both now retain the block. The release CLI and plugin separately replayed both the 8192 and 128 settings on a private peer, with only the endpoint changed. Each five-request replay recorded one startup, two transitions, two reuses and zero reloads.

### First preflight on 2026-12-13

The operator reported the previous interruption resolved, an empty backend and idle clients. Review `9f2a70fa-b943-42bb-8f9b-706f4bcfdc39` was consumed at 11:51:22 UTC. The read-only process returned, but the combined exit, empty stderr and empty report assertion failed. The runner discarded the individual results. Residency and the cause remain unknown. An isolated replay of the copied probe returned the expected double-empty report. This check cannot establish live residency.

No qualification proxy started. There were zero loads, unloads or inference attempts. The saved file still matched its original SHA-256. No prior consent carries forward. Future preflights must record redacted exit, counts and state separately.

### Second preflight on 2026-12-13

The separately approved review `d82d9b2b-9c4c-4f88-bae9-63ec9cf2efea` (plan SHA-256 `e376f4958bf46206fce04b73e3340f98cd91a1d55a62c0bf605cddad574b376c`) was consumed once. At 11:53:57 UTC the read-only probe exited 0 with empty stderr. It observed one resident matching only Architect across 40 load and nine base prediction fields. This does not identify the earlier instance, establish idle state or explain the first preflight.

Occupancy blocked the approved window. The proxy never started. No model was loaded or unloaded, no inference ran and no settings were written. The saved file still matched the original 8192 digest below. The resident was left untouched. No retry or recovery was authorized.

## A. Routing and transport window

Review the precise binary, plugin manifest, settings, model, endpoint, request definitions, identifiers, budgets and deadlines before live use. Compare the desktop image to [R04](r04-feasibility.md). Obtain separate window consent including exclusive use, experimental idle checks and the identifier-only unload race. Keep the old proxy untouched and all clients idle. Do not use the previous v2 receipt. Do not stop an external service.

1. Start a single bounded proxy with a fresh private run directory and pinned configuration. Confirm the route catalog and zero initial loads. An unknown route must produce no work. Check that no other client has connected before admitting the first request.
2. Warm up Architect once. Require the plugin to verify stable identity, all 40 load fields, nine base prediction fields, idle and zero queued. Record baseline counters. Every successful completion requires a fresh inspection.
3. Through that same listener submit Architect, Developer, Developer, Architect. Require exactly two additional loads, both transitions, two reuses, no same-profile reload, and one resident throughout inference. Exercise JSON, SSE, a synthetic required tool and a follow-up preserving the observed ID. Execute no tools. Keep the caller's smaller cap when present.
4. Repeat with different ordering. While an Architect stream is open, queue a Developer request, another Architect request and a Developer request. Close the first waiter. Require only the latter two to run, in order. Distinguish overlap observed during generation from a wait behind post-response inspection. Mark an unobserved race NOT EXERCISED. Check fragmented events, reasoning, tool arguments, usage, finish and DONE in memory only. Exact live byte parity requires an upstream comparator. A well-formed downstream response alone is insufficient.
5. Reconcile deltas for queue admission, canceled waiters, attempts, completions, failed exchanges, loads, reuses, timings and transitions. Confirm zero active and queued requests after clean work. Keep no request bodies, tool arguments, generated content, credentials or raw frames.
6. Perform active abort last only if covered by the approved plan. Require an incomplete stream and a held gate, zero later upstream attempts or mutations. Do not interpret HTTP disconnection as native completion. Leave residency untouched and record the block. No automatic retry or cleanup.

Use independent isolated fault injection for collisions, existing residents, wrong identity, stale or lost acknowledgements, busy/queued changes, configuration drift, backend loss and process interruption. Do not induce a live service restart or a foreign eviction to test these paths. Report mock and live results separately.

## B. P07 saved prediction budget

**Draft for separate permission. No saved file has been written.** If both windows start empty, schedule this one before any terminal disconnect. Do not change settings while requests or lifecycle operations are in progress. If LM Studio rewrites the file, requires a restart or cannot reliably reflect an external change, stop and review the discrepancy. No restart is authorized here.

The read-only check on 2026-12-13 found one matching file under the user profile at
`.lmstudio/.internal/user-concrete-model-default-config/unsloth/Qwen4-35B-A3B-GGUF/Qwen4-35B-A3B-UD-Q6_K_XL-00001-of-00002.gguf.json`.
It parsed identically to the [reference](../reference/lmstudio/qwen4-q6.saved-defaults.json). A memory-only dry run changed just the integer at operation.fields[4].value.value for the unique key llm.prediction.reasoning.budgetTokens, keeping checked true.

| Bytes | SHA-256 |
| --- | --- |
| Original and required restoration, 8192 | `929c7df681a24af814662924aadaf9112b54dd984c657a701923a555e26ab928` |
| Proposed temporary copy, 128 | `1a62012a4bedf257687e41362e78e15bd60a9f2eabfc1372d25d30a036d90806` |

1. Recheck the exact regular file, parents, original digest and unique field. Reject links or concurrent editing. Obtain specific permission for the temporary change, the bounded reloads and inference, and restoration. Make a private, exclusive byte-for-byte backup, verify the original digest and persist a recovery note before changing anything.
2. Use a same-directory temporary file, flush it, verify the temporary digest and replace only the still-matching original under exclusive operator control. Preserve permissions. Re-read the installed bytes. Any conflict blocks other work.
3. Pin both expected prediction maps to the 128 budget. Require a fresh verified load for each route and re-read effective base prediction settings before inference. Collect only redacted counts and predicates for reasoning effort, actual reasoning tokens, exhaustion behavior, completion and output cap. Report sampler, CPU thread and template configuration separately from measured effects. Do not infer enforcement from a short answer or count text fragments as tokens. If evidence is missing, report unknown.
4. End the isolated window before restoration. On any exit, including failure, restore the verified backup only if the live digest is still the proposed temporary digest. An already-original file requires verification only. For any other digest preserve both versions and report a conflict without overwriting user changes. Verify exact bytes, parsed budget 8192 and checked true. Retain the backup until confirmed. A crash requires checking the recovery note before any later operation. Restored disk bytes do not prove a loaded instance has refreshed its settings.
