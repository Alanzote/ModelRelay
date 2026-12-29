# Project Skills & MCP Workflow

ModelRelay separates platform-agnostic role contracts ([`crates/modelrelay-skills/templates/`](../crates/modelrelay-skills/templates/) compiled into [`crates/modelrelay-skills`](../crates/modelrelay-skills/src/lib.rs)) from platform bindings (`skill_binding`/`platform` plugins such as `t3-code`) and skill directory layouts (`provider` plugins such as `opencode`), and exposes all batch workflow operations through a strict stdio MCP server (`modelrelay mcp`, implemented in [`crates/modelrelay-mcp`](../crates/modelrelay-mcp/)).

## Pluggable skills (`modelrelay skills`)

```powershell
# Read-only preview and status (surfaces active-batch guard status)
modelrelay skills plan C:\Path\To\Project --binding t3-code
modelrelay skills status C:\Path\To\Project

# Apply changes (idle project, between closed batches; type APPLY to confirm, or 2-click confirm in Projects UI)
modelrelay skills install C:\Path\To\Project --binding t3-code
modelrelay skills update C:\Path\To\Project --binding t3-code
modelrelay skills rollback C:\Path\To\Project
modelrelay skills uninstall C:\Path\To\Project
```

Safety guarantees:
- **Explicit plugin pinning:** Both the `provider` plugin (`skills_layout`) and `skill_binding`/`platform` plugin (`binding`) must be explicitly enabled and SHA-256 pinned in `plugins/pins.json`. Pass `--provider <ID>` if multiple layout plugins are enabled, and `--plugins-dir <DIR>` to override the default `<modelrelay-dir>/plugins`.
- **Fail-closed active-batch guard (`modelrelay-ops`):** `plan` and `status` inspect the project's external batch store (resolving linked worktrees to the common main repo) and surface active or unreadable batches; all write transactions (`install`, `update`, `uninstall`, `rollback`) fail closed whenever an unclosed or corrupt/unverified batch exists.
- **Ownership external to the project:** receipts (`receipt.json`, recording `binding`, `provider`, `skills_dir`, and SHA-256 hashes) and in-flight journals (`pending.json`) live under `<modelrelay-dir>/skill-state/<project-hash>/`, never inside the target Git repository. Existing valid receipts upgrade cleanly via `modelrelay skills update` and roll back byte-identically.
- **No adoption & drift protection:** `install` refuses pre-existing files; `update`, `uninstall`, and `rollback` compare every managed `SKILL.md` against the recorded receipt hash and refuse if modified. Unrelated skills are untouched.
- **Link & crash safety:** symlinks, junctions, and hardlinks are rejected; interrupted transactions leave `pending.json` and block further writes until resolved.

## Extensible two-layer project settings (`modelrelay project`)

Projects can declare persistent protected paths and per-role default workspaces without repeating them in every `mr_plan` call:

- **Repository layer (`<main-repo>/.modelrelay/project.json`, `schema: 1`, portable & committed):** Stores `scope.{protected, workspaces}` (with optional `roles`), plus extensible `workflow`, `checks`, `extensions`, and preserved unknown fields. UTF-8 BOMs are stripped safely on read, and `.modelrelay/*` is implicitly protected from worker edits.
- **Machine-local override (`<install-dir>/project-state/<repo-key>/local.json`, outside Git):** Merges additively over repository settings with backups outside Git, symlink/reparse rejection, overlap refusal, and fail-closed `BatchGuard` enforcement.

Manage settings uniformly through three batch-guarded surfaces:
```powershell
modelrelay project status C:\Path\To\Project
modelrelay project add-protected assets --project C:\Path\To\Project
modelrelay project add-workspace build --kind generated --roles developer --project C:\Path\To\Project
modelrelay project remove-workspace build --scope local --project C:\Path\To\Project
```
The same engine powers the Tray UI **Projects → Settings…** editor and approval-gated Architect MCP actions (`mr_plan` `action: "propose_project_settings"` / `"apply_project_settings"` requiring exact `proposal_hash`, `user_approved: true`, `reason`, and an idle `BatchGuard`).

## Typed MCP server (`modelrelay mcp`)

`modelrelay mcp [--role architect|coordinator|developer] [--relay-url http://127.0.0.1:1236]` exposes a strict JSON-RPC 2.0 stdio server (zero non-JSON stdout; diagnostics to stderr only). It runs as an isolated child process independent of the background hardware operator daemon, synchronizes via the OS-locked external store (`current.json`, resolved to the common main repository across linked Git worktrees), and queries relay capacity strictly over loopback `GET /status` (failing closed to `1`).

### Static 7-tool surface

| Tool | Purpose |
| --- | --- |
| `mr_status` | Store readiness (`none` or active/closed batch summary), loopback relay `capacity`, top-level `roleRoutes`, effective `projectSettings` (+ `detectedIgnoredDirs`), and optional read-only `researchRouting` (`research_tasks`, `research_override`). |
| `mr_plan` | Validate (`validate_only: true`) or freeze a typed batch `plan` (inline or via `plan_file`, auto-merging `projectSettings.scope`, supporting per-task cloud-assist `override` and `prefer_direct`), returning deterministic `workflow` (`next: "delegate_coordinator"` on coordinated multi-task batches), `undeclared_ignored_dirs` warnings, and validate-all multi-blocker diagnostics; also handles approval-gated `propose_project_settings` / `apply_project_settings`. |
| `mr_activate_wave` | Pre-validates `skill_hash`/`route`/`isolation`/`permit_dir` before reserving; enforces fail-closed `coordinator_required` on coordinated multi-task batches when called directly by Architect; unlocks `maxConcurrentWriters: 2` for disjoint writers in `isolation: "worktree"` on verified `max_parallel >= 2` (sharing gitignored `generated` workspaces cleanly); emits enriched `dispatch` (`role`, `skill`, `skillHash`, `route`, `isolation`, optional `override`, `syncWorktreeRequired`, `brief`, optional `brief_file`); and supports Coordinator-owned `action: "replace_pre_ready"` to revoke a failed pre-`READY` child's permit and re-issue a fresh permit without Architect intervention. |
| `mr_submit` | Worker `submit` (`outcome`, `checks` mapping check name → numeric exit code `0` for pass, `deliverables`, `predicates`, `unchanged`), `progress` (`milestone`), `task`, `resume`, and Wave 2+ worktree `action: "sync_worktree"` (with optional `worktree` path). Preserves `42a4f72` generated-workspace sealing and `6426346` recoverable stray regular `create` handling inside worktrees. |
| `mr_settle` | Dispatcher settlement (`assignment`, `permit` or `permit_file`, `native_id`, `child_id`, `skill_hash`, optional `route`, `next: true`, and `cleanup_worktree: bool` defaulting to `false`). Atomically integrates verified worktree deliverables onto the main checkout, refuses non-destructively with `reader_active` while a `readOnly` sibling is active, auto-deletes `permit_file` on success, and never permanently blocks the batch on recoverable receipt errors. |
| `mr_review` | Compact batch/assignment review, `settledSummary`, recorded `amendments`, redacted `failedAttempts`, worktree metadata (`isolation`, `worktreePath`), and optional scoped `diff` (`diff_assignment`, `diff_filter`, `include_patches`). Redacts `permit_digest`, `before`, `after`. |
| `mr_close` | Explicit root `approve`, `accept`, `accept_settled`, `block`, `abandon`, and Architect-only `amend_scope` (appending an immutable `ScopeAmendment` for omitted file `operations` and/or `generated`/`research` `workspaces` while keeping `s.plan` frozen — either in `mode: "revalidate"` with exact `file_hashes` promoting `last_submission` straight to `submitted`/`settle`, or in `mode: "resume"` keeping the assignment `active`/`resume_developer` so the Coordinator resumes the same Developer thread). |

### Role scoping, multi-project safety & 3-role skill pinning
- **Role scoping (`--role`):** `architect` exposes all 7 tools; `coordinator` exposes `mr_status`, `mr_activate_wave` (including `replace_pre_ready`), `mr_settle`, and `mr_close` (`action: "block"` only); `developer` exposes `mr_status` and `mr_submit` (including `sync_worktree`). Unauthorized calls fail closed with `code: "role_denied"`.
- **Multi-project & worktree roots:** Pass explicit `project` (or `worktree` on `mr_submit`) whenever multiple MCP workspace roots or linked Git worktrees are active. Main checkout `P` and linked worktrees `W1`/`W2` share one common external store keyed by canonical `P`.
- **Verified 3-role skill receipt lookup:** `detect_installed_skills` verifies `architect`, `coordinator`, and `developer` `SKILL.md` files on disk against `<exe_dir>/skill-state/<hash(P)>/receipt.json`. `mr_activate_wave` auto-pins the verified Developer hash and rejects wrong-role hashes (e.g., Coordinator's hash) before reserving work.
- **State location:** External store lives under `MODELRELAY_AGENT_HOME` (or `%TEMP%\ModelRelay\batches`), keyed by canonical common Git repo root, protected by `owner.lock`, atomic write-and-rename, and binding checksum (`schema: 1`). Legacy `agent-v3` stores can be migrated non-destructively via `tools/migrate_agent_v3_store.py`.
