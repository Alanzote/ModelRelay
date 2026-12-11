# R03 cancellation qualification harness

2026-12-11: OFFLINE implementation and mock measurements. Live cancellation
NOT RUN. This is a bounded developer experiment, not application core or a
production cancellation authority. Earlier measured R03 entity/SSE/tool evidence
is unchanged; this does not establish complete R03 cancellation qualification.

## Two separate evidence tracks

The queued track is offline only. The new actual loopback test observes a
nonempty HTTP data frame from a stalled synthetic upstream, sends a second
local request, observes the queue counter become one, then fully closes that
queued socket. The queued service ends, the counter becomes zero, and prepare
remains one. Closing the active HTTP client makes the gate terminal Uncertain.
Even a hypothetical matching test-only idle proof cannot release its retained
permit. Existing EOF, header/body deadline, error, lost-task and no-next-prepare
regressions remain unchanged. No timer is used to assume queue entry occurred.
Prepare counters are transport fixture counters, not measured model loads.

The active track uses `r03-cancellation` and the shared R02 owned-work callback.
It accepts one exact manifest-bound HTTP request, routes to the verified owned
Developer instance, and disconnects after the first nonempty downstream data
frame while the receiver entity remains incomplete and transport still reports
Active. First data is not necessarily a token. A clean completion race or known
entity end is NOT_EXERCISED, never a successful active cancellation. No SDK
prediction API, agent runtime or real tool executes. There is no live queue test.

HTTP disconnect does not establish engine cancellation. Native SDK cancellation
and terminal completion belong to a different control surface and cannot be
correlated to this HTTP request by the inspected APIs. A later processing-state
snapshot, including candidate idle, cannot establish this request's completion.

## Exact proposed live boundary (NOT RUN)

Pure `plan` emits `modelrelay-r03-cancellation-v1`, with separate
`http-disconnect-fail-closed-v1` and `cancellation-safe-counters-v1` contracts.
Old inference manifests/consents cannot authorize execution. Unknown or changed
fields, stale approval, incorrect exact request/profile/limits, and missing
explicit left-resident consent reject before backend contact. The manifest
binds the complete source/model/SDK identities and a temporary identifier
`modelrelay-r03-cancellation-<UUID>`. It reuses the qualified Developer 65536,
full40 configuration including eight threads; one startup load and one official
SDK parity observation only. The random transport binding is run-local
continuity metadata, not an observed backend epoch or native lease.

Numeric loopback proxy port 1237 binds exclusively before any backend contact or
load; collisions never stop an existing listener. Native and HTTP backend port
is 1234. The whole run budget is 600 seconds, load budget 120 seconds, and the
first response-data wait is bounded at 90 seconds. The shared experimental
transport also has 90-second stages and a 190-second whole-connection deadline.
The response cap is 1 MiB and output limit 512 tokens. The exact reviewed request
asks for integers 1 through 500, one per line, uses streaming, include_usage and
reasoning_effort high. There is one local request and at most one upstream
inference: no baseline request, second live inference, retries or replay.
Unexpected requests reject before prepare. No saved defaults or app files change.

Before the inference intent the uninterrupted owned native session verifies
same identity/full40 and its narrow idle guard. After the transport attempt,
one bounded read-only same-identity/full40 plus processing-state observation is
attempted on that session. It records candidate-idle-only or unavailable, always
with release authority false. It never invokes experimental idle verification,
resets Uncertain, or authorizes cleanup. Protocol/read errors stop without retry.

A passing `p04_fail_closed` boolean means the HTTP trigger was observed, prepare
remained exactly one and the gate ended Uncertain. The overall R03 cancellation
result stays PARTIAL; engine quiescence is UNSUPPORTED. A missing trigger or EOF
race remains NOT_EXERCISED. Other execution failures return a blocked error.
Only fixed events, counts and booleans persist; no prompt, response, tool
arguments, token or remote error content is journaled. The reviewed manifest
itself contains the fixed synthetic prompt. Existing ignored local journals
retain exact model/profile identities for manual recovery, not ownership rights.

## Intentional residency and recovery

After inference intent the owned callback always returns an error, including
when safety measurements succeed. The shared lifecycle therefore never unloads,
resets, issues another inference or performs automatic cleanup. The backend
stays running and the loaded model stays resident intentionally. The executable
can return a measured safety summary successfully while lifecycle remains
blocked. Transport safety PASS does not mean native cancellation PASS.

A future live run needs separate explicit approval of the generated exact
manifest and this expected left-resident outcome. Manual recovery requires a
fresh, separately authorized inspection and ownership decision; neither this
journal nor an idle snapshot supplies authority to unload. No live run, load,
unload, service operation, app configuration edit, dependency installation or
model download was performed for this implementation.

## Offline verification

All final commands below passed using the cached dependency graph:

```text
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo fmt --manifest-path spikes/http-transport/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/lmstudio-readonly/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/lmstudio-readonly/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/lmstudio-readonly/target
cargo clippy --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --all-targets --features experimental-harness -- -D warnings
cargo test --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --features experimental-harness
node spikes/lmstudio-readonly/tools/test-r02-declarations.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
```

Lifecycle/protocol: 61 tests (40 library, 13 offline lifecycle, eight protocol).
Transport: 19 with experimental feature (13 library, six network), or 16 with
default features (ten library, six network). New lifecycle coverage combines an
actual HTTP first-data disconnect with the native mock full40 load/SDK parity
path and verifies zero unloads, plus exact consent and finite-EOF classification.
A sentinel response never appears in the persisted safety summary. Existing
independent fixtures and tool quality acceptance were not weakened.

Initial implementation compilation required using an owned Hyper client task
instead of unavailable Tokio macro features. First two JavaScript checks were
initially invoked without their required SDK path and failed; the corrected
source-read-only invocations above pass without importing the SDK.
