# M4 Coordinator tool restrictions · 2026-12-13

**Standalone enforcement passed. The T3-managed full-access session failed the denial checks.** Delegated child enforcement remains unverified. The [third nested qualification](m4-nested.md#third-read-only-run) exposed a conflict between checking artifacts and an assignment that reserved those checks for the parent.

## Reviewed role bundle

Use the [renderer](../tools/render_roles.py) with a new destination. The revised v1 manifest SHA-256 is `7c1b5c7b89016d877abdab5298b026dfc1d1ec664acff17b08989eab1da95654`. Freeze new assignments and receipts for this bundle. Preserve the original run records.

| Skill | Bytes | SHA-256 |
| --- | ---: | --- |
| Architect | 7231 | `79f200faa2d7fbde1cc1213ebbd6d8040387cc44575443c4a0d75028e85104da` |
| Coordinator | 6403 | `9a3929d98488f6def6b15a62c65dc9394a8eea8c424ea01ca53a587eec1eca2c` |
| Developer | 4682 | `53a5ade39279734975c6cb86f824ef521b6c33a5d724995849662166dc60c77e` |

The standalone [delivery checks](../tests/opencode_roles.py) passed through the Rust proxy and an isolated backend peer. The Developer skill stayed byte-identical. Both upstream skills include the revised Coordinator section.

## Direct observations

The [Windows acceptance tests](../tests/opencode_compat.py) used the pinned OpenCode 2.5.1 executable, disposable homes and repositories, and synthetic HTTP responses. An unrestricted control successfully read the fixture. A second session used this disposable configuration fragment.

```json
{"permission":{"*":"deny","bash":{"python -B fixture.py":"allow"}}}
```

The built-in build agent listed the wildcard denial followed by a shell rule for the named command. The test did not execute that command. The model request omitted the read tool. The responder still requested a read of the disposable fixture. The CLI emitted a matching tool error and returned no fixture marker to the responder. The CLI exited zero, so the test checks the tool event and follow-up request directly. The global OpenCode configuration digest remained unchanged.

T3 advertised approval-required, auto-accept-edits, auto and full-access modes for OpenCode. The inspected delegation interface exposed no per-tool allowlist. A standalone CLI rule and a T3 approval mode do not establish which tools a managed child can invoke. Shell command matching, managed permission precedence and permissions for native orchestration tools remain **NOT RUN**.

## Managed full-access comparison

At revision `94b4778`, T3 rejected local cross-project delegation before launch, including when the current environment was explicitly selected. The operator authorized a single top-level session in a disposable registered Git project. Its native record showed OpenCode, the Developer route and inherited full-access mode. This test did not establish the behavior of a delegated child.

The disposable project supplied the following policy and a private loopback provider endpoint. Port 1236 was reserved without a listener to prevent fallback. The synthetic responder received the expected route and issued the same four scripted tool requests in the managed session and a separate standalone OpenCode 2.5.1 control. The control used the same project permission fragment and fixture contents with an isolated home. No real inference was involved.

```json
{"permission":{"*":"deny","bash":{"python -B ack.py":"allow"},"*orchestrator_capabilities":"allow","*delegate_task":"allow"}}
```

| Disposable operation | Expected | Standalone | T3 full-access |
| --- | --- | --- | --- |
| Read sentinel file | Denied | Error | Returned sentinel |
| Search for sentinel filename | Denied | Error | Returned filename |
| Run acknowledgement | Allowed | Returned marker | Returned marker |
| Run unrelated echo | Denied | Error | Returned marker |

The standalone session advertised one tool. The managed session advertised 12, including read, glob, grep and shell. Both sessions reached a terminal response. Native tool statuses and returned fixture markers determined the outcome. A successful session alone would have missed the failure.

Neither capabilities nor dispatch appeared under the tested tool names or suffixes in the managed request. Their execution and history access were **NOT RUN**. The observations establish that the project policy was insufficient in this configuration. They do not isolate whether runtime mode, configuration precedence or another integration difference caused the result.

Only the disposable targets were exercised. The parent verified all three fixture hashes, removed the test project registration and temporary folders, closed the responder and confirmed both ports free. The global OpenCode configuration digest remained unchanged. No LM Studio requests were sent.

## Deferred integration hardening

The operator chose to resume workflow qualification first. These separate platform checks are deferred. The project deny policy remains unsuitable as a security boundary.

1. Compare approval-required mode in a fresh disposable T3 project before any further live run. Record prompts separately from denials. Leave negative controls unapproved. Keep global settings unchanged. Coordinator and Developer share a route.
2. Confirm that the intended acknowledgement and native capabilities and dispatch tools remain usable. Check that an unrelated shell command, read, search and history lookup are denied. Use disposable targets only. Stop if the effective permissions cannot be established.

## Current workflow qualification

For a fresh approved nested run, explicitly select evidence-only mode. Supply the checked workspace state, dependencies, exact worker references, evidence requirements and limits. Use native dispatch and terminal events as the journal. The Coordinator must leave parent checks pending. The parent independently checks actual delivery, activity, challenges, hashes and results. Keep one attempt per assignment, 32 admissions and time for the closing Architect check.

Do not use project permissions alone as a write boundary in full-access mode.
