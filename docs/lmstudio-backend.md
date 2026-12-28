# LM Studio Backend Plugin

[`plugins/lmstudio-backend`](../plugins/lmstudio-backend/) implements the ModelRelay inference backend contract over LM Studio's native loopback WebSocket protocol while leaving chat inference on direct loopback HTTP (`127.0.0.1:1234`).

## Executables, manifests & authority separation

- **Primary lifecycle binary (`lmstudio-backend.exe`, manifest [`plugin.json`](../plugins/lmstudio-backend/plugin.json)):** `id: "lmstudio"`, capabilities `["validate", "inspect", "lifecycle", "settings_schema", "discover_models", "starter_presets", "http_cancel"]`. Performs verified `inspect`, `load` (streaming `0–100%` IPC progress), `unload`, and bounded post-abort `wait_idle` against LM Studio under explicit operator/qualification rules. Staged by the host under `plugins/<plugin-id>/` (e.g., `plugins/lmstudio/`).
- **Read-only observer (`lmstudio-observer.exe`, manifest [`observer.json`](../plugins/lmstudio-backend/observer.json)):** `id: "lmstudio-observer"`, capabilities `["validate", "inspect", "observation"]` (explicitly excludes `http_cancel`). Lifecycle mutation code is compiled out; rejects all load/unload/mutation calls.
- **Offline test stub (`--example lmstudio-fixture`, manifest [`fixture.json`](../plugins/lmstudio-backend/fixture.json)):** `id: "lmstudio-fixture"`, capabilities `["validate", "inspect", "simulation", "http_cancel"]`. Embedded synthetic WebSocket + HTTP peer for offline routing tests.

## Reviewed hardware profiles

Reference snapshots live in [`reference/lmstudio/`](../reference/lmstudio/) and pinned native SDK load maps in [`plugins/lmstudio-backend/fixtures/`](../plugins/lmstudio-backend/fixtures/):

| Parameter | Architect (`modelrelay/architect`) | Developer / Coordinator (`modelrelay/developer`) |
| --- | --- | --- |
| Reference snapshot | `qwen4-q6-512k.load.json` | `qwen4-q6-128k-p2-cpu19.load.json` (historical 64K: `qwen4-q6-64k.load.json`) |
| Context length | `524,288` | `131,072` (unified KV) |
| Parallel predictions | `1` (`max_parallel = 1`) | `2` (`max_parallel = 2`, `unified_kv_cache = true`) |
| CPU MoE expert layers | `31/41` | `19/41` (17/41 also accepted on 128K/2) |
| K/V cache & flash attn | `q8_0 / q8_0`, GPU unified KV, Flash Attention on | same |
| Eval / physical batch | `2560 / 2560`, 8 CPU threads | same |
| Engram override | `-ot per_layer_token_embd=CPU` | same |

The adapter validates all 40 native load fields (39 SDK-derived fields + `llm.load.llama.cpuThreadPoolSize = 8`) and 9 base prediction fields before connecting, normalizing `llm.load.maxParallelPredictions` / `llm.load.numParallelSessions` and rejecting unknown, missing, or conflicting fields.

## Cold startup & safety limits

- **Cold catalog readiness:** Before opening a lifecycle session, `lmstudio-backend` polls the read-only local model catalog every 250 ms (up to 12 s) until a unique exact local LLM match appears, preventing cold-start missing-model failures immediately after launching LM Studio.
- **Exclusive use & fail-closed ownership:** LM Studio's native API does not provide a server-wide exclusive lease, an atomic unload-by-instance-reference, or HTTP-request-to-native-cancel correlation. ModelRelay therefore requires exclusive local access, verifies identity and idle state (`status == "idle"`, `queued == 0`) on `0 ↔ 1` active transitions, defaults to draining disconnected HTTP streams (`cancel_mode: "drain"`), gates upstream HTTP abort behind opt-in `cancel_mode: "abort"` + bounded `wait_idle` verification (Phase 2 live qualification pending), and permanently blocks on any ambiguity.
- **Desktop/service lifecycle:** Owned startup and graceful shutdown (GUI `WM_CLOSE` or `--run-as-service` + `lms server stop`) only apply to processes/listeners launched by the current operator run; pre-existing external LM Studio instances are never stopped.

For original R01–R04 feasibility findings and M1/M3/v3.1 live evidence, see [`docs/history/phase0-r04/`](history/phase0-r04/) and [`docs/history/v2-v3-alpha/v31-live.md`](history/v2-v3-alpha/v31-live.md).
