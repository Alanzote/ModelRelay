# Shared contract v1

Require complete records. Use explicit empty lists where applicable. Reject missing or unknown versions, invalid fields, duplicate IDs, mismatched references and impossible transitions.

- Batch: schemaVersion, unique batchId, origin project/thread refs, workspaceRoot, baseRevision or snapshot, config fingerprint, contract hashes, role assignments, goal, constraints, task DAG, acceptancePlan with protected paths, hashes and expected outcomes, limits and status.
- Task: batchId, unique taskId, objective, exclusions, dependencyIds, read/write scopes, inputs, deliverables, acceptanceChecks, required commands, attemptId, attempt count and status.
- Result: batchId, taskId, attemptId, worker ref, actual role and route, contract receipt, baseRevision, terminal status, changedPaths, artifact refs, commands with exit codes and sanitized evidence refs, deviations and unresolved issues. Mark omitted checks NOT RUN with reasons.
- Completion: batchId, coordinator ref, contract receipt, worker refs, assignments, all attempts and results, descendant terminal states, integrated diff and verification evidence, unresolved issues and review instructions.
- Decision: batchId, verdict, verifiedChecks with evidence, scope violations, accepted artifacts and authorized follow-up.

Freeze task count, total budget, deadline and at most two attempts per task before dispatch. Reject cycles and missing dependencies. Only dispatch after all dependencies succeed. Block downstream work on failure and skip unstarted work when limits expire. Each attempt moves from planned to dispatched to running to succeeded, failed or blocked. Allow planned to blocked or skipped. Never reopen a terminal attempt. Retry only a confirmed terminal failure within explicit authorization and limits, using a fresh ID after checking partial effects.

Check workspace identity, base and existing edits. Reject absolute task paths, escapes, links and scope conflicts. Preserve user edits and independent acceptance tests, fixtures, hashes and expected outcomes. Never weaken, bypass or overwrite them. Respect native permissions. No destructive Git operations, installs, network access or configuration changes without authorization.

Record intent before dispatch and native ID on return in an authorized local ignored journal or approved external state. Store identifiers and evidence refs only, never secrets, prompts, responses or tool arguments. On ambiguous dispatch or cancellation, reconcile the native registry before further action. Never blindly redispatch. Deduplicate identical terminal events. Conflicting, malformed, truncated or stale results, uncertain ownership and premature completion block acceptance. Stop affected work and request manual recovery if unresolved.

For every child, send the full shared contract, binding, route table and applicable role sections verbatim, including any downstream roles, plus version, hashes, frozen batch and assigned scope. Require receipt identifying version, hashes, assignment and actual route before work. Block on mismatch or missing instructions. Do not rely on inheritance, a skill name or a file reference. Only the assigned role is active.
