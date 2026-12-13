# M3 lifecycle qualification against an isolated WebSocket peer

**PASS for the tested offline cases.** The [controller](../plugins/lmstudio-backend/src/native/lifecycle.rs) and [stateful peer](../plugins/lmstudio-backend/src/native/peer.rs) run in Rust tests and the [separate routing fixture](m3-integrated-routing.md). The normal plugin remains [read-only](m3-native-inspection.md). The [acceptance tests](../plugins/lmstudio-backend/src/native/lifecycle/acceptance.rs) start a peer on a private OS-assigned 127.0.0.1 port. The controller takes a peer reference and has no operator-supplied endpoint. The tests make no call to LM Studio.

## Protocol and ownership

The controller shares the plugin's bounded guest handshake, JSON checks, request sequence and native configuration reads. The controller tests use a five-second connection deadline. The integrated fixture renews it per host operation so idle time between requests does not consume the next verification window. The peer preserves its own residency across reconnects and records only endpoint names. Its exclusive control of the simulated resident is an assumption that cannot be transferred to a live service.

1. Acquire an exclusive lock on the test journal. Read the list twice, inspecting load and base prediction fields by instance reference if occupied. Only a clean journal and verified empty state allow a new session to proceed.
2. Before loading, check empty again. Append and sync the load intent. Send one `loadModel` channel with a fresh identifier and the complete native override. Require correlated resolution, valid progress if present, matching success and clean close.
3. Verify exactly one resident, matching model key, identifier, null device and instance reference. Require idle with zero queued and exact full load and prediction maps, followed by another matching identity check. Sync the verification record. Keep the receipt in memory only.
4. Repeat verification before reuse or switching. Sync the unload intent and require the verification window to remain within one second. Send only the owned identifier. Require a correlated void acknowledgement with the result field omitted and a fresh empty list before recording completion.
5. Any ambiguous return consumes the receipt and blocks further work. Reconnecting can collect diagnostic evidence but cannot restore ownership. A later empty list cannot settle a lost unload acknowledgement.

The journal under ignored `local/` records only stage names and is removed after each test. An initial marker followed by zero or more complete load, verified, unload, empty cycles permits a clean start after fresh inspection. Missing, partially written, oversized or invalid history cannot authorize work. This tests controller reconstruction and simulated socket loss, not OS crash durability, tamper resistance, rollback detection or a permanent operator recovery procedure.

## Directly measured offline

- The two 39-field SDK-derived fixtures each receive the explicit eight-thread supplement. Nine prediction fields are synthetic. The sequence loads Architect, reuses it, switches to Developer, reuses it, returns to Architect with a fresh reference and unloads for cleanup. Three targeted loads and three targeted unloads are observed. No inference is involved.
- Foreign identifiers, replaced references, device changes, multiple residents, active or queued work and load or prediction drift prevent both reuse and eviction.
- Wrong correlation, wrong model, wrong success identity, premature or lost close, duplicate success, invalid progress and lost load reply yield no receipt. The peer can still be occupied.
- Lost or malformed unload acknowledgements and acknowledged but retained residency block the next load. Reopening against the same peer issues only reads. A simulated reset drops the socket and resident, with no automatic reload.
- Concurrent journal access, invalid history and failed intent writes are checked. A failed intent write produces no corresponding wire mutation.
- The [normal executable test](../tests/native_inspection.py) verifies negotiated capabilities and rejects direct native and synthetic mutation requests after validation.

Run [offline regression](../TESTING.md) to reproduce these results. Live lifecycle, real process recovery, ownership across an external restart, inference cancellation and P07 are **NOT RUN** for this implementation. The [identifier-only race](idle-identity-evidence.md) remains. Separate [simulation tests](m3-process-recovery.md) exercise actual host and mock plugin termination.
