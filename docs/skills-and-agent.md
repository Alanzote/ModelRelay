# Project Skills & Agent Workflow (`v3.2`)

ModelRelay ships its role instructions (`modelrelay-architect`, `modelrelay-coordinator`, `modelrelay-developer`) directly inside `modelrelay.exe` and `modelrelay-agent.exe` via the shared [`contracts/skills`](../contracts/skills/lib.rs) crate, rendered at compile time from [`roles/`](../roles/).

## Embedded skills (`modelrelay skills`)

Because the current role bundle is compiled into `modelrelay.exe`, no separate Python rendering step or adjacent `skills-vX/` directory is required.

```powershell
# Read-only preview and status
modelrelay skills plan C:\Path\To\Project
modelrelay skills status C:\Path\To\Project

# Apply changes (idle project, between closed batches; type APPLY to confirm)
modelrelay skills install C:\Path\To\Project
modelrelay skills update C:\Path\To\Project
modelrelay skills rollback C:\Path\To\Project
modelrelay skills uninstall C:\Path\To\Project
```

Safety guarantees:
- **Ownership external to the project:** receipts (`receipt.json`) and in-flight journals (`pending.json`) live under `<modelrelay-dir>/skill-state/<project-hash>/`, never inside the target Git repository.
- **No adoption & drift protection:** `install` refuses pre-existing files; `update`, `uninstall`, and `rollback` compare every managed `SKILL.md` against the recorded receipt hash and refuse if modified. Unrelated skills under `.opencode/skills/` are untouched.
- **Link & crash safety:** symlinks, junctions, and hardlinks are rejected; interrupted transactions leave `pending.json` and block further writes until resolved.
- **Single source of truth:** editing any file in [`roles/`](../roles/) and rebuilding automatically updates the rendered `SKILL.md` bytes and SHA-256 digests in both `modelrelay.exe` and `modelrelay-agent.exe`.

## Installing `modelrelay-agent` on `PATH`

`modelrelay agent` manages the standalone `modelrelay-agent.exe` installation in a user `PATH` directory (default `%USERPROFILE%\.local\bin`) with a `.modelrelay.json` SHA-256 ownership receipt:

```powershell
modelrelay agent status
modelrelay agent plan
modelrelay agent install --sha256 <SOURCE_SHA256>
modelrelay agent remove --sha256 <INSTALLED_SHA256>
```

Omitting `--sha256` on `install` prints the plan and requires typing `APPLY`. The command refuses off-`PATH` directories, shadowing executables earlier on `PATH`, reparse points, hardlinks, unowned files, and drifted binaries.

## Agent contract (`modelrelay-agent`)

Run `modelrelay-agent` (`AG`) from the target project's Git root. All commands return one compact JSON object (`--human` last for pretty JSON) with `ok`, `state`, `next`, and content-free structural `detail`/`hint` fields on error. Run `modelrelay-agent help --human` for full schemas.

### Role command boundaries
- **Architect (root):** `help`, `status [BATCH]`, `plan --validate FILE`, `plan FILE`, `review BATCH|REF`, `diff REF [--unexpected|--research]`, `approve REF`, `accept BATCH`, `accept-settled BATCH`, `block BATCH`, `abandon BATCH` (plus dispatcher commands on direct single-task batches).
- **Coordinator (dispatcher):** `capacity`, `status [BATCH]`, `activate-next BATCH --max-slots 1|2 --permit-file PATH`, `settle REF --permit-file PATH ...`, `block BATCH`. Never mutates Git or closes batches.
- **Developer (worker):** `status <BATCH>`, `task REF`, `resume REF`, `progress REF MILESTONE`, `submit REF ...`. Never settles, delegates, or mutates Git history.

### Key v3.2 workflow features
- **Preflight without mutation:** `plan --validate FILE` checks plan schema, grants, and `undeclared_ignored_dirs` warnings without creating or mutating AG store state; 0-arg `status` peeks the current batch read-only.
- **Capacity-aware concurrency:** `capacity` queries the loopback relay (`maxConcurrentInference`, `recommendedParallelTasks`, `maxConcurrentWriters: 1`) and fails closed to `1` if unreachable. Multi-slot dispatch allows at most **1 writer + 1 independent read-only task** or **2 read-only tasks** on the same route.
- **Fail-closed `--permit-file PATH`:** `activate-next` writes the one-use 32-hex dispatcher permit to an external file strictly outside both the Git repo and AG store (keeping raw permits off stdout); `settle --permit-file PATH` verifies the digest and auto-deletes the file on success.
- **Partial settlement closure (`accept-settled`):** When a later task fails on a blocked batch, root can close the cleanly settled prefix (`state: "partially_accepted"`) only if every trailing task is unsubmitted/unsettled and checkout drift is zero; otherwise use `block` + `abandon`.

### State & recovery
- State lives under `MODELRELAY_AGENT_HOME` (or `%TEMP%\ModelRelay\agent-v3`), keyed by canonical repo root, protected by an OS file lock, atomic rename, and corruption checksum.
- `modelrelay-agent` validates supplied declarations and filesystem snapshots; it does not authenticate native orchestration records or replace independent Architect diff/test verification.
