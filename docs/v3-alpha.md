# ModelRelay v3.0 Alpha

The [offline candidate guide](agent-alpha.md) documents the implemented commands, constraints and rollback. Live gates remain open.

Approved 2026-12-20 for future implementation. [v2.7](v27.md) remains active. This is the third experimental design generation, following initial delegation and structured verification. Continue incrementing development versions. Reserve v1.0 Stable for the eventual public release after qualification. Track generation, release channel, package version, skill release and schema compatibility explicitly so that the eventual stable migration cannot be mistaken for an automatic downgrade. Command spellings and storage layout below are design examples.

## Why change the contract

The read-only pilot project audit covered all three implementation delegations after the v2.7 reload through pilot project commit a56e410. Evidence came from native activity and settlement timestamps, local assignments and evidence, Git history and verifier source. No builds were rerun for the audit. Preserve the original history. Do not copy project journals or conversations into this repository.

| pilot project task and commit | Task / batch minutes | Dispatch to READY | Dispatch to completion | First result failure |
| --- | --- | --- | --- | --- |
| S2b dump tool, 28a1ffa | 40 / 90 | 3m38s | 56m38s | In-tree build and root test output changed ignored files |
| S3a shade ramp, ab27411 | 30 / 60 | 6m28s | 19m05s | External CMake configure still wrote .tools/cmake-deps inside checkout |
| S3b reroute, a56e410 | 45 / 90 | 7m00s | 49m52s | Expired despite a prebuilt tree and intact baseline |

All three ran directly on Developer, serially, with no pending work at settlement. Root reported independent checks including 25/25 suites per batch, obtained three explicit exceptions and committed. Zero result gates passed. Functional limitations remained, including provisional camera orientation. Test success alone cannot settle semantic quality.

* A 75-minute combined assignment hit the 45-minute ceiling. Root split two tasks across an accepted-commit dependency. This explains that particular return to Architect. Three samples cannot establish a general routing preference. v2.7 already measures worker time from dispatch, but the shared batch clock includes prior tasks and waits.
* Two workers exceeded their own limits. All finished inside the batch window. Startup to READY totaled about 17 minutes, including scheduling and skill loading. S3b used the longer batch deadline to estimate remaining time. No worker budget invocation was observed. The audit did not measure hardware transitions or isolate prefill costs.
* All three reconstructed HASH events used the Git baseline SHA-1 instead of the expected skill SHA-256, despite matching native skill hash evidence. The [result path](../integrations/verifier/src/main.rs) stopped on baseline or timing before receipt checks. A first error concealed further failures. One READY included extra prose and one DONE had a preamble.
* Three briefs totaled 16,247 characters. Developers produced 122 visible assistant messages totaling 26,963 characters. About 6,034 of 9,738 commit-message characters concerned settlement. These are communication measurements, not token counts. The first baseline diagnosis took roughly a dozen investigative steps. Neither baseline failure was attributed to the persistent research folder.

## Ownership and execution

Build modelrelay-agent as a small separately deployable Rust integration outside generic core. Retain modelrelay-verify compatibility for pinned releases and exact rollback. Keep the CLI passive. Agents invoke it for state changes and evidence. No host scheduler, new agent runtime, watcher, transcript ingestion, private platform APIs, tray or supervisor redesign. Keep model, role, hardware profile, backend, agent runtime and skill platform separate.

1. Architect checks feasibility and freezes the plan once. Include identity, project and workspace, baseline and existing edits, outcomes, known facts, routes, pinned skills, dependencies, allowed operations by path, protected inputs, conditional grants and predicates, deliverables, required checks, evidence sources, escalation rules, estimates and attempts. Check actual build/test dependencies including registration and generated side effects. Reject the T62 case of a required new CTest suite with forbidden registration, or narrowly authorize registration/count edits and review semantics independently.
2. Use direct Developer delegation for a single bounded implementation. Default to one Coordinator for multiple eligible tasks, including sequential work. Record a concrete reason locally for exceptions. Keep research read-only and separate. Return unresolved design decisions to Architect. Preserve mapped research roles and routes.
3. Coordinator stays on the Developer profile for implementation. Permit narrowly scoped CLI operations for eligibility, activation, results and correction, replacing the v2.7 prohibition on verifier calls. No general repository shell audits, independent reruns or transcript collection. Activate just in time and bind the actual native dispatch when observed. Activation alone never proves dispatch. Fail closed on ambiguous dispatch or ownership.
4. Pass only a minimal role and batch or assignment reference through native asynchronous T3 delegation. Include a fixed skill bootstrap instruction if needed. Developer retrieves the frozen assignment, verifies the correct loaded skill, implements and tests within authority, leaves changes unstaged and uncommitted and submits evidence. Preserve native approvals, route, deterministic attempt reference, task and child IDs, terminal status and descendant settlement. Keep a minimal completion signal until wake without a payload is proven reliable.
5. Submission and native settlement are distinct. A normal path is planned → eligible → active → submitted → native settled → verified → accepted. Handle late evidence, duplicate events, missing submissions, blocked, review-required, rejected and cancelled states explicitly. Never transfer ownership with pending or ambiguous work. One writer across the checkout. Never replace a pending attempt, reopen one, reset on resume or silently retry.
6. Architect independently verifies aggregate Git scope, semantics, protected inputs and final checks. Only Architect can accept, stage or commit under project authorization, change scope, design, checks, permissions or limits. Preserve partial effects on failure. Aim for two ordinary implementation profile transitions and zero extra for routine corrections. The historical extra round trip estimate is about 54 seconds before agent processing. Safety takes precedence.

| Dependency | Evidence required before advancing |
| --- | --- |
| completed | Valid completion evidence and native settlement |
| verified | Completed plus deterministic checks for that task |
| accepted | Explicit independent Architect acceptance |
| committed | Required Architect commit verified |
| decision | Architect resolves the specified question |

Reject missing dependencies and cycles. Default to verified for sequential implementation where safe. Preserve the batch origin and capture per-task changes against the previous verified state, including uncommitted predecessors. Account for cumulative edits and explicitly authorized overlapping paths. Reject unattributable drift. Never silently rebase authority. Require a new authorized boundary if a commit or changed design is necessary.

## Agent interface and evidence

Default every operation, including errors, to compact versioned JSON with stable descriptive keys, enumerated codes, severity, state, actionable next step, correction authority and meaningful exit status. Omit irrelevant details. Offer human-readable output and raw unified diffs explicitly. Consolidate operations to avoid paying for needless inference cycles.

| Illustrative operation | Responsibility |
| --- | --- |
| `plan batch.json` | Validate, freeze, return batch ID and dispatch reference |
| `activate-next B14` | Check dependencies and ownership, atomically reserve one assignment, return dispatch object |
| `task A721`, `resume A721` | Return exact contract, current state, prior effects, scratch location and next permitted action |
| `progress A721 implemented` | Record meaningful milestone and observed evidence |
| `submit A721 result.json` | Validate all applicable evidence together, return specific corrections or submission receipt |
| `status B14`, `review A721` | Summarize completed, active and waiting tasks, settlement, checks, timing and findings |
| `diff A721 --unexpected`, `diff A721 --research --raw` | Inspect selected changes without manually finding journals |

Example of a reference carried by native delegation

```json
{"role":"developer","assignment":"A721"}
```

Example of a response before acceptance

```json
{"schema":"v3-alpha","ok":false,"state":"review_required","findings":[{"code":"ESTIMATE_EXCEEDED","severity":"info","seconds":292},{"code":"SKILL_RECEIPT_MISMATCH","severity":"error","expectedType":"sha256","receivedType":"git_commit"}],"unevaluated":["skill_binding"],"next":"inspect_native_receipt"}
```

Keep operational records outside project repositories. Version and bind them to the original assignment, project, attempt and native identities. Use atomic updates, concurrent access protection, crash recovery, idempotent lookups and stale-reference rejection. Agents use CLI operations instead of editing shared state. Do not log prompts, responses, tool arguments, secrets or transcripts. Keep task data minimal and separate from diagnostics. Define retention and cleanup for local records and temporary data.

Generate observable fields once from authoritative sources. Distinguish expected hash, observed skill hash, Git object ID and proof of native skill load. Never synthesize observed receipts from expected values. Validate order, route, binding, actual changes, predicates, deliverables and checks. Report all independently evaluable findings and explicit unevaluated checks with reasons. Missing critical evidence blocks verification. CLI validation cannot authenticate arbitrary reports or prevent unrestricted shell writes. Preserve native permission controls and independent review.

Developer self-corrects ordinary in-scope errors within the open attempt. Coordinator may use proven preauthorized contingencies and recover evidence from existing records. A malformed submission can be corrected without repeating work while authority remains. Invalid mandatory receipts follow frozen failure policy. Escalate unauthorized edits, protected-input changes, permission or ownership conflicts immediately. An unexpected scratch path requires inspection and a stop if unauthorized. Never silently grant retrospective permission. Consolidate noncritical decisions only where frozen dependencies allow independent safe progress.

## Time, workspace and communication

* Keep one attempt by default. Use 30 minutes as an initial effort estimate, allow justified longer work and measure actual activation, dispatch, READY, implementation, validation, waiting, settlement and acceptance separately where observable. Mark unknown intervals. No manual epoch arithmetic, clock polling, timed narration or retroactive budgets. A valid completed result may be accepted despite an estimate overrun without user intervention or commit annotations.
* Use simple default checkpoints for small tasks. For complex work let Developer identify short evidence-based milestones before editing, such as locating integration points, building and testing. Stop repeated investigation or correction without new evidence. Distinguish long legitimate checks from stalls. Define an emergency threshold for unfinished work and bounded continuation on demonstrated progress. Investigate supported native steering separately. A passive CLI cannot interrupt an absent agent. No new watchdog.
* Allocate a unique external temporary directory by default, for example `%TEMP%/ModelRelay/<batch>/<assignment>`. Allow explicit persistent project research grants such as create/modify under `_rea/pseudocode/`. Keep persistent findings out of staging unless explicitly deliverable. Classify build outputs and dependency artifacts separately from source, settings, credentials and protected originals. Inspect forced CMake locations. Avoid blanket grants over ignored trees.
* Check tracked, untracked and ignored changes, additions, renames and deletions against operation-specific authority. Reject path escapes and link traversal. Return exact affected paths, operations, classifications and available diffs. Use bounded preimages only for eligible files. Hashes alone cannot reconstruct prior content. Report unavailable diffs honestly. Avoid copying arbitrary sensitive or large ignored data.
* Architect explains what was dispatched, why, what is waiting, what passed and what needs attention in concise natural language. Avoid bare wait tokens in user-facing summaries, repeated narration and copied result prose. Preserve native wait behavior and receipt guarantees. Remove visible READY only after equivalent independently corroborated evidence exists. Keep routine timing, tickets, agent deviations and exceptions local. Project history records engineering changes, validation and material project risks.

## Separate LM Studio cancellation qualification

The [current operator](operator-cli.md#stopping-an-agent) drains dispatched requests and discards output after downstream disconnect. A December 18 real short stream settled in 2.264 seconds. That observation did not test upstream abort or native T3 Stop. Queued cancellation should do no work and cancellation observed before dispatch should skip inference after safe preparation.

Installed LM Studio 0.4.31 was checked read-only. [TypeScript](https://lmstudio.ai/docs/typescript/llm-prediction/cancelling-predictions) and [Python](https://lmstudio.ai/docs/python/llm-prediction/cancelling-predictions) support request-local prediction cancellation. The [SDK investigation](idle-identity-evidence.md) distinguishes sending cancel, receiving a matching terminal stop reason and observing idle. No documented request-specific cancellation endpoint was found for the existing [HTTP route](https://lmstudio.ai/docs/developer/openai-compat). [Historical server reports](https://github.com/lmstudio-ai/lmstudio-bug-tracker/issues/108) suggest disconnect may interrupt generation after prefill. Current behavior remains unverified.

Reuse the [R03 harness](r03-cancellation-harness.md) first. Prefer qualifying request-specific upstream HTTP disconnect while preserving raw JSON, SSE, reasoning and tool IDs. Closing the socket loses the normal terminal channel. Require reliable request termination evidence plus fresh same-instance idle and zero queued backend work before advancing FIFO. Test the race where idle precedes admission. Never infer completion from EOF, silence, timeout or an isolated idle snapshot. Choose existing drain behavior **before** abort for unqualified paths. After an ambiguous abort retain the gate and fail closed. Never replay, unload to cancel, cancel unrelated work or silently switch transports. Investigate native prediction channels only if needed, with separate parity review. Keep backend logic outside the agent CLI.

## Implementation and acceptance order

1. **Offline first.** Freeze independent fixtures and a versioned state/JSON contract. Reproduce the three pilot project failures, masked receipts and T62 registration conflict. Cover malformed plans, conditional edits, ignored and generated files, protected paths, overlapping sequential changes, stale IDs, crash recovery, simultaneous activation, approvals, late wakes, cancellation, resume, missing evidence, correction limits, overruns and independent acceptance. Keep earlier release tests unchanged.
2. Build the Rust CLI against cached dependencies, then pinned alpha roles, renderer and explicit installer migration. Test compatibility entry points, hashes, ownership, preview, conflict handling, backup, upgrade from v2.7 and exact rollback. Run formatting, strict Clippy, workspace and integration tests, isolated platform tests and Git whitespace checks. No live configuration changes during a batch.
3. **Separately approved disposable pilot.** Compare v2.7 with Alpha on matched single-task, sequential, correction, blocked and ignored-artifact workloads. Include real native asynchronous Coordinator delegation, settlement, compaction/resume and reference-only wake. Compare compact JSON, pretty JSON and equivalent human output with actual local tokenizers. Measure interpretation accuracy, correctness, end-to-end time, startup, redundant reads, tool and inference counts, corrections, user interventions, acceptance delay and profile transitions separately from initial loads and same-profile reloads. Repeat warm trials and distinguish cold runs. Preserve failures and report unmeasured data. Require no safety or correctness regression before rollout.
4. **Separately approved backend experiment.** Compare normal long generation with cancellation before headers, during prefill, reasoning and visible tokens, nonstreaming, native T3 Stop, repeated stops and queued follow-ups. Measure request stop, upstream abort, termination, backend queue and idle, next prompt start, same-profile reuse and profile switching. Test ambiguous failures offline. Enable only qualified cases. This experiment can proceed independently of agent CLI development.
5. **Explicit rollout only after review.** Verify every existing pilot project attempt and descendant is settled. Compact the existing Architect context through native /compact **before switching versions**. Preserve project decisions and pending objectives. Apply the reviewed managed upgrade, verify installed hashes and CLI, reload through the native skill tool and confirm the actual new schema before work. Keep rollback ready. Do not infer deployment, live-test or dependency-install permission from this plan.
