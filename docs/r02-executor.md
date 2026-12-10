# Bounded R02 executor - review artifact

**Implemented and tested offline; live NOT RUN.** `r02-executor` is a separate developer binary. The default Cargo command remains the read-only probe. This executor implements two sequential Rust load/inspect/unload qualification cycles, Architect then Developer. It never reports R02 PASS: independent official SDK read-only observation of each same live instance remains NOT RUN. No inference, R03, proxy, cancellation, adoption, service management, downloads or application configuration changes are included.

The earlier offline review harness remains offline. Its authority blockers are unchanged for general/production operation. This narrow experiment permits an explicitly accepted identifier-only unload race under an operator exclusive-use assumption; it does not establish a supported native lease, generation proof, atomic drain or production safety.

## Concrete operation manifest

`plan <lowercase-v4-uuid> <exact-installed-model-key> <expires-unix>` prints a fixed `modelrelay-r02-executor-v1` manifest. It binds both unchanged reference files as exact UTF-8 bytes, their complete canonical native JSON identities, all40 requested fields including eight load threads, temporary identifiers, endpoint, limits and ordered operations. There are no editable settings or overrides. The UUID is supplied by the operator; use a fresh random UUID for every actual run. Plan does not inspect the backend, grant consent or create ownership. Reference files are reread and compared byte-for-byte before execution and before every load/unload. Rebuilding is required after intended reference changes.

Limits are absolute per operation, bounded by a 360-second total: 120 seconds per load including all progress/success/clean close; 10 seconds per read and initial handshake/authentication; 30 seconds per unload acknowledgment. These experimental load bounds allow margin above historical 17-30 second observations; they are not a performance guarantee. Progress does not extend a deadline. Maximum complete message/frame size is 1 MiB. Retries are zero. No output/reasoning budget exists because there is no inference.

A single authenticated WebSocket and shared monotonic call/channel namespace covers both cycles. Each cycle requires empty backend immediately before load, exact returned model/temporary identifier/local device/reference, a clean successful channel close, then exactly one resident with the same identity and complete native-map equality. Unknown additional backend fields block; none are filtered. Full Jinja templates and custom argument structures remain intact. Base prediction config is captured separately with strict KV validation; it is not evidence that prediction settings are effective.

Only that post-close full verification creates the in-memory run-created ownership evidence. There is no receipt serialization, adoption, ownership recovery or reconnect. Before unload the executor reads exact-reference `getInstanceProcessingState` with `throwIfNotFound:true`; it accepts only the two-member object with status exactly `idle` and nonnegative integral queued exactly zero. Active/unknown states, extra members and malformed counts block. It then immediately reinspects sole residency and complete config and checks unchanged disk references. The processing-state request start through unload preparation must take less than one second. The installed RPC still addresses only identifier, followed by verified empty residency.

**Residual risk:** another ingress can replace the identifier or start work between these reads and unload. The one-second freshness check does not eliminate that TOCTOU or prove quiescence. Operator agreement to prevent all other LM Studio UI/CLI/HTTP/SDK use is an assumption explicitly accepted for this experiment, never a technical lock. An open socket is not a boot epoch. Loss of continuity invalidates all in-memory evidence even if a subsequent process would present identical IDs. The executor never reconnects.

## Separate approval boundary

A separately reviewed operator consent receipt is mandatory, plus its exact token supplied to execute. Receipt contents are exactly:

```json
{
  "schema": "modelrelay-r02-operator-consent-v1",
  "reviewed_manifest": "REPLACE THIS STRING WITH THE COMPLETE REVIEWED MANIFEST OBJECT",
  "approval_token": "operator-supplied-reviewed-token",
  "operator_cleared_empty": true,
  "operator_exclusive_use_assumption": true,
  "accept_identifier_unload_toctou": true,
  "sdk_source_rechecked": "2.1.0 d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66"
}
```

This example is deliberately not executable. The plan command cannot produce a consent receipt. Prior explicit user review must authorize the exact manifest and risk assumptions before a developer records that authorization. Token/receipt are consent assertions by trusted user-level code, not authenticated user identity, a sandbox or an unforgeable security capability. File presence alone grants nothing. The token is 16-128 ASCII alphanumeric/hyphen/underscore characters and must match the separately recorded approval. Approval binds the complete manifest and is checked before connection; expiry must be 360-3600 seconds ahead. Expiry is rechecked immediately before each mutation. No command may be run using a self-created approval in this implementation task.

Step 4 final approval must identify the actual run/model, complete profile identities/temporary IDs/deadlines, independently rechecked installed SDK hash/version (the receipt string is an operator assertion; the executor does not rehash the SDK), operator-cleared empty backend, exclusive-use assumption and accepted identifier-only unload race. Existing external residency is never adopted or unloaded by this tool. The operator must independently clear it; this code provides no such command. An idle snapshot is not authority to unload an external model.

## Commands

Run from the repository root in PowerShell. The following **live execution command was NOT RUN**. Replace placeholders only after concrete independent review and explicit user approval. Redirect output exclusively under ignored `local/`; the executor creates a new run directory and journal at local/r02-executor/<UUID>/journal.jsonl and refuses an existing run directory. The journal contains raw model/reference/config snapshots and must not be committed. CLI stdout is a safe summary. No credentials, prompts, responses or tool arguments are emitted. On error only a fixed redacted blocked message is printed. A bounded16MiB journal records intent before load, identity immediately on success (still unverified), verified configuration, unload intent and outcomes. Every entry is flushed and synced. Journal write failure blocks subsequent mutation, including cleanup. Earlier entries remain for manual inspection even on transport loss; they can never authorize later unloading.

```powershell
# Offline plan only; supply actual UUID, installed model and reviewed Unix expiry.
cargo run --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r02-executor -- plan <UUID> <MODEL> <EXPIRES_UNIX> > local/r02-manifest.json
# NOT RUN: requires prior explicit approval and separate receipt.
cargo run --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r02-executor -- execute local/r02-manifest.json local/r02-operator-consent.json <REVIEWED_TOKEN> > local/r02-result.json
```

The final safe summary arrives only after both normal cleanup cycles; journal evidence is written during the run. A later official SDK observer must be independently coordinated while each same instance is resident; this executor has no wait/pause, observer subprocess or SDK bridge. The resulting Rust captures alone cannot finish R02. Whether engine threads/settings are effective is also unmeasured. A subsequent qualification design must retain ownership continuity and bounded observation if SDK parity is added.

Any extra/stale resident, identity/config drift, active/unknown processing snapshot, unsupported packet, timeout, transport loss or ambiguous mutation stops the run, drops the sole socket and leaves the backend running. There is no replay, forced cleanup, unload-all, process kill or automatic restore. A successfully loaded model can remain resident after a failure. Manual inspection/recovery then requires separate operator action; do not treat a saved capture as ownership.

## Offline verification

Authenticated ephemeral mock peers test both complete profiles, all40 outbound fields, exact temporary IDs, shared monotonic IDs, post-close config verification before unload, idle+zero plus immediate reinspection, unload acknowledgment and empty verification. Failure cases include active+zero, extra/replacement residents, changed config, success followed by disconnect, absolute timeout after success, preexisting residency, missing/denied/stale approval and manifest tampering. Peers bind ephemeral owned ports only, never the real backend. Source tests read/hash the installed SDK without importing it and match exact native declarations. No dependencies or lockfile changed.


Final verification (offline, locked, unchanged dependency graph): fmt/check/clippy with `-D warnings` passed; **42 Rust tests passed** (21 library,13 lifecycle,8 protocol); both existing JavaScript checks and the new installed-declaration check passed. Initial iterations exposed a private-interface warning, an unneeded unit expression, and then expired synthetic mock timestamps/one unused binding after approval recheck was tightened; these were corrected before the final pass. No real backend connection, lifecycle mutation, inference, service/configuration change, SDK import/execution, dependency download or original-project edit was performed. The plan and execute examples above were not run against a real backend.
