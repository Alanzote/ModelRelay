## Implementation dispatcher recipe

1. Implementation Coordinator only, query AG capacity once before dispatch. Set N to 1 unless verified is true, maxConcurrentInference >= 2, recommendedParallelTasks >= 2 and the Developer route supports unified KV with at least two slots. Then set N to 2. Keep maxConcurrentWriters == 1. Root direct assignments always use N = 1.
2. Run AG activate-next BATCH --max-slots N. Only if N = 2 and canPair is true, reserve the second assignment with that same command before launching either child. Dispatch only independent same-profile tasks with satisfied dependencies, either two readOnly workers or one writer and one readOnly worker. Serialize all writers, dependencies and different routes. Start the reader first in mixed waves. Do not refill a wave until every sibling settles.
3. For each assignment keep its one-use permit private, mapped to its reference and native IDs. Send ONLY dispatch.brief and the AG location to that Developer. Never retry an ambiguous activation. A Coordinator receives its exact READY line, hash and batch from root.
4. On each native wake corroborate exact task, child, completed status and terminal DONE REF. Use task_status once only for ambiguous completion or descendant settlement. If pending, wait. A writer deferring edits for a reader may resume in its original thread after confirmed reader settlement. Never replace it or treat deferral as completion. On conflicting, failed, cancelled or missing evidence preserve sibling work, call AG block BATCH and escalate.
5. Independently settle each completed assignment once using its own private permit, delegate_task taskId, childThreadId and observed full lowercase hash.
AG settle B.T1 --permit PRIVATE --native TASK --child CHILD --hash OBSERVED
Wait for any remaining worker. When all settle follow next. For activate-next repeat step 2 with the same N. For independent_review return DONE to root. Escalate all other gates. Keep operational records out of Git.

## Research only
No implementation CLI. Use mapped Architect route and bounded read-only briefs, exact READY and root-provided Architect skill hash. One research leaf directly, multiple through research Coordinator. Require native settlement and independent root corroboration.
