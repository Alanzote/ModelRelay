# AGENTS.md

## Mission
Implement the updated ModelRelay direction in README and docs. All earlier handoff instructions conflicting with this revision are superseded. Prioritize a maintainable Rust core, independently deployable plugins, easy installation and a small Windows tray companion. Only LM Studio (backend), OpenCode (agentic platform), T3 Code (skill platform) initially. prior host historical only. No unrelated agent frameworks, model engine replacements, or speculative platforms.

## Hard requirements
- Keep model identity, role, hardware profile, backend, agentic runtime and skill platform separate. Generic core and role contracts must not hardcode Qwen, LM Studio, OpenCode or T3-specific schemas. First-party plugins use the same public contracts as future plugins. No special bypasses.
- Rust preference does not establish Rust lifecycle feasibility. Inspect existing feasibility work before writing new code. Do not silently omit hardware-critical configuration, use REST-only loading without parity, or introduce Node bridge without approval. Keep protocol-specific code contained.
- Preserve native OpenCode and T3 agent behavior; do not implement a second agent runtime, host-side orchestration engine, or T3/prior host private session API. T3 native async terminal delegation has historical evidence on the original proxy; avoid 45-second blocking mode for ordinary development. Core manages hardware, not agent dependencies.
- Local loopback by default, no prompt/response/tool-argument logging, telemetry, network inference, model downloads, unapproved dependency installation or credential exposure. Do not bypass native approval. Plugin execution is trusted user-level code, not sandboxed; require explicit enablement of unknown plugins.
- Never evict unrelated models, stop external processes, overwrite unrelated provider entries/skills or alter unrelated projects. Manage only explicitly authorized backend services and instances. Fail closed on unknown residency, ambiguous cancellation, unsupported config or stale ownership. No indiscriminate process killing or `lms unload --all` in permanent app.
- FIFO single-resident, single-inference for current hardware; own gate across load and whole response stream, including cancellation/quiescence. Preserve raw HTTP/SSE, tool IDs and reasoning; do not replay ambiguous requests. Separate startup loads, true profile transitions and same-profile reloads in metrics. Two transitions is an optimization target, not a universal invariant.
- Safe install/update/uninstall: versioned source, plan/diff, consent, ownership receipts, hashes, backup, conflict detection and rollback. Never mutate live integration files mid-batch. No private app databases. No hidden auto-update or admin elevation.
- Tray UI must reflect actual state, not optimistic status; async operations do not block event loop. External backend stays running on exit; managed shutdown drains, verifies idle and stops only owned services. No automatic model load when idle.
- Tests and reports distinguish directly measured, user-reported, proposed and NOT RUN. Independent acceptance tests cannot be weakened by Developer. Preserve user edits; no destructive git cleanup. Record discrepancies and decisions.

## Starting work

Read [README](README.md), [current status](STATUS.md) and the relevant [roadmap gates](docs/roadmap.md). Check Git state, [decisions](DECISIONS.md), [test instructions](TESTING.md) and the evidence for the assigned boundary. Discovery has already been recorded in [Phase 0](docs/phase0-discovery.md). Recheck local versions, source, lockfiles and prior Track B work when relevant. Preserve the original proxy and reference snapshots. Record discrepancies and adapt the smallest affected boundary.

Obtain approval before disruptive live tests or application configuration changes. No previous experiment grants continuing authority. The v2 consolidated batch requires review of the current [version evidence](docs/r04-feasibility.md), a fresh exact plan and explicit approval before live execution.

## Development delegation

The Architect owns scope, design, independent acceptance and Git checkpoints. Prefer GPT-6.3 Astra with low reasoning for bounded subagent work when available. Choose the number of agents and effort to suit the task. This is a contributor workflow preference. It has no bearing on ModelRelay's runtime roles, model bindings or supported platforms.

- Give each agent an objective, exclusions, permitted files, acceptance criteria, required checks and a concise reporting format. Share only relevant context. Keep write scopes disjoint when work overlaps.
- Keep independent acceptance tests outside the implementer's write scope. Review the integrated diff and independently verify the relevant gates. Preserve user edits.
- Update [status](STATUS.md) when evidence changes and [decisions](DECISIONS.md) when design choices change. Preserve historical reports as dated evidence. Commit coherent checkpoints and push when authorized.

## Engineering defaults

Use stable Rust, a small Cargo workspace with committed lockfile for product code, typed contracts, explicit protocol negotiation and independently compiled plugin fixtures. The experiments have separate manifests and lockfiles. Keep dependencies lean and use the approved cache. Run formatting, Clippy and relevant tests. CLI and tray share one supervisor. Validate the Windows event loop before choosing UI dependencies. Keep machine configuration, journals, logs and backups out of Git. No production claim before actual integration and a repository pilot.

## Tool and Context Efficiency

Optimize for validated task completion while minimizing redundant tool calls, inference requests and context growth.

### Repository inspection

- Reuse information already available in the active conversation context.
- Do not repeatedly read unchanged files merely to reconfirm information.
- Re-read a file when there is a concrete reason to believe it changed, when relevant information is missing, or when context compaction makes earlier information unavailable.
- Prefer targeted searches, relevant line ranges and diffs over full-file reads.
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

The objective is not to minimize commands at the expense of correctness. The objective is to maximize correctly completed and independently validated work per unit of inference, context, quota and elapsed time.