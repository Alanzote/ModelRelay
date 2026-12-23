# OpenCode & T3 Code Platform Integration

ModelRelay preserves native OpenCode and T3 Code behavior—it never implements a second agent runtime, host-side orchestration engine, or private T3 session API. As of `v3.3`, all OpenCode and T3 Code schemas live exclusively inside dedicated pinned plugins built on [`crates/modelrelay-plugin-sdk`](../crates/modelrelay-plugin-sdk/) rather than core crates.

## OpenCode (Agentic Platform — `plugins/opencode-provider`)

All OpenCode-specific configuration lives in the independently built [`plugins/opencode-provider`](../plugins/opencode-provider/) plugin (`kind: "provider"`, `id: "opencode"`):

1. **Provider fragment (`providers.modelrelay`):** Targets `http://127.0.0.1:1236/v1` (`@opencode/ai/providers/openai-compatible`, `reasoning_effort: "high"`, `reasoningField: "reasoning_content"`, tools + text/image input) with two routes:
   - `modelrelay/architect` (`524,288` context, `32,768` output cap)
   - `modelrelay/developer` (`131,072` context, `16,384` output cap)
2. **Local stdio MCP server (`mcp.servers.modelrelay`):** Registers `{ "type": "local", "command": ["<abs-path-to-modelrelay.exe>", "mcp"] }` inside `opencode.json` (appending `["--relay-url", "<origin>"]` automatically when a non-default loopback `--relay-url` is configured), which covers all OpenCode threads inside T3 Code without ever touching T3 Code's private app database.
3. **Skill directory layout:** Supplies `.opencode/skills` to `modelrelay skills` via `skills_layout`.

Manage `opencode.json` safely with external ownership receipts, backups, drift/conflict checks, explicit `APPLY` consent, and 1-step rollback:

```powershell
modelrelay provider plan opencode
modelrelay provider install opencode
modelrelay provider status opencode
modelrelay provider update opencode
modelrelay provider rollback opencode
modelrelay provider uninstall opencode
```

Use `--target provider|mcp|all` and `--config PATH` to scope or override the target file. Unrelated providers, permissions, and other `mcp.servers.*` entries are preserved verbatim.

## T3 Code (Skill Platform — `plugins/t3-opencode-binding`)

- **Pluggable skill binding:** All T3 Code delegation instructions (`orchestrator_capabilities`, `delegate_task`, `task_status`, `childThreadId`, `providerInstanceId: "opencode"`, and sequential `skill` → SHA-256 hash → `READY` handshake) live in [`plugins/t3-opencode-binding`](../plugins/t3-opencode-binding/) (`kind: "skill_binding"`, `id: "t3-opencode"`).
- **Project-local skills:** Installed via `modelrelay skills install PROJECT --binding t3-opencode` into `.opencode/skills/modelrelay-{architect,coordinator,developer}/SKILL.md` (see [`docs/skills-and-agent.md`](skills-and-agent.md)).
- **Route mapping ([`crates/modelrelay-skills/templates/routes.json`](../crates/modelrelay-skills/templates/routes.json)):**
  - Implementation: Architect → `modelrelay/architect`; Coordinator & Developer → `modelrelay/developer`.
  - Research-only: Research Architect & Research Coordinator → `modelrelay/architect` (serial, read-only, no Developer).
- **Verification boundary:** Native skill instructions guide workflow discipline but are not a security sandbox; native tool permissions, protected-file checks in `modelrelay mcp`, and independent Architect diff/test verification remain mandatory.

Historical M4 compatibility, restriction, and nested-delegation evidence is archived under [`docs/history/m1-m4/`](history/m1-m4/).
