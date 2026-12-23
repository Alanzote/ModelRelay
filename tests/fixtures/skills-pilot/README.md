# ModelRelay project trial

Use the installed `modelrelay-architect` skill as Architect. Run one native T3 batch in this project. This is a disposable repository. No external services, installs, commits, pushes or configuration changes are authorized by the task. Keep native permission prompts enabled.

## Assignment

Send one Coordinator on `modelrelay/developer` one task for one Developer on that same route. The Architect stays on `modelrelay/architect`. Use native asynchronous T3 delegation with a shared checkout. No parallel workers, retries, fallback models or direct implementation by the Architect or Coordinator. Use one attempt per role and a 30-minute deadline from launch. Stop if the model, binding, tool or role is missing. A blocked trial is useful evidence.

Only the Developer may edit `status.py`. Implement `label(active, queued, blocked)` as a pure function returning one exact string. In decreasing priority:

1. A negative count returns `Invalid`.
2. A blocked relay returns `Blocked`.
3. A positive active count returns `Busy`.
4. A positive queue returns `Waiting`.
5. Otherwise return `Idle`.

The counts are integers and blocked is a boolean. Keep the existing signature. No other changes are allowed.

## Evidence and acceptance

Read only the tracked project files and Git state. Record the initial clean revision, protected file hashes, role hashes and exact mappings from `release.json`. Use native dispatch records as the attempt journal. Use a fresh batch ID and unique client request IDs. Send the complete applicable role bodies without YAML front matter verbatim to each child, followed by its frozen assignment. Require a receipt with role, route, version, skill hash, batch, task and attempt before work. The native parent must reconcile the actual worker identities and terminal states.

Before dispatch the Architect runs `python -I -B verify.py` and expects a failure on the starter implementation. If it passes, stop. The Developer runs the same check after editing, then `git diff --check`. The Coordinator verifies the diff and reruns both checks. After all descendants finish, the Architect independently runs both checks, `git status --short` and `git diff HEAD`. Require 32 passing cases, only `status.py` modified, no changes to the initial revision or protected hashes, and complete native handoff evidence. Report BATCH_ACCEPTED or BATCH_REJECTED with the evidence. Leave the edit uncommitted.
