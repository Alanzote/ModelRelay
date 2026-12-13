# Consolidated qualification batch

**The [first v2 window](m1-live-evidence.md) completed on 2026-12-12. A [separately approved repeat](m3-resident-review.md#live-result) completed on 2026-12-13.**
Each approval covered one execution. The final Architect
instance was left resident. No automatic recovery was attempted.
Existing R02/R03 live reports retain their original scope. Direct baseline
inference already measured there is not repeated here.

> **Any additional run requires fresh approval.** Version 2 replaces the fixed v1 totals with observed counts. The schedule below is the target. This fixed sequence cannot qualify request-driven routing (P01). Review the [R04 findings](r04-feasibility.md) before authorizing another live attempt.

## One reviewed window

`qualification-batch plan` generates `modelrelay-qualification-batch-v2`.
`execute` accepts one separate exact `modelrelay-qualification-batch-consent-v2`
assertion for the complete batch. There is no per-scenario confirmation. The
receipt/token asserts prior human review; file presence is not security or
ownership authority. This preparation grants no live consent.

The manifest binds complete source bytes (including parsers, profile conversion,
observer, executable entry point, both Cargo manifests and lockfiles), the SDK
observer script, installed Node/SDK paths and SHA-256 claims, both unchanged
reference sources and canonical full40 native maps, model key, exact synthetic
request definitions, temporary identifiers, finite counts and deadlines.
The observer rechecks installed hashes before SDK import and uses the existing
minimal environment with OS-derived SystemRoot on Windows. It is only a bounded
developer read-only parity oracle, not a production Node lifecycle bridge.
Source bytes are compared against disk before binding and each profile cycle,
and after normal phase work. References are independently rechecked by the
shared native lifecycle before load and unload. Rebuild after any source edit.

Both profiles retain complete settings, eight CPU threads, original memory/CPU
ratios, and contexts 524288/65536. The same downloaded physical model is used;
roles and hardware profiles remain distinct. Saved 8192 reasoning defaults do
not change; every synthetic inference requests high reasoning effort. No model
is downloaded, no tool executes and no application integration file changes.

| Order | Profile and work | Local requests maximum | Upstream maximum | Output cap |
| --- | --- | ---: | ---: | ---: |
| 1 | Startup Architect; nonstream fixture | 1 | 1 | 256 |
| 2 | Transition Developer; nonstream, SSE, required sole fixture tool, strict observed-ID fixture followup | 4 | 4 | 256 / 512 tool |
| 3 | Same Developer; two identical FIFO fixture requests and one queued full-close cancellation | 3 | 2 | 256 |
| 4 | Transition Architect; streaming integer-list HTTP disconnect LAST | 1 | 1 | 512 |
| Total | Three loads, two normal unloads, three SDK parity observations | 9 | 8 | 512 maximum |

The exact upstream trace is A,D,D,D,D,D,D,A, plus one local D request canceled
before upstream. Its grouped profile/reuse pattern is A,D,D,A. Expected metrics
are startup loads 1, true transitions 2, same-profile reloads 0; two transitions
is the target for this controlled starting-empty sequence, not a universal
runtime invariant. A failure stops before the remaining phases, so incomplete
runs must not receive the complete-window efficiency verdict.

One exclusive numeric-loopback listener on 1237 is retained across all phases;
a collision blocks before backend contact and never stops another listener.
Native and HTTP backend use numeric loopback 1234. The working proxy 1236 is
untouched. Initial empty residency is mandatory; preexisting residents are never
adopted or unloaded. Initial and final Architect loads have distinct temporary
identifiers containing the fresh run UUID. All native operations retain one
uninterrupted authenticated session and one monotonic namespace. A run UUID
and that session are not a backend epoch or native exclusive lease.

No HTTP accept task runs during load/unload. Each phase fixes its resident
profile; the developer batch owns the window across lifecycle and complete
HTTP response/idle verification. It never chooses a profile from an arbitrary
queued request. Normal completed exchanges use the existing experimental
operator-idle adapter, full40 exact-reference reinspection and narrow idle /
queued-zero check before releasing the transport permit. Native identifier-only
unload TOCTOU and external-client exclusivity remain operator assumptions.

## FIFO and cancellation interpretation

FIFO starts after the first Developer HTTP entity and downstream socket have
completed, while its completion lease still blocks release. It observes one
queued connection, then a second queued connection, fully closes the latter,
and observes the queue return to one with prepare count still one. Fresh native
owned-idle verification releases the first lease; only then can the second
request prepare. Exchange IDs must be 1,2, with prepare count 2 and zero queued
at phase end. This is real network contention on a retained completion lease,
not proof that the first model inference is still active. The separate existing
stalled-body mock covers queue overlap while an HTTP body remains active.
The canceled local connection causes zero upstream requests and no load;
transport prepare counters alone are never reported as measured load counts.

The FIFO phase admits exactly three identical manifest-defined request bodies.
Mismatch or exhausted budget rejects before prepare. The shared listener never
becomes free between phases. No custom HTTP parser, inferred tool command,
request replay, unbounded accept loop or general workflow language was added.

Final cancellation reuses the existing first-nonempty-data trigger, while the
receiver entity remains incomplete and the transport is Active. First data need
not be a token. A clean completion race is NOT_EXERCISED. Regardless of that
race, the callback returns an error after final inference intent, preventing
normal lifecycle cleanup or any subsequent inference/load/unload. A bounded
same-reference/full40 and processing-state observation may record candidate
idle only, with release authority false. It never resets Uncertain.

HTTP disconnect cannot be correlated to native SDK prediction cancellation by
the inspected API. Full R03 remains PARTIAL even when HTTP fail-closed passes.
Functional normal/FIFO evidence and efficiency are reported separately. The
result vocabulary includes PASS, FAIL, PARTIAL, BLOCKED and NOT_EXERCISED;
execution/control failures exit with the fixed redacted BLOCKED diagnostic.
No quality acceptance was weakened, and an invalid tool result prevents the
followup and later phases.

## Consent, stops and recovery

The installed desktop executable now reports 0.4.31+1. Check its version and
hash against [R04](r04-feasibility.md) before execution. This is a manual
preflight, separate from the Node and SDK checks in the binary. Record any
drift and stop for review. With approval, first check empty residency through a
bounded, read-only local SDK observation. Require the executor's own native
authentication and empty check before loading. An empty list establishes
neither engine version nor full compatibility. Each load still requires exact
configuration and independent SDK parity before inference.

Prior approval must cover the complete generated manifest, one isolated window,
initial empty residency, operator exclusivity, identifier-only unload TOCTOU,
all requests/models/identifiers/timeouts and the expected left-resident outcome.
Required receipt fields, in addition to exact reviewed_manifest and token, are:

```json
{
  "schema": "modelrelay-qualification-batch-consent-v2",
  "operator_cleared_empty": true,
  "operator_exclusive_use_assumption": true,
  "accept_identifier_unload_toctou": true,
  "experimental_operator_idle_policy": true,
  "accept_left_resident_no_automatic_cleanup": true,
  "http_cancellation_correlation_unsupported": true
}
```

This incomplete example is deliberately not executable. Consent must be recorded
separately after actual review, never generated by plan or by this task.

The whole window is bounded to 1200 seconds, including lifecycle and observer
work. Each load has 120 seconds, each native read 10, unload acknowledgement 30,
and observer 10. HTTP header/body stages have 90 seconds and whole connections
190; queue-observation barriers have 10 seconds. The existing completion proof
has a two-second validity window, so slow queue/native verification fails closed.
Actual inference stages also use the remaining whole-window budget. Request
entities are at most 16 KiB, response capture at most 1 MiB, retries zero.
These are ceilings; output caps do not guarantee completion within them.

Unknown/multiple residency, changed model/reference/config, active/unknown state,
continuity loss, unsupported messages, timeout, journal failure or ambiguous
mutation stops the batch without retry or cleanup. A semantic failure stops
before the next phase after its completed exchange has been checked. The
harness never requests a backend stop. Failure can leave the current test model
resident. Final cancellation deliberately skips unloading the final Architect,
including a finite-EOF race. There is **no automatic recovery option**.

Manual recovery requires a fresh separately authorized exact-instance decision.
A later idle snapshot and saved journal do not establish canceled-request
completion or authority to unload. If recovery cannot be justified, leave the
backend running and stop for operator intervention. There is no unload-all,
process kill, service restart, gate reset or blanket unsafe override.

The ignored journal is `local/r03-executor/<UUID>/journal.jsonl`; its existing
native records retain full model/reference/config metadata for inspection.
Operational events contain fixed names, counts, status and predicates only,
never prompt/response/tool-argument content, reviewed source blobs or approval
tokens. The manifest itself is a review artifact containing fixed synthetic
requests and source bytes.

## Interpreting v2 evidence

A new `result.json` beside the journal records the observed counters and
verdicts. The executor reduces events only after writing them to the bounded
journal. A failed or incomplete journal cannot qualify a window. A process
crash or file failure may leave no result. Do not rerun the batch to replace
missing evidence.

- Each transport has its own admission sequence. Use phase plus admission ID.
  Admission follows validation. An attempt records dispatch immediately before
  sending the HTTP request. This count cannot establish engine acceptance.
  An HTTP completion records downstream socket completion. It says nothing
  about model quiescence.
- Queue time runs from admission to acquisition or abandonment. Response time
  runs from dispatch to downstream completion or interruption. Timings use
  monotonic microseconds. Queue and lifecycle timings can include journal I/O.
  These are local measurements, never a token timestamp.
- Count verified loads separately from intent and unverified success. Compare
  consecutive full configurations for startup, transition and reload counts.
  Load time ends at clean channel close. Unload time ends at acknowledgement.
  Configuration, SDK parity, idle and empty verification have separate samples.
- The successful disconnect case has seven complete responses, one interrupted
  and one abandoned waiter. Expect the terminal `blocked_uncertain` record.
  The snapshot can report observed matching residency or unknown. The idle
  candidate is never authority to continue. Missing final inspection or a clean
  EOF race leaves efficiency PARTIAL. A control failure blocks the run.
- Independently check the reviewed manifest, journal and summary with
  [the offline verifier](../spikes/lmstudio-readonly/tools/verify_batch.py).
  Review the three separate SDK observation files against their journal entries.
  The verifier accepts a consistent full trace, including correctly labeled
  unknown or EOF outcomes. An early stop is never a full trace. Its nonzero
  result requires review of the partial counts. No verifier grants authority.

```text
python -B spikes/lmstudio-readonly/tools/verify_batch.py <manifest.json> <journal.jsonl> <result.json>
```

## Commands and directly measured offline evidence

Use the [testing guide](../TESTING.md) for v2 regression and fixture export.
From the repository root, all dependencies use existing approved cached graphs.
No Cargo manifest or lockfile dependency change was made.

```text
cargo build --release --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/m1-release/target --bin qualification-batch
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/lmstudio-readonly/target
cargo test --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --features experimental-harness
```

Pure plan, requiring no backend connection:

```text
local/m1-release/target/release/qualification-batch.exe plan <fresh-v4-UUID> <exact-installed-model-key> <expiry-unix> <absolute-node-exe> <absolute-sdk-mjs> <node-sha256> <sdk-sha256>
```

The live command requires explicit approval of a complete fresh manifest
and a separate matching consent assertion.

```text
local/m1-release/target/release/qualification-batch.exe execute <reviewed-manifest.json> <separate-consent.json> <reviewed-token>
```

The original six batch tests use the actual Batch::work execution path with an
authenticated native mock, full40 profiles, fake SDK parity observations and
actual ephemeral loopback Hyper HTTP bodies/streams. They measure the full
three-load/two-unload/eight-upstream sequence, real queued cancellation and final
terminal disconnect; cover busy, extra/replaced residency, config drift,
missing clean close, preexisting residency, observer failures, strict tool
quality, wrong/denied consent, stale plan, source/manifest tampering and port
collision. The serialized source-bound plan is checked below 1 MiB.
Initial Architect and both FIFO responses also emit the shared safe diagnostic
predicates before semantic/control rejection, including same-exchange entity
equality. Negative initial/FIFO fixtures assert fixed failure reasons and no
subsequent phase or unload.
Two transport tests add finite exact-budget rejection and exclusive listener
continuity. Existing independent tests and fixtures are unchanged.

Original v1 validation: lifecycle/protocol 67 tests; experimental transport 21 tests.
Fmt, locked offline check, all-target clippy with warnings denied, and all three
source-only JavaScript declaration/provenance/comparator checks passed. Default
transport also passes 17 tests (11 library and six network).

Initial preparation checks exposed a Python-version write_text newline argument,
a Rust visibility edit matching a function parameter, final-cancel async error
inference, a source-embedded sentinel assertion, a Drop fixture field move and
a successful-body helper used for intended rejection. These were corrected;
none caused live backend contact or weakened acceptance.

Live scheduling, hardware effects, complete cancellation correlation, production
core/plugins, service/restart/install/tray and a repository pilot remain NOT RUN.
