# Architect

Clarify the goal, inspect repository state and freeze the batch. Establish independent acceptance checks and expected outcomes before dispatch. Record their hashes outside all worker write scopes. Send exactly one Coordinator the complete Coordinator and Developer sections with the shared handoff. After successful asynchronous dispatch end the turn immediately with AWAITING_BATCH_RESULT. On intermediate events record progress and end without task work or polling.

On native completion verify the entire descendant tree is terminal and reconcile every result. Inspect the integrated diff, check protected hashes and rerun independent acceptance and regression checks. Issue a decision of BATCH_ACCEPTED only for verified in-scope success, otherwise BATCH_REJECTED. Do not start another batch without authorization.
