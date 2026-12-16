# Long conversation failures · 2026-12-16

## Diagnosis

The leading explanation is the relay's 1 MiB HTTP request limit. It applies to the full serialized body including history, reasoning, tool calls, tool results and tool definitions. The configured model context is measured in tokens. A conversation can cross the byte limit before the runtime decides to compact it.

The [HTTP handler](../src/proxy.rs) collects at most 1,048,576 bytes within five seconds. Oversize, collection failure, timeout, invalid JSON, unsupported headers, unknown route and invalid generation fields can all produce HTTP 400 with `{"error":"Config"}`. These checks precede scheduler admission. A clean inference failure counter does not rule out rejected requests.

## Evidence

T3 activity and OpenCode session error metadata agreed on two independent Architect sessions. All 13 provider failures returned that exact status and body. Times below are UTC on December 16.

| Case | First failure | Failures | Last matching backend request | Final backend slot tokens |
|---|---|---:|---:|---:|
| Archived planning | 02:03:15 | 12 through 02:26:29 | 267 messages | 264,576 |
| F2 research | 22:40:13 | 1 | 359 messages | 400,718 |

The slot counts describe earlier successful processing. Neither count measures rejected input. Backend diagnostics abbreviate long strings. Matching retained fields by tool ID or message order and checking available string prefixes and suffixes against public OpenCode session exports gave partial compact JSON estimates of about 957,000 and 993,000 bytes for the preceding requests. The final assistant and tool exchanges would add roughly 3,800 and 19,100 bytes respectively. System instructions, tool definitions and some results remained abbreviated. These are estimates, not wire captures. The exact rejection branch is unproven. No transcript or payload was saved for this investigation.

An isolated [simulation](../tests/simulation.py) sent valid chat JSON on the same route with only ASCII message padding varied. Bodies of 1,048,575 and 1,048,576 bytes returned 200. Bodies of 1,048,577 and 1,048,586 bytes returned 400 Config. A subsequent 500-byte request returned 200. After drain the scheduler showed three admissions, three completions, zero failures and no block.

## v2.1 acceptance proposal

- Return a distinct HTTP 413 with a stable error code, the byte ceiling and concise recovery instructions. Distinguish timeout, malformed requests and routing failures. Confirm what OpenCode and T3 actually display.
- Expose aggregate pre-admission rejection counts by reason. Keep prompts, responses, tool arguments and session identifiers out of diagnostics.
- Select a bounded limit with headroom for supported contexts. Budget simultaneous body buffering, queued requests and serialization copies. Test fixed-length and chunked bodies below, at and above the boundary, plus a subsequent small request. Verify no backend work or resident change on rejection.
- Validate a synthetic long history through the installed OpenCode version. Verify that native compaction or a fresh, concise handoff restores progress. Never silently truncate history or replay uncertain tool actions.

Until then, inspect partial edits before continuing. Use native compaction if available or carry a concise checkpoint into a fresh conversation. Repeating a short continuation message still sends the existing history.
