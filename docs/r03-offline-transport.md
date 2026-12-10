# R03 offline HTTP transport foundation

2026-12-10: **PARTIAL offline transport evidence; R03 live NOT RUN.**
The isolated library in `spikes/http-transport` has no executable or public
listener command, and no lifecycle executor dependency. Tests bind exclusively
owned ephemeral IPv4 loopback ports and use synthetic payloads. No actual model,
LM Studio inference, load/unload, service, application configuration or original
proxy/SDK source was changed. Dependency acquisition was explicitly approved.

## Boundary and directly measured behavior

Seven Rust tests pass: six integration tests operate actual mock upstream and
proxy/client TCP connections; one unit test uses actual TCP with a deliberately
truncated HTTP fixture to check repeated polling after errors and timeout.

- Fragmented SSE with a multibyte character, reasoning, tool ID/arguments, usage
  and DONE reaches the client with exactly equal entity bytes. The producer
  yields one byte at a time; TCP/Hyper may coalesce fragments. Fragment sizes
  are not asserted as wire-preserved.
- Routing rewrites only the configured model value semantically. Unknown JSON
  values, large numeric precision, synthetic tool IDs, reasoning and smaller
  caller output limits survive. JSON whitespace/key order are reserialized.
  Recursive duplicate members, unknown routes and oversized bodies are rejected
  before synthetic prepare/upstream connection. No inference payload decoder or
  reasoning reconstruction exists.
- HTTP 200/400/429/503 status, content type and opaque entity bytes survive,
  including a synthetic gzip-marked byte sequence. This sequence is intentionally
  not a valid compressed document: absence of decoding is tested, rather than
  compression support. Dynamic Connection-nominated and standard hop headers
  are removed. Request headers allow only Content-Type and Accept plus a fresh
  configured Host; caller credentials/custom headers are dropped.
- A channel-capacity-one mock producer attempts 64 MiB while the downstream
  pauses for 100 ms; production remains below the full body size. The proxy
  forwards polled frames directly without a response accumulator or custom
  queue. This measures backpressure, not an exact RSS/kernel-buffer ceiling.
- Active downstream disconnect and upstream midstream failure block the gate;
  no second synthetic prepare or request replay occurs. A waiting future is
  explicitly aborted through its fixture-owned task handle; its queue entry is
  removed without prepare. Queue saturation rejects another request. Automatic
  detection of a disconnected client while its handler is still queued is NOT
  established by this explicit-cancellation test.
- Error/timeout state is terminal immediately, before Body drop. Repeated polls
  return EOF without replacing Uncertain with successful completion.

## Lease and limits

State is Ready -> Active -> AwaitingVerification on clean upstream entity EOF;
any uncertainty becomes Uncertain. Both terminal states block further prepares.
There is no reset/recovery API. The permit spans connection setup/headers/body
and is kept until body destruction; the blocked conceptual lease outlives it.
**EOF does not prove downstream socket flush or backend hardware quiescence.**
This spike intentionally supports one exchange per gate pending a later credible
completion/quiescence authority. It does not pass production FIFO scheduling,
normal reuse, profile switching, cancellation quiescence, or A,D,D,A acceptance.
Synthetic prepare counts are not load/transition/reload metrics.

Test-only fixed limits are 1 MiB collected request entity body, 16 KiB Hyper
HTTP/1 header/read buffer, 64 response header fields, a configured bounded queue,
two seconds each for body/queue/connect/handshake/response-header stages, and a
five-second absolute response body lifetime from header receipt. Stage deadlines
are separate, not one whole-exchange deadline. Test proxy server builders also
bound inbound headers to 16 KiB/64 fields. The library accepts already parsed
Incoming requests and does not own the ingress listener. Admission currently
happens after body collection: per-request memory is bounded, but aggregate
pre-queue connection/body buffering needs an ingress concurrency cap before any
production serving. Response size has no total accumulator limit; Hyper frame
buffers and kernel socket buffers apply. Unsupported request content encodings
are rejected; response content encoding stays opaque. Trailers fail closed.

Raw preservation means HTTP entity bytes and status, not original wire framing,
header casing/order, transfer chunk sizes, informational responses or connection
metadata. Hyper regenerates HTTP/1 framing. No TLS, HTTP/2, redirects, environment
proxy discovery, reconnect, retries, decompression, logs or telemetry are enabled.
The only destination is a configured numeric nonzero loopback SocketAddr; request
URI and JSON cannot choose an upstream endpoint. The library is generic over
logical-route/backend-model mapping and contains no concrete model/profile schema.

## Dependencies and verification

The independent committed Cargo.lock resolves 32 third-party packages. Existing
lifecycle Cargo.toml/Cargo.lock remain unchanged. Direct exact pins:

| Package | Version | Features / reason | Declared license |
| --- | --- | --- | --- |
| hyper | 1.13.1 | client, server, http1; HTTP parsing/framing | MIT |
| hyper-util | 0.1.22 | tokio only; TokioIo adapter | MIT |
| http-body-util | 0.1.5 | default features disabled; bounded/boxed bodies | MIT |
| tokio | 1.54.1 | rt, net, sync, time, io-util; no macros/multithread | MIT |
| bytes | 1.12.2 | shared entity buffers | MIT |
| serde_json | 1.0.154 | arbitrary_precision; opaque JSON values | MIT OR Apache-2.0 |
| serde | 1.0.230 | recursive duplicate-member validation | MIT OR Apache-2.0 |

Published manifests reviewed before download:
[Hyper](https://docs.rs/crate/hyper/latest/source/Cargo.toml),
[hyper-util](https://docs.rs/crate/hyper-util/latest/source/Cargo.toml),
[http-body-util](https://docs.rs/crate/http-body-util/latest/source/Cargo.toml),
[Tokio](https://docs.rs/crate/tokio/latest).
Cargo metadata confirms MIT-compatible alternatives throughout the resolved
third-party graph, with Unicode-3.0 additionally required by unicode-ident.
This is a manifest-license inventory, not a distribution-notices/legal audit.
No full-feature legacy client pool, tracing, system proxy, TLS or h2 graph is used.

Commands from repository root (all final checks exit 0):

```text
cargo fmt --manifest-path spikes/http-transport/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target
cargo clippy --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
```

New tests: 7 passed; existing lifecycle/protocol tests: 45 passed. Existing
profile provenance, installed SDK source declaration and R01 comparator Node
checks: all three passed offline, without SDK import/backend contact. Initial
compile/test exposed one unused test import; first clippy after RAII refactor
exposed an unread driver field. Both corrected; no acceptance test weakened.
Build artifacts remain ignored under local/.

## Next boundary and NOT RUN

Before another transport slice: add global ingress admission, a supported
queued-disconnect signal, fixture verification authority with bounded identity
binding, complete downstream transmission observation, and tests that verified
completion alone can release FIFO while cancellation ambiguity cannot. Keep
hardware authority separate from transport completion and do not add arbitrary
manual reset. Then extend status/header/timeout fault coverage and meaningful
nonstream JSON fixtures before calling transport qualification complete.

Any live R03 experiment still requires a separately approved manifest binding
exact endpoints, requests, owned identity/config, residency disposition and
recovery policy. Establish current empty residency/exclusive use independently;
reuse the R02 lifecycle boundary only after its own fresh checks. Cancellation
must remain visibly blocked unless supported evidence proves idle. Real SSE,
nonstream/tool follow-up behavior, engine-effective settings, hardware residency,
service ownership, profiles/metrics, application integration, release support,
RSS/overhead benchmarks and live cancellation/quiescence are **NOT RUN** here.
