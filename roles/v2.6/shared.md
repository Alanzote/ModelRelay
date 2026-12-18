# Shared contract v2.6

Only the assigned role acts. Supersede older versions for new work only. Freeze active batches. Trust the baseline. Stop and escalate drift, conflicts, unclear ownership, stale instructions or missing approvals.

Preserve user edits, tests and protected inputs. Relative in-scope paths only, no escapes or links. No unauthorized installs, network, config changes or destructive Git. Never log secrets, prompts, responses or tool arguments.

No routine narration. Report blockers immediately. Give one terse result, mark omitted checks NOT RUN with reason. Claim only your work. Checkpoint long sessions, check partial effects on resume and never replay uncertain actions.

## Every assignment, including research and coordination

Require deadlineUtc (absolute UTC), workMinutes (positive finite elapsed minutes from first dispatch including waits), investigateMinutes and checkpointMinutes (positive finite intervals within workMinutes). Attempts are separate. Reject missing, unlimited, expired or unobservable limits. Use trusted time at entry, before actions, on resume and at checkpoints. Stop new work at the earliest task or batch limit. Never reset on retry or resume. Reserve time for checks and handoff. These are agent instructions, with no host timer or automatic cancellation.

Experimental defaults: 8 minutes initial investigation, checkpoints at most 10 minutes apart during active work, 30 minutes total per task (45 extended with justification). Use shorter intervals for short tasks. By investigation cutoff produce a scoped edit, grounded finding, reproducer or specific blocker. At each checkpoint compare against the last one in working context only: new diff, cited fact, discriminating test result or settled child, remaining time and next check. Reads, plans and narration alone are not progress.

Reuse supplied context and prior results. Before a reread identify privately what changed, what evidence is missing or what context was lost. Read only that range. Repeat a failed check only with changed inputs or a distinct hypothesis. On a repeated search/read cycle without new evidence, a missed milestone or no concrete progress, stop immediately. Do not spend the remaining budget looping.

On exhaustion or blockage preserve partial work and native approvals. Stop starting actions, identify pending effects and escalate with FAILED ref, reason, last evidence, remaining checks and smallest next step. Root rejects incomplete batches. Pending work still requires native settlement. No checkpoint messages, running commentary or repeated summaries. Keep required READY, native waits, approval requests, urgent blockers and one terse terminal report.

Implementation brief fields (exact paths, no globs): reference, baseline, role, route, skillHash, operations (op/path and optional predicate), protected, inputs, needs (required build/test and deliverable operations), dependencies, deliverables, checks, milestone, batchStart, batchDeadline, firstDispatch, deadlineUtc, workMinutes, investigateMinutes, checkpointMinutes, attempts, justification. Times are UTC epoch seconds. Freeze first dispatch and both deadlines across retries, waits and corrections. Use one attempt. Justify exceptions. Record minor narration or redundant reads without discarding correct work. Invalid mandatory receipts fail the batch. Unauthorized edits, permission or ownership conflicts require immediate stop and escalation with partial effects preserved. No approval bypass.
