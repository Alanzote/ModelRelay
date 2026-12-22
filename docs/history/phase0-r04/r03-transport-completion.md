# R03 bounded offline session completion

2026-12-10: PARTIAL offline transport evidence. Live R03 NOT RUN.
This extends the historical report in `r03-offline-transport.md`; that report
is preserved. There is no serve executable, model lifecycle implementation,
application configuration change, model inference or service operation here.

## Implemented boundary

`spikes/http-transport/src/lib.rs` now owns a small `Sessions` harness around
an explicitly supplied numeric loopback listener, route map and immutable
per-route profile fingerprint/backend-generation snapshot. Each
`accept_and_serve` invocation owns one accepted HTTP/1 connection and its
service future inline. Callers own invocation scheduling/cancellation. There
is no hidden accept loop or detached ingress/forwarding task. The upstream
Hyper driver retains its existing exact-handle abort-on-drop owner.

A configured semaphore admits 1..64 active accepted sessions before creating
Hyper or collecting a request body. Over-capacity accepted sockets close
immediately, without prepare or a response body. The kernel backlog and
kernel socket buffers are outside this application-memory bound. This harness
does not claim to bound arbitrary caller-created tasks awaiting accept.

Keepalive is disabled: exactly one request per connection. Hyper's supported
connection lifecycle with `half_close(false)` detects read EOF while a service
is queued and drops that exact service future. A full client close removes the
queue entry without prepare. This deliberately also rejects clients that
half-close their request-writing side while expecting a response. No socket
clone, speculative reads or custom HTTP parser is used.

The whole accepted session has an absolute 12-second deadline, including
initial headers and downstream writing. Other limits remain: 16 KiB Hyper
header/read buffer, 64 headers, 1 MiB collected request entity, configured FIFO
queue, two seconds each for collection/queue/connect/handshake/upstream
headers, five seconds absolute upstream response-body lifetime after headers.
The whole-session deadline may expire before a later stage deadline. The
legacy direct `forward` entry point retains only its stage limits; it does
not provide session admission or downstream-completion evidence.

## Completion and gate ownership

A clean Hyper server connection future with keepalive disabled, together with
known upstream entity end, privately mints an immutable `Completion`. It binds
exchange ID, route, profile fingerprint, backend generation, transport instance
and a two-second validity window. Hyper may finish a Content-Length body after
the last data frame without polling another EOF; `Incoming::is_end_stream`
therefore also supplies upstream entity-end evidence, including empty bodies.

Successful connection completion means Hyper completed its downstream socket
writes/shutdown. It does not establish TCP acknowledgement, remote application
consumption, backend idle or hardware residency. The production gate remains
AwaitingVerification, retaining its semaphore permit. Any active connection
error, timeout, task loss or incomplete body becomes terminal Uncertain and
also retains the permit. Already queued requests cannot race through the gap
between entity end and downstream completion. No replay/reset/recovery method
exists. Queue expiration or queued disconnect does not change an earlier
exchange's state.

Only `src/session_tests.rs`, behind `cfg(test)`, contains synthetic idle proof
construction/verification. It rejects wrong transport, exchange, route,
fingerprint, generation, expired, duplicate and stale evidence. It can release
the retained permit only for the current matching AwaitingVerification exchange.
This fixture authority is not compiled into the production library and is not
a native-idle producer or public reset. Production FIFO reuse awaits an actual
backend authority contract and supported evidence.

## Directly measured tests

14 tests pass: eight library tests and six preserved integration tests. Seven
new tests exercise actual owned ephemeral IPv4 loopback TCP connections:

- Three connections prepare in FIFO exchange order 1,2,3 only after matching
  synthetic idle proofs; transport completion alone holds the next connection.
  Wrong/stale/duplicate/expired proof variants cannot release the gate.
- A real queued client's full close removes its entry with no additional prepare;
  the server task is not externally aborted in this test.
- Sixteen oversized-length ingress attempts while admission is occupied all
  close before prepare; total synthetic prepares remains zero.
- Oversized headers and a body over 1 MiB reject before prepare. A client sending
  no headers reaches the absolute 12-second session deadline with zero prepares.
- Active client disconnect, upstream midstream error and upstream header timeout
  leave Uncertain; a subsequent actual request does not prepare.
- A stalled upstream body reaches its five-second lifetime timeout, while a
  queued request expires without prepare; no next exchange is released.
- Explicit owned session-task cancellation drops the active exchange and leaves
  Uncertain rather than detaching its forwarding work.

The previous seven tests still cover opaque raw SSE/nonstream entity bytes,
status and headers, unknown JSON fields/precision, duplicate-member rejection,
backpressure, existing cancellation faults and repeated polling after failure.
These are actual mock transport tests; all prepare counts and idle proofs are
synthetic. They do not establish real model/profile lifecycle or transition
metrics. No new dependencies, feature flags or Cargo.lock changes were needed.

## Verification and remaining gates

Commands from repository root, all final runs exit 0:

```text
cargo fmt --manifest-path spikes/http-transport/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target
cargo clippy --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/http-transport/Cargo.toml --target-dir local/http-transport/target
```

Initial new-test compilation exposed a Hyper service boxed-error Send/lifetime
boundary and a Debug requirement in a task-cancellation assertion; both were
corrected. Initial completion tests exposed the last-frame EOF behavior and
blocked-before-queue admission; the implementation was corrected without
weakening acceptance. The unchanged lifecycle suite was not rerun for this
transport-only slice; its prior 45-test result remains historical evidence.

NOT RUN: live inference, real SSE/nonstream/tool follow-up, real cancellation
quiescence, native hardware idle authority, profile transitions, production
scheduler/core/plugin/tray, application integration, release qualification,
RSS/overhead or remote receive benchmarks. A future live R03 run still needs
separate approval of exact endpoints/requests, owned identity/config, current
empty residency/exclusive use, effective settings and recovery policy. The
R02 lifecycle boundary requires its own fresh checks; this harness grants no
backend load/unload/service authority.
