# M3 read-only LM Studio plugin

**Live empty discovery and Architect parity passed on 2026-12-13.** The [first observation](m3-observation-plan.md#live-result) found no resident on LM Studio 0.4.31+1. The [second observation](m3-resident-review.md#live-result) uniquely matched Architect. Developer remains offline-only for this plugin. The [R01 comparison](r01-readonly-evidence.md) and [M1 qualification](m1-live-evidence.md) used different binaries.

## Operator boundary

The explicit command `modelrelay observe DIRECTORY` contacts the endpoint specified by the operator's configuration. Use the [offline regression](../TESTING.md) for development. Do not point it at a live service on the strength of an earlier approval. Discovery never launches the plugin. The native plugin does not support the synthetic `check`, `probe` or `simulate` flows.

The host uses normal [version 1 discovery and pinning](m2-contract.md) with the [plugin manifest](../plugins/lmstudio-backend/plugin.json). The backend selects plugin ID `lmstudio`, a reviewed executable digest and a numeric 127.0.0.1 socket with a nonzero port. Each profile's opaque settings contain `load` and `prediction`. Each is a native object with one `fields` array of unique, nonempty key/value pairs. For example, the shape of a synthetic expectation is

```json
{
  "load": {"fields": [{"key": "llm.load.contextLength", "value": 65536}]},
  "prediction": {"fields": [{"key": "prediction.0", "value": 0}]}
}
```

A comparison expects **all** keys, including hardware settings, checked flags, templates and opaque nested values. No omitted keys are filled in. Array order within a value matters. Top-level field order does not. Context must match the generic profile. The [test harness](../tests/native_inspection.py) constructs a temporary complete configuration, pins the actual built binary and chooses its own listening port.

## Contract and safety

The adapter negotiates `observation` in addition to `inspect` and `validate`. Validation is local. After all profiles validate, the host sends one `inspect` request with the configured `endpoint`. The plugin replies with that endpoint, `state` (empty or resident), `load_fields`, `prediction_fields` and `matches` (ascending zero-based validation indices). The host rejects unexpected endpoints, invalid counts or invalid indices. It prints only state, counts and the corresponding logical profile IDs. A successful observation can have no matching profile. That is a diagnostic result, never permission to route, adopt or evict.

The [native transport](../plugins/lmstudio-backend/src/native/wire.rs) performs a single handshake on `/llm` with fresh guest material. It accepts no redirect, uses a 16 KiB handshake budget, limits frames and messages to 1 MiB and applies a five-second deadline. The CLI allows seven seconds per IPC call. No guest material or raw upstream error is reported.

1. Read `listLoaded`. Reject multiple residents and invalid identities.
2. For one resident, use its exact instance reference for `getLoadConfig` and `getBasePredictionConfig`. Validate envelope shape, request correlation, unique JSON members and KV keys.
3. Read `listLoaded` again. Require the same identifier, model key and instance reference, or two empty lists. Compare all fields for the same physical key. Discard the session.

These sequential reads cannot prove atomicity, ownership, engine generation, effective sampler behavior, idleness or cancellation. The plugin has no lifecycle or inference methods. The scheduler cannot consume this observation as a verified lease.

## Acceptance evidence

The independent Python peer checks the actual guest handshake, allowed RPC names, exact parameters, ordering and absence of retries. It never imports an SDK. It uses the committed R01 identity and nested-value fixtures plus each 39-field SDK-derived profile with the documented eight-thread supplement. The nine prediction entries are synthetic, following the M1 mock convention. The committed data does not reproduce a full live exchange.

- Both 40-field profiles matched independently. Reordered fields matched. Two empty lists produced an empty report.
- Missing, additional, changed CPU, nested flag, precision-sensitive decimal and prediction fields prevented a match.
- Multiple residents, identity changes, an appearing resident, authentication failure, upstream errors, redirects, wrong IDs, duplicates, oversize and timeout blocked observation.
- Discovery, simulation, ordinary checks and mismatched profile context opened no socket to the peer.

The [integrated routing tests](m3-integrated-routing.md) exercise lifecycle control in a separate qualification executable. Keep live switching blocked until the evidence required by the [decision record](../DECISIONS.md) exists.
