# OpenCode & T3 Code Platform Integration

ModelRelay preserves native OpenCode and T3 Code behavior—it never implements a second agent runtime, host-side orchestration engine, or private T3 session API. All OpenCode and T3 Code schemas live exclusively inside dedicated SHA-256-pinned plugins (`modelrelay plugins`) built on [`crates/modelrelay-plugin-sdk`](../crates/modelrelay-plugin-sdk/) rather than core crates.

## OpenCode (Agentic Platform — `plugins/opencode-provider`)

All OpenCode-specific configuration lives in the independently built [`plugins/opencode-provider`](../plugins/opencode-provider/) plugin (`kind: "provider"`, `id: "opencode"`):

1. **Provider fragment (`providers.modelrelay`)** publishes one model per configured route at `http://127.0.0.1:1236/v1` by default (`@opencode/ai/providers/openai-compatible`, `reasoning_effort: "high"`, `reasoningField: "reasoning_content"`, tools + text/image input).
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

### Model limits

Provider plans, installs and updates read the verified `config/relay.json` beside the CLI. Each route ID becomes a model alias. Its referenced profile supplies `limit.context`, the route's `output_cap` supplies `limit.output`, and optional `input_limit` supplies `limit.input`. Both route limits must be positive and no larger than the profile context. Omitting `input_limit` leaves OpenCode's input limit unset, including on update. This client budget does not resize backend context or enforce a proxy input cap.

For example, with a 131,072-token Developer profile, set its route to

```json
{"id": "developer", "profile": "developer", "input_limit": 114688, "output_cap": 16384}
```

Between batches, review the new preset and its `config/pins.json` relay hash. Deploy the matching CLI and pinned plugin manifest and executable together. Run `modelrelay provider plan opencode --target provider` to review the resolved limits, then `modelrelay provider update opencode --target provider` and confirm with `APPLY` for an owned installation. Supply the same custom `--relay-url` on both commands if applicable. There is no automatic rewrite. MCP-only transactions, status, uninstall and rollback do not require the relay preset.

## T3 Code (Skill & Shared MCP Platform — `plugins/t3-code`)

- **Multi-capability platform plugin:** [`plugins/t3-code`](../plugins/t3-code/) (`kind: "platform"`, `id: "t3-code"`, capabilities `["skill_binding", "mcp_config"]` served over composable `serve_integration`):
  - **`skill_binding`:** Parameterizes `WORKER_MD` over `{{skills_dir}}` and `{{version}}` (rendered dynamically from `modelrelay_skills::VERSION`, e.g., `ModelRelay 0.1.0`), supports worktree skill-path fallback, and consumes `mr_plan.workflow`, `mr_status.researchRouting`, and `mr_activate_wave.assignments[].dispatch` (`isolation`, `route`, `skill`, `skillHash`, optional cloud-assist `override`, `sync_worktree`, `mode: "async"`).
  - **`mcp_config` (`McpDeliveryMode::GuidedManual`):** `modelrelay integration plan t3-code` renders the exact pinned `["<abs-path-to-modelrelay.exe>", "mcp", ...]` command, JSON snippet, and T3 Code setup steps without mutating `~/.t3/` private databases. When T3 Code owns shared `modelrelay` MCP across providers, scope `opencode` to `modelrelay provider update opencode --target provider` to avoid duplicate MCP server registration (non-blocking duplicate-MCP advisories surface in both CLI and `Settings → Integrations`).
- **Project-local skills & settings:** Install role skills via `modelrelay skills install PROJECT --binding t3-code` into `.opencode/skills/modelrelay-{architect,coordinator,developer}/SKILL.md` (earlier skill receipts upgrade and roll back cleanly), and configure portable protected paths / workspaces via `modelrelay project` (see [`docs/skills-and-agent.md`](skills-and-agent.md)).
- **Route mapping ([`crates/modelrelay-skills/templates/routes.json`](../crates/modelrelay-skills/templates/routes.json)):**
  - Implementation: Architect → `modelrelay/architect`; Coordinator & Developer → `modelrelay/developer` (unless an explicit user-authorized assignment `override` specifies an external provider/model route).
  - Research-only: Research Architect & Research Coordinator → `modelrelay/architect` (serial, read-only, no Developer).
- **Verification boundary:** Native skill instructions guide workflow discipline but are not a security sandbox; native tool permissions, protected-file checks in `modelrelay mcp`, and independent Architect diff/test verification remain mandatory.

Historical M4 compatibility, restriction, and nested-delegation evidence is archived under [`docs/history/m1-m4/`](history/m1-m4/).
