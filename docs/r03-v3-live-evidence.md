# R03 v3 compatibility live evidence

**PARTIAL: four of five scenarios passed; normal owned cleanup succeeded.** The single approved v3 attempt ran on clean baseline `c8be6433be3b8a6ee956f11ce0edf35d98bf903d` from `2026-12-11T12:19:35.6376721Z` to `12:20:22.2262812Z`. Native harness exit was 0 and total process duration was 46,584 ms. Exit 0 means the bounded run completed; it does not establish aggregate acceptance. All five requests returned HTTP 200. No retry or alternate choice was attempted.

The followup failed only the exact fixture content predicate. Its discarded response content is unknown beyond that safe boolean; no wording or cause is inferred. It had stop finish, valid JSON, completion usage 52 within 256, and an empty tool_calls array. Acceptance was not weakened. The earlier diagnostic attempt and separate cleanup evidence remain historical and unchanged.

## Directly measured

A fresh quiet official SDK guest list-only connection at `2026-12-11T12:19:12.399Z` observed zero residents (246 ms process, native exit 0, empty stderr). A local snapshot at `12:19:13.0180078Z` found no listener on port 1237. The harness bound that port before native work and independently required empty residency. External residents were never adopted or unloaded. The operator exclusive-use window and identifier-only unload TOCTOU assumption were explicitly accepted controlled assumptions.

Pure plan refreshed the existing approved v3 manifest with a fresh UUID, corresponding temporary identifier and 1800-second expiry. An independent semantic comparison proved those were the only changes, and the embedded observer source matched the local script bytes. Separate fresh exact manifest consent and a run-local token were created; no prior receipt was reused and no token was printed. Scope stayed one Developer 65536 startup load with all 40 fields including eight threads, maximum five synthetic requests, high reasoning effort, caps 256/512, native port 1234, proxy port 1237 and total 600 seconds. Saved defaults were unchanged.

| Scenario | HTTP | Entity bytes | Accepted | Completion tokens | Safe reason | Proxy same-exchange entity equality |
| --- | ---: | ---: | --- | ---: | --- | --- |
| Direct baseline | 200 | 1502 | true | 179 | none | Independent generation; no comparison |
| Proxy nonstream | 200 | 1158 | true | 102 | none | true |
| Proxy SSE | 200 | 29350 | true | 82 | none | true |
| Required fixture tool | 200 | 976 | true | 35 | none | true |
| Fixed fixture followup | 200 | 955 | false | 52 | content_exact_match | true |

Direct baseline, proxy nonstream and followup recorded tool_calls_shape empty_array, count zero, tools_absent false and no_actual_tool_calls true. The first two additionally matched exact fixture content. This directly measures the empty-array representation on this run; absent/null remain supported by offline contract tests rather than observed live forms here.

SSE recorded valid JSON/UTF-8 under the existing line parser, stop finish, DONE, nonempty reasoning and usage within cap. Final SSE text correctness and stricter parsing are not established. The required-choice request returned exactly one bounded nonempty call ID, function type, exact fixture name and recursively unique valid arguments matching the fixed fixture. Its finish was tool_calls and usage was within 512. Source review confirmed that followup preserves the observed assistant message and maps the fixed result to that exact ID. The tool roundtrip transport completed, while the final literal quality predicate failed. Required choice acceptance on this run does not establish the cause of the historical named-object HTTP 400. No real tool was executed. Live call IDs, names, argument values and content were not persisted. Current route-to-temporary-identifier mapping was source reviewed; there is no independent raw request capture.

Independent offline checks of the journal, manifest and SDK capture passed: 40 unique native fields exactly matched the profile; 40 unique SDK fields matched native; all nine unique prediction fields matched; type/model/identifier/reference/device identity remained stable and SDK before/after info matched. The SDK omits native engine metadata, so whole info-object equality is not claimed. These are configuration parity observations, not effective hardware measurements.

The journal contains 19 events: one startup load intent, five inference intents and completed scenario verdicts, aggregate PARTIAL with requests_sent 5 and scenarios_passed 4, one unload intent, unloaded_verified_empty and completed. Each proxy verdict follows same-owned full40/idle-zero verification. Source retains the gate through response completion and that verification; idle snapshots are not separately journaled. Independent checks asserted order, all statuses, acceptance flags, byte counts, capped tokens, nonstream shapes and cardinalities, exact failure reason, SSE flags, fixture predicates, four same-exchange equality flags, aggregate and verified empty cleanup. No byte equality is claimed between independent generations.

Normal cleanup freshly rechecked exact owned identity/configuration and idle with queued zero, unloaded the owned identifier once and verified zero residents. Backend_left_running was true. No further backend calls or recovery inspection followed success. Backend stop count was zero. The responding backend and empty residency are the final measured snapshot, not a claim about subsequent app lifetime.

## Provenance and validation

Node v26.13.0, SDK source/package 2.1.0, Rust 1.95.0 and Cargo 1.95.0 were checked. LM Studio app and engine versions were not freshly queried. Source/reference/lockfile diffs were empty before and after execution. No code, request, settings, dependency or application configuration edits occurred; no packages were installed and no commits were made by this agent.

The locked offline build passed. All three offline JavaScript declaration, provenance and comparator checks passed without SDK import. The first declaration command omitted its required SDK source argument and failed offline; the corrected explicit argument passed before live work. This invocation error caused no backend contact. Existing tests were not repeated because source was unchanged.

Commands used the existing direct hidden ProcessStartInfo helper with compatible Arguments, no shell, redirected stdout/stderr and native exit capture. Live Node and harness children inherited only OS-reported SystemRoot after environment clearing; no credentials or Node options were passed. There was exactly one actual harness execute invocation, with no launcher failure.

```text
cargo build --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r03-harness
node spikes/lmstudio-readonly/tools/test-r02-declarations.mjs <installed-sdk-index.mjs>
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <installed-sdk-index.mjs>
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
r03-harness plan <fresh-uuid> <approved-model-key> <now-plus-1800> <node> <sdk> <node-sha256> <sdk-sha256>
node local/r03-v3-preflight-list.mjs
node local/r03-v3-refresh.mjs
r03-harness execute local/r03-v3-manifest.json local/r03-v3-consent.json <unprinted-fresh-token>
node local/r03-v3-verify.mjs
```

| Rechecked artifact | SHA-256 |
| --- | --- |
| Node | `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5` |
| SDK index | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Cargo.lock | `e1f1ab27c2d47c9f1d2b47a9ca2da62e114aaec64761e701c3cbf32139f0e914` |
| R03 harness | `ae0638a522d0045ebc9494fcf67789675a83e8bcf60e6f91543be423efbfa7c7` |
| Lifecycle | `3806ba26407b87279cb62ef8ee6b5de903f0b68f599037c5feaf64acefbb6aa4` |
| Observer Rust | `86bcdd9fb5eb3bc7356b3ea5c349141bca31e7bf4588b8b61950949800cd1fbd` |
| Observer JavaScript | `10dab4ffbd83f67ce6ea720006d7e6ee2409923636cde685dc38dc886234559e` |

Ignored evidence lives in `local/r03-executor/de54dc3f-9b6f-45f9-9f50-9c8d2aab8365/journal.jsonl`, `sdk-preflight.json`, `sdk-developer.json`, and `local/r03-v3-*` manifests, consent, refresh, hashes, preflight, empty-port, execution streams, verification script and independent summary. SDK captures and journal retain local identity/configuration metadata only. The manifest contains reviewed fixed synthetic requests. No raw live inference prompts, responses, tool arguments, errors or credentials were persisted. Harness stderr was empty and stdout contained only its safe aggregate result.

Cancellation, transitions/reloads, event-level timings, hardware effectiveness, named-object tool_choice support, platform integration, tray, repository pilot and production readiness remain NOT RUN. Only total process time was measured. The v3 run supplies partial compatibility evidence and successful normal cleanup under operator assumptions, not production qualification.
