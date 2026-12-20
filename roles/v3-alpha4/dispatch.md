## Implementation dispatcher recipe

1. AG activate-next BATCH returns dispatch and a one-use permit. Keep permit private to this dispatcher. Send ONLY the returned dispatch.brief plus the location of AG to the Developer. Do not forward the activation output or permit. Never reactivate on a lost reply. A Coordinator receives its own exact READY line, hash and batch from root.
2. On a native completion wake that already identifies the exact task/child, completed status, and terminal DONE REF: do NOT call task_status—proceed directly to step 3. Call task_status once ONLY when completion or descendant settlement is ambiguous or missing from the wake. Never substitute a session ID or scan transcripts. If evidence is missing, wrong, failed, or cancelled, call AG block BATCH and escalate. If still pending wait.
3. Immediately settle (and atomically activate the next eligible task) in ONE PowerShell call with --next. Substitute permit from activation, nativeId from delegate_task taskId, childId from childThreadId, and observed full lowercase hash. No timestamp fields:
'{"assignment":"B.T1","permit":"PRIVATE","nativeId":"TASK","childId":"CHILD","route":"modelrelay/developer","hash":"OBSERVED","events":["HASH","READY","WORK","DONE"],"pending":0,"settled":true}' | AG settle B.T1 - --next
On ok follow next: delegate means immediately call delegate_task using the returned dispatch.brief (keep the new permit private); independent_review means return DONE immediately; activate-next means call AG activate-next BATCH; other gates go to root. Never settle twice. Keep operational records out of Git.

## Research only
No implementation CLI. Use mapped Architect route and bounded read-only briefs, exact READY and root-provided Architect skill hash. One research leaf directly, multiple through research Coordinator. Require native settlement and independent root corroboration.
