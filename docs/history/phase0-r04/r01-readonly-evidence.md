# R01 native Rust read-only evidence - 2026-12-10

**PASS for this bounded R01 observation.** Native Rust and installed official SDK 2.1.0 returned matching resident identity and every native load/base prediction KV field. This does not establish lifecycle feasibility or production readiness. R02/R03, inference, cancellation/quiescence, service lifecycle, effective hardware behavior, size/memory/performance and integration pilot: **NOT RUN**.

## Directly measured

The SDK-before -> Rust -> SDK-after sequence observed one resident, with the same exact instance reference, model key and identifier at all six before/after list observations. All **40 load fields** and **9 base prediction fields** matched field-by-field as JSON values, including checked/value structures and unknown hardware keys. No defaults or equivalences were applied; key order is immaterial. Eighteen SDK resident fields matched, excluding time-varying `ttlMs` and `lastUsedTime`. Native resident JSON additionally returned `engine`, which the SDK schema strips; Rust retains it. This is a disclosed schema difference, not a missing configuration key.

Resident/config reads are sequential and **non-atomic**. Stable references before/after cannot prove no intervening changes, idle state, ownership or effective future prediction options. This preexisting resident was neither loaded nor adopted by the probe. Raw snapshots remain only in ignored `local/protocol-spike/`; committed evidence contains safe counts and hashes. No credentials, prompt/response/tool payloads or raw backend errors were logged.

| Canonical map | SHA-256 |
|---|---|
| Full native load KV | `553194433e0efbf661e465a27d89934d2bf08f37a91f1b68b3dd9874cddb9245` |
| Full base prediction KV | `507633fd63ca91244f220190d04433706ebe06ca610ece995bc647754c3c00e8` |

Comparator requires unique KV keys and exact field shape in **all three** snapshots. Missing/additional/different configuration fields fail parity. Missing/duplicate identities and identity instability fail closed. Synthetic comparator self-tests exercise those cases independently of live evidence. No serialization fixture was used as live evidence.

## Transport boundary

`src/transport.rs` exposes only argument-free `probe()` with `ws://127.0.0.1:1234/llm`; private test helpers accept mock ports. Direct numeric IPv4 loopback TCP connection avoids DNS/proxy/environment lookup; the low-level single WebSocket handshake never follows redirects. Guest identity/passkey come from fresh randomness, are never persisted or printed, and do not consume LM credential environment variables. Read-only reducer methods alone construct RPCs. No lifecycle/inference requests, reconnect or replay exist.

One absolute ten-second deadline starts before TCP connect and covers handshake, every read/write/flush, auth and all RPCs. A stream wrapper recomputes remaining time before each underlying I/O, preventing slow-drip traffic from resetting the deadline. Session also checks its absolute deadline before accepting responses. Tests may shorten the private transport timeout; the reducer retains its fixed ten-second deadline, so the earlier transport deadline wins. Errors drop/shutdown the socket and cannot resume a client. The probe is synchronous developer tooling, not a tray event-loop implementation.

HTTP handshake input is cumulatively capped at 16 KiB. Tungstenite caps individual frames and complete reassembled messages at 1 MiB; source review confirms frame length check precedes payload reservation and continuation appends check the complete message limit. Input read buffer is 8 KiB and output buffer is bounded at 1 MiB + 1024 bytes. Unsupported binary/control/application messages fail closed. No custom RFC6455 implementation or Node runtime bridge was introduced. SDK JavaScript remains an optional developer oracle only.

## Dependency and provenance review

Pinned `tungstenite = 0.30.0`, defaults disabled, **handshake only**; no TLS, URL-parser, compression or connection-helper feature. Primary [release/package metadata](https://docs.rs/crate/tungstenite/0.30.0) identifies 0.30.0 as current stable, released 2026-07-11. [Published source](https://docs.rs/crate/tungstenite/0.30.0/source/Cargo.toml) declares Rust 1.85 and MIT OR Apache-2.0; installed Rust 1.95.0 builds it. Reviewed [WebSocketConfig](https://docs.rs/tungstenite/0.30.0/tungstenite/protocol/struct.WebSocketConfig.html), client handshake, frame allocation and message accumulation source. This is an active release-history observation, not a security audit or future support guarantee. Wire compatibility remains tied to installed SDK/server observations; no public wire protocol stability guarantee was found.

Pinned `rand 0.10.2` supplies guest randomness and matches tungstenite's compatible dependency baseline (MIT OR Apache-2.0). Replaced inherited yanked serde 1.0.229 with pinned **1.0.228** (MIT OR Apache-2.0); retained pinned serde_json 1.0.154. Fresh registry resolution and identical offline lock regeneration succeeded. Cargo.lock SHA-256: `c353605b8343338fd0eb0876525a6d6b5c4fb606eaaddd8bd887eb212980cd1d`. Complete locked dependency metadata was inspected: MIT/Apache choices, memchr Unlicense OR MIT, and unicode-ident additionally Unicode-3.0; target-specific r-efi offers MIT/Apache/LGPL alternatives. A distribution notice bundle and security audit are **NOT RUN**; this unpublished spike makes no redistribution-readiness claim.

Installed official SDK source SHA-256 rechecked: `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66`. SDK package.json MIT versus LICENSE Apache-2.0 discrepancy remains unresolved. Its implementation is not copied or shipped. Original proxy/lockfile and historical Rust project remain read-only and unchanged. Approved network access was restricted to dependency acquisition and primary dependency documentation; live probes used loopback only.

## Reproduction and exact results

Run from repository root. Every final command below exited **0**:

```powershell
cargo update --manifest-path spikes/lmstudio-readonly/Cargo.toml
cargo fetch --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo generate-lockfile --offline --manifest-path spikes/lmstudio-readonly/Cargo.toml
cargo metadata --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --format-version 1
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
node spikes/lmstudio-readonly/tools/official-readonly-probe.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
Copy-Item local/protocol-spike/official-readonly.json local/protocol-spike/official-before.json
cargo run --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
node spikes/lmstudio-readonly/tools/official-readonly-probe.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
node spikes/lmstudio-readonly/tools/compare-r01.mjs
```

The metadata command's raw path-bearing output was redirected locally when executed. Lock regeneration preserved the identical hash. **15 Rust tests passed** (7 local mock/stream tests + 8 reducer integration tests); zero failures, binary/doc suites zero tests. Socket tests cover successful raw retention, malformed JSON, oversized frame/fragmented message, remote errors, correlation, disconnect, binary, auth rejection, oversized handshake, slow drip, absolute handshake/auth/RPC deadlines, expired write/read/flush, redirects and non-loopback refusal. No actual service lifecycle fault was injected. Comparator synthetic self-test passes.

Development failures were corrected before final verification: initial Rust check exit 1 (accidental literal newline token), initial test compile exit 1 (ambiguous `.into()`), clippy exit 1 (unused read byte count). Initial comparator exit 1 exposed SDK-stripped `engine`; comparison now explicitly reports native-only resident fields and compares every SDK resident field except the two time-varying members. Initial offline metadata could not download target-specific r-efi; explicit approved `cargo fetch --locked` supplied it, final offline metadata succeeds. An ad hoc key-inspection `node -e` exited 1 from shell quoting; replaced with ignored local script, exit 0. These failures are not reported as successful acceptance runs.

No models were loaded/unloaded, inference sent, backend service altered, application integration changed, unrelated process stopped or original project edited. R01 closes the read-only transport/config boundary only; disruptive feasibility tests still require a separate concrete plan and authorization.
