# AGENTS.md

## Mission
Maintain and extend ModelRelay according to [README](README.md) and the living architecture docs under [docs/](docs/README.md). Prioritize a maintainable Rust core, independently deployable plugins, safe transactional installation, and a lean desktop tray companion. First-party integrations cover LM Studio (backend), OpenCode (agentic platform), and T3 Code (skill/MCP platform). Avoid unrelated agent frameworks, inference engine replacements, or speculative platforms.

## Hard requirements
- Keep model identity, role, hardware profile, backend, agentic runtime, and skill platform separate. Generic core, ops, CLI, UI, and role contracts must not hardcode vendor, model, or platform-specific schemas. First-party plugins use the exact same public SDK contracts (`crates/modelrelay-plugin-sdk`) as third-party plugins—no special bypasses.
- Keep protocol-specific backend logic strictly inside backend plugins. Do not silently omit hardware-critical configuration or weaken config-drift verification.
- Preserve native OpenCode and T3 Code agent behavior; do not implement a second agent runtime, host-side orchestration engine, or access private application session databases. Core manages hardware and typed MCP workflow state, not agent dependencies.
- Local loopback by default (`127.0.0.1`), zero prompt/response/tool-argument/permit logging, zero telemetry, zero hidden network calls, and zero credential exposure. Do not bypass native approvals. Plugin execution is trusted user-level code (not sandboxed); require explicit SHA-256 pinning (`plugins/pins.json`) and inert discovery.
- Never evict unrelated models, stop external processes, overwrite unrelated provider entries/skills, or alter unrelated projects. Manage only explicitly authorized backend services and instances. Fail closed on unknown residency, ambiguous cancellation, unsupported config, or stale ownership. Never run indiscriminate process kills or `lms unload --all`.
- Enforce single-resident hardware management (`max_resident_profiles = 1`) with opt-in qualified same-profile concurrency (`max_parallel`), owning the gate across load, full response stream, and cancellation/quiescence verification. Preserve raw HTTP/SSE, tool IDs, reasoning, and multimodal payloads; never replay ambiguous requests.
- Safe install/update/uninstall: versioned source, plan/diff, explicit consent, ownership receipts, hashes, backups, conflict detection, symlink/hardlink refusal, and rollback. Never mutate live integration files mid-batch. Never touch private app databases, add hidden auto-update, or require admin elevation.
- Tray UI must reflect actual state (never optimistic status); async operations must not block the UI event loop. External backends stay running on exit; managed shutdown drains, verifies idle, and stops only owned services. Never auto-load a model when idle.
- Tests and reports must distinguish directly measured, user-reported, proposed, and NOT RUN. Never weaken independent acceptance tests. Preserve user edits; avoid destructive Git cleanup. Record discrepancies and architectural decisions.
- Never reference external or private repositories, target project names, workstation-specific absolute paths, usernames, hostnames, or project-specific directory layouts in tracked code, tests, fixtures, docs, `STATUS.md`, `CHANGELOG.md`, `DECISIONS.md`, or commit messages. Always use generic synthetic fixture names and anonymized descriptions when documenting bug reproductions, benchmarks, or verification evidence derived from external projects.
- Protect `main` and clean up merged PR branches: never commit or push directly to `main`. Perform all work on dedicated feature or fix side branches (one scoped branch and pull request per feature or fix, e.g., `feat/...` or `fix/...`) and merge into `main` exclusively through pull requests. Once a PR is merged (and no open stacked PRs target its branch), ensure its remote branch is deleted (automatically via repository settings / [cleanup-merged-branch.yml](.github/workflows/cleanup-merged-branch.yml), or explicitly with `--force-with-lease` against the merged PR head SHA if still present) and prune/delete the merged local branch after switching off it; never force-delete unmerged branches or discard local edits.

## Starting work

Read [README](README.md), [STATUS.md](STATUS.md), [DECISIONS.md](DECISIONS.md), [TESTING.md](TESTING.md), and the relevant guides in [docs/](docs/README.md) (including [architecture](docs/architecture.md), [plugin development](docs/plugin-development.md), [porting](docs/porting.md), and [roadmap](docs/roadmap.md)). Historical pre-`0.1.0` design notes and evidence are archived under [docs/history/](docs/history/README.md).

Obtain explicit user approval before running disruptive live GPU/backend tests, interactive desktop/tray runs against a live session, or modifying local application configurations.

## Development delegation

When delegating bounded work to subagents:

- Give each agent an objective, exclusions, permitted files, acceptance criteria, required checks, and a concise reporting format. Share only relevant context and keep write scopes disjoint when work overlaps.
- Keep independent acceptance tests outside the implementer's write scope. Review the integrated diff and independently verify the relevant gates. Preserve user edits.
- For user-visible feature/fix PRs, add a fragment file under `docs/changelog.d/<slug>.<added|changed|fixed|deprecated|removed|security>.md` instead of editing [CHANGELOG.md](CHANGELOG.md) directly, and record routine PR verification in the PR description and CI. Reserve [STATUS.md](STATUS.md) for releases, live hardware/GPU qualifications, and major milestone sign-offs (preserving historical dated evidence), update [DECISIONS.md](DECISIONS.md) when architectural choices change, and roll up + clean `docs/changelog.d/` on every release via `python -B tools/version.py changelog <version>`.

## Engineering defaults

Use stable Rust 1.89+ (2024 edition), a virtual Cargo workspace with committed lockfiles, typed `serde` wire contracts, explicit protocol negotiation, and independently compiled plugins. Keep dependencies lean, keep `modelrelay-cli` free of GUI/tray crates, and run `python -B tools/test.py` (or `--offline` with a pre-warmed cache) covering formatting, strict Clippy (`-D warnings`), Rust tests, version checks, and offline acceptance suites. Keep machine configuration, journals, logs, and backups out of Git.

## Tool and Context Efficiency

Optimize for validated task completion while minimizing redundant tool calls, inference requests, and context growth.

### Repository inspection

- Reuse information already available in the active conversation context.
- Do not repeatedly read unchanged files merely to reconfirm information.
- Re-read a file when there is a concrete reason to believe it changed, when relevant information is missing, or when context compaction makes earlier information unavailable.
- Prefer targeted searches, relevant line ranges, and diffs over full-file reads.
- Treat unchanged requirements documents and architectural contracts as authoritative once they have been inspected.

### Tool execution

- Group related independent read-only operations into a single tool invocation where practical.
- Avoid repeating commands when neither repository state nor diagnostic conditions have changed.
- Avoid unnecessary intermediate status checks.
- Execute the smallest set of commands necessary to resolve the current uncertainty.

### Validation

- Perform targeted validation after meaningful implementation milestones.
- Run comprehensive validation before declaring the task complete.
- Avoid repeating repository-wide checks after minor changes unless those changes justify them.
- Run `git diff --check` at meaningful checkpoints and during final validation, rather than automatically after every editing batch.
- Never omit required acceptance tests or safety-critical verification solely to reduce tool usage.

### Troubleshooting

- Establish explicit diagnostic hypotheses.
- Select tests that distinguish between competing explanations.
- When a fix fails, determine why it failed before attempting another speculative fix.
- Avoid broad code changes without supporting diagnostic evidence.
- Escalate unresolved uncertainty instead of repeating ineffective diagnostic loops.

### Completion

The objective is not to minimize commands at the expense of correctness. The objective is to maximize correctly completed and independently validated work per unit of inference, context, quota, and elapsed time.
