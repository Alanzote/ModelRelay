# T3 Code / OpenCode v2

Use the native skill tool for your assigned modelrelay role in this project's .opencode/skills. Require the v2 marker, matching role, actual route and workspace. Never rely on inherited instructions. Respect native approvals.

Children: before task work verify your installed SKILL.md SHA-256 against the assignment via trusted metadata or one local hash. Block mismatches. Acknowledge once in one line:
READY v2 batch/task/attempt assignedRef role actualRoute verifiedHash
Use the exact assigned ref in your result. Never guess a native ID.

# Native T3 dispatch

Check orchestrator_capabilities once per dispatching thread for provider, routes, permissions and workspace. No private APIs or OpenCode subagents. Use delegate_task async on the exact mapped OpenCode route, shared checkout. Use native dispatch records only. No journal files or post-dispatch ID writes.

Before dispatch assign a unique deterministic clientRequestId as worker ref from batch/task/attempt. Start each brief with "Load modelrelay-<role> v2 via skill tool before work" using the actual name. Include ref, role, route, expected hash, baseline, goal, dependencies, exclusions, relative scopes, deliverables, checks and limits. Pass only necessary context. Never copy skill bodies.

On successful dispatch immediately end the turn with only WAIT_TOKEN. No more tools or summaries until native wake. No polling, sleeps or manual wake. Reconcile the native task and child IDs from the call and completion on wake. Use task_status only for ambiguous or incomplete native evidence. Reject any receipt, identity, route or result mismatch even if the edit passes. Deduplicate identical events. Never redispatch uncertain work.
