# Idle and backend identity evidence - 2026-12-10

**PARTIAL.** A supported public, experimental per-instance processing-state read exists in installed SDK 2.1.0. One bounded read directly observed `generating` with `queued: 0`. No supported proof of HTTP cancellation completion, atomic backend quiescence, exclusive access or restart generation has been established. Uncertain cancellation remains blocked. This is step 2 evidence only; no lifecycle transport/runtime was added.

## Provenance

Read-only source: `<prototype-dir>/node_modules/@lmstudio/sdk/`, package.json version **2.1.0**. SHA-256 rechecked:

| File | SHA-256 |
|---|---|
| dist/index.mjs | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| dist/index.d.ts | `f226280cbcd0d84af94f273378614988d35d932810d5cc34e35d3be5e43cf128` |

One-based references below are to these exact files. Source-derived wire declarations are version-bound observations, not a public stable wire protocol guarantee. Existing [R01](r01-readonly-evidence.md), [native configuration qualification](native-config-qualification.md), [offline](offline-lifecycle-evidence.md) and [mock](mock-lifecycle-evidence.md) reports were reviewed. Old statements that no idle API had been established are superseded only by the snapshot capability described here; their cancellation and authority blockers remain.

## Actual APIs and coverage

| Source | Exact capability and limit |
|---|---|
| mjs 1459-1469 | State schema: `status` in `idle`, `processingPrompt`, `generating`, `computingEmbedding`, `computingDecision`; `queued` is a number. No request ID, completion watermark, timestamp, generation or lock token. |
| d.ts 1661-1668, 5746-5764; mjs 8712-8724 | Public experimental `getInstanceProcessingState(): Promise<ModelProcessingState>`; throws if no associated model. Declares current state, not a cancellation barrier. |
| mjs 14250-14255 | Native RPC `getInstanceProcessingState`, parameter `{specifier, throwIfNotFound}`, returns the above state. Exact-instance request is `{specifier:{type:"instanceReference",instanceReference:"<fresh reference>"},throwIfNotFound:true}` on the LLM namespace. |
| mjs 8474-8477, 17924-17940 | `client.llm.listLoaded()` returns handles whose specifier binds the observed instance reference. No model load is needed to read processing state. |
| mjs 304-309, 735-745 | Resident `instanceReference`, identifier, TTL and last-used time; reference specifier is distinct from query. A resident reference is not service/process generation or ownership. |
| mjs 14434-14506, 17383-17471 | Native `predict` channel emits request-local progress, fragments, tool events and `success` containing stats/model/config; accepts client `cancel`. Events are not global activity subscriptions. |
| mjs 14508-14541, 17474-17514 | `completeRawText` has its own prediction channel and cancel path; no global cancellation acknowledgment established. |
| mjs 14146-14184 | Load channel has progress/resolved/success and client cancel; unload RPC uses identifier plus optional device and returns void. Neither establishes inference idle. |
| mjs 15494-15568, 21344-21359, 21401-21406 | Public system `getInfo()` gives PID/isDaemon/version; version RPC gives version/build; `whenDisconnected()` watches an `alive` channel. No boot UUID, server-start nonce, ownership lease or generation epoch appears in this interface. |

The inspected base/LLM interfaces have no processing-state signal endpoint, global inference drain barrier, compare-and-unload by reference, or exclusive-access lease. No supported proof of those capabilities was established from this source. This does not assert that all LM Studio versions or other documented interfaces can never provide them. Plugin processing-context APIs were not used: they serve app/plugin request contexts and do not supply a global hardware authority.

## Directly measured bounded read

A developer-only script under ignored `local/protocol-spike/idle-readonly-probe.mjs` imported the installed official SDK and used explicit `ws://127.0.0.1:1234`, throwaway guest credentials, suppressed SDK logging and an **eight-second absolute process deadline**. It performed exactly: list loaded; require one resident; read that handle's processing state once; list loaded again; compare model key, identifier and instance reference in memory; dispose. No get/getOrLoad/load/predict/unload, log subscription, prompt capture or implicit environment credential was used. Raw resident identities were not printed or persisted. It is a developer oracle, not an approved Node production bridge.

At **2026-12-10T15:52:05.084Z**, exit 0: resident counts **1 / 1**, identity stable **true**, state **generating**, queued **0**. Safe result is in ignored `local/protocol-spike/idle-readonly-summary.json`. This establishes endpoint availability and an active-status observation only. No idle sample or cancellation was induced.

**Discrepancy:** d.ts 5753-5756 describes queued count as including the current request, yet this read returned generating with zero. The backend implementation behind that count was not inspected. Never use zero queue alone to infer idle. A proposed conservative snapshot classifier would require status exactly idle AND queued exactly zero; reject negative, nonfinite, fractional or contradictory values. That classifier is proposed, not implemented or live qualified as a barrier. Stable before/after references do not prove absence of intervening activity or replacements (ABA).

## Cancellation and stream boundaries

`OngoingPrediction.cancel()` (mjs 17245-17251) merely invokes its cancellation callback. The callback sends `{type:"cancel"}` if local finished is false (17465-17469). Awaiting cancel therefore does not await engine cessation. Native prediction `success` drives `onFinished` (17458-17460); d.ts 4958-4975 includes `userStopped`, `modelUnloaded` and other stop reasons. A matching terminal result is stronger evidence about that native request than cancel-send, but neither it nor channel closure proves every request/engine task is idle. A request stopped because its model was unloaded is not an idle resident.

An HTTP/SSE client disconnect or aborted fetch is a different transport action from sending native prediction-channel cancel. The inspected SDK supplies no verified correlation from an HTTP request to a native prediction cancel/terminal result and no source-backed server guarantee that HTTP disconnect cancels computation. `[DONE]`, EOF, quiet periods, timeout and socket closure must not become backend quiescence. No HTTP cancellation test was run. A later idle snapshot cannot by itself settle an ambiguous HTTP request: ordering, outstanding queued work, request association and exclusive access are still unqualified. Keep the gate blocked.

## Identity, restart and exclusivity

A fresh instance reference can bind a resident read to a particular handle within the observed server session. The schemas do not promise uniqueness across process/server restarts or non-reuse. Same model key/identifier/config after reconnect does not prove the old instance survived. TTL and lastUsedTime are not generation tokens or idle authorities.

System PID is a useful process locator, not a generation. PID plus OS process creation time plus listener ownership could detect some process replacements; PID reuse, listener handoff, in-process server restart, engine restart and sequential-read races remain. An open WebSocket or alive channel detects some disconnects, not an immortal service identity; successful reconnect must invalidate old receipts. No system/OS identity probe was added because it would not settle the missing server epoch. No restart/reconnect test occurred. Caller-chosen generation strings in offline tests cannot acquire native authority from their spelling or freshness.

The repository's gate can serialize its own admitted operations only. Other LM Studio UI, HTTP, native SDK or CLI clients can bypass that gate. Loopback narrows exposure, not local access. Authentication does not establish sole access without verified server policy covering every ingress. No such exclusive backend lock/lease or enforceable ingress isolation is established here. Operator agreement to avoid concurrent use remains an **operator assumption**, distinct from a technical guarantee. It must not be relabeled observed exclusivity. No server configuration was changed.

Identifier-only unload retains an unavoidable check/action race under these interfaces: another client may replace the identifier after reference/config/idle checks and before unload. Checking twice or using a short freshness window cannot make it atomic. Device null restricts locality, not identity. No safe live unload is qualified by this report.

## Evidence gates and fail-closed decisions

| Gate | Status | Decision |
|---|---|---|
| Exact installed public experimental state API | PASS (source) | Version-bound capability exists; preserve experimental qualification. |
| Bounded exact-instance state read | PASS (measured) | Active generating observed; keep lifecycle/inference mutation blocked. |
| Queue semantics | PARTIAL | Zero did not exclude activity; never accept queue-only idle. |
| Idle snapshot classifier | NOT RUN (proposed) | Do not synthesize ProvenIdle from this investigation. |
| Whole backend idle / atomic drain | UNSUPPORTED by inspected interface | No supported proof established; retain gate. |
| Native cancel completion | PARTIAL (source only) | Cancel-send is insufficient; native terminal/quiescence behavior NOT RUN. |
| HTTP cancellation/quiescence | UNSUPPORTED by inspected evidence; live NOT RUN | Disconnect, close, timeout or later silence cannot release gate. |
| Server generation across restart/reconnect | UNSUPPORTED by inspected interface | Invalidate receipts on lost continuity; unknown restart stays blocked. |
| Exclusive backend use | UNSUPPORTED technically in inspected scope | Operator assumption cannot satisfy native authority. |
| Atomic exact-instance unload | UNSUPPORTED by inspected interface | Identifier-only TOCTOU unresolved; no live unload qualification. |
| Existing mock generation/exclusive/ProvenIdle inputs | PASS only as mock assertions | Not a native capability, production evidence or new authorization. |

For any error, unknown/malformed state, active status, nonzero queue, identity/config drift, extra resident, transport loss or uncertain cancellation: retain blocked state; no automatic retry/replay, adoption, unload or process stop. An idle/zero snapshot with stable residency is at most a candidate observation; missing generation, exclusivity or cancellation correlation still blocks. An unloaded/missing model does not satisfy resident idle. Fresh timestamps limit age only and establish none of these authorities.

## Implementation boundary and smallest next action

No Rust policy was added: installed-source evidence cannot justify a producer of `Activity::ProvenIdle`. Existing `offline_lifecycle::Activity::ProvenIdle`, Observation generation/exclusive_use and the one-second freshness rule remain **unqualified external trusted assertions for the offline experiment**. Existing docs/comments already mark that boundary; ordinary native callers cannot supply them honestly from the newly found snapshot alone. Mock assertions and operator assumptions must remain separately labeled in any future adapter.

The smallest next action is independent review of the active/zero discrepancy and exact API semantics, followed by a concrete supported-authority proposal for server epoch, all-ingress exclusivity and HTTP cancellation ordering. Until that exists, proceed only with offline classification fixtures or further specifically authorized read-only evidence. A future cancellation experiment needs a separate approved manifest; this report does not request or authorize it. No live lifecycle harness, host runtime or scheduler is warranted by this evidence.

Validation here: installed SDK hashes/version and exact source/types checked; bounded read exited 0; report-only repository change. Existing Rust and JavaScript suites were not rerun because no implementation/fixture changed. No model/service/process mutation, inference request, app configuration change, original-project edit, dependency installation or download occurred.
