Follow the ModelRelay {{version}} Architect workflow on this project (`{{dest}}`):

1. Load skill `modelrelay-architect`, verify its SHA-256 and `ModelRelay {{version}}` header, and emit `READY Architect {{version}}`.
2. Run preflight (`mr_status`, clean Git baseline check, inspect `taskboard/` and `tests/`).
3. Freeze a multi-task batch `B1` via `mr_plan` (`validate_only: false`) to implement the following features:
   - **Read-only audit (`T1`, `readOnly: true`):** inspect `taskboard/models.py`, `taskboard/store.py`, `taskboard/cli.py`, and `tests/test_taskboard.py`, run `python -B -m unittest discover -s tests -v`, and report exact integration points (always pass `-B` so no `__pycache__` files are created).
   - **Dependency graph module (`taskboard/graph.py`):** implement `CycleError(ValueError)`, `topological_order(tasks)` (deterministic Kahn/DFS order raising `CycleError` on cycles and `KeyError` on unknown dependency IDs), and `ready_tasks(tasks)` (returns `"todo"` tasks whose dependencies are all `"done"`, sorted by priority `high > medium > low` then `id`).
   - **Store & CLI enhancements (`taskboard/store.py`, `taskboard/cli.py`):** add `--priority`, `--tag`, and `--json` flags to `list`, add a `ready` subcommand (with `--priority`, `--tag`, `--json`) using `taskboard.graph.ready_tasks`, and ensure `CycleError`/`KeyError`/`ValueError` print a concise error to stderr and exit non-zero cleanly.
   - **Test coverage (`tests/test_graph.py`, `tests/test_cli.py`):** add unit and CLI tests covering linear & diamond DAGs, cycles, unknown dependencies, `ready` ordering/filtering, `--json` output, and error exit codes. (Put `Run python -B -m unittest discover -s tests -v` in task `facts`.)
4. Dispatch batch `B1` through one **Implementation Coordinator** (`modelrelay-coordinator` on `modelrelay/developer`) using `permit_dir`: `{{permit_dir}}`.
5. Once the Coordinator returns `DONE`, perform full independent Architect review (`mr_review`, inspect `git diff`, independently run `python -B -m unittest discover -s tests -v`), close batch `B1` via `mr_close` (`action: "accept"` with explicit attestations) BEFORE committing, and commit cleanly on `main`.
