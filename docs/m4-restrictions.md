# M4 Coordinator tool restrictions · 2026-12-13

**Standalone read denial passed. T3-managed enforcement is unverified.** The [third nested qualification](m4-nested.md#third-read-only-run) exposed a conflict between checking artifacts and an assignment that reserved those checks for the parent.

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

## Next qualification

1. First establish an isolated, supported T3 configuration boundary. Use a disposable project and synthetic responder. Do not change global settings or infer isolation from the role name. Coordinator and Developer share a route.
2. Confirm that the intended acknowledgement and native capabilities and dispatch tools remain usable. Check that an unrelated shell command, read, search and history lookup are denied. Use disposable targets only. Stop if the effective permissions cannot be established.
3. For a fresh approved nested run, explicitly select evidence-only mode. Supply the checked workspace state, dependencies, exact worker references, evidence requirements and limits. Use native dispatch and terminal events as the journal. The Coordinator must leave parent checks pending. The parent independently checks actual delivery, activity, challenges, hashes and results. Keep one attempt per assignment, 32 admissions and time for the closing Architect check.

No managed child policy was installed or exercised in this offline investigation. No LM Studio requests were sent.
