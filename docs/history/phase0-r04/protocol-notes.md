# Native read-only protocol investigation (2026-12-10)

## Verdict and scope

**PARTIAL.** An isolated Rust offline protocol reducer and eight fault tests are implemented in `spikes/lmstudio-readonly`. It has no transport, executable service, authentication sender, inference, lifecycle, autoload or reconnect. Official SDK read-only inspection succeeded, but **Rust-to-SDK live R01 parity is NOT RUN**. R02/R03 and lifecycle/cancellation feasibility remain NOT RUN. This slice does not establish Rust lifecycle feasibility, runtime-effective hardware behavior, application readiness or production suitability.

No original source/project was edited, dependency downloaded, integration configuration changed, service started/stopped, model loaded/unloaded or inference sent. Machine-specific data and build output are under ignored `local/protocol-spike/`. The JavaScript tool is an optional developer oracle using the already installed official SDK, not a runtime bridge or proposed production dependency.

## Source provenance

Inspected local `<prototype-dir>\node_modules\@lmstudio\sdk\dist\index.mjs`, installed SDK **2.1.0**, SHA-256 `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66`. The package lock and previous Rust serialization investigation were read, not modified. Suggested historical feasibility path does not exist; actual prior project is `<rust-spike-dir>`.

Line references below apply to this installed SDK file, not a remote/latest version:

| Source lines | Evidence |
|---|---|
| 289-309, 1061-1079 | Model identity and LLM instance schema |
| 565-571, 735-745 | Raw KV config and exact instance-reference specifier |
| 11707-11718, 13029-13140 | Default `raw` serialization and RPC envelope schemas |
| 13211-13220, 13459-13496 | Auth result and authVersion 1 sender |
| 13261-13313 | WebSocket construction and complete JSON message handling |
| 13510, 13903-13931 | Shared channel/RPC integer sequence starts at zero; RPC serialization |
| 14185-14210 | Resident/load/base prediction read-only endpoints |
| 15581-15598, 21549-21552 | Namespace URL construction and client port |
| 21589-21626 | Token parsing, explicit/environment credentials and guest defaults |
| 8474-8477, 8698-8713 | Official model list and raw config reads |

The protocol is inferred from the installed TypeScript SDK; no external supported wire-protocol guarantee or compatibility negotiation was established. Supported evidence is this exact SDK version/hash and one read-only installed-server observation. Other versions are unsupported/unverified until fixtures and live reads are repeated.

## Exact wire boundary

For explicit base URL `ws://127.0.0.1:1234`, LLM namespace uses **`ws://127.0.0.1:1234/llm`** (`${baseUrl}/${namespace}`). HTTP Upgrade/RFC6455 framing belongs to the missing transport. Application messages are complete WebSocket text messages containing JSON, with raw serialization for these endpoints, not JSON-RPC 2.0, newline framing, an HTTP REST load request or SuperJSON.

First message after WebSocket open:

```json
{"authVersion":1,"clientIdentifier":"<ephemeral guest or token identifier>","clientPasskey":"<secret, never log>"}
```

Server auth reply is `{"success":true}` or `{"success":false,"error":"..."}`. No RPC may be sent before success. SDK tokens match `sk-lm-<8 alphanumeric identifier>:<20 alphanumeric passkey>` and are split into these two fields. SDK checks explicit token first, explicit legacy identifier/passkey next, environment `LM_API_TOKEN` next, otherwise generates guest credentials (`guest:` plus random base64 identifier; random passkey). This spike does not implement token discovery or persist credentials. The optional SDK oracle supplies fresh guest credentials explicitly, preventing implicit environment-token use, and suppresses all SDK logs and raw error text.

Resident request (the SDK passes JavaScript `undefined`; JSON.stringify **omits** the parameter member):

```json
{"type":"rpcCall","endpoint":"listLoaded","callId":0}
```

Resident response:

```json
{"type":"rpcResult","callId":0,"result":[{"type":"llm","identifier":"...","modelKey":"...","instanceReference":"..."}]}
```

This example abbreviates the result. The SDK LLM instance schema also has format, displayName, publisher, path, sizeBytes, indexedModelIdentifier, nullable deviceIdentifier, nullable ttlMs and lastUsedTime, vision, trainedForToolUse, maxContextLength and contextLength, plus optional model metadata. A public model identifier is not a unique instance reference or ownership receipt. The reducer validates only the identity envelope and preserves other resident members; it does not claim full SDK instance-schema validation.

Only a reference observed in the current session may be used for config inspection:

```json
{"type":"rpcCall","endpoint":"getLoadConfig","callId":1,"parameter":{"specifier":{"type":"instanceReference","instanceReference":"..."}}}
{"type":"rpcCall","endpoint":"getBasePredictionConfig","callId":2,"parameter":{"specifier":{"type":"instanceReference","instanceReference":"..."}}}
```

Do not send both simultaneously: this reducer permits one outstanding call. Base prediction `ignoreServerSessionConfig` is omitted, matching the ordinary SDK handle's default; this is a base configuration snapshot, not proof of a future request's effective prediction options.

Both config results are `{"type":"rpcResult","callId":N,"result":{"fields":[{"key":"native.key","value":"arbitrary JSON"}]}}`. Every field/value is retained, including unknown hardware keys and nested checked/value forms. Duplicate KV keys or duplicate JSON object members fail closed. No config defaults are synthesized and no values are declared equivalent or applied. SDK errors use `{"type":"rpcError","callId":N,"error":{...}}`; the reducer returns a payload-free `Remote` error. It intentionally does not decode or log extended server error content.

Unexpected message type, extra result-envelope members, wrong/fractional call ID, unsolicited/replayed response, duplicate reference, malformed config or any invalid state poisons the session. A fresh session is a caller decision; there is no automatic reconnect/replay. Keepalive acknowledgements and channel messages are unsupported and fail closed, rather than silently expanding the allowed protocol. Known SDK mutation endpoints such as `loadModel`, `unloadModel`, `getOrLoad` and prediction channels have no representable request method in this reducer.

## Limits and transport blocker

`MAX_MESSAGE_BYTES` is **1 MiB per complete input message**, checked before JSON parsing. The parser rejects malformed JSON, duplicate members recursively, and excessive nesting through serde_json's default recursion limit. The session has a fixed ten-second total deadline evaluated on every operation and checked before any response is accepted; errors are terminal. The caller supplies monotonic `Instant` time. An offline reducer cannot interrupt a blocked socket or limit buffering performed by someone else.

Any future transport must bound **both frames and reassembled messages before buffering**, bound HTTP handshake/connection/auth/RPC reads and writes under one absolute deadline, allow only the fixed configured loopback endpoint, close on errors, disable implicit reconnect/autoload, and suppress payload/credential logging. These transport checks are NOT IMPLEMENTED or tested here. Residency can change between reads; a reference match at two observations is not an atomic idle/ownership guarantee. Processing-state/quiescence, mutation cancellation and service ownership are unimplemented.

The local Cargo source cache has tokio but neither `tungstenite` nor `tokio-tungstenite`. No existing WebSocket implementation was available in the inspected Rust spike. Implementing RFC6455 manually or using a Node runtime bridge was deliberately outside this slice. Proposed next dependency boundary: a pinned, reviewed `tungstenite` client for this synchronous bounded discovery spike (or `tokio-tungstenite` when integrating the async plugin), with default TLS/network breadth minimized for fixed loopback. Version and complete dependency availability must be checked and permission obtained for any download; neither package was installed or assigned an invented compatible version.

## Directly measured official SDK evidence

The committed developer oracle `tools/official-readonly-probe.mjs` has an eight-second process deadline, fixed loopback URL, resident bound, no SDK logs, no auth output and only resident/config reads. Run once, exit **0**, elapsed **233 ms** as measured by the script. It observed **one resident**, **40 native load KV fields** and **nine base prediction KV fields**; the same instance reference was observed again afterwards. Full responses are saved only in `local/protocol-spike/official-readonly.json`; safe counts/key summary is in `local/protocol-spike/official-summary.json`.

Load keys include CPU thread pool size, CPU MoE ratio, context length, GPU offload ratio, eval/physical batch size, K/V quantization, KV GPU/unified flags, custom arguments, parallel sessions, checkpoints, mmap, flash attention and speculation flags. Prediction keys include CPU threads and checked/value reasoning budget. The complete raw maps are retained; no hardware-critical key was filtered out. This read is a backend-returned configuration snapshot, not a measurement that the engine honors every setting. The current resident was not loaded by this investigation and was not adopted as owned.

R01 **PARTIAL**: official SDK residents/full raw configs observed; Rust transport unavailable, so no native Rust resident/config comparison and no complete field-by-field parity verdict. Reference-profile serialization from the earlier project remains a distinct offline result; it is not substituted for live evidence. No inference, idle proof, effective request defaults, profile transition or restore experiment was run.

## Offline verification and reproducibility

Run from repository root. All listed final checks exit **0**:

```powershell
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
node spikes/lmstudio-readonly/tools/official-readonly-probe.mjs <prototype-dir>\node_modules\@lmstudio\sdk\dist\index.mjs
```

Eight integration tests pass; unit/doc suites contain zero tests. Fixtures are explicitly synthetic identity/config envelopes, not copied machine configuration. Tests cover state/auth failures, unknown reference, exact read request construction, opaque KV preservation, malformed/oversized input, duplicate JSON members/references/KV keys, absolute expiry and poisoning, correlation, remote error suppression, unsupported messages, parallel calls and response replay. Mutation endpoints cannot be passed as an endpoint string; request construction selects only a private read-only enum. No socket or live Rust test is represented by these checks.

Initial `cargo generate-lockfile --offline --manifest-path spikes/lmstudio-readonly/Cargo.toml` exited **101** because cached serde **1.0.229** is yanked in the local index. The already committed historical spike lock graph was reused (root package renamed/version changed, existing serde added as a direct dependency for duplicate-member rejection). Cargo accepts this exact locked graph offline. No registry was contacted or package installed. Fresh resolution and portability to another machine are therefore **not established**; resolve a reviewed non-yanked graph only after dependency download approval. Initial clippy exited **101** on collapsible-if style; corrected and final all-target clippy passes.

## License and maintenance limits

**Discrepancy:** installed SDK `package.json:41` declares **MIT**, but installed SDK `LICENSE` is **Apache-2.0** (SHA-256 `3ddf9be5c28fe27dad143a5dc76eea25222ad1dd68934a047064e56ed2fa40c5`). The earlier phase0 summary's MIT-only label is incomplete. `@lmstudio/lms-isomorphic` 0.5.0 declares Apache-2.0. Clarify the SDK licensing discrepancy before redistribution; this slice does not copy its implementation or package it. The reducer was written from protocol observations and depends on serde/serde_json, which declare MIT OR Apache-2.0; no complete distribution notice audit or transport-dependency license review has been completed.

Maintenance remains version-sensitive: no native capability/version handshake was found for these read endpoints, unknown changes must fail closed, and opaque config preservation is not semantic validation. The inherited yanked dependency graph also requires review before adoption. Binary size, memory, proxy overhead, lifecycle timings, SDK-versus-Rust performance and R02/R03 are **NOT RUN**. Next step is an approved/reviewed cached-or-installed WebSocket transport and bounded loopback R01 comparison, followed by a separate concrete approval plan for disruptive lifecycle/inference experiments.

## Follow-up: native Rust R01 observation

The transport blocker above is historical and superseded by [R01 native Rust evidence](r01-readonly-evidence.md). Approved dependency acquisition supplied pinned tungstenite 0.30.0 with only handshake enabled and a refreshed non-yanked serde graph. The bounded synchronous developer transport now connects only to the fixed loopback namespace, uses ephemeral guests, caps handshake input/frame/reassembled message sizes, and applies one absolute deadline across all I/O. No lifecycle/inference or production runtime bridge was introduced.

R01 read-only parity **PASS for the recorded observation**: bracketed SDK/Rust/SDK snapshots retained stable identity and matched all 40 load and nine base prediction native KV fields. Eighteen SDK resident members matched after explicitly excluding time-varying ttlMs/lastUsedTime. Native resident `engine` is retained by Rust but stripped by SDK schema; this discrepancy is recorded, not silently discarded. Reads remain non-atomic and do not prove idle, ownership or effective engine behavior. Fifteen Rust offline tests and the comparator synthetic self-test pass. R02/R03 and production acceptance remain **NOT RUN**. Exact commands, hashes, dependency/license limits and corrected development failures are in the focused evidence report; raw snapshots remain ignored locally.

## Follow-up: offline lifecycle boundary (2026-12-10)

**OFFLINE ONLY, PARTIAL feasibility.** [Offline lifecycle evidence](offline-lifecycle-evidence.md) records a pure profile converter and lifecycle experiment. `transport::probe()` and the binary remain structurally read-only: no mutation transport, mutation CLI, service manager or inference path was added. `offline_lifecycle` only returns JSON drafts and reduces supplied mock messages; none is sent to the installed backend. Live lifecycle, R02/R03 and idle proof remain **NOT RUN**.

Installed SDK 2.1.0, same SHA-256 recorded above, supplies these exact declarations and framing. Source line numbers are one-based:

| Lines | Evidence |
|---|---|
| 289-309, 1061-1079 | Success info includes exact instanceReference/modelKey/identifier; config is not in success info |
| 348-368, 431-505 | Jinja/public GPU/manual profile types and validation |
| 2763-2772 | `{layers:[{layerName:"apiOverride",config:<native KV>}]}` stack |
| 4399-4472 | Public load profile to native KV conversion, including autoFit and speculation sidecar reset fields |
| 8373-8453 | load creation, resolved/progress/success callback, error subscription and abort behavior |
| 8462-8470 | Public unload targets identifier and optional deviceIdentifier |
| 13039-13064, 13098-13127 | Channel create/send/close/error and RPC envelopes |
| 13665-13712 | Channel packet validation, close and error handling |
| 13935-13972 | Channel ID allocation and raw channelCreate/channelSend construction |
| 14146-14184 | loadModel channel schema, cancel packet and unloadModel RPC returning void |

Load draft for the local-device, no-TTL subset:

```json
{"type":"channelCreate","endpoint":"loadModel","channelId":0,"creationParameter":{"modelKey":"<exact key>","identifier":"<authorized temporary ID>","loadConfigStack":{"layers":[{"layerName":"apiOverride","config":{"fields":["<complete native fields>"]}}]}}}
```

`deviceIdentifier` and `ttlMs` are omitted, matching undefined omission; remote-device selection and auto-unload TTL are unsupported by this experiment. Received packets use `{"type":"channelSend","channelId":0,"message":{...}}`, with inner `resolved` containing `info` and optional `ambiguous`, `progress` containing numeric progress, or `success` containing full instance info. Outer `channelError` contains `error`; outer `channelClose` has only type/channelId. The experiment rejects any `ambiguous` member, uses only exact model keys, checks local nullable device identity on success and bounds progress to [0,1]. These are conservative subset restrictions beyond the SDK's number-only progress validation. Progress may precede resolved because the schema establishes no order; success is conservatively required to follow one resolved packet and clean channel close before verification. This ordering is a mock-tested policy, not directly measured live behavior. No channel ack is required by SDK load sends; optional ack/other control packets are unsupported and block here.

Cancellation draft is exactly `{"type":"channelSend","channelId":0,"message":{"type":"cancel"}}`. SDK abort sends cancel and immediately rejects the promise; it establishes no cancellation-complete or idle acknowledgment. This experiment immediately enters terminal blocked uncertainty after producing the cancel draft. Error, malformed/correlation failure, timeout, disconnect and completion ambiguity likewise block without replay. Load success alone cannot mint ownership; complete fresh sole-resident/config verification after close must match the exact returned instance identity, expected config and backend generation.

**Unload is identifier-only, not exact-instance wire addressing.** The draft is `{"type":"rpcCall","endpoint":"unloadModel","callId":1,"parameter":{"identifier":"<verified owned identifier>"}}`; optional deviceIdentifier is omitted in this local subset. Returning `z.void()` implies omitted `result` in raw JSON, so the supported acknowledgment shape is `{"type":"rpcResult","callId":1}`; explicit null is rejected. This is installed-source inference, not a captured live unload. `rpcError` blocks. Acknowledgment is followed by a fresh verified empty resident observation before the experiment returns to Empty.

The private in-memory ownership receipt is produced only by this experiment's completed and verified load. It binds generation, model key, identifier, exact instance reference, canonical full native config identity and verification time. Friendly ID allowlisting never adopts a resident. Unload additionally requires fresh known sole residency, identical config, explicit exclusive-use assertion and externally supplied proven-idle evidence bound to the same generation/reference/observation time. Unknown/active idle, stale/future observation, drift, extras or multiple residents block. One-second evidence freshness and ten-second action deadlines are conservative local policy, not backend atomicity guarantees. No supported idle producer or generation/exclusivity authority exists yet; assertions are trusted mock inputs. Identifier lookup remains subject to TOCTOU even with these checks, so exact-instance unload safety and production lifecycle are **not established**.
