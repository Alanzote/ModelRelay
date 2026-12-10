# Offline lifecycle feasibility evidence — 2026-12-10

**PASS for the bounded offline slice; PARTIAL lifecycle feasibility.** Two complete reference profiles convert to all 39 fields of the installed SDK-generated stored golden maps with exact JSON values. A pure lifecycle state experiment rejects unsafe ownership/unload and ambiguous completion. This adds no runnable mutation transport or CLI. Live load/unload, lifecycle restore, inference, processing/quiescence, R02/R03, integration and production acceptance remain **NOT RUN**.

## Scope and independent source provenance

Read-only references were `<prototype-dir>\node_modules\@lmstudio\sdk\dist\index.mjs` (SDK 2.1.0), `<rust-spike-dir>\src\config.rs`, and historical `evidence/generate-sdk-golden.mjs`, `sdk-provenance.json` and the two SDK-native goldens. Those projects were neither edited nor executed. The historical converter was inspected as context; new adapter-local conversion has stricter complete-profile/type/range/nested-key validation. SDK implementation is not copied or shipped. Installed SDK source was hashed, never imported/executed in this slice. No credentials, private app DB, service/model mutation, network request, dependency installation or real-backend test was performed.

Historical goldens are reused with provenance rather than regenerated. The inspected historical generator exports `llmLoadModelConfigToKVConfig` from a locally copied installed module and serializes the two profiles offline; it never contacts a backend. Its existing SHA-256 is `e1edbd0cfa8783ae057cb2fb80dd35d74849ec8bf845ec0f9974da6d135be4d6`. That historical local SDK copy is not added here or executed. Golden JSON plus original provenance metadata are copied as immutable test data. Current byte hashes establish identical SDK/profile inputs and identical stored outputs; this is prior offline serialization evidence, not newly measured backend behavior. Installed SDK package version/hash and both input/output hashes are checked by the new offline `test-profile-provenance.mjs` using Node built-ins only.

| Artifact | SHA-256 |
|---|---|
| Installed SDK index.mjs | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Architect reference profile bytes | `9f71a9a133f9d84bd9586beb39427d5e0057f94f3bb5642976b36d80de949345` |
| Developer reference profile bytes | `30374e0aed351172fd7cc5735167e29e8e2a3feed55044b8e7d498831529d322` |
| Architect SDK golden bytes | `22e2227b570a33b5781863625bfb2870b5c7b945c4aff02b4846ce896d0f5c4a` |
| Developer SDK golden bytes | `2c85ac4719d178f4a09ddee38b1bc346ebc5a8e58405d477b44a61e1e41d25f5` |

Installed-source lifecycle framing and line references are appended to [protocol notes](protocol-notes.md#follow-up-offline-lifecycle-boundary-2026-12-10). SDK MIT package metadata versus Apache-2.0 LICENSE discrepancy remains unresolved; no SDK implementation redistribution is introduced.

## Implemented and directly tested offline

`src/profile.rs` accepts the exact complete 31-field manual public profile shape, including full Jinja template and complete custom argument structures. It rejects duplicate JSON members, unknown top-level/nested GPU/template/argument fields, missing/null/wrong-type fields, invalid integer/range/enum values and unsupported automatic placement. It supports numeric GPU/MoE ratios in [0,1], explicit evenly split with empty disabled GPU list, disabled speculative selectors with empty draft model, checkbox false/value conversion and supported K/V enums. Other SDK shapes, enabled speculation, remote devices, partial profiles, main GPU/custom placement and additional engine settings are unsupported; this is explicitly a fail-closed subset. It does not claim all installed SDK configuration combinations are implemented.

The native KV comparison ignores key order and compares exact values, rejects duplicate KV keys and preserves additional backend fields in `additional_backend_unclassified`. Full canonical JSON map text supplies collision-free in-memory config identity; it is deliberately not labeled a SHA-256 fingerprint or logged. `ValidatedProfile` has private native data and only the validating converter can construct it; lifecycle drafts cannot take arbitrary unchecked native KV. No CPU default is inserted. Eight CPU threads and all base prediction defaults remain separate observed prior R01 data, outside this load converter and outside this slice's application/effectiveness claims.

`src/offline_lifecycle.rs` has no I/O and is not connected to `transport.rs` or `main.rs`. It produces command drafts, consumes supplied mock complete text messages and allows one outstanding action. The read-only transport and existing executable remain unchanged. Config/identity/residency snapshots, generation, exclusive use and proven idle are explicit trusted inputs, not capabilities discovered by the experiment. A private receipt arises only after matching load success, clean close, and subsequent complete sole-resident/native config verification. Cancellation or any ambiguous outcome irreversibly blocks that experiment; no recovery/reconnect/replay path exists. A new experiment cannot adopt a nonempty backend from its allowlisted friendly ID.

Twelve new tests use in-process deterministic mock messages and supplied observations, not a live lifecycle socket or external mock plugin process. They cover both full oracle maps/template/custom arguments, invalid/unknown profile input, unordered exact comparison and explicit extras, alternate synthetic model identity, exact load/cancel/unload drafts, success not ownership, post-success verification, unknown/multiple/stale residency, changed config/reference/model/generation, active/unknown/unbound idle, exclusive-use requirements, malformed/duplicate/oversized JSON, correlation, unsupported channel messages, channel/RPC errors, ambiguous resolution, device drift, cancellation, timeout, disconnect, parallel action refusal and no replay. Existing seven local read-only transport mock tests and eight reducer tests still pass. Total **27 Rust tests**, zero failures; binary/doc suites have zero tests. Both JavaScript offline verification scripts pass.

## Deliberate blockers and limits

1. Intended conversion has 39 fields; prior live R01 returned 40. Current ownership verification requires complete native-map equality and **will block** on additional backend fields, missing requested values or mismatches. Additional fields must be explicitly qualified against captured actual config before a future runtime can own a loaded instance; no filtering/default insertion is hidden here. No new live config comparison was run.
2. Native unload addresses identifier, not instance reference. Fresh exact-reference/config checks plus explicit exclusive use reduce accidental targeting but cannot eliminate TOCTOU. Exclusive-use, generation and proven-idle inputs have no real producer in this slice. A concrete harness needs a reviewed authority for those assertions; unknown remains blocked.
3. No supported public backend idle/quiescence observation has been established. Load cancel is a request, not an acknowledgment. Connection closure, timeout, load success or RPC result is never used to infer idle. Inference cancellation remains unimplemented.
4. The offline experiment is not authenticated transport and does not own the read-only session's call/channel sequence. A future harness must integrate one shared sequence/authenticated session, whole-operation I/O limits, declared supported packet subset, exact observation timing and no replay. Its one-second evidence policy is not an atomic backend guarantee.
5. Result schema checks focus on identity plus exact native config, not complete SDK model metadata validation. Conservative success/resolved/clean-close ordering, omitted-void unload result, and rejected ack/control messages are source-inferred subset behavior, not live-qualified lifecycle compatibility.

## Exact verification

From repository root, final commands all exited **0**:

```powershell
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
```

Cargo.toml/Cargo.lock unchanged; all checks used the approved cached R01 dependency graph. Initial clippy exited **1** for an unneeded unit expression; corrected before final verification. One exploratory source `rg` glob failed on Windows wildcard handling (no data/source changes). No final check failure is represented as a pass. Existing machine snapshots/build output remain under ignored `local/`; no new raw backend payloads were captured.

## Smallest next step

Independent review should first settle additional-field qualification, actual idle/exclusive-use/generation evidence, and identifier-only unload limits. Then implement a separate **mock-only** native lifecycle harness around the existing bounded transport primitives, with no real endpoint mutation entry point, to test authentication/shared IDs, channel closure/void result variants and total I/O deadlines. Keep the shipped read-only probe structurally read-only. A live harness would additionally require a concrete dry-run manifest, exact local resident disposition, profile hashes, ownership/recovery policy and separate explicit live authorization under [R02/R03 plan](r02-r03-test-plan.md). No live approval is requested by this offline report.
