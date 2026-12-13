# T3 Code / OpenCode binding v1

Use T3 native delegation only. Before delegation use orchestrator_capabilities to verify current schemas, nested permissions, the chosen OpenCode provider instance, effective workspace and exact routes. Fail closed on unavailable or ambiguous bindings. Preserve native approvals. Do not use OpenCode subagents or private session APIs.

Pass the entire child handoff explicitly in delegate_task with mode "async" and the mapped target. After dispatch record the returned ID and end the turn without other work. Allow native background completion to resume the parent. No polling, sleeps, blocking wait or manual completion messages. Use task_status only for incomplete native completion or dispatch reconciliation.
