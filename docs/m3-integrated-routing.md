# M3 scheduler and native protocol integration

**Offline qualification only.** The [independent Python client](../tests/native_routing.py) drives the real Windows CLI over HTTP. The CLI starts a separately built [qualification executable](../plugins/lmstudio-backend/src/qualification.rs) through the same manifest validation, executable pin, IPC handshake and simulation capability as the earlier mock. The [normal plugin](m3-native-inspection.md) remains read-only.

## Request path

1. The [scheduler](../src/scheduler.rs) resolves the route, acquires its FIFO permit, records intent and selects the instance ID. It has no LM Studio schemas.
2. The [simulation adapter](../plugins/lmstudio-backend/src/native/lifecycle/bridge.rs) accepts only a validated model, context and full settings combination. It maps host operations to the [lifecycle controller](m3-native-lifecycle.md). The controller connects to a WebSocket listener created by its own private peer. No native endpoint can be supplied through configuration or IPC.
3. The controller sends the full load override, verifies the identity and compares all 40 load and nine synthetic prediction fields. Snapshots repeat the identity, processing state and configuration checks. The host receives a simulated resident only after those checks succeed.
4. The proxy sends inference directly to the [HTTP side of the peer](../plugins/lmstudio-backend/src/native/peer/http.rs) on the configured simulation loopback port. Both listeners use the same in-memory resident. The HTTP responder checks the requested identifier and reads context and thread count from the received WebSocket load configuration. It reports a synthetic generation counter, never an engine measurement.
5. Successful downstream completion still requires a fresh verified snapshot. A lost reply, malformed load, unexpected resident, failed idle check or incomplete active exchange blocks the host. No retry is scheduled.

The example uses a fresh temporary directory per scenario. Its journal and method-only trace are created exclusively. It deliberately does not reuse an old directory. Persistent restart behavior remains covered separately by the [process interruption suite](m3-process-recovery.md).

## Acceptance

Run [the offline entry point](../TESTING.md). No SDK, model, saved settings, live services or additional packages are required.

| Test | Evidence |
| --- | --- |
| Warm-up and A → D → D → A | Five completed exchanges in one proxy process. One startup, two switches, two reuses, zero reloads. The peer returned 524288 or 65536 context as selected, eight configured threads and the expected capped output limit. The test compares host counters, peer calls and the controller journal. |
| Overlap | A paused SSE response held the gate. A canceled waiter produced no work. The next two calls reused then switched in FIFO order. The synthetic reasoning, tool ID, usage, finish and DONE bytes matched. |
| Active cancellation | Disconnecting after the first event blocked the queued and subsequent requests. No second inference or unload occurred. |
| Verification after streaming | Configuration drift after a complete SSE response prevented a queued switch and a verified-completion count. |
| Load faults | Lost acknowledgement or close, wrong channel or identity, prediction mismatch and load drift prevented HTTP inference. |
| Switch faults | Lost or malformed unload acknowledgement, retained residency, identity changes, activity, drift and socket reset prevented a replacement load. Removing the fault did not release the block. |

The two profile fixtures share a synthetic physical model key. The peer is exclusive to the test. These results cannot establish native ownership, exclusive access to a live backend, effective hardware utilization or cancellation of a real prediction. The normal executable has no mutation interface. Live routing and P07 remain **NOT RUN**.
