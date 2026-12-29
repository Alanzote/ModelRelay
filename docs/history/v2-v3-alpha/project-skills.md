# Project skills and the manual T3 trial

For the current source build use the [v2.7 package, verification and recovery instructions](v27.md). The v2.5 examples below apply to the previously deployed CLI. Never pair the new CLI with only a v2.5 bundle.

The CLI installs three OpenCode skills into one project. Selecting a model controls hardware routing. Loading a skill gives that conversation its operating instructions. A child needs an explicit handoff from the parent.

## pilot project version changes

Once the Architect, descendants and background tasks have settled, **compact the existing pilot project Architect context before switching skill versions**. Use the native compact action and confirm completion. Preserve project decisions, outstanding objectives and unresolved effects. Keep the relay available until compaction completes. If the native action is unavailable or unconfirmed, pause the switch.

Then perform the approved managed update and check all installed hashes. Ask the existing Architect to discard earlier procedural templates, reload the Architect skill through the native skill tool, verify the child hashes and verifier help, confirm the new schema and stop. Inspect the actual skill result and wait for settlement before new work. A READY reply alone cannot establish the version.

## Choose the v2.5 path

| Requested work | Dispatch by the root Architect | OpenCode route for descendants |
| --- | --- | --- |
| Advice without an investigation | Answer directly | None |
| One research question | One read-only Architect | `modelrelay/architect` |
| Multiple research assignments | One Coordinator, then serial read-only Architects | `modelrelay/architect` throughout |
| One implementation assignment | One Developer | `modelrelay/developer` |
| Multiple implementation assignments | One Coordinator, then serial Developers | `modelrelay/developer` throughout |

A research Coordinator loads `modelrelay-coordinator` on the Architect route. Each researcher loads `modelrelay-architect` with an explicit read-only assignment. It cannot delegate again, change files or accept the batch. This gives each investigation its own larger context without mixing in implementation work. The actual context limit comes from the configured profile.

For a direct investigation, ask ?Research how startup failures are reported. Cite the relevant files and lines. Make no edits.? For a batch, ask ?Research two questions separately. Where is listener ownership established? How is it checked at shutdown? Return evidence and unknowns for each. Make no edits.?

For mixed work, the root reviews the findings before preparing a separate authorized implementation phase. Keep the research results compact and forward the evidence needed for implementation.

## Bound each task

Give each worker one observable result, the relevant facts already established, narrow paths or sources and a specific check. Split a broad investigation from the fix. For example, first reproduce a missing state label in one test. In a separate task fix that label and run the named test. Keep independent acceptance with the root.

Include the following in each native brief alongside identity, scope, hashes and checks. Use real UTC times. For a coordinated batch, freeze each child's limits in the plan and supply its start time at first dispatch. Give the Coordinator its own allowance covering serial work and reconciliation.

```text
firstDispatchUtc=2026-12-18T14:00:00Z deadlineUtc=2026-12-18T14:40:00Z
workMinutes=35 investigateMinutes=10 checkpointMinutes=15 retries=0
Milestone reproduce the missing label with verify.py or identify the blocking input
Outcome correct the label in status.py and pass verify.py
```

Here the work budget ends at 14:35 UTC even with a later deadline. An earlier parent or batch limit wins. A retry consumes the same allowance. The experimental targets are 10 minutes to initial evidence, at most 15 minutes between active checkpoints and 30?45 minutes per task. Shorten these for small assignments. No implicit unlimited mode. If the available clock cannot establish remaining time, escalate.

Keep checkpoints private. Compare the diff, test result, cited finding or settled child with the previous checkpoint. Reuse context and justify rereads by a change, gap or lost context. A repeated read cycle without evidence ends the attempt immediately. Preserve edits and report the blocker, evidence, unused checks and smallest next step. For example,

```text
FAILED pilot25/state/a1
Changed status.py. Missing fixture blocked reproduction at 6/35 min.
Checks verify.py exit 2. Integration NOT RUN pending fixture.
Next supply the approved fixture path.
```

The CLI enforces package integrity and owned updates. Task limits depend on the agent and observable native timing. An in-flight tool or native wait can overrun. Never interrupt approvals, poll for a checkpoint or replace pending work. Reconcile late effects on wake before deciding the outcome. Relay request timeouts operate independently.

## Move an existing project to v2.5

Keep the running release unchanged until all batches, child tasks and outstanding requests finish. Obtain the operator's go-ahead before live testing or deployment. Use the original portable directory and retain its `skill-state` directory. A separately staged candidate has no authority over an existing installation.

After stopping the idle relay, back up the CLI and place the reviewed v2.5 CLI and its adjacent `skills-v2.5` bundle in that same portable directory. Keep all previous bundles. Run `skills plan PROJECT` and review the three replacements, then `skills update PROJECT` and confirm with `APPLY`. Check `skills status PROJECT` for **Installed v2.5**. The label **Available release v2.5** alone does not establish activation. No project manifest, journal rewrite or provider change is required.

After restarting the relay, send this to the existing idle Architect conversation.

> Reload modelrelay-architect using the native skill tool. Confirm the loaded body says ModelRelay v2.5. Preserve project decisions. Reply READY Architect v2.5 and stop, or report that the skill is stale. Do not dispatch anything.

Check the actual skill tool result for the v2.5 marker. A reply alone cannot prove reload. If the thread retains an earlier version, start a fresh Architect conversation and repeat the check before continuing. Never combine versions within a batch. To revert the update, use the v2.5 CLI's `skills rollback PROJECT` before any further transaction, verify the previously installed version, then reload the previous instructions. Preserve the receipt and the bundles.

## How v2.5 delegates

The root Architect inspects the baseline once and owns final acceptance. For research it hashes its installed Architect file once and passes that full digest down unchanged. It checks the other required skills against their release hashes. A Coordinator dispatches only ready workers in order. Each child loads its own named skill, verifies the supplied hash, acknowledges its assigned identity and checks only its scope. Drift or ambiguous evidence stops work.

The parent uses a deterministic request ID and the native T3 registry for dispatch history. After dispatch the only response is the wait token. The parent reconciles returned IDs on native wake. Project milestone notes may still be written between batches. No post-dispatch journal write, status summary or pasted role body is required.

Each child verifies its installed file once against the full assigned SHA-256 digest. Report only the first eight lowercase hex digits. The prefix alone cannot verify an installation. The single reference is also the deterministic client request ID. For example, a Developer whose verified digest starts with `aa3ad1b0` sends one initial line.

```text
READY v2.5 pilot25/state/a1 Developer modelrelay/developer aa3ad1b0
```

This receipt is an intermediate message. The worker continues immediately in the same turn. A standalone receipt without work is incomplete. The idle reload above is the only case where a READY reply ends the interaction.

Before moving to the next task or considering a replacement, check the native record for background work and late completions. A completed turn can still have a running calculation. Wait for settlement, reconcile its output and inspect partial effects. If settlement is uncertain, stop and escalate. New attempts still require authorization. For long read-only research, limit each calculation and return compact evidence without writing files.

A successful Developer can finish with four short lines.

```text
DONE pilot25/state/a1
Changed status.py
Checks verify.py passed 32/32, exit 0
Issues none. State test reproduced by minute 6. Used 18/35 min.
```

Check the initial receipt against the native assignment and actual route on wake. Do not ask the worker to repeat it. A missing, late or mismatched receipt fails the batch.

| Owner | Routine checks |
|---|---|
| Architect | Freeze baseline, existing edits, child hashes and protected inputs. Review the final integrated diff, protected hashes and acceptance tests. |
| Coordinator | After its own skill hash use the frozen plan and native evidence only. Check task readiness, receipts, scope and terminal results. Escalate drift. |
| Research Architect | Verify only its own skill, investigate the assigned question and return sources and uncertainty. |
| Developer | Check conflicts in assigned paths, run task-specific tests and inspect the scoped diff. |

A successful Coordinator should have zero shell calls after its own hash. Native activity reads for receipt reconciliation still cost time. Measure them separately. These instructions do not change the relay scheduler or enforce agent behavior at runtime.

## Live v2.4 pilot

On 2026-12-17 the second local deployment completed 25 requests with one startup load, 24 reuses, zero profile transitions, zero reloads and zero failures. The parent selected the research paths. Temporary project skills were verified and removed. the pilot project's three installed files matched the release. Its existing conversation was not reloaded.

- Direct research used four requests. The Architect loaded the expected skill body, verified its hash, sent READY, read the assigned source and returned DONE with correct citations in one turn.
- Two overlapping live SSE requests produced one active and one queued request. Queue time increased by 6.458 seconds. Both streams terminated normally. No live deadline was deliberately exhausted.
- Coordinated research used 19 requests. The Coordinator and both researchers loaded the expected skill bodies on the Architect route. Both leaves continued after READY and cited the correct rules. The second dispatch followed the first terminal result. No duplicate attempts or pending background tasks remained. The reported WAIT_TOKEN difference is expected. The renderer substitutes the role's wait token.

Strict reporting was partial. The Coordinator used a phase-specific role label and added commentary to the receipt. Both leaves used lowercase role names. The Coordinator consulted native completion records, but those checks did not establish explicit inspection of pending background tasks before advancement. No calculation outlived its turn in this pilot. A controlled late completion remains untested.

## Live v2.3 pilot

On 2026-12-17 the portable operator and pilot project were upgraded with manifest `3a3281fc587c41062bb1b4631b9709eff044b3b1185558a4d0281e3e94f29015`. All three installed hashes matched. The pilot used temporary project skills in the ModelRelay checkout. Those skills were uninstalled afterward. The existing pilot project conversation was not reloaded or tested.

The operator explicitly selected the direct and coordinated paths. One direct Architect researched route mappings in four relay requests. One Coordinator dispatched two serial Architect researchers in another 17 requests. All four native skill results contained the full expected bodies. Each participant hashed its own installed skill once before its initial receipt. The Coordinator used native tools afterward. Each researcher read only the assigned source after verification. No tracked changes occurred. The fresh run recorded one startup load, 20 reuses, zero transitions, zero reloads and zero failed requests. This tests the selected paths, not autonomous task classification by a root model.

**Strict coordinated acceptance failed.** The Coordinator and first nested researcher included commentary in their initial receipt messages. Both nested researchers repeated receipts at completion and used noncanonical role labels. The retry answer identified the correct rule but omitted its requested numeric citation (dispatch.md line 3). The Coordinator flagged that omission yet reported success. The reporting answer correctly cited developer.md line 5. The direct answer correctly mapped the routes but contradicted itself about Developer, which has no research assignment. Keep independent review of citations and receipts. An automated acceptance verdict based solely on the Coordinator report would be unreliable.

## Live v2.2 pilot

On 2026-12-17 UTC the previous operator drained and verified empty. Backups covered the CLI, project receipt and installed files. All three project files matched v2.2 manifest `115ae400aed18d79a7d75d563a2b1f1570d1e6351307d7c2357c6b2d8b77c2df`. The project Git revision, clean state, journal and OpenCode configuration were preserved. In a separate disposable OpenCode session, native skill calls returned the exact v2.1 and then v2.2 Architect bodies across an in-place upgrade. These four requests account for the initial Architect load and three reuses. The original project conversation was left alone.

### Project baseline before upgrade

Only one completed assignment followed the v2.1 rollout. Both parent and research child loaded Architect v2.1. This was a direct research assignment on the Architect route, outside the standard Developer workflow. From dispatch to final parent completion elapsed time was 81 minutes 29 seconds. The child ran for 77 minutes 4 seconds. The parent made no tool calls after dispatch before wake. No Coordinator or Developer was measured here.

| Native record measure | Parent | Research child |
|---|---:|---:|
| Shell events | 3 | 33 |
| Shell first lines mentioning git status or rev-parse | 2 | 4 |
| Assistant messages | 4 | 46 |
| Assistant text, UTF-8 bytes | 3,886 | 12,973 |
| Of which final report, bytes | 3,230 | 4,262 |

Counts exclude the parent's preceding reload turn, reasoning, system notifications and tool output. The child brief measured 6,291 bytes. First-line Git counts are lower bounds for multiline commands. The old relay finished at 185 completions, up 143 since the prior pilot, with unchanged transitions and zero failures. These are interval counters. No isolated per-assignment hardware delta or matched v2.2 research sample is available.

### Comparable two-task coding pilot

A fresh T3 checkout repeated the classifier, formatter, protected tests and visual read from the v2.1 pilot with a new randomized PNG. All four skill bodies matched. Architect correctly identified all four color bands. The two Developers ran in order and changed only their assigned files. Independent checks passed 32/32 and 5/5. The original revision and protected inputs were unchanged. All four participants completed, with no retries or manual interventions.

| Measure | v2.1 | v2.2 |
|---|---:|---:|
| Coordinator shell calls after skill hash | 3 | 0 |
| Calls between successful dispatch and native wake | 0 | 0 |
| Relay completions starting warm on Architect | 40 | 39 |
| Profile transitions | 2 | 2 |
| Same-profile reloads | 0 | 0 |
| Failed inferences or rejected inputs | 0 | 0 |

The v2.2 pilot took 7 minutes 22 seconds from launch to final checkpoint. It reused the resident 37 times. There were eight shell events across all roles, including the three child hash checks. The Coordinator used five native activity lookup calls. The three briefs totaled 6,728 UTF-8 bytes. The 19 assistant messages totaled 6,976 bytes, including 2,926 from the Coordinator. Its final report alone was 2,445 bytes. Historical v2.1 pilot messaging totals were not retained. One run cannot establish a speedup.

**Functional checks passed. Strict reporting remains open.** Each child checked its full skill hash and provided the correct six-field line before task work. The Coordinator prefaced the line with narration and quoted both worker receipts at completion. Both Developers omitted repeated receipts. The formatter worker's activity showed the edit and passing test but no independent scoped diff command. The Architect accepted the batch. Do not assume exact compliance from that verdict. Retain these aggregate results after removing the disposable project.

## Live v2.1 pilot

On 2026-12-16 the previous operator drained and verified empty. The CLI, receipt, installed roles and provider configuration were backed up. Only the two input lists changed in OpenCode. The upgraded project matched manifest `39aa80710691904feed7709ccf4a6c31832ed8166cd8825a10e472e31206c3b4`. Git remained clean and the existing journal digest was unchanged.

Standalone OpenCode on each route identified four independently randomized color bands in order with no tool calls. Each PNG was 640 by 480 with more than 1 MiB of base64 data. These two requests accounted for startup on Developer and one switch to Architect. In a fresh T3 project the Architect used native read on a separate PNG and the reported sequence matched the independent answer digest. Direct T3 attachment upload was not tested.

The coordinated pilot started warm on Architect. Relay deltas were 40 completed requests, two transitions, 38 reuses, no same-profile reloads, no failures and no input rejections. All four skill bodies matched. The Coordinator dispatched two serial Developers. Both parents yielded without post-dispatch tool calls. Only the two assigned Python files changed. Independent checks passed 32/32 and 5/5, with protected files intact. The pilot used a fresh conversation and did not reload the user's existing one.

**Strict result rejected despite the Architect's acceptance.** All three children emitted an initial READY line after their skill hash and quoted it at completion. Each supplied six fields instead of seven. The binding sets the assigned reference equal to the batch/task/attempt string but requires both fields. No identity mismatch was observed. The Coordinator repeated HEAD and status checks but did not rerun the workers' tests. One Developer also ran repository-wide status. Consider removing the duplicate field in the next version, with independent matching against the native dispatch record. Do not reinterpret this release's acceptance criteria.

## Live v2 pilot

On 2026-12-16 the portable operator and three project skills were upgraded after an idle stop and backup. The CLI reported installed v2, release `62a3c54a4c392c82f9e9667587e6d6ec3d86aacef6a54e6c16562dc942e7b61b`. The existing project journal hash and clean Git state were preserved. In a disposable project, standalone OpenCode 2.5.1 used the same session ID across v1 installation and v2 update. Both native skill results matched the full respective Architect bodies and both acknowledgements matched. Reload in the user's existing T3 conversation remains untested.

A fresh T3 project ran one coordinated batch with two serial Developers. All four native skill results matched the respective installed bodies. Only the classifier and formatter changed. Independent checks passed 32/32 and 5/5, with protected files unchanged. All descendants completed. The relay started this batch warm on Architect. Between the pre-launch and settled snapshots it completed 32 requests, with zero failures, two transitions, zero reloads and 30 reuses. The single startup load belonged to the earlier standalone check. Elapsed time was about six minutes. No parent tool calls occurred between successful dispatch and native wake. No journal was written.

**Strict result rejected.** Both Developers supplied matching refs and hashes. The Coordinator reported matching hashes but omitted its required READY receipt. The Architect still accepted. The Coordinator checked HEAD and repository status three times and repeated the tests. The second Developer also checked HEAD and repository status before editing. The handoffs used short wait responses. The trial establishes functional delivery and the observed switch count only. Require the Architect to reject missing receipts and check for repeated baseline work in the next trial.

## Pending live comparison

With fresh approval, use separate clean copies of one baseline and the same two dependent edits, protected checks, permissions and deadlines for v2.1 and v2.2. A suitable pair is implementing the classifier and then a formatter that calls it. Use a fresh batch ID per run. Exercise a direct single-task dispatch separately. Require matching native identities, complete skill tool results, correct edits, unchanged protected files and terminal descendants. A missing tool, stale role or mismatched reference fails the trial.

For an existing project, compare only settled batches. Confirm actual delivery from the version marker in each role's native skill result. Keep mixed or unknown versions separate. Pair comparable task types and dependency counts. Separate direct dispatch, coordinated work, retries and blocked attempts. Count failed batches too. Do not change the project or insert a journal step for measurement.

| Measure | Read-only method |
|---|---|
| Role overhead | Count shell calls after skill verification, repository-wide Git probes including those in combined commands, duplicate test runs and native activity reads per role and per attempt. |
| Messaging | Count UTF-8 bytes of dispatch briefs, initial acknowledgements, progress messages and terminal reports separately. Exclude reasoning, tool outputs and system notifications. Do not store message text, prompts or tool arguments. |
| Handoffs | Compare the initial receipt to the version-specific format. Count calls after dispatch and before native wake, interventions, retries, outcomes and independent acceptance. |
| Latency | Use elapsed time from the first dispatch to Architect verdict. Report sample sizes and medians for comparable batches. Do not attribute changes to skills alone across different workloads. |
| Hardware | Take relay metric deltas only for isolated same-run windows. Separate startup, transitions and same-profile reloads. Mark unavailable historical deltas unknown. |

The coordinated target is no post-dispatch work before wake, no descendant repository-wide preflight, no Coordinator shell work after hashing, complete evidence and two profile transitions starting warm on Architect. Compare like-for-like native activity outside the agent turns. A decrease in message bytes does not establish a speedup.

## Historical v1 trial

The prepared project below uses v1 instructions and a completed edit. Preserve it as evidence. Its verbatim handoff requirements do not apply to v2.

1. Start the [background relay](operator-cli.md) with exclusive access to an empty LM Studio server. Wait for the run ID.
2. Open **`<repo-root>\local\skills-pilot`** as its own T3 Code project. It has a separate Git history and no remote. Start a fresh OpenCode conversation using **ModelRelay Architect**. Confirm both ModelRelay entries are available.
3. Send this single request and keep native approvals in effect.

> Load the modelrelay-architect skill using the skill tool. Read README.md and release.json. Run the project trial exactly once using native T3 delegation. Stop if a skill, route or delegation tool is unavailable. Report the final decision and evidence. Do not implement the task yourself.

4. Expect the Architect to establish a failing baseline and delegate to one Coordinator, who delegates one edit to one Developer. Wait for native completions. The Architect must check the diff, protected files, receipts and test result. A passing implementation alone cannot establish delegation success.
5. After the final decision, check the project with `git status --short`, `git diff HEAD` and `python -I -B verify.py`. Only `status.py` should have changed. Expect **32/32 passed**. The starter passes **1/32**. Keep the uncommitted result for review. Stop the relay after all work finishes.

If a child stalls, preserve the dispatch ID and reconcile its native state before considering another attempt. Never retry an uncertain delivery. Do not enable broader permissions as a workaround. The trial runs local code in a disposable project. It does not sandbox the models.

## Trial result

On 2026-12-14 the operator initiated a single T3 trial at local baseline `15d5137`. The Architect loaded the installed skill. The Coordinator and Developer each received their complete applicable role body and acknowledged the assignment before work. Native records show one completed chain on the expected routes in approximately 16 minutes. The Developer alone edited `status.py` in the repository. Both parents reran the checks.

Independent review on 2026-12-16 reproduced **32/32 passed** against the original seven byte-identical protected files. The baseline had passed 1/32. HEAD was unchanged, the diff passed whitespace checks and the edit remained uncommitted as requested.

The Architect issued `BATCH_ACCEPTED`. The Developer's final worker reference identified the Coordinator. The native record established who performed the work, but the shared contract requires rejection of mismatched references. Both parents identified the mismatch and treated it as nonblocking. The trial demonstrates successful editing and delegation while leaving strict identity enforcement open. Both parents also wrote temporary journals outside the checkout despite the pilot specifying native dispatch records for journaling.

## Manage another project

Use the prepared executable from an installation outside the target project. The target must exist. Omit the path to use the shell's current directory.

```powershell
$relay = '<repo-root>\local\operator\modelrelay.exe'
$project = '<example-project>'
& $relay skills plan $project
& $relay skills install $project
& $relay skills status $project
```

Review the destination, proposed file operations and SHA-256 hashes. Type `APPLY` only when the project is idle and you have exclusive access. Close any active task first. Review the new files with Git. Existing conversations may need to be reopened to discover the skills. The CLI does not edit provider configuration, register T3 projects, authorize tools or commit changes.

| Action | Effect |
| --- | --- |
| `plan` or `status` | Read-only comparison of the package, project and ownership receipt |
| `install` | Create three new `.opencode/skills/modelrelay-*/SKILL.md` files, or do nothing if already current |
| `update` | Upgrade a previous unchanged, owned release |
| `uninstall` | Remove only unchanged owned files and their role directories |
| `rollback` | Undo the last applied install, update or uninstall once |

Unrelated skills are preserved. Existing names without a receipt, changed files, unexpected role-directory contents and unsafe links block the operation. Preserve your changes and resolve conflicts before trying again. A Git checkout containing these files on another machine does not transfer ownership.

## Packaging and recovery

For a fresh portable build, put a standalone `modelrelay.exe` in a trusted writable directory outside the project. Run `python -B tools/render_roles_v2_7.py OUTPUT` from the repository with the new adjacent `skills-v2.7` directory as OUTPUT. The CLI pins the release manifest and verifies the three role files. No Python runtime is needed to install this packaged bundle.

Keep `skill-state` beside the executable across updates. Each project receipt binds its canonical path and Windows directory identity to the current and previous content. A project move, directory replacement or lost receipt requires manual reconciliation. Backups cover file bytes. Custom ACLs are not restored. Empty shared parent directories can remain after removal.

Each transaction stages individual files and records intent before modifying the project. A normal failure attempts to restore earlier steps. A crash or failed restoration may leave a partial transaction. Preserve the project, receipt and `pending.json` together, stop other writers and inspect the hashes before manual recovery. Never delete pending state to force a retry.

The [standalone OpenCode test](../tests/opencode_roles.py) checks the exact role text delivered through a private peer. Only a manual trial in T3 can verify the effective project, tool availability, native child delivery, decisions and interventions for that session.
