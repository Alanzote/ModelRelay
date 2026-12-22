# v3.1 live qualification | 2026-12-21

Tested release binaries from d364e94 on one RTX 4090 reporting 24,564 MiB. All inference used local synthetic inputs. Reports contain counters, timestamps and GPU samples only. This window did not exercise a repository or install a release.

## Isolated engine

The existing parallel comparison harness ran local Q6_K_XL on the installed 2.89.0 CUDA 11 runtime with unified q8_0 K/V, 131,072 context and 256 output tokens per request. One round per case. Peak memory is sampled whole-device usage. Other applications and missed transient peaks can change the available margin.

The quick matrix used 17 then 19 CPU expert layers for each of one and two slots, with 20 requests in four loads. A disposable copy restricted the full matrix to two slots and the three long cases below, reversing layer order for 10 more requests across two loads. The timing, cold-input validation and engine launch paths were unchanged. Local evidence IDs are 20261221165243630546 and 20261221165722780313 under the ignored parallel reports directory.

| Measurement | 17 layers | 19 layers |
|---|---:|---:|
| One slot, simultaneous 16K pair, wall seconds | 16.797 | 17.750 |
| Two slots, serial 16K pair, wall seconds | 16.579 | 17.562 |
| Two slots, simultaneous 16K pair, wall seconds | 14.922 | 16.047 |
| Two slots, 120K single, wall seconds | 39.860 | 42.813 |
| Two slots, 120K single, decode tokens/s | 69.26 | 66.36 |
| Two slots, 48K + 48K, wall seconds | 34.140 | 36.328 |
| Two slots, 80K + 16K, wall seconds | 33.766 | 36.328 |
| Two slots, long-case peak MiB | 23,037 | 21,777 |
| Remaining MiB at peak | 1,527 | 2,787 |

Both long pairs showed at least five seconds of client-observed output overlap. The 19-layer profile bought 1,260 MiB at a 6.4-7.6% elapsed-time cost on these long cases. Earlier warm-history testing saw only 656 MiB remaining at 17 layers. The runs have different workloads and desktop baselines. Prefer 19 for a future margin-focused trial. Do not infer an exact live margin from the isolated delta.

## Disposable operator

The separately built release CLI and native-live plugin used a private copy of the reviewed preset, loopback backend on 1234 and ephemeral relay port. The installed LM Studio 0.4.31+1 image and controller matched their pins. The temporary Developer map changed only context and parallel session count, with 17/41 CPU experts. Switch grace was 1,500 ms for Developer and zero for Architect. Architect retained its 524,288 context. The service policy used the normal background launcher and managed stop.

The first cold process reported ready but the native load channel explicitly returned Model not found for the configured Q6 key. No inference occurred. The relay returned 502 and blocked. Two later inventories were empty and the installed model list contained the requested key. This is consistent with an index readiness race. The exact cause remains unproven. The test-owned runtime was exited normally after identity, empty residency and connection checks. The same disposable operator verified a fresh empty service and wrote a matching recovery receipt without modifying the failed journal. The second trial waited 12 seconds after readiness, checked the model key and empty residency, and used new inputs. No automatic retry was added. Readiness for immediate cold inference is still unqualified.

### Direct observations from the second trial

- Two Developer streams generated simultaneously. A third queued while both generated and entered after the first finished, before the longer sibling finished. The first pair's visible output overlapped for 5.344 seconds.
- Closing one client after eight output deltas produced one draining and one generating slot simultaneously. The sibling completed, cancellation settled once and the relay returned idle without blocking.
- Architect queued behind two Developers. Both drained. Two warm Developer follow-ups entered within the original grace window. A further Developer waited through Architect loading and completed after Architect. The return to Developer showed one startup, two transitions and zero reserved tokens at idle.
- Stop began with both final streams generating. Both completed with 128 output chunks. Across 14 attempts, 13 streams reached valid terminal events, one cancellation settled, and the operator reported verified empty and listener shutdown. Native history recorded three verified load/unload cycles. Both recovery and completion receipts matched the corresponding journal hashes.
- Sampled peak was 23,342 MiB with Developer through LM Studio, leaving 1,222 MiB nominal headroom. Sampling ran about every 0.35 seconds. The test-owned background app exited normally. No test listeners or engine workers remained.

The content-free local event and GPU records are in the ignored v31-live-20261221 directory. This run did not qualify a 19-layer native profile, sustained mixed workloads, a live malicious or malformed stream, native T3 dispatch or project deployment. Keep the staged profile unchanged pending a separately reviewed native map and live comparison.

## Cold start with 19/41 CPU expert layers

A follow-up release build based on 07a14a9 included the native catalog check and the [reviewed profile](../reference/lmstudio/qwen4-q6-128k-p2-cpu19.load.json). Developer retained 131,072 context, two slots, unified q8_0 K/V and 1,500 ms grace. Only the expert ratio changed from the earlier dual-slot map. Architect was unchanged.

With LM Studio initially absent, the disposable operator reported ready 4.250 seconds after launch. The harness submitted the first synthetic request immediately after checking status. First output arrived at 19.125 seconds from launch and the 32-chunk stream finished at 19.594 seconds. There was no fixed indexing delay or load retry. This single successful launch cannot establish how frequently indexing lags the listener. The offline peer independently forced that ordering.

Two Developer streams generated while a third queued. During disconnect one slot drained while its sibling generated. Two warm follow-ups ran before Architect and the next Developer waited through the switch. After returning to Developer the relay reported two transitions and zero reserved tokens at idle. Stop began with two generating slots at 82.657 seconds. Both completed with 128 chunks each. Across 14 attempts, 13 finished and one cancellation settled. At 89.563 seconds the operator verified empty residency and listener shutdown. The completion hash matched the journal. Native history showed three verified load and unload cycles ending empty. The test-owned app exited normally and no test listeners or workers remained.

Whole-device sampling roughly every 0.35 seconds peaked at 22,126 MiB during Developer, leaving 2,438 MiB nominal headroom. This is 1,216 MiB more headroom than the earlier 17/41 operator run. Desktop usage, sampling and synthetic inputs can vary. The isolated long-input cases above remain the only long-context measurements. No installed settings changed. Content-free records are under the ignored local/v31-cpu19-live directory.

## Repeat launches and sustained traffic on 19/41

Used the same pinned disposable release binaries and two-slot Developer profile as the preceding run, now recorded in `8c63595`. Each launch started with the application and listeners absent. These were cold application processes on a running Windows desktop. The OS file cache was left intact. Times below include starting the operator and querying status.

| Launch | Ready (s) | First output (s) | Outcome |
|---|---:|---:|---|
| 1 | 4.360 | 19.188 | Three completions and verified drain |
| 2 | 4.609 | 19.469 | Three completions and verified drain |
| 3 | 4.375 | 19.485 | Cold request succeeded, later oversized input blocked the run |
| 4 with recovery | 5.485 | 20.313 | Empty service verified before admission |

No launch needed a harness delay or inference retry. The first two stopped while two streams were generating. Both journals sealed and matched their receipts.

### Oversized input and recovery

The third launch reached 16 completed streams and one settled disconnect before the harness supplied 192,049 tokens to a 131,072-token Developer context. The native backend returned HTTP 400 for context overflow. The relay blocked, the queued sibling received HTTP 503 and normal stop could not certify unload. The conservative reservation saturates at the profile limit to permit one large request alone. It cannot enforce an exact tokenizer limit. Keep sufficient room for formatting and output.

Repeated inventory checks found only the test-owned third instance, idle with zero queued work. After verifying process ownership and connection state, the operator conducting the test unloaded that exact instance, verified empty inventory twice and exited the application normally. The next cold startup verified fresh empty residency and wrote a recovery receipt whose hash matched the preserved journal. The corrected run used new inputs. No failed request was replayed.

### Sustained run after recovery

**Passed for in-context synthetic traffic.** The fourth launch lasted 832.781 seconds including startup and shutdown. After the initial concurrency and grace checks, the timed workload ran 738.734 seconds including a short paired warm-up and four complete ten-request rounds. The harness finished the current round after crossing ten minutes.

Each round verified overlapping output from two Developer streams with a third queued. A roughly 120K request held a reservation of 121,029 tokens. A roughly 72K request queued despite a free slot and produced output after the first finished. Each round also verified a disconnect draining alongside generation, a long Architect request with Developer waiting, and warm Developer reuse. Each round ended with zero active, queued and reserved tokens.

Across the entire fourth launch, 51 requests completed with terminal SSE evidence and five intentional disconnects settled independently. The relay recorded one startup, ten switches and 45 reuses. Both final streams finished during stop. All 11 native cycles recorded load, verification, unload and empty inventory. The completion receipt matched the journal. The test-owned application exited normally.

**VRAM.** Across 2,276 whole-device samples, peak usage was 23,395 MiB and peak reported GPU temperature was 74.95 °C. The second sampler started during round two and collected 886 direct free-memory readings. At the same peak it reported **748 MiB free** and 422 MiB reserved by the driver. Total minus used was 1,169 MiB. Independently rounded GPU counters can differ by 1 MiB. The earlier short-run figures are nominal margins and overstate allocatable memory. Between-load usage varied across rounds, so the change cannot be attributed solely to inference. Sampling can miss transient peaks.

Keep 19/41 for now. This result covers one RTX 4090 and one synthetic workload window. It gives no minimum free-memory guarantee under other desktop loads. No integrated T3 or project rollout was attempted. Local counters and samples are under the ignored v31-repeat1 through v31-repeat3 directories.
