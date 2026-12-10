# Bounded R02 official SDK observer - v2 review

Implemented and tested offline. **Official SDK import, real backend observation and v2 live execution: NOT RUN.** The previous Rust-only v1 load/config evidence remains PARTIAL in [live evidence](r02-live-evidence.md). This change prepares one separately approved repeat of the two fixed profiles; it grants no live authority.

The developer-only Rust executor retains its single authenticated session while each Rust-loaded instance remains resident. After clean load close, sole-resident identity, exact full40 native load map and base prediction capture, it launches the fixed repository `tools/r02-sdk-observer.mjs` directly using an explicit installed Node executable. No shell, arbitrary command string, SDK copying, new dependency, production runtime bridge or host agent runtime is introduced. The default read-only probe does not call this module.

The v2 manifest binds the observer's exact source bytes, explicit absolute installed executable and SDK source paths, externally reviewed SHA-256 claims, SDK version 2.1.0, all existing complete profile identities and operations, fresh UUID and expiry. Prior v1 consent is rejected. Rust rechecks the fixed script bytes and repository containment before starting and before every observer invocation. A fixed `--preflight` child runs before the Rust backend connection and any mutation: it rechecks its Node executable/installed SDK SHA-256, canonical SDK target and package name/version without importing SDK or using the network. The same checks repeat before each `--observe` import. Windows slash/case spellings normalize for canonical target comparison; a different symlink target is rejected. These installed files are explicitly trusted user-level code, not sandboxed; exact source/executable claims must be independently checked before approval. The executable cannot authenticate itself against a malicious replacement; package dependencies/transitive files are not independently hashed by this harness. No unknown plugin is enabled.

Child environment is cleared; on Windows only `SystemRoot` is restored from the validated OS-reported Windows directory (not inherited environment), stdin and stderr are null, and SDK logging is suppressed. The observer uses fresh explicit guest credentials instead of an environment token. It only lists loaded handles, requires exactly one, reads that handle's model info/full native load KV/base prediction KV, lists again and reads the sole remaining handle's info. It never calls getOrLoad, load, unload, predict or other inference/lifecycle APIs. No prompt, response, tool arguments or credentials are recorded.

The child emits one JSON value of at most 1 MiB to a newly created private `local/r02-executor/<UUID>/sdk-1.json` or `sdk-2.json`. Rust checks output-file size while polling and hard-caps the read before strict duplicate-rejecting parsing. This is not a hard filesystem quota: periodic checks can overshoot between polls, and trusted installed code runs with ordinary user permissions. No pipe-reader thread can leak or block on inherited handles. Node has a nine-second absolute deadline; Rust has a ten-second deadline bounded by the 400-second total. On failure/timeout Rust terminates and reaps only its own child handle; it never kills a process tree, external backend or unrelated process. Raw configs stay under ignored local evidence; the durable journal retains the Rust identity before observation.

Rust requires matching schema, SDK/executable claims and exact type/model key/identifier/instance reference/local device in both SDK observations. Full native load and full base prediction KV sets/values must equal Rust captures; duplicate, missing, unknown extra or differing fields block. SDK omission of resident `engine` metadata is disclosed, never treated as permission to omit a config field. Rust then verifies sole residency and exact full load config again, and rereads/compares the full prediction map. Only then does the original strict idle/queued-zero, immediate reference/config reinspection, subsecond freshness and owned identifier unload sequence proceed. All uncertainty stops the session without unload, cleanup, retry, reconnect or adoption. Saved journals cannot authorize later recovery.

A successful result is named `R02 lifecycle/config parity PASS under operator assumptions`. It proves the bounded observed lifecycle/config comparison only. No effective hardware settings, engine behavior, inference, cancellation/quiescence, native lease, server generation or atomic identifier unload is established. Operator exclusive use and the identifier-only unload TOCTOU remain explicit accepted assumptions. The backend stays running.

## Concrete review and commands

Review the exact v2 manifest and source, independently recheck Node/SDK bytes and version, and record separate explicit user authorization for the actual run before making a consent receipt. Never reuse the old manifest, UUID or token. Plan generation is offline and grants no consent. A live repeat was not performed in this task.

```powershell
# Read-only identity checks; no SDK import or backend requests.
(Get-Command node).Source
Get-FileHash -Algorithm SHA256 'C:\Program Files\nodejs\node.exe'
Get-FileHash -Algorithm SHA256 '<prototype-dir>\node_modules\@lmstudio\sdk\dist\index.mjs'
Get-Content '<prototype-dir>\node_modules\@lmstudio\sdk\package.json'
# Offline plan only, using fresh values and exact native absolute SDK path spelling.
cargo run --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r02-executor -- plan <FRESH_UUID> <INSTALLED_MODEL> <EXPIRY_UNIX> 'C:\Program Files\nodejs\node.exe' '<prototype-dir>\node_modules\@lmstudio\sdk\dist\index.mjs' <LOWERCASE_NODE_SHA256> d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66 > local/r02-sdk-manifest.json
# NOT RUN: only after separate review and explicit approval for this exact manifest.
local/protocol-spike/target/debug/r02-executor.exe execute local/r02-sdk-manifest.json local/r02-sdk-consent.json <REVIEWED_TOKEN> > local/r02-sdk-result.json
```

The consent format and no-cleanup recovery policy remain in [executor review](r02-executor.md). Direct offline `--preflight` against the installed SDK and Node passed: SDK 2.1.0 matched the pinned SHA-256; Node SHA-256 was `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5`. No SDK import or backend contact occurred. Actual installed SDK import is deliberately excluded from offline tests. Windows synthetic subprocess tests use the explicit installed `C:/Program Files/nodejs/node.exe` with temporary fixed fixture scripts, clear environment and no sockets. Cross-platform pure/mock tests remain available; that installed-path child fixture is Windows-only. No synthetic execution path is selectable through the shipped plan or execute interface.

## Final offline verification

All commands below exited 0 from the repository root. Rust tests: **45 passed** (24 library, 13 offline lifecycle, eight protocol); binary/doc suites contain zero tests. The three existing JavaScript checks and observer syntax check passed. Parent independent reruns confirmed the same results.

```powershell
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
node --check spikes/lmstudio-readonly/tools/r02-sdk-observer.mjs
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
node spikes/lmstudio-readonly/tools/test-r02-declarations.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
```

During development, an editing helper used a Python `write_text(newline=...)` argument unsupported by the installed interpreter; it failed before writing source and was replaced with compatible writes. Review also identified that strict SDK path string equality could reject Windows slash/case spelling and that installed-code identity checks should occur before loading. Canonical target normalization and a fixed no-import preflight were added before final verification. No failing final tests remain. These corrections do not count as live integration evidence.

**NOT RUN:** actual SDK observer import, real backend observation, v2 lifecycle execution, inference and cancellation qualification. No backend/service/application mutation, dependency installation/download or original-project edit occurred during this implementation and verification.
