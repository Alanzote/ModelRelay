# LM Studio backend and Rust feasibility

## Tested scope

The [M3 read-only plugin](m3-native-inspection.md) passed [live empty discovery](m3-observation-plan.md#live-result) and [Architect parity](m3-resident-review.md#live-result) on 2026-12-13. Its [lifecycle controller](m3-native-lifecycle.md) runs only in tests and the [integrated qualification fixture](m3-integrated-routing.md). The live lifecycle results below apply to earlier experiments.

Use the Rust native control plane for the first backend plugin. The [discovery baseline](phase0-discovery.md) identified LM Studio 0.4.29.0 and SDK 2.1.0. The [M1 live run](m1-live-evidence.md) confirmed both profiles and HTTP exchanges with the 0.4.31+1 desktop executable on disk. Engine version and cancellation correlation remain unverified. [Current status](../STATUS.md) tracks which operations have evidence. Recheck the installed version, protocol and profile compatibility before expanding support.

## Reference hardware and prototype

Windows, i9-13900K, RTX 4090 24 GB, 64 GB DDR5-5600. Physical model `qwen4-35b-a3b@q6_k_xl` (Unsloth Qwen4-35B-A3B UD-Q6_K_XL, 53,997,791,776 bytes). Classic LM Studio HTTP `http://127.0.0.1:1234`, SDK WS `ws://127.0.0.1:1234`; prototype proxy `127.0.0.1:1236`. prior host standalone 1235 was not SDK compatible; not target. Historical Node 26.13.0, npm 11.11.0, lms 1.3.3.0, CUDA runtime 2.86.1, prior host 1.2.5 build 3. Verify actual installed versions. Prototype `<prototype-dir>`, `proxy.mjs`, `@lmstudio/sdk`, profile JSONs. Do not modify prototype; inspect its source and exact SDK version locally.

## Validated profile snapshots

Use byte-exact `reference/lmstudio/qwen4-q6-512k.load.json` and `qwen4-q6-64k.load.json` as reference, not reconstructed summary. Only `contextLength` and `gpu.numCpuExpertLayersRatio` differ. Full prompt template and native runtime fields retained.

| Parameter | Architect | Developer / Coordinator |
|---|---:|---:|
| Context allocation | 524288 | 65536 |
| CPU MoE layers | 31/41 | 17/41 |
| CPU MoE ratio | 0.7560975609756098 | 0.4146341463414634 |
| GPU ratio | 1 | 1 |
| Eval / physical batch | 2560 / 2560 | same |
| K/V types | q8_0/q8_0 | same |
| GPU / unified KV | true / true | same |
| Flash attention / mmap | true / true | same |
| Parallel predictions | 1 | 1 |
| MTP / simple speculation | false / false | same |
| Active experts / checkpoints | 8 / 32 | same |
| Engram | `-ot per_layer_token_embd=CPU` | same |

SDK load snapshots have empty reasoningBudgetMessage and no CPU thread pool field. Saved per-model defaults contain 8 threads and Architect load settings; explicit load profiles must override context/MoE correctly. Prediction defaults: temperature 1, top K 20, top P .95, min P 0, reasoning budget 8192; desired repetition penalty 1, presence/frequency 0, max output 32768, exhaustion message `I have to answer now.` (not all present/effective in saved file). Inspect supplied `qwen4-q6.saved-defaults.json`, do not silently overwrite live defaults. LM Studio stores them under `%USERPROFILE%\.lmstudio\.internal\user-concrete-model-default-config\...`; path/version-specific. `llm.prediction.reasoning.budgetTokens` value `{ "checked": true, "value": 8192 }`. REST numeric budget and attempted llama.cpp `--reasoning-budget` override failed; direct SDK budget worked, saved 128 budget reported respected by REST. Restore 8192 after temporary tests; independent per-route effective validation outstanding. Qwen template reasoning high rendered correctly; OpenCode provider requests high; do not map to other models blindly.

## From reference profiles to native loads

The [configuration investigation](native-config-qualification.md) accounts for the difference between the reference inputs and the inspected native fields. The 31 public fields translate to 39 native fields. The experimental Rust adapter explicitly requests `llm.load.llama.cpuThreadPoolSize=8` as the 40th. Preserve the original snapshots. Reject missing, extra, duplicate or mismatched native fields until a change has been reviewed.

[R01](r01-readonly-evidence.md) compared Rust and SDK reads. [R02](r02-sdk-live-evidence.md) then verified both profiles on the same instances observed by the SDK, with all 40 load and nine base prediction fields matching. These comparisons establish the reported configuration. They leave hardware effects and request-specific sampling behavior open.

## Qualification boundaries

- Keep native WebSocket details in the backend adapter. Use direct loopback HTTP for inference. The [v3 run](r03-v3-live-evidence.md) and [focused follow-up](r03-followup-live-evidence.md) cover a subset of R03. Still verify catalog behavior, multiple tool calls, error paths, streaming under load and disconnection on the new proxy.
- Check full identity, profile and actual activity on the current backend session. An identifier-only unload can race with replacement. Exclusive operator use was a controlled assumption. The [idle investigation](idle-identity-evidence.md) could not establish a backend lease, restart generation or correlated HTTP cancellation. Block on uncertainty.
- Keep SDK comparisons developer-only. REST-only loading would need complete parity evidence. A production SDK bridge requires a separate decision and approval. Recheck the [protocol and license findings](protocol-notes.md) before distribution.
- Follow the [roadmap](roadmap.md) for R04 measurements, request-driven P01 and separate P07 prediction qualification. The [batch runbook](consolidated-qualification-batch.md) never authorizes a settings change or automatic cleanup after cancellation.
