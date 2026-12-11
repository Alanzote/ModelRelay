# R03 explicit final followup contract

2026-12-11: offline implementation and mock verification only. No live inference,
load/unload, backend/service operation, application configuration, download,
dependency installation or commit occurred in this slice.

The [v3 live evidence](r03-v3-live-evidence.md) remains PARTIAL, four of five
scenarios accepted with normal owned cleanup. Its final response had stop finish,
52 completion tokens within 256 and no actual calls, but failed exact fixture
content. The discarded wording remains unknown. The original user instruction
never specified the required final answer. This is a request/acceptance contract
gap, not proof that the model violated a final-answer instruction.

The architect approved an explicit prompt correction and a focused two-request
scope before implementation. The original prompt was:

```text
Call fixture_echo exactly once with value fixture. Do not call another function.
```

The revised fixed prompt is:

```text
Call fixture_echo exactly once with value fixture. Do not call another function. After receiving the fixture result, reply with the single word fixture and nothing else.
```

Both the original request and followup user message use this identical constant.
The observed assistant message remains unchanged. The synthetic result fixture
maps to the exact validated observed call ID. No real tool is executed.
Acceptance is unchanged: final trimmed content must equal fixture, finish must
be stop, usage must be valid within 256 and there must be no actual calls.
The tool request remains required choice with the sole fixture_echo definition,
exact unique fixture arguments, one bounded nonempty ID and 512 output cap.
Every request retains high reasoning effort; saved 8192 defaults stay unchanged.
No alternate choice, cap, reasoning setting, semantic relaxation or retry exists.

## Explicit versioned scope

Manifest modelrelay-r03-bounded-v4 binds compatibility contract
lmstudio-required-single-fixture-explicit-final-v2 and safe-diagnostics-v2.
Exact authorization reconstructs every manifest field including mode, source
bindings, profile, requests, limits and scope. Missing/unknown mode, old manifests,
old consent, changed scope and self-asserted altered manifests reject. Consent
remains a separate exact operator assertion; a file's presence grants no authority.

- plan-tool-followup creates experiment_mode tool-followup: only proxy_tool and
  proxy_followup, maximum two requests. This is the proposed next diagnostic.
- plan creates experiment_mode full-five: the original five-scenario sequence,
  maximum five requests, with the same revised tool prompt.
- execute accepts only the explicitly reviewed mode. There is no fallback or
  implicit selection based on prior outcomes.

Both modes use one Developer startup load, full 40 fields including eight threads,
SDK parity observation, unchanged 600-second total bound and verified idle owned
cleanup. Focused mode skips previously measured baseline/nonstream/SSE scenarios;
it does not claim to remeasure them. Aggregate planned/sent/passed counts and
journal request numbering use the selected scope. An invalid tool scenario skips followup, including missing usage or usage
over 512 even when the call itself is valid. This v4 admission tightening was
separately approved by the architect; final acceptance remains unchanged. HTTP/control failure stops further inference and unload.

```text
r03-harness plan-tool-followup <fresh-uuid> <model-key> <expiry-unix> <absolute-node-exe> <absolute-sdk-mjs> <node-sha256> <sdk-sha256>
r03-harness plan <fresh-uuid> <model-key> <expiry-unix> <absolute-node-exe> <absolute-sdk-mjs> <node-sha256> <sdk-sha256>
r03-harness execute <reviewed-manifest.json> <separate-operator-consent.json> <local-assertion-token>
```

Plan generation is pure local work. Neither these commands nor an existing
manifest authorize live execution. Fresh source/hash review, exact separate
consent, empty residency, operator exclusivity and separate live approval remain
required. Live v4 acceptance and cleanup are NOT RUN. Identifier-only unload
TOCTOU and snapshot-idle limits remain as documented in the original harness.

## Directly measured offline

Fmt check, locked offline check, all-target clippy with warnings denied and all
58 lifecycle/protocol tests passed (37 unit, 13 lifecycle, 8 protocol). Three
JavaScript declaration/provenance/comparator checks passed using the installed
SDK source without importing it. Transport source/dependencies are unchanged;
its separate suite was not repeated.

The shared native plus actual loopback HTTP mock exercises both full-five and
focused-two scopes. Focused scope asserts exactly two requests, the same revised
user prompt, required choice and sole schema, unchanged observed assistant call,
exact ID mapping, 512/256 caps, high reasoning effort, sequential journal counts,
aggregate count two and normal verified unload. Twelve focused negative cases cover
wrong ID/name/arguments and missing/over-cap tool usage (no followup),
extra/missing final text, missing/over-cap
usage, unsolicited calls, HTTP error (no next inference or unload), and initial
nonidle native control failure (no inference or unload). Exact manifest mutation
and stale-contract/consent rejection are independently exercised.

The first offline test run exposed old version expectation, shared temporary
journal filename collision, and missing initial focused idle inspection. These
were corrected; the complete suite then passed. No live response content was
logged or reconstructed. Safe diagnostics retain existing structured predicates
only. Production readiness, cancellation, integration, transitions/reloads,
hardware effects, tray and repository pilot remain NOT RUN.
