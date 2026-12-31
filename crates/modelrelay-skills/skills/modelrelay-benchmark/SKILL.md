---
name: modelrelay-benchmark
description: Plan and compare approved hardware sweeps and isolated agentic benchmark runs.
---

ModelRelay {{version}} | Active role: benchmark operator

Before using this skill, compare its SHA-256 with the recorded and available hashes
from `modelrelay skills status --global --benchmark` (for a project, use
`status <project> --include-benchmark`). Stop on drift or unknown ownership.
Verify plugin pins, suite sources and independent checks. Never log prompts,
responses, credentials, tool arguments or permits. Preserve native approvals.

## Phase 1. Hardware and parameter sweeps

Run `modelrelay benchmark discover`. Record the available sensors, profiles and
engine capabilities. Preview `modelrelay benchmark sweep` with bounded axes.
Choose lifecycle mode or, when supported, `--engine raw` in an exclusive idle
window. Obtain explicit user approval before any live GPU work or stopping a
running relay. Never evict unrelated models or stop external services.
Add `--run` only for the approved plan. Track VRAM headroom and WDDM shared
memory pressure. Exclude spill_risk candidates and flag missing measurements.

## Phase 2. Calibration and verification

Use `modelrelay benchmark calibrate` on each shortlisted profile, then
`modelrelay benchmark verify` and `modelrelay benchmark switch`. Review each
preview and run approved trials. Check limits, drift, cold and warm timings,
reloads and cancellation. Stop on ambiguous residency or failed verification.

## Phase 3. Multi-arm agentic evaluation

Record the initial preset. With the relay idle, use `modelrelay preset use <arm>`
without restarting or editing global configuration. Run
`modelrelay benchmark stage --suite <path> --preset <arm> --json` and optionally
add `--merge-mcp <file>` for trusted, credential-free local servers.
Use the returned workspace and rendered-prompt.md. In T3 Code create a temporary
project with `t3_project_create` and use `t3_thread_launch(..., notifyOnCompletion: true)`.
Wait reactively for completion, never poll. Alternatively run the approved
headless CLI there. Once settled, run `modelrelay benchmark finalize <run-id> --json`.
Always delete the temporary T3 project registration on PASS and FAIL, including
error paths. Leave failed workspaces and check logs on disk. For unattended runs
preview `modelrelay benchmark matrix --presets <arms> --suites <paths> --driver cli`
and use `--run` after approval instead of staging each cell manually.

In cleanup use `modelrelay preset reset` and restore any prior override. Compare
per-suite acceptance, checks, duration, requests, reloads and peak VRAM.
Label directly measured, user-reported, estimated, proposed and NOT RUN separately.
Require explicit approval before `modelrelay preset set-default <winner> --sync-provider`.
