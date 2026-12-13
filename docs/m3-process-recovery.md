# M3 process interruption and restart

**PASS for isolated Windows simulation.** The [black-box tests](../tests/simulation.py) run separately built CLI and mock executables with fresh temporary directories and loopback ports. They kill only the CLI they started. The plugin's test faults exit its own process without acknowledging a mutation or completing a response. The normal LM Studio plugin, real services and application configuration are outside this test.

## What survives termination

The [host journal](../src/recovery.rs) is exclusive to one simulation root. The host checks the header against the backend ID, plugin ID, endpoint and executable pin. It holds the file without sharing while the simulation is running. Only stage names follow the header. The journal contains no request, response, tool or credential data. A malformed, torn, oversized or mismatched history prevents startup. A missing history inside an existing state directory also prevents startup. There is a 1 MiB limit and no automatic rotation.

The [scheduler](../src/scheduler.rs) syncs the intent before dispatch. It syncs completion only after the required observations. Disk I/O runs on blocking workers.

| Durable stage | What has been established | Next permitted transition within the same session |
| --- | --- | --- |
| empty | Initial stage or acknowledged unload followed by verified empty | loading after fresh inspection |
| loading | Load intent, outcome uncertain | resident after acknowledgement and full verification |
| resident | Last verified profile, no transferable authority | serving or unloading after reinspection |
| serving | Inference may have started | resident after downstream completion and successful same-instance idle inspection |
| unloading | Targeted unload intent, outcome uncertain | empty after acknowledgement and verified empty |

The [fixture](../fixtures/mock-backend/src/storage.rs) separately locks and syncs its synthetic resident before replying. Its file contains the synthetic identity and profile or JSON null. Invalid state prevents startup. A crash during an in-place write can leave invalid state. Only use the fixture with synthetic data in a disposable, trusted directory.

Restart performs a fresh handshake, validation, listener setup and snapshot. Only a clean empty journal and a fresh idle, empty snapshot allow new requests. Other valid histories expose diagnostics with `blocked: true` and return HTTP 503 for new work. The status fields `startup_stage` and `startup_resident` describe restart evidence. Counters are process-local. No ownership is reconstructed. A resident left by a previously successful response also blocks reuse. There is no force reset or automatic cleanup.

## Direct observations

- With the child paused after persisting a load or unload and before replying, stopping the host left the corresponding intent pending. Restart observed the saved resident or empty state respectively. Neither permitted replay.
- If the plugin itself exited at either point, the running host blocked and a replacement host stayed blocked. The unload case remained blocked even with an empty snapshot.
- After the first SSE event, host termination discarded a queued request. A separate plugin exit truncated a declared-length response. Both left serving history and blocked subsequent work.
- After a successful response, restarting found the resident but acquired no authority. A never-used empty simulation restarted normally. A concurrent host could not launch a second plugin for the same root.
- Invalid histories and malformed resident data were rejected. For each interrupted case the client compared pre- and post-restart file bytes and verified that the new child performed setup and inspection only, even after two new chat requests.

Run `./tools/test-offline.ps1` on Windows. See [testing](../TESTING.md) and the separate [native controller evidence](m3-native-lifecycle.md).

## Limits

This verifies process loss with intact local storage. It does not establish power-loss durability, rollback or tamper resistance, cross-directory exclusion, orphan service cleanup, or an operator recovery procedure. A fresh directory is a separate simulation. Deleting its state is outside the contract. The [integrated routing fixture](m3-integrated-routing.md) shares the native controller with the scheduler but uses fresh directories. Its process restart behavior remains unqualified. No production recovery, native cancellation correlation, server generation or exclusive ownership is inferred.
