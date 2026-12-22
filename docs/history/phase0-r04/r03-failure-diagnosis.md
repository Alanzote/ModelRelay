# R03 offline failure diagnosis

2026-12-10: source inspection and synthetic offline tests only. No live backend
calls, inference, load/unload, settings, services, downloads or dependencies changed.

The original four-request result remains BLOCKED/PARTIAL; see
[r03-live-evidence.md](r03-live-evidence.md) and the separately successful
[cleanup](r03-cleanup-evidence.md). Those historical reports are not rewritten.
The two HTTP 200 nonstream failures have no recoverable individual predicate
results. The discarded 93-byte HTTP 400 body cannot be reconstructed from status
and length. Its precise cause remains unknown. SSE passed the existing stop,
usage, nonempty reasoning and DONE criteria. This does not establish final text
correctness. Same-exchange proxy entity equality passed independently of semantics.

## Source evidence

Read-only installed source at
`<prototype-dir>/node_modules/@lmstudio/sdk/` reports version
2.1.0 (`package.json:3`). `dist/index.d.ts:5158` defines native `LLMToolChoice`
as `{type: "generic", mode: "none" | "auto" | "required"}`;
`dist/index.mjs:1100` defines its runtime schema, used by prediction configuration
at line 1126. Native SDK prediction configuration is a different protocol surface
from `/v1/chat/completions`. Absence of named function selection there does not
prove the REST endpoint rejects the approved OpenAI-shaped named `tool_choice`.
No local REST handler source or authoritative installed REST schema was found in
this inspected SDK surface. No external documentation or backend was queried.

Original `<prototype-dir>/proxy.mjs:212` forwards requests;
line 239 serializes the body to `/v1/chat/completions` unchanged apart from the
existing model routing. It supplies no named-tool conversion or compatibility
proof. Existing profile docs record saved reasoning budget 8192. A 256-token
completion cap with high reasoning could finish with length or omit the expected
literal; this is a hypothesis, not a measured explanation of the old failures.
No request, output cap, reasoning setting or named tool choice has been changed.
There is no source-backed request correction to apply yet.

## Safe diagnostics

The harness now generates manifest `modelrelay-r03-bounded-v2`, binding
`evidence_schema: safe-diagnostics-v1`. Existing v1 consent cannot authorize v2.
The five requests, caps and acceptance predicates remain unchanged. The original
`schema` field remains for report readers. Each completed exchange adds fixed
reason categories and boolean facts. The accepted diagnostic value calls the
existing acceptance function, avoiding a second acceptance implementation.

Nonstream diagnostics expose message validity, safe finish enum, usage validity,
content exact-match and unsolicited-tool checks. Tool diagnostics expose one-call,
ID validity, function type/name match, argument JSON validity, uniqueness and
exact fixture match, plus followup mapping. No ID, function name or argument
value is persisted. SSE diagnostics expose DONE and nonempty reasoning, valid
JSON/UTF-8, finish and usage. These mirror existing line-based SSE semantics;
this slice does not introduce a stricter SSE parser or change its acceptance.
Completion tokens saturate at the scenario cap plus one; finish strings map to
stop/length/tool_calls/content_filter/other/missing_or_invalid only.

HTTP errors are classified before the existing stop path. Only exact structured
error code/type whitelist values map to unsupported_tool_choice, invalid_request
or model_not_found. Other JSON/non-JSON errors become fixed generic categories.
Transient error strings or error.message may set three fixed lexical hint
booleans for tool_choice, tools and max_tokens. Hints are not verified causes.
Arbitrary codes, messages, fragments, hashes, prompts, responses and tool
arguments never enter diagnostics. The lifecycle error policy, idle verification,
no retry and blocked cleanup behavior are unchanged; HTTP 4xx is not used as a
new authority to unload. Errors before a completed exchange retain existing
sanitized blocking behavior.

## Offline verification and next measurement

Locked offline check, fmt check, all-target clippy with warnings denied and all
54 lifecycle/protocol tests passed (33 unit, 13 lifecycle, 8 protocol). The three
JavaScript source/provenance/comparator checks passed without importing SDK.
Transport source is unchanged; its separate suite was not repeated in this slice.
The existing full five-request native/HTTP mock now captures serialized journal
verdicts, checks diagnostics on all five and checks a synthetic private reasoning
sentinel and observed tool ID do not enter the journal. Pure synthetic diagnostics
cover length finish, absent/over-cap usage, literal mismatch, unsolicited tool,
null reasoning, absent DONE, bad arguments, structured known/unknown errors and
string/message errors containing a private sentinel. Original acceptance and
duplicate-argument tests remain unchanged. A second full native/HTTP mock emits a tool HTTP 400 with secret-bearing error
strings, verifies the safe fourth journal verdict, blocks the fifth request and
unload, and confirms no private error sentinel enters the journal.

A future live diagnostic run is NOT RUN and needs separate approval, fresh v2
manifest/consent, source/hash review, empty-residency preflight and the existing
exclusive-use assumptions. Its scope should be the same bounded five requests,
unchanged caps/settings/schema, one Developer startup load and existing verified
idle cleanup rules. Inspect only safe categories to choose a separately reviewed
request correction if needed. Do not retry automatically, infer the vanished
error, silently replace named selection with auto, or raise caps to obtain PASS.
