# ModelRelay v3 Alpha offline guide

This implements the offline stages of the [approved design](v3-alpha.md). Use a trusted disposable Git root and the same Windows account, environment and executable throughout. No live service, project installation or inference is needed for these checks.

## Build and check

```powershell
cargo build --workspace --locked --offline
cargo build --locked --offline --release -p modelrelay-verify --bin modelrelay-agent
target/release/modelrelay-agent.exe help --human
python -B tests/agent3.py
python -B tests/skills3.py
```

The integration package still builds modelrelay-verify for earlier releases. Alpha adds a separate executable with no additional dependencies. Keep modelrelay-agent on the trusted PATH for all participating agents. On Windows, `python -B tools/verifier_path.py plan --agent` previews the optional user-bin helper. Install or remove only with explicit consent and the reviewed SHA-256 via `install --agent --sha256 DIGEST` or `remove --agent --sha256 DIGEST`. Preserve the previous binary externally for rollback. Do not change a running installation.

Render a new adjacent `skills-v3-alpha6` directory using `python -B tools/render_roles_v3_alpha6.py OUTPUT`. Keep `skills-v2.7` intact. A reviewed portable `modelrelay.exe` supports `skills plan --alpha PROJECT`, `skills update --alpha PROJECT` from v2.7 or earlier Alpha versions, fresh `skills install --alpha PROJECT` and `skills rollback --alpha PROJECT` for the latest reversible transaction. Writes require APPLY, idle exclusive access and unchanged owned files. The default package remains v2.7. For the pilot project follow the separate [rollout gate](v3-alpha.md#implementation-and-acceptance-order), including native context compaction before any version change.

## Contract

Run from the Git root. Commands return one compact JSON object with schema v3-alpha and ok. Exit 0 means the requested operation succeeded. Examine state and next before advancing. Exit 1 returns findings or a failure code. Blocked work can be recorded successfully. Use `--human` last for indented JSON. `help` supplies input templates. Keep all JSON inputs external, UTF-8 without a BOM and at most 1 MiB.

An example assignment for a small existing project follows. Substitute the actual full HEAD. The second task depends on the verified first change without requiring a new commit.

```json
{
  "schema":"v3-alpha",
  "batch":"B14",
  "baseline":"FULL_HEAD",
  "protected":["reference.bin"],
  "tasks":[
    {
      "id":"T1","objective":"Fix the parser",
      "operations":[{"path":"parser.cpp","op":"modify"}],
      "needs":["parser.cpp"],"dependencies":[],
      "checks":["build"],"deliverables":["parser"],
      "workspaces":[{"path":"build","kind":"generated","ops":["create","modify","delete"]}],
      "milestones":["implemented","validated"],"previewPaths":["parser.cpp"]
    },
    {
      "id":"T2","objective":"Register parser regression",
      "dependencies":[["T1","verified"]],
      "operations":[{"path":"test.cpp","op":"create"},{"path":"CMakeLists.txt","op":"modify","predicate":"registration_only"}],
      "needs":["test.cpp","CMakeLists.txt"],"checks":["ctest"],"deliverables":["suite"]
    }
  ]
}
```

* Declare tasks in execution order. IDs use ASCII letters, digits, underscore and hyphen. Each task has one attempt. List required changed files including registration in `needs` (or `needs: []` with non-empty `operations` for verify-or-fix tasks where zero edits is valid). A missing grant rejects preflight. Exact grants are operation-specific. Later edits of the same path require a direct dependency on its prior owner. List optional context under facts and positive estimateMinutes when deviating from 30.
* Protected entries are existing files or directories. Workspace grants cover only ignored paths under the named directory. Use research for persistent local analysis, generated for disposable build trees. Never grant a broad dependency source directory to allow object files. Opaque links are inventoried without traversal. External effects, transient edits between snapshots and the semantics of predicates still require native controls and independent review.
* `plan FILE` freezes a clean baseline and returns a binding. Repeating the identical plan reads existing state. `activate-next B14` reserves exactly one writer and returns `dispatch` (including `dispatch.brief` with the compact frozen task details) plus a private one-use `permit`. Keep `permit` private to the dispatcher; forward only `dispatch.brief` plus the CLI location through native async delegation. Only the dispatcher performs activation. Never replay a lost dispatch. Inspect native records and `status B14` instead.
* Developer starts work directly from the frozen task in `dispatch.brief` (calling `task B14.T1` only if omitted, or `resume B14.T1` after context loss). Use scratch for temporary files. Call `progress B14.T1 implemented` at a meaningful boundary. Repeated milestone labels fail. At three times the estimate, status advises review of unfinished work. No background timer runs. All timing (`activated`, `submitted_at`, `settled_at`) is captured locally by the CLI; never pass manual timestamps.
* `submit B14.T1` accepts either `FILE`/`-` JSON or plain flags (`--outcome TEXT --check NAME=EXIT --deliver KEY=PATH [--predicate KEY=FACT] [--unchanged PATH=REASON]`), checking assignment, outcome, exact required file changes (or justified `--unchanged` declarations cross-checked against scope and disk state), check exit codes, deliverables and predicates. Use zero for passing checks. Declared unchanged paths emit non-blocking `unchanged_claimed` `info` records in `review` for Architect judgment; undeclared missing `needs` paths fail closed with `missing_change`. Correct missing evidence during the open attempt. On success `submit` returns `next: "stop_and_return_done"`; the Developer stops all tool calls and returns `DONE`. Keep files unchanged after submission. The dispatcher uses `settle B14.T1` (`FILE`/`-` or `--permit P --native N --child C --hash H [--next]` to atomically activate the next eligible task when no approval gate intervenes) only after native completion, supplying its private `permit`, real native task/child IDs (rejecting equal IDs and `ses_` session IDs), observed full skill SHA-256 (never Git HEAD) and ordered event labels. Unsettled work stays pending. A final invalid receipt blocks the batch.
* completed and verified both require successful settlement and deterministic verification in this Alpha. accepted and decision additionally require root `approve B14.T1` (`FILE`/`-` or `--native-settled --scope-reviewed --checks-passed --reason TEXT [--pending 0]`) for the waiting dependency. committed also requires a clean, direct successor commit preserving the verified files. Root alone can make that intermediate commit after independent acceptance. Check all approval flags against actual evidence. Continue with activate-next.
* `review B14` or `review B14.T1` returns local results and findings. `diff B14.T1` accepts --unexpected or --research. Patches align with changes. Null means unavailable. To enable bounded full-file unified diffs, explicitly list up to eight nonsensitive exact grants per task in previewPaths. Only UTF-8 text up to 32 KiB per file is retained. Add --raw last to receive text only when all requested patches are available.
* Root independently reviews the integrated Git diff and native evidence, reruns required checks, then uses `accept B14` (`FILE`/`-` or `--native-settled --scope-reviewed --checks-passed --reason TEXT [--pending 0]`) before final staging so `current.json` closes cleanly. On cancellation or conflict use `block B14`, preserve effects and reconcile all native work. Only after settlement may root close a blocked batch with `abandon B14` (`FILE`/`-` or `--native-settled --reason TEXT [--pending 0]`). Neither operation rolls back Git. A fresh plan requires a clean baseline.

## Trust and recovery

State lives under MODELRELAY_AGENT_HOME or the user temporary directory under ModelRelay/agent-v3, keyed by canonical root. Choose a persistent, private, external home before starting long work. Never switch it mid-batch. Commands hold an OS file lock and publish a checked snapshot by same-directory rename. A busy result grants no ownership. Reads use the last published state. Preserve corrupt state and reconcile native ownership manually before recovery. New batches archive closed state. Keep archives and scratch private and remove only after explicit review of settled work. Do not recycle batch IDs or clear state to retry.

The CLI validates supplied facts and observable filesystem changes. It cannot authenticate the invoking role, native records, reported check exits or semantic correctness. Its checksums detect accidental corruption. The same account can edit local files. Use trusted inputs and native approvals. The current snapshot scans and hashes the whole working tree including ignored files at mutation boundaries. Measure overhead on representative projects before rollout. Research remains native and read-only.

The real T3 comparison, backend cancellation qualification and deployment are separate approval gates. The current operator continues draining disconnected inference.
