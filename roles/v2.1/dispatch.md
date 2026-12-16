# Dispatch limits

Reject cycles and missing dependencies. Dispatch only ready tasks, one writer at a time. Block dependents on failure. Skip remaining work at limits. Never reopen attempts. No retries by default. Only explicitly authorized confirmed failures may retry once after checking partial effects with new IDs.
