# R03 focused v4 tool followup live evidence

**PASS under experimental operator policy: two of two scenarios accepted.**
The sole approved focused attempt ran on clean baseline
`7ff5bffb4f5fb179b8a11ec73d2290b377041d88` from
`2026-12-11T12:38:32.2045766Z` to `12:39:18.4353272Z`. Native exit was 0;
total process duration was 46,227 ms. Acceptance was unchanged. No inference
retry, alternate request or output-cap change occurred.

## Directly measured

A fresh bounded quiet official SDK guest list-only connection at
`12:38:17.777Z` observed zero residents; its process exited 0 in 235 ms.
The port snapshot at `12:38:18.7927096Z` found zero listeners on 1237.
The harness independently bound that port before native work and required empty
residency. Existing external residents were never adopted or unloaded.

The expired/short-window reviewed plan was refreshed using pure
`plan-tool-followup`. An independent semantic comparison confirmed only
run UUID, temporary identifier and expiry changed, with a fresh 1800-second
window. The embedded observer matched local script bytes. After empty residency
was established, the explicitly authorized exact local consent assertion and
fresh run-local token were recorded separately. No token was printed or old
receipt reused. Operator exclusivity and identifier-only unload TOCTOU remained
the accepted controlled assumptions, not native atomic guarantees.

Scope was one Developer 65536 startup load, full 40 fields including eight
threads, native 1234, proxy 1237 and total bound 600 seconds. Both requests used
high reasoning effort and the identical revised explicit-final user prompt
defined in [the contract](r03-followup-contract.md). Saved 8192 defaults were
unchanged. The sole fixture function used required choice. No real tool ran.

| Scenario | Request | HTTP | Entity bytes | Accepted | Completion tokens/cap | Same-exchange entity equality |
| --- | ---: | ---: | ---: | --- | --- | --- |
| Required fixture tool | 1 | 200 | 1479 | true | 134/512 | true |
| Fixed fixture followup | 2 | 200 | 957 | true | 54/256 | true |

The tool verdict recorded exactly one bounded nonempty ID, function type,
expected fixture name, recursively unique valid fixture arguments, tool_calls
finish and valid usage within 512. Full tool acceptance gated followup admission.
Source review confirmed unchanged observed assistant message and exact observed
ID mapping to the synthetic result, with the identical explicit-final user
constant. The final response satisfied exact trimmed fixture content, stop
finish, valid usage within 256 and no actual calls; its tool_calls shape was
empty_array with count zero. Absent/null support remains offline evidence.
No independent-generation byte equality or raw request capture is claimed.

Independent local journal/SDK checks passed: native 40 unique fields exactly
matched the profile; SDK 40 matched native; all nine unique prediction fields
matched; model/type/identifier/reference/device identity was stable and SDK
before/after info matched. SDK omits native engine metadata. These observations
establish configuration parity, not effective hardware behavior.

The journal has 13 events: one startup load intent, two sequential inference
intents and verdicts, aggregate planned/sent/passed 2/2/2, one unload intent,
unloaded_verified_empty and completed. The gate remains held through response
completion and same-owned full40/idle-zero verification. Normal cleanup freshly
rechecked exact identity/configuration and idle/queued zero, unloaded only the
owned temporary identifier once and verified empty. Backend_left_running was
true; stop count was zero. No further backend calls or recovery inspection
followed completion. Empty residency is the final measured snapshot.

## Provenance and validation

Locked offline build and all three JavaScript declaration/provenance/comparator
checks passed on their first invocation, with the required installed SDK source
arguments. Installed Node/SDK and reference/lock/source hashes were rechecked
before and after; no provenance hash changed. Source, acceptance, dependencies,
requests, settings and application configuration were unchanged. No package
installation or commit occurred. Existing offline tests were not repeated.
Node v26.13.0, SDK source/package 2.1.0, Rust 1.95.0 and Cargo 1.95.0 were
checked. LM Studio app and engine versions were not freshly queried.

| Artifact | SHA-256 |
| --- | --- |
| Node | `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5` |
| SDK index | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Cargo.lock | `e1f1ab27c2d47c9f1d2b47a9ca2da62e114aaec64761e701c3cbf32139f0e914` |
| R03 harness module | `7a904a540f25857dd6726a428739f08148d2f3fe47f9bf5be8b99fd7dd6bf910` |
| Lifecycle | `f9567628c30e9a3a3588a1d3b7ad8d21f9bfb2a652a2c3b1fcf978dfc9803eac` |
| Observer Rust | `86bcdd9fb5eb3bc7356b3ea5c349141bca31e7bf4588b8b61950949800cd1fbd` |
| Observer JavaScript | `10dab4ffbd83f67ce6ea720006d7e6ee2409923636cde685dc38dc886234559e` |
| Developer reference | `30374e0aed351172fd7cc5735167e29e8e2a3feed55044b8e7d498831529d322` |
| Saved defaults reference | `929c7df681a24af814662924aadaf9112b54dd984c657a701923a555e26ab928` |

Commands used direct hidden ProcessStartInfo with compatible Arguments, no
shell, redirected streams and native exit capture. Live children inherited only
OS-reported SystemRoot after environment clearing. Exactly one actual execute
attempt occurred, without launcher failure. Stderr was empty; stdout held only
the safe aggregate. No live prompt/response/tool-argument bytes, raw errors or
credentials were persisted or printed.

```text
cargo build --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r03-harness
node spikes/lmstudio-readonly/tools/test-r02-declarations.mjs <installed-sdk-index.mjs>
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <installed-sdk-index.mjs>
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
r03-harness plan-tool-followup <fresh-uuid> <approved-model-key> <now-plus-1800> <node> <sdk> <node-sha256> <sdk-sha256>
node local/r03-followup-refresh.mjs
node local/r03-followup-preflight-list.mjs
r03-harness execute local/r03-followup-manifest.json local/r03-followup-consent.json <unprinted-fresh-token>
node local/r03-followup-verify.mjs
```

Ignored evidence is under
`local/r03-executor/7f3ebc44-c8df-4135-813f-cc75609804c3/` (journal.jsonl,
sdk-preflight.json and sdk-developer.json) and `local/r03-followup-*`
manifests, consent, refresh, preflight, port snapshot, execution metadata,
hashes and independent verification summary. SDK captures contain local
identity/configuration metadata only. The manifest contains reviewed fixed
synthetic requests.

Direct baseline, proxy simple/SSE, other profiles, transitions/reloads,
cancellation, event-level load/inference timings, hardware effectiveness,
platform integration, tray, repository pilot and production qualification were
NOT RUN in this focused attempt. Historical v3 evidence remains unchanged.
