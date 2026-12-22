# R03 bounded developer inference harness

Current offline contract revision: [R03 explicit final followup contract](r03-followup-contract.md).
It records architect-approved v4 explicit final wording and focused two-request
mode, retaining full-five mode and unchanged acceptance. Historical v3 evidence
remains four of five. The original implementation record below is historical.

2026-12-10: implementation and offline mock evidence only. Live R03 NOT RUN.
No actual backend connection, model load/unload/inference, SDK import, service
operation, application configuration change or model download was performed.

## Implemented scope

`spikes/lmstudio-readonly/src/bin/r03-harness.rs` is an explicit developer
entry point. The existing default executable remains the read-only probe.
`plan` is pure generation; `execute` requires a separate exact versioned
manifest/consent assertion, token, unexpired window, empty backend and the
experimental operator-exclusive-use policy. The assertion is not a credential
or security boundary. Unknown/changed fields or denied/missing consent reject
before binding or backend contact. Five requests are the absolute maximum.

The manifest binds the existing full Developer 65536 profile, all40 native
fields including the separately qualified8-thread supplement, exact source,
model, temporary `modelrelay-r03-developer-<UUID>` identifier, installed
Node/SDK identities, fixed endpoints1234/1237, request definitions and limits.
Only one startup load occurs; no Architect profile, transition or reload.
The R02 native lifecycle/parser is shared through a small owned-work callback
after clean load close, sole-resident full40 verification, official SDK parity
observation and stable Rust reinspection. A callback error skips unload and
all remaining inference. Normal cleanup uses the existing immediate exact
identity/config reinspection plus idle/queued0 guard before identifier unload,
then verifies empty. No saved defaults are changed.

Port1237 is exclusively bound before any native connection/load. A collision
returns an error without stopping a listener. Each HTTP exchange owns one
keepalive-disabled connection; client/proxy driver handles abort on drop.
There is no background serving loop, host agent runtime or tool execution.
The experimental ingress accepts only the exact next fixed synthetic request
before prepare. The operator must still keep other backend clients inactive.

## Exact proposed synthetic requests

The generated manifest contains the exact request JSON from `requests()`.
All request bodies are at most16KiB. The fixed route is
`modelrelay-r03-developer`; only its model value becomes the verified temporary
backend identifier. Unknown fields continue through the generic transport.

| Order | Path | Synthetic scenario | Output cap |
| --- | --- | --- | ---: |
| 1 | Direct backend | User: `Reply with the single word fixture.` | 256 |
| 2 | Proxy nonstream | Same fixed user message | 256 |
| 3 | Proxy SSE | Same message; stream and include_usage enabled | 256 |
| 4 | Proxy nonstream | User: `Call fixture_echo exactly once with value fixture. Do not call another function.`; one fixed function schema and named tool_choice | 512 |
| 5 | Proxy nonstream | Original fixed tool user message, unchanged observed assistant tool call, fixture result `fixture` mapped to that observed tool ID | 256 |

Every request specifies `reasoning_effort: high`. No invented numeric reasoning
budget field is sent. Saved8192 reasoning defaults remain unchanged. Exact
per-request settings behavior, tool_choice support and resulting output remain
unqualified until separately approved live measurement. Output caps are request
limits, not promises of runtime or wall time. Reported completion usage is
checked against the scenario cap; missing/over-cap usage is PARTIAL.

A followup is permitted only for exactly one nonempty bounded tool ID, type
function, name fixture_echo and recursively unambiguous arguments exactly
`{"value":"fixture"}`. No model-selected command or tool is executed.
Unexpected shape is PARTIAL and skips followup. Five passing scenario verdicts
are required for the aggregate experimental-policy PASS; missing reasoning,
usage, finish/DONE, expected content or tool mapping never becomes a coerced
pass. HTTP errors block the attempt. Real responses may legitimately fail these
qualification criteria at these small output caps.

## Evidence and limits

Independent direct/proxy generations are nondeterministic. The direct request
provides a separate schema/quality observation; no byte-equality claim is made
between independent generations. For each proxied exchange, the same actual
upstream entity is captured transiently with a1MiB cap, compared against the
bounded downstream client entity, then drained and dropped. No cryptographic
hash is invented. Only counts/status/booleans/verdicts are persisted. Entity
bytes, rather than HTTP wire framing or TCP remote consumption, are compared.

The generic transport's opt-in experimental feature retains a private
Completion across full upstream entity and downstream socket completion. A
trusted adapter then inspects exact same owned resident/full40 and idle with
queued0 over the uninterrupted native session. A fresh run-local random nonce
occupies the binding generation field; it is explicitly NOT a measured backend
epoch. This is operator-policy evidence, not native atomic idle/exclusivity.
The consuming verifier cannot release Uncertain; wrong/expired/rejected
backend evidence becomes terminal Uncertain. Dropping an unverified completion
also becomes Uncertain. No reset/replay/reconnect path exists.

Only the harness uses90-second HTTP header/body stage limits,190-second whole
connection,1MiB entity cap, one admitted connection and queue1. The whole owned
run has a600-second absolute budget including lifecycle and SDK observation;
each inference sequence uses the actual remaining budget. The default transport
retains2-second stages,5-second body and12-second whole session. These limits
can expire before all five requests finish. No HTTP cancellation is attempted
in the live harness; its separate qualification is NOT RUN.

Safe journal events go to ignored
`local/r03-executor/<UUID>/journal.jsonl`, with operation intent and exact local
identities for manual recovery. SDK outputs there contain model/config metadata,
not inference content. No approval token is journaled. Observer output remains
contained to a direct run directory under local/r02-executor or
local/r03-executor. On error leave the backend running and resident untouched;
inspect manually. A journal never grants future ownership/unload authority.
Identifier-only unload TOCTOU, snapshot-idle limitations and exclusive-use
assumptions remain explicit risks. Preexisting external models are not adopted.

## Offline evidence and dependency discrepancy

The existing45 lifecycle/protocol tests remain passing. Seven new tests cover
the full mock native Developer load/verify40 plus five actual HTTP direct/proxy
requests, nonstream/SSE raw comparison, fixture tool followup and verified
normal unload; callback failure blocks unload; exact consent/staleness, port
collision before backend work, shape failure/duplicate arguments, full numeric
precision, and bounded observer output paths. The lifecycle suite totals52.

The preserved14 transport tests remain. The default suite adds a response-byte
cap rejection test (15 total). Opting into experimental-harness additionally
checks consumed matching reuse/drained witness, wrong binding terminal state,
expired/rejected adapter and unexpected synthetic request before prepare
(18 total). Existing actual TCP tests still cover disconnect, header/body
timeout, midstream error, FIFO, overload and no replay. These fault tests and
the shared callback-error test establish composition boundaries; each fault was
not separately repeated through the full native+HTTP sequence.

No packages were downloaded. The lifecycle graph incorporates only cached
packages from the two previously approved lock graphs, and aligns
serde/core/derive1.0.228 to the already approved1.0.230. Transport's existing
arbitrary_precision feature exposed a real custom-visitor incompatibility with
lifecycle decimal parsing in the first combined test run. The fix uses
serde_json's cached raw_value feature plus an independent recursive duplicate
scanner and normal Value parsing. All unchanged independent profile goldens
pass, including complete float/config equality. No fixture expectations were
weakened. No new third-party package beyond the approved graphs was added.

## Commands and remaining review

Offline verification commands (from repository root):

```text
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo fmt --manifest-path spikes/http-transport/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo check --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target
cargo clippy --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target
cargo clippy --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --features experimental-harness --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --features experimental-harness
```

Future executable commands, NOT RUN against a backend:

```text
r03-harness plan <fresh-v4-uuid> <approved-model-key> <expiry-unix> <absolute-node-exe> <absolute-sdk-mjs> <node-sha256> <sdk-sha256>
r03-harness execute <reviewed-manifest.json> <separate-operator-consent.json> <local-assertion-token>
```

Before execution: independently review source/manifest and installed hashes,
confirm empty residency and no active direct clients, accept the exact
exclusive-use/unload policy and remaining cancellation limitations, generate a
fresh bounded manifest, and obtain separate live approval and consent. No
consent or live command was executed in this implementation slice. Production
qualification, hardware effectiveness, real SSE/reasoning/tools, cancellation,
profile transitions, integration, tray, performance and recovery remain NOT RUN.
