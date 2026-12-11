# R03 reviewed compatibility experiment

2026-12-11: source research and offline verification only. No backend call,
inference, load/unload, service operation, application configuration, download,
dependency installation or commit was performed in this slice. The earlier
[diagnostic attempt](r03-diagnostic-live-evidence.md) remains BLOCKED/PARTIAL.
Its discarded response field forms and precise HTTP 400 cause remain unknown.
The separately authorized cleanup remains historically successful.

## Primary evidence and limits

The official OpenAI generated Python response model declares
`tool_calls: Optional[List[ChatCompletionMessageToolCallUnion]] = None` and
describes it as generated calls. The source says it is generated from OpenAPI.
An optional nullable list permits missing/null representations; an empty list
has zero calls. This supports a semantic no-actual-calls check, rather than
requiring that the property itself be absent. It does not establish which
representation the discarded LM Studio responses actually used.

- [Pinned OpenAI response model](https://github.com/openai/openai-python/blob/f348ec87b934c98889102668913e0a3ae7fc303d/src/openai/types/chat/chat_completion_message.py),
  lines 82-83; raw-file SHA-256
  `9fb369e540871b3a7ddd5e8acd73cfc03b6973a52245514d750f00a977c74a34`.
- [OpenAI Chat Completions reference](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)
  describes optional tool-call arrays. This is upstream schema evidence, not a
  guarantee of LM Studio version parity.
- [LM Studio 0.3.15 release notes](https://lmstudio.ai/changelog/lmstudio/lmstudio-v0.3.15)
  explicitly list REST `tool_choice` strings none, auto and required. Required
  is limited there to llama.cpp engines. The same statement is preserved in the
  [pinned official API changelog](https://github.com/lmstudio-ai/docs/blob/8c7159be3ffe364af10aa8ae6f5a7570e9402089/1_developer/api-changelog.md),
  raw-file SHA-256
  `9e851df8523b41c4299fcaabe923213f7c027972c08edb03ac0dde71ac3ccc89`.
- [Current LM Studio tools documentation](https://lmstudio.ai/docs/developer/openai-compat/tools)
  describes parsed call arrays, normal content when no correctly formatted
  calls parse, and preserving the assistant call plus mapped tool result in
  history. It does not explicitly establish named-object tool_choice support.

Sources were read on 2026-12-11. Hashes refer to exact raw source bytes, not
rendered website HTML. Ignored local copies are under
`local/r03-compatibility-primary/`. Direct Python retrieval of the release HTML
returned HTTP 403; browser search/open supplied that page, and the official
repository supplied the separately hashed changelog. No private backend schema
endpoint was guessed or contacted. SDK 2.1.0's native generic choices remain a
separate protocol and cannot prove REST acceptance. Installed LM Studio 0.4.29
behavior for the new request is NOT RUN. Named-object support or rejection in
that installed REST version is NOT ESTABLISHED.

## Architect decision and explicit contract change

The parent architect independently reviewed these sources and approved both
changes before implementation. Manifest `modelrelay-r03-bounded-v3` binds
`compatibility_contract: lmstudio-required-single-fixture-no-actual-tools-v1`
and `evidence_schema: safe-diagnostics-v2`. Old manifests/consents fail exact
authorization. This is a new reviewed experiment, not an automatic fallback or
retry, and does not retroactively change historical verdicts.

Plain nonstream acceptance now treats absent, null and empty-array tool_calls
as no actual calls. Nonempty arrays and every malformed field type reject.
Exact fixture content, stop finish and valid completion usage within the
unchanged cap remain mandatory. Tool acceptance still requires exactly one
bounded nonempty ID, function type, exact fixture_echo name, recursively unique
valid arguments exactly matching the fixed fixture, tool_calls finish and valid
usage. Followup preserves the observed assistant and maps the fixed fixture
result to that exact observed ID. No tool is executed.

Only the fourth request's tool_choice changes, from a named function object to
the documented string required. The sole tool remains fixture_echo. This is an
LM Studio experimental harness boundary, not a generic core normalization or
proof that the new request works. All five maximum requests, synthetic prompts,
caps 256/512, high reasoning effort, total 600-second limit, no-retry policy,
profile, ownership checks and cleanup guards remain unchanged.

For each nonstream HTTP 200, safe diagnostics retain property absence as
`tools_absent` independently from semantic `no_actual_tool_calls`, and add
`tool_calls_shape`: absent/null/empty_array/nonempty_array/invalid. Cardinality
is saturated to 0/1/2 (2 means at least two); invalid shapes use null. No call
ID, name, argument value or response content is persisted. HTTP lexical hints
also expose fixed booleans for exact quoted none/auto/required tokens. Those
are source-backed choice names, not a parsed allow-list or verified cause.
The existing exact structured code/type classification remains distinct.
No arbitrary error fragments, content hashes or error messages are logged.

## Offline verification and next live scope

Fmt, locked offline check, all-target clippy with warnings denied and all 55
lifecycle/protocol tests passed (34 unit, 13 lifecycle, 8 protocol). The three
JavaScript declaration/provenance/comparator checks passed without SDK import.
The first provenance invocation omitted its required SDK argument and failed;
the corrected explicit installed-source invocation passed. Transport source
and dependencies are unchanged; its separate suite was not repeated.

Synthetic fixtures cover absent/null/empty/nonempty/malformed field forms,
saturated counts, sentinel privacy and retained literal/finish/usage failures.
The complete native/HTTP mock exercises neutral null and empty arrays across
direct/proxy/followup responses, checks required with the sole exact fixture
tool, and preserves exact followup mapping and normal verified unload. Existing
wrong-name/ID/arguments, duplicate argument and blocked HTTP-error tests remain.

A future live experiment is NOT RUN. Proposed scope is one separately approved
fresh v3 five-request run, with unchanged caps/settings/profile and existing
empty-residency, source/hash review, exclusive-use, fresh consent and verified
idle cleanup requirements. No automatic alternate choice or retry is allowed.
New request acceptance, actual field shapes, tool followup and normal live
cleanup remain unmeasured until that separately authorized run.
