# LM Studio backend and Rust feasibility

## Local baseline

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

## Why pure Rust requires a spike

Earlier research identified unofficial `hypernetix/lmstudio-rust` (https://github.com/hypernetix/lmstudio-rust), promising WebSocket lifecycle but full config/inspection and maintenance not confirmed. Official TypeScript SDK source and installed package are protocol references. Documented native REST load schema lacked several required fields (CPU MoE placement, GPU ratio, physical batch, KV types and custom arguments); recheck installed version, no assumption this is still true. No mature Rust package confirmed end-to-end. Native lifecycle is key; HTTP inference is straightforward with reqwest/axum. Do not implement llama.cpp/Candle inference engines. Candidates: existing Rust library if source supports all gates; otherwise minimal native WebSocket client using tokio-tungstenite, serde, official source; fallback isolated official SDK executable plugin with bundled runtime only after explicit user approval. Rust core need not change for fallback. Compare licensing, protocol surface, dependency maturity and version risk. Avoid recreating whole SDK. Use raw HTTP/SSE data plane and native control plane. Candidate crates tokio, axum, reqwest, tokio-tungstenite, serde, serde_json, clap, tracing, thiserror, sha2, tempfile, schemars; verify versions locally.

## Feasibility execution (existing separate track; locate results before duplicate work)

1. Read-only inventory: installed SDK source, versions, exact native endpoints/handshake, model list and resident inspect; no auto-load. Compare against official SDK. Search existing `<rust-spike-dir>` or actual location and FEASIBILITY-REPORT.md / PROTOCOL-NOTES.md first. No verdict available in this handoff.
2. In isolated test with approval, load Architect under custom test ID using full JSON; inspect full effective config and compare with official SDK result; infer via REST. Repeat Developer; A→D→D→A starting verified A yields exactly two in-batch transitions, no same-profile reload, one resident. Unload only owned instances; restore original state where safe. Never omit unsupported hardware fields to pass. Normalize only proven equivalence; list every unsupported/uninspectable field. Compare prompt template, MoE, GPU, KV, batches, overrides, runtime flags, identity, all requested fields.
3. Minimal Rust proxy test on spare port 1237 (verify unused): model catalog, chat completion, raw streaming and nonstream, reasoning/tool deltas, follow-up tool results, multiple tool calls, SSE fragmentation, upstream status/errors, backpressure and client disconnect. Serialize gate across stream and verify backend idle on cancellation or block. Mock failure paths; test actual LM Studio when approved.
4. Real OpenCode/T3 integration with temporary distinct provider/route registration, backup and consent. Test native tools and async delegation, optionally repeat nested test only if needed for new implementation. Historical Rust feasibility handoff named prior host; latest target is T3/OpenCode, prior host retest not required. Restore temporary registration safely.
5. Report PASS/PARTIAL/FAIL, exact config comparisons, test commands/results, protocol operations and source versions, release binary size/runtime dependencies, process memory, load/unload durations, switching, TTFT only if measurable and labeled, proxy overhead, maintainability/unsupported operations. A build or normal chat is not a pass. No full coding benchmark rerun for this spike.

Essential gate: exact complete hardware config, native lifecycle, streaming/tool compatibility, safe cancellation and credible maintenance. If unknown protocol or quiescence cannot be resolved, document blocked behavior and fallback options, do not silently adopt bridge. No new Rust result supplied by user as of this handoff.
