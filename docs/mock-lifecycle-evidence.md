# Mock lifecycle transport evidence - 2026-12-10

**PASS for authenticated loopback mocks only; lifecycle feasibility remains PARTIAL.** No installed backend request, model mutation, inference, process/service operation, application configuration change, dependency acquisition or original-project edit occurred. Live lifecycle, R02/R03, integration and production acceptance remain **NOT RUN**.

`spikes/lmstudio-readonly/src/mock_lifecycle.rs` is compiled only by `#[cfg(test)]` inside the existing transport module. Its only connection address is obtained from a listener it owns on `127.0.0.1:0`; callers cannot supply an endpoint. It reuses the private authenticated `Client` and its existing absolute deadline stream rather than exposing lifecycle transport. The argument-free production binary and fixed read-only probe remain structurally read-only. No production mutation endpoint, CLI or runtime was added.

The small common change is an endpoint-agnostic single-threaded `Sequence` shared by the pure read and lifecycle reducers. Clones share one checked monotonic counter; there is no reset method. Only the test-only experiment constructor can share the authenticated client's sequence. The observed test sequence is list RPC 0, load channel 1, list/config RPCs 2-5, unload RPC 6, empty-list RPC 7. The harness owns one synchronous action for the entire cycle, denies observation during Loading/Unloading/Blocked, and never schedules a second operation or reconnects/replays. This establishes one outstanding operation for this harness; a production FIFO queue is not implemented or claimed.

## Directly measured mock evidence

Five new tests plus the existing 27 tests pass: **32 Rust tests, zero failures** (12 library, 12 offline lifecycle, eight protocol; binary/doc suites contain zero tests).

- Complete authenticated load resolved/progress/success/clean-close, fresh sole-resident/full native-config verification, second fresh list/config observation, supplied mock idle assertion, identifier-only void unload acknowledgment, and fresh empty verification. Synthetic model identity uses the existing complete 39-field profile converter output; exact equality and the additional-field blocker are unchanged. Success alone remains unowned.
- Actual WebSocket faults cover malformed JSON, wrong channel ID, duplicate resolved/success, ambiguous resolution, premature close, channel errors before/after success, disconnect before/after success, oversized frame and fragmented oversized message. Failures leave the experiment blocked without retry.
- Extra resident and an additional unclassified native config field block receipt creation; the peer observes connection termination without unload.
- Cancel without acknowledgment produces the exact native cancel packet, blocks further load, and denies read traffic while the channel holds the gate. Cancellation never supplies idle proof.
- Progress arriving every 20 ms cannot extend the 120 ms whole-session I/O deadline. Existing shared-transport tests separately cover denied auth, oversized/slow-drip handshake, handshake/auth/read total expiry, redirect refusal, binary input, bounded frames/messages and expired writes/flush. Those tests exercise the same private Client/DeadlineStream used by this harness. The inherited 16 KiB handshake and 1 MiB frame/message bounds remain unchanged.

Existing pure reducer tests separately cover stale/mismatched generation, residency/config/reference drift, unknown/active/unbound idle and exclusivity, malformed/duplicate JSON members, bad RPC IDs, ambiguous unload completion, and second action refusal. These are supplied-state tests, not claims that a native generation or quiescence provider exists.

## Source boundary and limits

Read-only installed SDK 2.1.0 inspection confirmed load/cancel/unload declarations at lines 14146-14184, load callback/abort/unload behavior at 8373-8470 and shared channel allocation at 13935-13972. The existing provenance script confirmed the previously recorded SDK hash and golden/profile inputs. No SDK module was executed or implementation copied. The conservative resolved/success/clean-close requirement and omitted-result void acknowledgment remain source-inferred subset policy, not live protocol qualification.

Generation, exclusive use and idle remain explicit synthetic test authority. The harness obtains resident/config observations over the mock socket, but **does not discover real idle, exclusivity or backend generation**. Identifier-only unload still has a TOCTOU limitation. Prior R01's 40th native field remains unqualified and blocks ownership; the mock deliberately supplies exactly the expected 39 fields. No claim of full SDK model-metadata validation, cancellation completion, hardware-effective settings or safe live unload is made.

## Exact verification

From repository root, each command exited 0:

```powershell
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
```

Cargo.toml/Cargo.lock are unchanged. No failed build/test command occurred in this slice. No raw backend snapshot, credential, prompt or response was persisted.

The smallest next slice is independent review of this mock-only boundary and the unresolved real assertion authorities/additional native field. Establish a supported idle/generation/exclusivity authority and classify complete native config before any live mutation harness. A separately authorized concrete R02/R03 manifest remains required; this report requests no live approval.
