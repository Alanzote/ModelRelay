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
