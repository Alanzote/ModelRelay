# R03 safe-diagnostics live evidence

**BLOCKED after four requests; partial inference evidence.** One approved unchanged bounded v2 attempt ran on clean baseline `4422d25ac8ed52e80359a7caadc9a581303a0f74`, from `2026-12-11T00:15:20.0652411Z` to `00:15:37.8596615Z`: 17,788 ms total, native exit 2, final journal event `blocked_uncertain`. No retry, fifth request, unload, cleanup mutation or session restart occurred. A separately authorized single read-only recovery inspection found the exact run-created resident still present, full40 matching, idle with queued zero. It was subsequently unloaded once under separate fresh per-instance consent; see [diagnostic cleanup evidence](r03-diagnostic-cleanup-evidence.md). The external backend was left running; the journal grants no future unload authority.

## Directly measured

A bounded quiet official SDK list-only fresh guest connection observed zero residents at `2026-12-11T00:15:01.095Z` (process 124 ms, exit 0, empty stderr). The port snapshot at `00:15:01.4589526Z` found no listener on 1237. The harness subsequently bound 1237 before native connection and independently checked empty residency. The operator exclusive-use window and identifier-only unload TOCTOU assumption were explicitly accepted; external residents were never adopted.

The existing v2 manifest was refreshed by pure plan with a fresh UUID and 1800-second expiry. Semantic comparison proved only UUID, corresponding temporary identifier and expiry changed. Separate per-run trusted local consent/token assertion was created after empty preflight. No prior receipt was reused and no token was printed. Scope remained the approved existing model, one Developer 65536 startup load, all40 fields including eight threads, at most five fixed synthetic requests, caps 256/512 and total 600 seconds. Reasoning, tool choice, request bodies and acceptance were unchanged.

Independent offline verification compared the manifest, journal and SDK capture: 40 unique native load fields and 40 unique SDK load fields exactly matched; all nine unique base prediction fields matched; type/model/identifier/reference/device identity remained stable and SDK before/after info matched. SDK omits native engine metadata; whole info-object equality is not claimed. These establish configuration parity, not effective hardware behavior.

| Scenario | HTTP | Entity bytes | Accepted | Completion tokens | Safe reason | Proxy same-exchange entity equality |
| --- | ---: | ---: | --- | ---: | --- | --- |
| Direct baseline | 200 | 928 | false | 54 | `tools_absent` | Independent generation; no comparison |
| Proxy nonstream | 200 | 790 | false | 23 | `tools_absent` | true |
| Proxy SSE | 200 | 21018 | true | 59 | none | true |
| Named fixture tool | 400 | 93 | false | unavailable | `http_error` | true |
| Fixed fixture followup | - | - | NOT RUN | - | Stopped after HTTP error | - |

Both nonstream diagnostics had valid JSON, stop finish, usage within cap and exact fixture content. Their strict `tools_absent` predicate was false. Source checks absence of the `tool_calls` property itself; this observation does **not** prove an actual unsolicited tool call, because null/empty property values also fail it. The discarded bodies cannot now distinguish those cases. No acceptance predicate was changed.

SSE diagnostics recorded valid JSON/UTF-8 under the existing line parser, stop finish, DONE, nonempty reasoning and usage within cap. This establishes only the existing SSE criteria; final text correctness and stricter SSE parsing are not established.

The fourth response classified as `unrecognized_json_error`; only the lexical `references_tool_choice` hint was true (`references_tools` and `references_max_tokens` false). A lexical hint is not a verified backend cause or exact message. Tool fixture mapping was false. No alternate auto choice, cap adjustment, actual tool execution or replay was attempted.

The journal contains 14 records: four inference intents, four completed scenario verdicts, one startup load intent, and final blocked event. No inference summary, unload intent, verified-empty cleanup or completed event exists. Each verdict followed the reviewed same-owned full40/idle-zero check; idle snapshots are not separately journaled. The independent offline verifier asserted exact scenario order, statuses, counts, diagnostic keys/booleans/reasons/finish/numeric usage and all proxied same-exchange equality flags. It passed with native exit 0.

## Current cleanup context

The sole authorized read-only recovery process ran `00:15:46.6112121Z`-`00:15:46.7541738Z`, 137 ms, exit 0, empty stderr. It used only listLoaded and the returned exact handle for identity, load configuration and processing reads. Exactly one resident matched the journal identity and full40 profile, processing status idle and queued zero. This is a snapshot after continuity loss, not renewed ownership. No adopt, unload, inference, reload or cleanup mutation occurred during that read-only recovery. The user subsequently supplied separate per-instance cleanup authority. The sole cleanup session passed fresh exact identity/full40/idle-zero checks, unloaded once and verified zero residents; see [diagnostic cleanup evidence](r03-diagnostic-cleanup-evidence.md). This does not change the historical blocked run.

Ignored evidence: `local/r03-executor/1d2e70e0-99b1-45d4-80a1-6660d9992207/journal.jsonl`, `sdk-preflight.json`, `sdk-developer.json`; `local/r03-diagnostic-{manifest,consent,refresh,hashes,empty-port,independent-summary,recovery-safe,recovery-private}.json`, execution/stream files and developer-only verification/recovery scripts. The manifest stores only reviewed synthetic requests. SDK and recovery captures contain local identity/config metadata. No live inference prompts, responses, tool arguments, raw errors or credentials were persisted. Result stdout was empty and stderr was the fixed sanitized blocked message.

## Provenance and validation

Installed Node v26.13.0, SDK 2.1.0, Rust 1.95.0 and Cargo 1.95.0 were checked. LM Studio app and engine versions were not freshly queried. Offline locked build and the three pinned SDK declaration/profile provenance/comparator JavaScript checks passed with native exit 0; correct explicit SDK argument was supplied. No packages were installed. Source was unchanged, so previously reported suites were not repeated. Processes used direct hidden ProcessStartInfo, no shell, redirected streams and native exit capture. Live Node and harness children inherited only OS-reported SystemRoot; no environment credentials or Node options were passed.

| Rechecked artifact | SHA-256 |
| --- | --- |
| Node | `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5` |
| SDK index | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Cargo.lock | `e1f1ab27c2d47c9f1d2b47a9ca2da62e114aaec64761e701c3cbf32139f0e914` |
| R03 harness | `d98e1adc26fa9a055bc4c1a23fb42949132dc58640ea526ddecc19c2e67dd64c` |
| Lifecycle | `12dc2d32b2a0fce5f5d551585c64decb8df5a221ba32590c3ea64d2c3e1cef9e` |
| Observer Rust | `86bcdd9fb5eb3bc7356b3ea5c349141bca31e7bf4588b8b61950949800cd1fbd` |
| Observer JavaScript | `10dab4ffbd83f67ce6ea720006d7e6ee2409923636cde685dc38dc886234559e` |

Observer script bytes matched the manifest. Profile provenance checks also verified reference files and native goldens. Tracked source/reference/lockfile diffs remained empty after execution. No application configuration, saved defaults, service, downloads or unrelated projects changed. No commits were made.

Normal cleanup and final-empty verification, fixture followup, cancellation, transitions, hardware effectiveness, event-level timings, platform integration, tray and production readiness are **NOT RUN**. Only total process time was measured. Historical R03 and separately authorized cleanup reports remain unchanged.
