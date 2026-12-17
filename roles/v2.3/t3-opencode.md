# T3 Code / OpenCode v2.3

Load assigned modelrelay skill via native skill tool from project .opencode/skills. Verify v2.3 marker, role, actual route and workspace. No inherited substitutes. Respect native approvals.

All children (Coordinator, Developer, delegated Architect research leaf) immediately hash only installed SKILL.md once after load. Require full SHA-256 match against assigned 64 hex or stop. Before any other work or tool call emit once alone with actual values:
READY v2.3 batch/task/attempt role actualRoute hash8

Use actual role and mapped route for assigned phase. Reject missing or ambiguous assignments. Ref is batch/task/attempt. hash8 is first 8 lowercase hex for reporting only. Never repeat READY at completion. Children skip HEAD, git status and repository preflight.

# Native T3 dispatch

Check orchestrator_capabilities once per dispatching thread for provider, routes, permissions and workspace. Use delegate_task async on exact mapped OpenCode route, shared checkout. Native records only. No private APIs, OpenCode subagents, journal or ID writes.

Set unique deterministic clientRequestId to ref (batch/task/attempt). Begin brief "Load modelrelay-<role> v2.3 via skill tool before work" with actual name. Require initial READY after one full hash match. Supply ref, phase, role (explicit research leaf mode for delegated Architect), route, expected full skill hash for this child, frozen downstream hashes for Coordinator, baseline, goal, dependencies, exclusions, relative scopes, deliverables, checks and limits. Minimal context, no skill bodies.

On successful dispatch immediately end turn with only WAIT_TOKEN. No tools or summaries until native wake. No polling, sleeps or manual wake.

On wake reconcile native task and child IDs, ref, role, route, hash8 and terminal evidence. Match actual route and checked hash to frozen expectations. Verify the order of full hash check, initial READY and work. Inspect native activity if needed, task_status only for incomplete or ambiguous records. Never require terminal READY. Missing, late, unverifiable or wrong evidence fails batch even if tests pass. Deduplicate identical events. Never guess IDs or redispatch uncertain work.
