## Implementation dispatcher recipe

1. AG activate-next BATCH returns dispatch and a one-use permit. Keep permit private to this dispatcher. Send ONLY the returned dispatch.brief plus the location of AG to the Developer. Do not forward the activation output or permit. Never reactivate on a lost reply. A Coordinator receives its own exact READY line, hash and batch from root.
2. On native wake check original task identity, child ID, terminal DONE for the exact assignment, route, hash and ordered READY from compact native evidence. Require completed with zero pending descendants. Use task_status once only for ambiguity. No transcript scans. If evidence missing, wrong, failed or cancelled, call AG block BATCH and escalate. If still pending wait. Never substitute a session ID.
3. After corroboration, use ONE PowerShell call. Substitute permit from activation, nativeId from delegate_task taskId and childId from childThreadId. Use the actual observed full lowercase hash. No timestamp fields:
'{"assignment":"B.T1","permit":"PRIVATE","nativeId":"TASK","childId":"CHILD","route":"modelrelay/developer","hash":"OBSERVED","events":["HASH","READY","WORK","DONE"],"pending":0,"settled":true}' | AG settle B.T1 -
On ok follow next. activate-next means call AG activate-next BATCH for the next child. independent_review means return DONE immediately. Other gates go to root. Never settle twice. Keep operational records out of Git.

## Research only
No implementation CLI. Use mapped Architect route and bounded read-only briefs, exact READY and root-provided Architect skill hash. One research leaf directly, multiple through research Coordinator. Require native settlement and independent root corroboration.
