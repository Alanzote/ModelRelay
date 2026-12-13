# M4 OpenCode compatibility · 2026-12-13

**I04 partial.** The installed Windows OpenCode v2.5.1 CLI listed both routes and executed native tools against a disposable HTTP responder. **I05 partial discovery only.** OpenCode loaded a project skill. T3-managed delivery has not yet been exercised.

## Read-only discovery

For this checkout, standalone `debug config` reported exactly one document defining ModelRelay, the global `%USERPROFILE%\.config\opencode\opencode.json`. The standalone `models` catalog included `modelrelay/qwen-architect` and `modelrelay/qwen-developer`. The global file SHA-256 remained `2bfef00d76ee6089e3b471485b2aeb5a766eaf364e0b51cd33b286818d355108`. The check retained the actual configuration location and used disposable data, cache, state and home directories. No inference was sent to the configured listener on port 1236.

The ModelRelay subtree differed from the [historical reference](../reference/opencode/provider-fragment.json) only in its package. Both spellings worked in isolated sessions on this build. Preserve the global entry. The historical unsupported-package report does not reproduce here. The CLI executable SHA-256 is `d0861603553b7c5d247c7ade3b012cfada9214fd3d12b48dc43c64299e33b049`.

## Independent compatibility checks

The [opt-in acceptance tests](../tests/opencode_compat.py) start private standalone CLI sessions in temporary Git repositories under ignored local storage. Each test supplies isolated OpenCode directories, disables update and catalog fetches, and points the custom provider to an [owned responder](../tests/fixtures/opencode_peer.py) on an ephemeral loopback port. No native permission bypass flag is used. The responder returns scripted SSE. It only records predicates, route, output cap and response type. The real OpenCode runtime executes the tools. The temporary repositories, settings and session data are discarded.

| Case | Direct observation |
| --- | --- |
| Global-shaped configuration using `@opencode/ai/providers/openai-compatible` | Developer completed a native read of a disposable file. The peer received the expected marker under the original call ID and OpenCode returned the expected final text. |
| Global-shaped configuration plus project `opencode.json` using `aisdk:@ai-sdk/openai-compatible` | Architect called the native skill tool with a project skill ID. The peer received the marker from `.opencode/skills/modelrelay-test/SKILL.md` with the correct call ID. Both requests reached the project peer and zero reached the global peer. |
| Both cases | Two streamed calls per route with high reasoning effort and an output cap of 32,768. The configuration declares contexts 524,288 and 65,536. Effective context capacity and model behavior were not measured. |

The first exploratory tool call used `filePath`. OpenCode rejected it with a missing `path` error. The corrected fixture uses `path` for read and `id` for skill. Catalog visibility alone would have missed this difference. The initial standalone API snapshots for skills and models returned empty lists, so acceptance requires runtime tool delivery.

## Next boundary

Bounded discovery found no reusable Track B role deliverables in this checkout or the checked skill locations. The fixture is deliberately a marker, not a role package. No T3 private storage was consulted. Do not infer T3 child skill inheritance, provider selection or catalog refresh from standalone OpenCode.

1. Prepare versioned role contracts and a disposable repository with immutable acceptance checks. Bind roles explicitly to the intended routes and verify each child's contract receipt.
2. Verify T3's OpenCode provider instance, workspace and effective project configuration. Keep the global listener and settings untouched. Any temporary integration registration needs a reviewed scope, consent, ownership checks and rollback.
3. Exercise the actual Rust proxy with the selected runtime after resolving the [M3 interrupted session](m3-live-routing.md). Then measure native asynchronous completion, nested delegation and the repository pilot. No real LM Studio request, T3 registration or pilot was part of these checks.
