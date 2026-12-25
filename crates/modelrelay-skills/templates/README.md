# Embedded Role Skill Templates (`v3.4`)

These files are compiled directly into the `modelrelay-skills` crate ([`../src/lib.rs`](../src/lib.rs)) and combined at install time with a pinned `skill_binding`-capable plugin (such as `t3-code`) via `modelrelay skills install PROJECT --binding <NAME>`.

- **`shared.md`**: Cross-role invariants (worktree vs. shared writer isolation, local-first cloud-override policy, fail-closed recovery, MCP tool role boundaries).
- **`architect.md` / `coordinator.md` / `developer.md`**: Platform-agnostic role workflow rules rendered into `modelrelay-{architect,coordinator,developer}/SKILL.md`.
- **`dispatch.md`**: Platform-agnostic wave activation, worktree/shared settlement, pre-`READY` recovery, and serial research rules appended to Architect and Coordinator skills.
- **`routes.json`**: Canonical role-to-route mapping (`architect` → `modelrelay/architect`; `coordinator` & `developer` → `modelrelay/developer`; research `architect` & `coordinator` → `modelrelay/architect`). Used in two places:
  1. Rendered into the `## Route table` section of every generated `SKILL.md`.
  2. Exposed as `roleRoutes` by `modelrelay-mcp`'s `mr_status` tool so agents know programmatically that `modelrelay-coordinator` dispatches onto `modelrelay/developer` (not a separate `modelrelay/coordinator` route).
