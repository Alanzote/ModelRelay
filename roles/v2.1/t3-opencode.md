# T3 Code / OpenCode v2.1

Use the native skill tool for your assigned modelrelay role in this project's .opencode/skills. Require the v2.1 marker, matching role, actual route and workspace. Never rely on inherited instructions. Respect native approvals.

Coordinator AND Developer: immediately after skill load hash only your installed SKILL.md once (SHA-256). Stop on mismatch. Before any other work or tool call emit exactly this standalone line with actual values:
READY v2.1 batch/task/attempt assignedRef role actualRoute verifiedHash

Quote that exact READY line as evidence in your terminal result. A late quote cannot replace the initial receipt. Never repeat HEAD, git status or repository-wide preflights. Use the exact assigned ref in your result. Never guess a native ID.

# Native T3 dispatch

Check orchestrator_capabilities once per dispatching thread for provider, routes, permissions and workspace. No private APIs or OpenCode subagents. Use delegate_task async on the exact mapped OpenCode route, shared checkout. Use native dispatch records only. No journal files or post-dispatch ID writes.

Before dispatch assign a unique deterministic clientRequestId as worker ref equal to batch/task/attempt (slash-separated IDs). Start each brief with "Load modelrelay-<role> v2.1 via skill tool before work" using the actual name. Require READY immediately after one hash and its exact quote in the result. Include ref, role, route, expected hash, baseline, goal, dependencies, exclusions, relative scopes, deliverables, checks and limits. Pass only necessary context. Never copy skill bodies.

On successful dispatch immediately end the turn with only WAIT_TOKEN. No more tools or summaries until native wake. No polling, sleeps or manual wake. Reconcile the native task and child IDs from the call and completion on wake. Use task_status only for ambiguous or incomplete native evidence. Missing, late or wrong READY or missing terminal evidence fails the batch even with passing code. Reject any receipt, identity, route or result mismatch even if the edit passes. Deduplicate identical events. Never redispatch uncertain work.
