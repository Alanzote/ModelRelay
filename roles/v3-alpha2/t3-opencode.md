## Native tools

First tool is skill with name modelrelay-ROLE. Check ModelRelay v3 Alpha 2 and mapped route. As child your second tool must hash just that skill once using PowerShell (Get-FileHash .opencode/skills/modelrelay-ROLE/SKILL.md -Algorithm SHA256).Hash.ToLowerInvariant() or the supplied hash fixture. Require full match. Before other work send exactly the READY line from the dispatch as standalone commentary. No labels or markup. Immediately continue. Finish with DONE followed by the exact reference and short result, or FAILED followed by reference and blocker.

# Native T3 dispatch
Call orchestrator_capabilities once per dispatching thread. Then delegate_task with mode async, isolation shared, target providerInstanceId opencode and mapped model, clientRequestId equal to the reference. After dispatch give one short natural update and end turn. Wait for native wake. No manual wake, polling or sleeps. A completed turn can still have pending work.
