# Project Skills & MCP Workflow (`v3.3`)

ModelRelay separates platform-agnostic role contracts ([`crates/modelrelay-skills/templates/`](../crates/modelrelay-skills/templates/) compiled into [`crates/modelrelay-skills`](../crates/modelrelay-skills/src/lib.rs)) from platform bindings (`skill_binding` plugins such as `t3-opencode`) and skill directory layouts (`provider` plugins such as `opencode`), and exposes all batch workflow operations through a strict stdio MCP server (`modelrelay mcp`, implemented in [`crates/modelrelay-mcp`](../crates/modelrelay-mcp/)).

## Pluggable skills (`modelrelay skills`)

```powershell
# Read-only preview and status
modelrelay skills plan C:\Path\To\Project --binding t3-opencode
modelrelay skills status C:\Path\To\Project

# Apply changes (idle project, between closed batches; type APPLY to confirm)
modelrelay skills install C:\Path\To\Project --binding t3-opencode
modelrelay skills update C:\Path\To\Project --binding t3-opencode
modelrelay skills rollback C:\Path\To\Project
modelrelay skills uninstall C:\Path\To\Project
```

Safety guarantees:
- **Explicit plugin pinning:** Both the `provider` plugin (`skills_layout`) and `skill_binding` plugin (`binding`) must be explicitly enabled and SHA-256 pinned in `plugins/pins.json`. Pass `--provider <ID>` if multiple provider plugins are enabled, and `--plugins-dir <DIR>` to override the default `<modelrelay-dir>/plugins`.
- **Ownership external to the project:** receipts (`receipt.json`, recording `binding`, `provider`, `skills_dir`, and SHA-256 hashes) and in-flight journals (`pending.json`) live under `<modelrelay-dir>/skill-state/<project-hash>/`, never inside the target Git repository. Existing `v3.2` receipts upgrade cleanly to `v3.3` and roll back byte-identically.
- **No adoption & drift protection:** `install` refuses pre-existing files; `update`, `uninstall`, and `rollback` compare every managed `SKILL.md` against the recorded receipt hash and refuse if modified. Unrelated skills are untouched.
- **Link & crash safety:** symlinks, junctions, and hardlinks are rejected; interrupted transactions leave `pending.json` and block further writes until resolved.

## Typed MCP server (`modelrelay mcp`)

`modelrelay mcp [--role architect|coordinator|developer] [--relay-url http://127.0.0.1:1236]` replaces the legacy standalone `modelrelay-agent.exe` CLI with a strict JSON-RPC 2.0 stdio server (zero non-JSON stdout; diagnostics to stderr only). It runs as an isolated child process independent of the background hardware operator daemon, synchronizes via the OS-locked external store (`current.json`), and queries relay capacity strictly over loopback `GET /status` (failing closed to `1`).

### Static 7-tool surface

| Tool | Purpose |
| --- | --- |
| `mr_status` | Store readiness (`none` or active/closed batch summary), loopback relay `capacity`, and top-level `roleRoutes` (emitted once). |
| `mr_plan` | Validate (`validate_only: true`) or freeze a typed batch `plan` object directly (full nested schema advertised in `tools/list`, no temp file), including content-free structural field diagnostics and `undeclared_ignored_dirs` warnings. |
| `mr_activate_wave` | Queries relay capacity internally, reserves 1–2 compatible tasks preserving `maxConcurrentWriters = 1`, and returns `waveSize`, `maxSlots`, `maxConcurrentWriters`, `capacityVerified`, and `assignments` (`dispatch: { role, brief }` + private `permit` or external `permitFile` when `permit_dir` is set). Permits are never placed in `dispatch.brief`, `review`, `status`, or error messages. |
| `mr_submit` | Worker `submit` (`outcome`, `checks` mapping check name → numeric exit code `0` for pass, `deliverables`, `predicates`, `unchanged`), `progress` (`milestone`), `task`, and `resume`. |
| `mr_settle` | Dispatcher settlement (`assignment`, `permit` or `permit_file`, `native_id`, `child_id`, `skill_hash`, optional `next: true` single-slot chaining). Auto-deletes `permit_file` on success and, when chaining `next: true` from a `permit_file`, writes the next assignment's permit into the same private `permit_dir`. |
| `mr_review` | Compact batch/assignment review, `settledSummary`, and optional scoped `diff` (`diff_assignment`, `diff_filter`, `include_patches`). Redacts `permit_digest`, `before`, `after`. |
| `mr_close` | Explicit root `approve`, `accept`, `accept_settled`, `block`, or `abandon` with required typed boolean attestations (`native_settled`, `scope_reviewed`, `checks_passed`, `reason`). |

### Role scoping, multi-project safety & skill pinning
- **Role scoping (`--role`):** `architect` exposes all 7 tools; `coordinator` exposes `mr_status`, `mr_activate_wave`, `mr_settle`, and `mr_close` (`action: "block"` only); `developer` exposes `mr_status` and `mr_submit`. Unauthorized calls fail closed with `code: "role_denied"`.
- **Multi-project roots:** Pass explicit `project` on tool calls whenever multiple MCP workspace roots are configured; single MCP root or `cwd` is used when unambiguous; multiple roots without `project` fail closed with `code: "project_root"`.
- **Automatic skill hash pinning:** `mr_activate_wave` reads the project's external skill receipt (written by `modelrelay skills install`) and verifies `modelrelay-developer/SKILL.md` on disk against its receipt SHA-256 without hardcoding `.opencode/skills/`. If no skill receipt exists, callers must pass explicit `skill_hash` or it fails closed with `code: "skill_not_installed"`.
- **State location:** External store lives under `MODELRELAY_AGENT_HOME` (or `%TEMP%\ModelRelay\agent-v3`), keyed by canonical Git root, protected by `owner.lock`, atomic write-and-rename, and binding checksum.
