# Long conversation failures · 2026-12-16

## Original v2 diagnosis

The leading explanation is the relay's 1 MiB HTTP request limit. It applies to the full serialized body including history, reasoning, tool calls, tool results and tool definitions. The configured model context is measured in tokens. A conversation can cross the byte limit before the runtime decides to compact it.

The original [HTTP handler](../src/proxy.rs) collected at most 1,048,576 bytes within five seconds. Oversize, collection failure, timeout, invalid JSON, unsupported headers, unknown route and invalid generation fields can all produce HTTP 400 with `{"error":"Config"}`. These checks precede scheduler admission. A clean inference failure counter does not rule out rejected requests.

## Evidence

T3 activity and OpenCode session error metadata agreed on two independent Architect sessions. All 13 provider failures returned that exact status and body. Times below are UTC on December 16.

| Case | First failure | Failures | Last matching backend request | Final backend slot tokens |
|---|---|---:|---:|---:|
| Archived planning | 02:03:15 | 12 through 02:26:29 | 267 messages | 264,576 |
| F2 research | 22:40:13 | 1 | 359 messages | 400,718 |

The slot counts describe earlier successful processing. Neither count measures rejected input. Backend diagnostics abbreviate long strings. Matching retained fields by tool ID or message order and checking available string prefixes and suffixes against public OpenCode session exports gave partial compact JSON estimates of about 957,000 and 993,000 bytes for the preceding requests. The final assistant and tool exchanges would add roughly 3,800 and 19,100 bytes respectively. System instructions, tool definitions and some results remained abbreviated. These are estimates, not wire captures. The exact rejection branch is unproven. No transcript or payload was saved for this investigation.

An isolated [simulation](../tests/simulation.py) sent valid chat JSON on the same route with only ASCII message padding varied. Bodies of 1,048,575 and 1,048,576 bytes returned 200. Bodies of 1,048,577 and 1,048,586 bytes returned 400 Config. A subsequent 500-byte request returned 200. After drain the scheduler showed three admissions, three completions, zero failures and no block.

## Original v2.1 acceptance proposal

- Return a distinct HTTP 413 with a stable error code, the byte ceiling and concise recovery instructions. Distinguish timeout, malformed requests and routing failures. Confirm what OpenCode and T3 actually display.
- Expose aggregate pre-admission rejection counts by reason. Keep prompts, responses, tool arguments and session identifiers out of diagnostics.
- Select a bounded limit with headroom for supported contexts. Budget simultaneous body buffering, queued requests and serialization copies. Test fixed-length and chunked bodies below, at and above the boundary, plus a subsequent small request. Verify no backend work or resident change on rejection.
- Validate a synthetic long history through the installed OpenCode version. Verify that native compaction or a fresh, concise handoff restores progress. Never silently truncate history or replay uncertain tool actions.

Until then, inspect partial edits before continuing. Use native compaction if available or carry a concise checkpoint into a fresh conversation. Repeating a short continuation message still sends the existing history.

## Staged v2.1 behavior

The [handler](../src/proxy.rs) accepts up to 8,388,608 serialized bytes inclusive with a five-second read deadline, fixed length or chunked. It limits top-level fields to 4,096 to bound map overhead. Nested histories remain opaque. Ten body slots bound simultaneous input payloads to 80 MiB. Transient parsing, serialization, transport buffers and allocator overhead are additional. The FIFO still allows eight queued inferences and one active inference.

On Windows, closing during upload can hide a rejection behind a connection reset. For ordinary oversized uploads the handler discards excess data up to 16 MiB total received within the same deadline. It never forwards the oversized body. Larger or stalled uploads may still lose the diagnostic. Oversized declared requests with an Expect header are rejected before upload.

Inspect `pre_admission_rejections` at `GET /metrics` for counts by reason. Missing keys mean zero. Counters are per running process and contain no request values.

| HTTP | Error codes |
|---|---|
| 413 | `request_too_large` |
| 408 | `body_timeout` |
| 429 | `body_budget_exhausted` |
| 400 | `unsupported_headers`, `body_read_error`, `invalid_json`, `invalid_model`, `unknown_route`, `invalid_generation` |

The error object includes a stable code and a message. If the request is too large, compact the conversation or use a fresh session with a concise handoff. Check partial edits first. The relay never truncates or resubmits user history. No finite byte limit guarantees coverage for every token sequence.

## Offline results

Windows boundary checks accepted 1,048,577, 8,388,607 and 8,388,608 bytes for both fixed and chunked uploads. One extra byte returned 413 with no inference or backend change. The following small request succeeded. Ten incomplete uploads timed out and the eleventh received a distinct 429. Early rejection during upload sometimes produced Windows error 10053 before bounded discard was added.

OpenCode 2.5.1 standalone continued a synthetic history past 1 MiB. Synthetic usage triggered native compaction. The next turn in the same session carried less than 64 KiB of messages. When a separate oversized input exceeded the byte ceiling and the peer withheld a valid summary, OpenCode surfaced the limit and recovery advice. Live summary quality and T3 rendering remain unverified.
