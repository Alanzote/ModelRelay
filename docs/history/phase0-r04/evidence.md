# Historical evidence (cutoff 2026-12-10)

Original prototype JS/Node SDK lifecycle + HTTP passthrough, FIFO queue, exact profile verification, loopback 1236, backend 1234. Source lives on user's Windows machine, not included; inspect locally. Original prior host docs and logs supplied in prior chat; prior host historical only, no new adapter. Actual Rust feasibility report and Track B artifacts not supplied/retrieved. Do not assume completed.

## Validated observations

| Experiment | Result | Requests | Failures | Switches | Switch seconds |
|---|---|---:|---:|---:|---:|
| SDK isolated Developer | exact config, differences [] | — | — | 1 | 17.9696975 |
| SDK isolated Architect | exact config, differences [] | — | — | 1 | 17.1202124 |
| Prior host 39B.4 direct | 3/3 | 17 | 0 | 5 incl setup | 132.336706 |
| Prior host 39C.1 manual Coordinator | 3/3 | 28 | 0 | 2 | 57.871676 |
| Prior host 39C.2.2 autonomous | 3/3 | 25 | 0 | 2 | 58.2214964 |
| Prior host 39D.5 final | BATCH_ACCEPTED 3/3 | 28 | 0 | 3 | 81.9059337 |
| T3 initial direct | functional | not reported | not reported | 4 | not reported |
| T3.2 blocking | correct 216225, 45s hard cap | not reported | not reported | not confirmed | not reported |
| T3.3 async terminal | correct 7350, 60s sleep, auto wake | not reported | not reported | 2 (user confirmed) | not reported |
| T3.4 nested async | BATCH_ACCEPTED 3/3, auto wake | not reported | 0 (user confirmed) | optimal (two-transition target, user confirmed) | not reported |

39C.2.2 observed A×6,D×16,A×3, switching 29.7834406+28.4380558 seconds, first inference to last completion ~310.96s. 39B.4 excluding setup ~103.70s switch overhead, 4 transitions. 39D.5 third switch not diagnosed (no raw final trace); don't infer premature wake. T3.4 Coordinator result_available and no pending child runs, exactly three workers, 60s sleep for third task; final verification correct; temporary verification files in approved temp area and self-corrected check bugs disclosed. Task IDs truncated in report; no material deviation. T3.3 no polling, no extra calls after dispatch, native full completion notification. T3.4 no duplicate dispatch or premature notification reported. T3.4 accepted tasks sum cubes 1..30=216225; gcd(123456,789012)=12; MISSISSIPPI without adjacent S=7350 (34650 unrestricted). T3 initial four transitions observed user report; timeout cap 45000 from actual tool schema reported by user. Both platforms worked with unchanged proxy. T3 is preferred by user after practical use. No real repo pilot yet established.

## Performance baseline (not new measurements)

Q6 Developer ~65 t/s at ~17K input, TTFT ~5.9s, ~22.9 GB VRAM/43.5 GB RAM. Architect ~43.6 t/s at ~17K, 26.65 at 508345 actual tokens; TTFT ~9.52 to 312.97s; retrieval 15/15 reported. Long context intermediate 67831 tokens TTFT36.63/gen43.02; 135642 TTFT77.55/gen39.88; 271197 TTFT157.32/gen34; 508345 TTFT312.97/gen26.65. Hardware switching isolated 17–18s, workload 20–30s typical; T3 times not measured. Reuse TTFT estimates not measured restoration; checkpoint behavior across unload unknown.

Completed local coding benchmark (Q6 64K, 8192 budget): Rust 13/30 first, 20/30 two attempts, 26/30 cumulative; C++ 19/26 first, 22/26 two, 24/26 cumulative. Combined 32/56 first, 42/56 two, 50/56 cumulative (89.29%); 94 requests, 396642 completion tokens, 5998.72 generation seconds, 66.12 t/s weighted. Custom exercises not official leaderboard. Earlier partial Rust run excluded. No GPT comparison or multi-agent superiority established.

## Source provenance

Reference three JSON snapshots are exact copies of user uploads `qwen-architect-512k.json`, `developer-load-config.json`, `Qwen4-35B-A3B-UD-Q6_K_XL-00001-of-00002.gguf.json`. Original switch result files, coding summary JSONs, proxy logs `Pasted text(20261208-181330).txt` and `Pasted text(20261208-191122).txt` and prior user reports underpin historical evidence. OpenCode fragment reconstructed from configuration instructions plus user's successful package substitution, not local file export. Prior host native skill archive documented approval-gated global skills and project-local skill editing; historical only, do not apply prior host paths/rules to T3. No source weights/private session logs or full user settings included. No live operations performed for this handoff.
