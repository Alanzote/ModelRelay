# Direct and relayed chat comparison

Run this Windows experiment in an exclusive window. It sends synthetic, streamed
OpenAI chat requests to the local LM Studio listener on 1234 and the regular
ModelRelay operator on 1236. It bypasses the operator gate for direct requests,
so keep T3, OpenCode and other clients idle. Do not stop, reload or reconfigure
the backend during the test. The SDK cannot guarantee exclusivity.

## Run from the repository root

Preview the schedule without contacting either server.

```powershell
python -B tools/chat_compare.py
```

Start with no loaded models and a fresh, unused operator. If the operator has
already served requests, let all work finish and stop it normally from the tray.
Leave unrelated residents alone. When the backend is empty, start the operator
from the tray or use the first command below. Skip that first command if already
running fresh. Wait for startup to succeed before running the second.

```powershell
.\local\operator\modelrelay.exe start
python -B tools/chat_compare.py --run
```

The default run loads Developer through ModelRelay, measures both routes, then
transitions to Architect and repeats. There are 50 requests including two short
setup requests excluded from the paired results. Use --profile developer or
--profile architect for just one. A separate longer run, again with a fresh
operator, is available with `python -B tools/chat_compare.py --run --profile architect --long`.
It adds roughly 64K and 128K inputs. The default uses about 4K, 16K and 32K.
Use --rounds 1 for a shorter, order-sensitive pass.

The last model remains under operator control. Stop normally from the tray or
with `.\local\operator\modelrelay.exe stop` after success if desired. This follows
the operator's usual owned-instance and listener policy. No automatic shutdown,
retry or resume. On interruption, check both the operator and LM Studio for idle
and zero queued work before taking any further action. A direct request can still
be processing when the operator reports idle. Follow normal recovery if blocked.

## Measurement and limits

The harness uses the pinned local SDK via a separate read-only test observer
before and after requests. It checks resident identity, idle state, expected
context, operator counters and the loaded Windows CUDA runtime. It cannot prevent
another client from racing the checks. The operator owns all loads and transitions.
The direct route uses the same loaded identifier. No credentials or app settings
are required beyond the existing local guest configuration.

For each size, a generated coding prompt is sent directly then repeated, followed
by the relay pair. Round two reverses route order. The system message differs
by one early digit between paired routes to avoid reusing the other route's
prefix. The code body is identical. A repeat resends the exact request. Neither
cache misses nor hits are guaranteed. Treat missing cached-token counts as unknown.
Actual prompt counts must match between routes. Responses are capped at 32 tokens.

Reports go to local/chat-comparison/RUN_ID. The plan, status, individual verified
requests and incremental summary are JSON. The harness stores no prompt, output,
tool arguments, instance identifiers or SDK credentials. Backend logging policy
is unchanged. Progress prints on each request and roughly every ten seconds.

Summary times are medians in milliseconds to first nonempty reasoning or answer
text. Positive paired_delta_ms means the relay took longer. Individual reports
include time through sending, headers, first SSE event, text and stream completion,
usage, hardware samples and operator counter changes in microseconds. The operator
response timer includes final verification. Samples use the [prefill monitor](prefill.md).
Client timings exclude SDK probes and payload construction. They include the local
HTTP path, chat preparation and inference. They do not isolate tokenization or
reproduce a native agent's complete history. Do not equate first-text latency
with engine-only prefill throughput.

Run offline checks with `python -B tests/chat_compare_offline.py -v`.
