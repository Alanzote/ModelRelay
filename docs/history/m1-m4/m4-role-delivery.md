# M4 role delivery · 2026-12-13

**Standalone OpenCode delivered the complete v1 instructions through the Rust proxy.** The model and lifecycle service were simulated. No T3 child was started by this test. Native T3 role binding, instruction compliance and recovery behavior remain open.

## Versioned bundle

The sizes and digest below describe the original qualification. For new batches use the [revised Coordinator bundle and manifest pin](m4-restrictions.md#reviewed-role-bundle).

The [shared contract](../roles/v1/shared.md) defines batch, task, result, completion and decision records. Generic [Architect](../roles/v1/architect.md), [Coordinator](../roles/v1/coordinator.md) and [Developer](../roles/v1/developer.md) sources contain the role responsibilities. The [binding](../roles/v1/t3-opencode.md) and [route table](../roles/v1/routes.json) supply the platform-specific instructions.

| Active skill | OpenCode model | Additional sections for explicit handoff | Size in bytes |
| --- | --- | --- | ---: |
| modelrelay-architect | modelrelay/qwen-architect | Coordinator and Developer | 6359 |
| modelrelay-coordinator | modelrelay/qwen-developer | Developer | 5531 |
| modelrelay-developer | modelrelay/qwen-developer | None | 4682 |

Run the [renderer](../tools/render_roles.py) from the repository root with an existing parent and a new destination, for example `python -B tools/render_roles.py local/role-review-v1`. It writes three skill directories and a manifest. This is staging only. Keep live configuration outside the staging directory. Discard an incomplete output and use a fresh destination after investigating the cause.

The manifest records input and output SHA-256 digests. The reviewed manifest digest is `0d0879975691e1ec768dc1ad6b5c4644ca5dae6d9a6b60b6fd45d8771ba16ed5`. Protect the expected digest independently of the staged files. The renderer rejects altered inputs, including changed role mappings, before creating a destination. Review source and pin changes together. The manifest is not a signature or proof of a child's receipt.

## Independent evidence

The [release checks](../tests/role_contracts.py) verified repeatable bytes, exact mappings, included and excluded sections, preserved existing files and rejection of stale, missing, unexpected or linked inputs. The [delivery check](../tests/opencode_roles.py) rendered all three skills under a disposable project's `.opencode/skills`. OpenCode 2.5.1 used a temporary provider pointing at the real Rust CLI and dedicated qualification plugin. The plugin connected only to a private HTTP and WebSocket peer.

Four standalone sessions ran in order through one proxy. Architect, Coordinator, Developer and Architect each made one streamed request and a follow-up after the native skill tool executed. The peer required the requested profile context, current resident identifier, high effort, output limit 32768 and the complete role body within the matching tool result. Frontmatter and outer whitespace were excluded from the body comparison. The marker-only check from the [earlier experiment](m4-opencode.md) would not have established this result.

The proxy recorded eight completed requests, one startup, two transitions, five reuses, zero same-profile reloads and zero failed exchanges. The peer recorded one native session, three loads and two unloads. The eight-admission ceiling closed the gate as intended. Coordinator and Developer shared one resident while receiving distinct instructions. Separate negative checks rejected truncated content, an unrelated call ID, a different role body and stale or non-tool messages.

## Remaining pilot gates

- **I04 and I05.** Verify the T3-managed OpenCode instance, project scope and both model IDs. Require explicit delivery to native children. The synthetic peer chose the skill and returned a scripted answer. The test cannot establish that a real model will select or obey the role.
- **O01 and O02.** Measure actual asynchronous wake-up and nested completion. Four standalone invocations are not evidence of native delegation.
- **O03 and O04.** Exercise uncertain dispatch, duplicate completion, cycles, blocked dependencies and protected test drift in a disposable pilot. The contracts describe required decisions. The renderer does not enforce runtime behavior.
- **W01.** Freeze independent tests and their digests before dispatch. Use an authorized disposable repository. Preserve the global provider, existing proxy and [M3 terminal block](m3-live-routing.md).
