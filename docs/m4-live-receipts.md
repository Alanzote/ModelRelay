# M4 live T3 receipts · 2026-12-13

**Live routing and asynchronous completion passed for two read-only tasks. The Developer batch was rejected.** The Architect independently identified both missing fields and correctly refused a retry. Neither task changed repository files.

## Window and boundaries

The operator confirmed resolution of the prior M3 interruption and authorized targeted cleanup. An earlier M4 window was interrupted and excluded from these results. On resumption, the operator authorized stopping the old Node proxy and clearing residency. The process listening on 1236 was verified as Node running proxy.mjs. The sole Architect instance matched the expected identity and both configuration maps. Two idle checks preceded targeted unload, followed by two empty lists. The interrupted plan was never reused.

The fresh [operator window](../tools/m4_window.py) at revision `110ecad` used the reviewed M3 release binaries, the restored 8192 budget and the two public routes capped at 2048 output tokens. The launcher bound 127.0.0.1 port 1236 for at most 12 admissions and 20 minutes. T3 advertised both routes on its OpenCode provider. The global configuration hash stayed unchanged. No skill was installed globally.

## Direct evidence

| Stage | Completed requests so far | Profile | Transitions | Reuses |
| --- | ---: | --- | ---: | ---: |
| Direct arithmetic warm-up | 1 | Architect | 0 | 0 |
| T3 Developer read and answer | 3 | Developer | 1 | 1 |
| T3 Architect read and review | 5 | Architect | 2 | 2 |

The two native runs took 46.804 and 52.645 seconds. Both exceeded 45 seconds and woke the parent through native completion without polling. Each activity record showed one completed tool invocation and contained the complete rendered role body in the task input. The requested route and observed profile agreed. T3 did not populate a separate executed-model field. There was one startup, zero same-profile reloads and zero failed exchanges. Both lifecycle histories matched all three metric snapshots. The final snapshot showed zero active and queued requests, with Architect resident. The operator stop marker closed the launcher with exit code 0 and released port 1236. LM Studio and the resident were left running.

### Receipt decision

The frozen Developer task allowed one attempt. Its answer matched the independently generated challenge and correctly counted four occurrences. Its terminal receipt contained the version, role, route, batch ID and attempt ID. The required contract hash and task ID were absent. Parent verification of the protected file and role hashes cannot substitute for those declarations. The result is **BATCH_REJECTED**, with no retry.

The separate Architect task received a redacted comparison fixture containing the required and returned field names. It supplied all seven of its own receipt fields, identified exactly `contractSha256` and `taskId` as missing from the Developer receipt, and declined redispatch. The Architect was given an explicit response format. This one observation does not prove that a template alone ensures compliance. Neither terminal response establishes a separate acknowledgement before work.

The parent dispatched the tasks sequentially. This was not nested delegation. Coordinator handoff, actual child skill discovery, pre-work acknowledgement, duplicate and ambiguous dispatch recovery, and the disposable coding pilot remain open. Future batches should use an explicit receipt format and validate the fields before allowing writes. Keep the rejected attempt closed.

## Private evidence

The subsequent [strict checker](../tools/verify_receipt.py) rejects either original omission and rejects the pair together. [Independent tests](../tests/receipts.py) also cover role mismatch, stale or conflicting events, duplicate keys, file aliases, artifact drift and invalid input. The failed attempt remains closed. For new work require a separate declaration before task activity, preserve the expected record outside worker write scope and check the native event order.

Run `32de2b56-a873-4b6f-8a70-2b8354da9f4a` is under ignored local storage. SHA-256 digests follow.

| Artifact | Digest |
| --- | --- |
| Consumed plan | `baa75d8df1b0b0ed553e871f5bd381e592fb549753056945d716e6060714868b` |
| Warm-up metrics | `8dedf73e9aa1d4ace035bd9f7a8a2038c7c6dbcc3c7a1ebbdea67ff775fe5b0a` |
| Developer metrics | `9641845c9072eb29ac53db662865d4e61eb8908cc2f9b8b2cfe4bd1196914208` |
| Architect metrics | `02fb9eba069eaeaa371a8881cfef026944b013d4e5c9d0af72a1f75f7a123f71` |
