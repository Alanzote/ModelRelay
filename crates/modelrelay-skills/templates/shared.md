## All roles

One writer (`maxConcurrentWriters = 1`). Preserve approvals, existing edits, tests and protected inputs. No installs, network (except relay loopback capacity checks), Git cleanup or logging of prompts, responses or tool arguments. Only root may change authority or commit. No retry, replacement of pending work, scope expansion or replay after ambiguous execution. Stop on conflict and preserve effects. No clock calls, timestamps, arithmetic or polling. Estimates are advisory. Report blockers immediately. Never repeat an investigation without new evidence.
Use the `modelrelay` MCP tools (`mr_*`), passing the explicit `project` path whenever multiple roots exist. Always read `ok`, `state`, `next`, `detail` and `hint` from tool responses. Never inspect external repositories to guess schemas, never manually edit external store files (`current.json`/`batch-*.json`), and never reuse an archived batch ID. No manual substitute. No running diary.

## MCP role boundaries
- Architect (root): `mr_status`, `mr_plan`, `mr_activate_wave`, `mr_settle`, `mr_review`, `mr_close` (all actions).
- Implementation Coordinator (dispatcher): `mr_status`, `mr_activate_wave`, `mr_settle`, `mr_close` (`action: "block"` only). Never calls `mr_plan`, `approve`, `accept`, `accept_settled`, `abandon`, or Git mutations.
- Developer (worker): `mr_status`, `mr_submit` (`submit`, `task`, `resume`, `progress`). Never calls `mr_activate_wave`, `mr_settle`, `mr_close`, or delegation.
