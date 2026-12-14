# W01 disposable Rust coding pilot

**Batch rejected.** Both local Developers completed their assignments on 2026-12-13. The proposed formatter failed to compile and both worker handoffs differed from the frozen rendering. On 2026-12-14 the Architect recovered the native submissions after the T3 restart and tested them without another model request.

## Execution

The [prepared repository](m4-nested.md#disposable-coding-pilot-preparation) started at local revision `cc6b8f8` with no remote. The opening Architect request correctly identified the classifier as the first dependency. The Coordinator checked the proposed classifier before assigning the formatter.

| Participant | Native interval UTC | Result |
| --- | --- | --- |
| Coordinator including wake-ups | 19:48:35–19:56:08 | Terminal completion, independent checks left to parent |
| State Developer | 19:52:43–19:54:10 | Returned classifier with required state precedence |
| Display Developer | 19:54:52–19:55:45 | Called classifier but omitted debug formatting argument |

Each worker returned source in its terminal report. Compilation, edits and integration belonged to the parent. Autonomous editing and compiler-driven recovery were **NOT RUN**. Each assignment had one attempt.

## Independent acceptance

The parent verified all 27 pinned files before integration, a clean baseline, three challenge echoes, exact receipts, native identities and sequential completion. All assignment suffix hashes matched. The Coordinator passed the complete handoff check. Both Developer messages had a 52-character implementation-role preamble and three fewer blank lines in the role body. Both native dispatches selected the implementation role. All nonempty role lines matched. The original messages failed the [exact verifier](../tools/verify_handoff.py).

Both suites failed to compile against the unchanged submissions. Rust reported a positional formatting placeholder with no argument. The Coordinator's source review missed this. No stale test binaries were used.

The Architect changed only `{:?}` to `{state:?}` in the proposed formatter. The corrected integration compiled with warnings denied and passed two smoke tests and 24 combinations covering invalid concurrency, blocking, activity, waiting, idle and integer limits. Only `state.rs` and `display.rs` changed relative to the baseline. The correction is on local branch `review/architect-correction` at `81a59ff` in the disposable repository. Its main branch retains the baseline. No product code was imported.

## Relay and recovery

Last metrics showed 14 completions, zero failed requests, one startup, one transition, 12 reuses, zero reloads and an empty queue. Native activity spanned 7 minutes 33 seconds. The journal confirmed 14 complete serving intervals ending resident, two verified loads and one verified unload. Token totals and per-worker request counts were not measured.

The launcher was interrupted by the T3 restart. Neither relay port was listening on recovery. A closing Architect request and normal shutdown verification were **NOT RUN**. No attempt was reopened and no backend mutation was made during recovery.

For a subsequent pilot, compile proposed source before reporting success. Freeze the native role envelope in advance and check it separately from the assignment. Preserve the original rejection.
