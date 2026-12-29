"""Independent offline acceptance tests for ModelRelay MCP workflow, recovery, and worktree parallel writers:
1. Architect-authorized scope amendments (mr_close action='amend_scope') + all negative gates.
2. Coordinator-owned pre-execution dispatch recovery (S34 Coordinator-hash mix-up pre-reservation
   refusal + mr_activate_wave action='replace_pre_ready') + all negative gates.
3. Deterministic dispatch (3-role skill receipts, mr_plan.workflow, mr_status.researchRouting,
   enriched mr_activate_wave dispatch) and explicit cloud-assist route overrides.
4. Validate-all-before-mutate multi-blocker diagnostics across all 7 MCP tools (including
   recoverable non-blocking mr_settle receipt retries).
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import skills_cli
from provider_and_mcp_acceptance import (
    CLI,
    McpClient,
    TEST_SKILL_HASH,
    WS_VER,
    init_repo,
    make_plan,
    reader_task,
    start_capacity_server,
    writer_task,
)


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class V34Phase3aAcceptance(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.cli = skills_cli.package(self.root / "portable", binary=CLI)
        self.repo = self.root / "repo"
        self.head = init_repo(self.repo)
        self.env = dict(os.environ, MODELRELAY_AGENT_HOME=str(self.root / "agent-home"))

    def install_v34_skills(self, repo: Path) -> dict[str, str]:
        skills_cli.command(self.cli, "install", repo, "APPLY\n", binding="t3-code", env=self.env)
        subprocess.run(["git", "-c", "core.autocrlf=false", "add", ".opencode"], cwd=repo, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "install skills"],
            cwd=repo,
            check=True,
        )
        hashes = {}
        for role in ("architect", "coordinator", "developer"):
            p = repo / f".opencode/skills/modelrelay-{role}/SKILL.md"
            hashes[role] = sha256_file(p)
        return hashes

    def open_mcp(self, repo=None, role=None, relay_url=None) -> McpClient:
        target = repo or self.repo
        mcp = McpClient(self.cli, self.env, target, role=role, relay_url=relay_url)
        self.addCleanup(mcp.close)
        mcp.request("initialize", {"roots": [{"uri": target.as_uri()}]})
        return mcp

    def test_architect_scope_amendment_recovery_and_negative_gates(self):
        # Seed a pre-existing gitignored workspace file so modifying it triggers critical unexpected finding
        # (reproducing an omitted generated/research workspace op that blocks normal submit).
        (self.repo / "ignored-dir").mkdir()
        (self.repo / "ignored-dir/cache.bin").write_text("old-cache\n", encoding="utf-8")

        t1 = writer_task("T1", "src.txt", "modify")
        t2 = writer_task("T2", "second.txt", "create", deps=[["T1", "completed"]])
        plan = make_plan("AM1", self.head, [t1, t2])

        arch = self.open_mcp(role="architect")
        coord = self.open_mcp(role="coordinator")
        dev = self.open_mcp(role="developer")

        frozen, is_err = arch.call_tool("mr_plan", {"plan": plan})
        self.assertFalse(is_err, frozen)
        binding = frozen["binding"]

        wave, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "AM1", "max_slots": 1, "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
        )
        self.assertFalse(is_err, wave)
        permit = wave["assignments"][0]["permit"]

        # Developer completes granted src.txt AND modifies omitted gitignored workspace artifact.
        (self.repo / "src.txt").write_text("v1\n", encoding="utf-8")
        (self.repo / "ignored-dir/cache.bin").write_text("new-cache\n", encoding="utf-8")
        cache_hash = sha256_file(self.repo / "ignored-dir/cache.bin")

        rej, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "AM1.T1",
                "outcome": "updated src.txt and rebuilt cache",
                "checks": {"unit": 0},
                "deliverables": {"code": "src.txt"},
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(rej["state"], "blocked")
        self.assertIn("unexpected", [f["code"] for f in rej["findings"]])

        amend_args = {
            "action": "amend_scope",
            "assignment": "AM1.T1",
            "plan_hash": binding,
            "revision": 1,
            "scope_reviewed": True,
            "reason": "Architect omitted ignored-dir generated cache modify op",
            "workspaces": [{"path": "ignored-dir", "kind": "generated", "ops": ["modify"]}],
            "file_hashes": {"ignored-dir/cache.bin": cache_hash},
        }

        # Negative gate 1: Coordinator & Developer are strictly denied amend_scope.
        c_den, is_err = coord.call_tool("mr_close", amend_args)
        self.assertTrue(is_err)
        self.assertEqual(c_den["code"], "role_denied")
        d_den, is_err = dev.call_tool("mr_close", amend_args)
        self.assertTrue(is_err)
        self.assertEqual(d_den["code"], "role_denied")

        # Negative gate 2: Stale plan_hash and wrong revision rejected fail-closed.
        bad_ph, is_err = arch.call_tool("mr_close", {**amend_args, "plan_hash": "0" * 40})
        self.assertTrue(is_err)
        self.assertEqual(bad_ph["code"], "stale_approval")

        bad_rev, is_err = arch.call_tool("mr_close", {**amend_args, "revision": 2})
        self.assertTrue(is_err)
        self.assertEqual(bad_rev["code"], "stale_approval")

        # Negative gate 3: Protected path rejected.
        bad_prot, is_err = arch.call_tool(
            "mr_close",
            {
                **amend_args,
                "workspaces": [{"path": "protected.txt", "kind": "generated", "ops": ["modify"]}],
                "file_hashes": {"protected.txt": sha256_file(self.repo / "protected.txt")},
            },
        )
        self.assertTrue(is_err)
        self.assertIn("workspace", {e["code"] for e in bad_prot["errors"]})

        # Negative gate 4: Mismatched on-disk file hash rejected.
        bad_hash, is_err = arch.call_tool(
            "mr_close",
            {**amend_args, "file_hashes": {"ignored-dir/cache.bin": "f" * 64}},
        )
        self.assertTrue(is_err)
        self.assertEqual(bad_hash["code"], "file_hashes")

        # Negative gate 5: Unrelated tracked/unignored source file cannot be smuggled through amend_scope.
        (self.repo / "rogue.txt").write_text("unrelated\n", encoding="utf-8")
        bad_src, is_err = arch.call_tool("mr_close", amend_args)
        self.assertTrue(is_err)
        self.assertIn("unexpected", {e["code"] for e in bad_src["errors"]})
        (self.repo / "rogue.txt").unlink()

        # Negative gate 6: Git staging drift rejected.
        subprocess.run(["git", "add", "src.txt"], cwd=self.repo, check=True)
        bad_git, is_err = arch.call_tool("mr_close", amend_args)
        self.assertTrue(is_err)
        self.assertEqual(bad_git["code"], "git_drift")
        subprocess.run(["git", "reset", "-q", "HEAD", "src.txt"], cwd=self.repo, check=True)

        # Positive path: Architect approves exact reviewed artifacts.
        amended, is_err = arch.call_tool("mr_close", amend_args)
        self.assertFalse(is_err, amended)
        self.assertEqual(amended["state"], "submitted")
        self.assertEqual(amended["binding"], binding)
        rec_amend = amended["amendment"]
        self.assertEqual(rec_amend["planHash"], binding)
        self.assertEqual(rec_amend["batch"], "AM1")
        self.assertEqual(rec_amend["taskId"], "T1")
        self.assertEqual(rec_amend["revision"], 1)
        self.assertEqual(rec_amend["paths"], ["ignored-dir/cache.bin"])
        self.assertEqual(rec_amend["operations"], ["modify"])
        self.assertEqual(rec_amend["fileHashes"], {"ignored-dir/cache.bin": cache_hash})
        self.assertEqual(rec_amend["revalidationOutcome"], "passed")

        # Negative gate 7: Replaying revision 1 fails closed.
        replay, is_err = arch.call_tool("mr_close", amend_args)
        self.assertTrue(is_err)
        self.assertEqual(replay["code"], "stale_approval")

        # Negative gate 8: Post-submission drift after amendment still fails closed on settle!
        (self.repo / "src.txt").write_text("tampered-after-amend\n", encoding="utf-8")
        drift_check, is_err = arch.call_tool(
            "mr_close",
            {
                **amend_args,
                "revision": 2,
            },
        )
        self.assertTrue(is_err)
        self.assertIn("post_submission_drift", {e["code"] for e in drift_check["errors"]})
        (self.repo / "src.txt").write_text("v1\n", encoding="utf-8")

        # Negative gate 9: Coordinator settle still rejects invalid permit and invalid identity.
        bad_perm, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "AM1.T1",
                "permit": "0" * 32,
                "native_id": "n1",
                "child_id": "c1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(bad_perm["code"], "dispatcher_required")

        # Coordinator resumes normal settlement WITHOUT redispatching Developer T1!
        settled, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "AM1.T1",
                "permit": permit,
                "native_id": "n1",
                "child_id": "c1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, settled)
        self.assertEqual(settled["state"], "eligible")
        self.assertEqual(settled["completed"], 1)

        # Verify mr_review surfaces the immutable amendment audit record and frozen plan binding.
        rev, is_err = arch.call_tool("mr_review", {"batch": "AM1"})
        self.assertFalse(is_err, rev)
        self.assertEqual(rev["binding"], binding)
        self.assertEqual(len(rev["amendments"]), 1)
        self.assertEqual(rev["amendments"][0]["fileHashes"]["ignored-dir/cache.bin"], cache_hash)

    def test_amend_scope_file_operations_revalidate_and_resume_same_developer(self):
        # Seed tracked build registration file and independent future target.
        (self.repo / "CMakeLists.txt").write_text("add_test(existing)\n", encoding="utf-8")
        (self.repo / "future_only.txt").write_text("future-base\n", encoding="utf-8")
        subprocess.run(["git", "add", "CMakeLists.txt", "future_only.txt"], cwd=self.repo, check=True)
        subprocess.run(
            [
                "git",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "add build file and future target",
            ],
            cwd=self.repo,
            check=True,
        )
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.repo, text=True).strip()

        arch = self.open_mcp(role="architect")
        coord = self.open_mcp(role="coordinator")
        dev = self.open_mcp(role="developer")

        # --- Scenario A (S51-style): mode="revalidate" with omitted tracked file operation ---
        t1 = writer_task("T1", "src.txt", "modify")
        t2 = writer_task("T2", "spin_test.cpp", "create", deps=[["T1", "completed"]])
        plan_a = make_plan("AMOPS1", head, [t1, t2])
        frozen_a, is_err = arch.call_tool("mr_plan", {"plan": plan_a})
        self.assertFalse(is_err, frozen_a)
        binding_a = frozen_a["binding"]

        # Settle T1 cleanly first.
        w1, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "AMOPS1", "max_slots": 1, "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
        )
        self.assertFalse(is_err, w1)
        p1 = w1["assignments"][0]["permit"]
        (self.repo / "src.txt").write_text("t1-done\n", encoding="utf-8")
        sub1, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "AMOPS1.T1",
                "outcome": "t1 complete",
                "checks": {"unit": 0},
                "deliverables": {"code": "src.txt"},
            },
        )
        self.assertFalse(is_err, sub1)
        set1, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "AMOPS1.T1",
                "permit": p1,
                "native_id": "na1",
                "child_id": "ca1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, set1)

        # Activate T2; Developer creates spin_test.cpp AND edits omitted CMakeLists.txt, then submits.
        w2, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "AMOPS1", "max_slots": 1, "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
        )
        self.assertFalse(is_err, w2)
        p2 = w2["assignments"][0]["permit"]
        (self.repo / "spin_test.cpp").write_text("int main() { return 0; }\n", encoding="utf-8")
        (self.repo / "CMakeLists.txt").write_text(
            "add_test(existing)\nadd_test(spin_test)\n", encoding="utf-8"
        )
        cmake_hash = sha256_file(self.repo / "CMakeLists.txt")

        rej2, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "AMOPS1.T2",
                "outcome": "added spin_test and registered in CMakeLists.txt",
                "checks": {"unit": 0},
                "deliverables": {"code": "spin_test.cpp"},
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(rej2["state"], "blocked")
        self.assertIn("unexpected", [f["code"] for f in rej2["findings"]])

        # Negative gate: protected file in operations fails closed.
        bad_prot, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMOPS1.T2",
                "plan_hash": binding_a,
                "revision": 1,
                "scope_reviewed": True,
                "reason": "attempt protected op",
                "operations": [{"op": "modify", "path": "protected.txt"}],
                "file_hashes": {"protected.txt": sha256_file(self.repo / "protected.txt")},
            },
        )
        self.assertTrue(is_err)
        self.assertIn("protected", {e["code"] for e in bad_prot["errors"]})

        # Negative gate: already-granted file cannot be duplicated in amended operations.
        bad_dup, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMOPS1.T2",
                "plan_hash": binding_a,
                "revision": 1,
                "scope_reviewed": True,
                "reason": "duplicate grant",
                "operations": [{"op": "modify", "path": "spin_test.cpp"}],
                "file_hashes": {"spin_test.cpp": sha256_file(self.repo / "spin_test.cpp")},
            },
        )
        self.assertTrue(is_err)
        self.assertIn("grant", {e["code"] for e in bad_dup["errors"]})

        # Negative gate: mode="revalidate" rejects 'predicate' on amended grant (predates Developer submit).
        bad_pred, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMOPS1.T2",
                "plan_hash": binding_a,
                "revision": 1,
                "scope_reviewed": True,
                "reason": "Authorize omitted CMakeLists.txt test registration",
                "operations": [
                    {
                        "op": "modify",
                        "path": "CMakeLists.txt",
                        "predicate": "register spin_test target",
                    }
                ],
                "file_hashes": {"CMakeLists.txt": cmake_hash},
            },
        )
        self.assertTrue(is_err)
        self.assertIn("grant", {e["code"] for e in bad_pred["errors"]})

        # Negative gate: mr_submit schema error returns next='correct_submission' (aligned with developer skill).
        schema_err, is_err = dev.call_tool(
            "mr_submit",
            {"action": "submit", "assignment": "AMOPS1.T2"},
        )
        self.assertTrue(is_err)
        self.assertEqual(schema_err["code"], "schema")
        self.assertEqual(schema_err["next"], "correct_submission")

        # Positive path: Architect amends T2 with modify CMakeLists.txt + exact hash (default mode=revalidate).
        am_a, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMOPS1.T2",
                "plan_hash": binding_a,
                "revision": 1,
                "scope_reviewed": True,
                "reason": "Authorize omitted CMakeLists.txt test registration",
                "operations": [{"op": "modify", "path": "CMakeLists.txt"}],
                "file_hashes": {"CMakeLists.txt": cmake_hash},
            },
        )
        self.assertFalse(is_err, am_a)
        self.assertEqual(am_a["state"], "submitted")
        self.assertEqual(am_a["next"], "settle")
        self.assertEqual(am_a["binding"], binding_a)
        self.assertEqual(am_a["amendment"]["mode"], "revalidate")
        self.assertEqual(am_a["amendment"]["revalidationOutcome"], "passed")
        self.assertEqual(am_a["amendment"]["grants"][0]["path"], "CMakeLists.txt")
        self.assertEqual(am_a["amendment"]["grants"][0]["op"], "modify")

        # Coordinator settles T2 directly with its original permit (no Developer resume needed).
        set2, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "AMOPS1.T2",
                "permit": p2,
                "native_id": "na2",
                "child_id": "ca2",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, set2)
        self.assertEqual(set2["state"], "verified")

        acc_a, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "accept",
                "batch": "AMOPS1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "verified after file-op amend_scope",
            },
        )
        self.assertFalse(is_err, acc_a)
        self.assertEqual(acc_a["state"], "accepted")

        # Reset working tree cleanly for Scenario B.
        subprocess.run(["git", "reset", "--hard", "HEAD"], cwd=self.repo, check=True)
        (self.repo / "spin_test.cpp").unlink()

        # --- Scenario B: mode="resume" — Developer stopped BEFORE editing omitted file ---
        tb1 = writer_task("T1", "src.txt", "modify")
        tb2 = writer_task("T2", "future_only.txt", "modify")  # independent of T1!
        plan_b = make_plan("AMRES1", head, [tb1, tb2])
        frozen_b, is_err = arch.call_tool("mr_plan", {"plan": plan_b})
        self.assertFalse(is_err, frozen_b)
        binding_b = frozen_b["binding"]

        wb1, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "AMRES1", "max_slots": 1, "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
        )
        self.assertFalse(is_err, wb1)
        pb1 = wb1["assignments"][0]["permit"]

        # Developer only edits granted src.txt, notices CMakeLists.txt is missing, stops BEFORE editing it,
        # and Coordinator blocks & escalates to Architect.
        (self.repo / "src.txt").write_text("partial-work\n", encoding="utf-8")
        blk, is_err = coord.call_tool(
            "mr_close",
            {"action": "block", "batch": "AMRES1", "reason": "T1 needs CMakeLists.txt"},
        )
        self.assertFalse(is_err, blk)
        self.assertEqual(blk["state"], "blocked")

        # Negative gate: mode="revalidate" fails with missing_submission (hinting mode='resume').
        no_sub, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T1",
                "plan_hash": binding_b,
                "revision": 1,
                "scope_reviewed": True,
                "reason": "no submission yet",
                "operations": [{"op": "modify", "path": "CMakeLists.txt"}],
                "file_hashes": {"CMakeLists.txt": sha256_file(self.repo / "CMakeLists.txt")},
            },
        )
        self.assertTrue(is_err)
        self.assertIn("missing_submission", {e["code"] for e in no_sub["errors"]})

        # Negative gate: amending an independent future task's path fails closed (undeclared_overlap).
        ov_err, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T1",
                "plan_hash": binding_b,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "would collide with independent T2",
                "operations": [{"op": "modify", "path": "future_only.txt"}],
            },
        )
        self.assertTrue(is_err)
        self.assertIn("undeclared_overlap", {e["code"] for e in ov_err["errors"]})

        # Negative gate: unreviewed rogue file on disk blocks mode="resume".
        (self.repo / "rogue_unreviewed.txt").write_text("stray\n", encoding="utf-8")
        rogue_err, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T1",
                "plan_hash": binding_b,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "authorize CMakeLists.txt",
                "operations": [{"op": "modify", "path": "CMakeLists.txt"}],
            },
        )
        self.assertTrue(is_err)
        self.assertIn("unexpected", {e["code"] for e in rogue_err["errors"]})
        (self.repo / "rogue_unreviewed.txt").unlink()

        # Positive path: Architect amends T1 in mode="resume" with a predicate (no file_hashes needed for untouched CMakeLists.txt).
        am_b, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T1",
                "plan_hash": binding_b,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "Grant CMakeLists.txt so same Developer thread can finish and verify",
                "operations": [
                    {
                        "op": "modify",
                        "path": "CMakeLists.txt",
                        "predicate": "register resumed_target",
                    }
                ],
            },
        )
        self.assertFalse(is_err, am_b)
        self.assertEqual(am_b["state"], "active")
        self.assertEqual(am_b["next"], "resume_developer")
        self.assertEqual(am_b["amendment"]["mode"], "resume")
        self.assertEqual(am_b["amendment"]["revalidationOutcome"], "resumed")
        self.assertEqual(am_b["amendment"]["grants"][0]["path"], "CMakeLists.txt")

        # Same Developer calls mr_submit(action="resume") and immediately sees CMakeLists.txt (and predicate) in effective ops!
        res_info, is_err = dev.call_tool(
            "mr_submit",
            {"action": "resume", "assignment": "AMRES1.T1"},
        )
        self.assertFalse(is_err, res_info)
        eff_paths = {op["path"] for op in res_info["task"]["operations"]}
        self.assertEqual(eff_paths, {"src.txt", "CMakeLists.txt"})

        # Developer finishes editing CMakeLists.txt, runs checks, and submits once (attesting the amended predicate).
        (self.repo / "CMakeLists.txt").write_text(
            "add_test(existing)\nadd_test(resumed_target)\n", encoding="utf-8"
        )
        sub_b, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "AMRES1.T1",
                "outcome": "finished src.txt and CMakeLists.txt after scope amendment",
                "checks": {"unit": 0},
                "deliverables": {"code": "src.txt"},
                "predicates": {"register resumed_target": "registered resumed_target in CMakeLists.txt"},
            },
        )
        self.assertFalse(is_err, sub_b)
        self.assertEqual(sub_b["state"], "submitted")

        # Negative gate: mode="resume" refuses once assignment is already validly submitted.
        already_sub, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T1",
                "plan_hash": binding_b,
                "revision": 2,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "should reject submitted",
                "operations": [{"op": "create", "path": "extra.txt"}],
            },
        )
        self.assertTrue(is_err)
        self.assertIn("state", {e["code"] for e in already_sub["errors"]})

        # Coordinator settles T1 with the original permit!
        set_b, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "AMRES1.T1",
                "permit": pb1,
                "native_id": "nb1",
                "child_id": "cb1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, set_b)
        self.assertEqual(set_b["state"], "eligible")
        self.assertEqual(set_b["completed"], 1)

        # --- Scenario C: hybrid mode="resume" where newly granted file was already edited before stopping ---
        # Must fail closed if file_hashes omits the already-modified file, and succeed once attested.
        wb2, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "AMRES1", "max_slots": 1, "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
        )
        self.assertFalse(is_err, wb2)
        pb2 = wb2["assignments"][0]["permit"]
        (self.repo / "future_only.txt").write_text("t2-edit\n", encoding="utf-8")
        (self.repo / "helper.txt").write_text("already-created\n", encoding="utf-8")
        helper_hash = sha256_file(self.repo / "helper.txt")

        miss_hash, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T2",
                "plan_hash": binding_b,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "forgot hash for already-created file",
                "operations": [{"op": "create", "path": "helper.txt"}],
            },
        )
        self.assertTrue(is_err)
        self.assertIn("file_hashes", {e["code"] for e in miss_hash["errors"]})

        ok_hybrid, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "AMRES1.T2",
                "plan_hash": binding_b,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "attested already-created helper.txt and resume for checks",
                "operations": [{"op": "create", "path": "helper.txt"}],
                "file_hashes": {"helper.txt": helper_hash},
            },
        )
        self.assertFalse(is_err, ok_hybrid)
        self.assertEqual(ok_hybrid["state"], "active")
        self.assertEqual(ok_hybrid["next"], "resume_developer")

        sub_b2, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "AMRES1.T2",
                "outcome": "completed with helper.txt",
                "checks": {"unit": 0},
                "deliverables": {"code": "future_only.txt"},
            },
        )
        self.assertFalse(is_err, sub_b2)
        set_b2, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "AMRES1.T2",
                "permit": pb2,
                "native_id": "nb2",
                "child_id": "cb2",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, set_b2)
        self.assertEqual(set_b2["state"], "verified")

        rev_b, is_err = arch.call_tool("mr_review", {"batch": "AMRES1"})
        self.assertFalse(is_err, rev_b)
        self.assertEqual(len(rev_b["amendments"]), 2)
        self.assertEqual(rev_b["binding"], binding_b)

    def test_worktree_parallel_amend_scope_file_ops_and_overlap_guard(self):
        (self.repo / "a.txt").write_text("a0\n", encoding="utf-8")
        (self.repo / "b.txt").write_text("b0\n", encoding="utf-8")
        (self.repo / "reg.txt").write_text("reg0\n", encoding="utf-8")
        subprocess.run(["git", "add", "a.txt", "b.txt", "reg.txt"], cwd=self.repo, check=True)
        subprocess.run(
            [
                "git",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "seed parallel files",
            ],
            cwd=self.repo,
            check=True,
        )
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.repo, text=True).strip()

        cap_srv, cap_url = start_capacity_server(2)
        self.addCleanup(cap_srv.shutdown)

        arch = self.open_mcp(role="architect", relay_url=cap_url)
        coord = self.open_mcp(role="coordinator", relay_url=cap_url)
        dev = self.open_mcp(role="developer", relay_url=cap_url)

        plan = make_plan(
            "WTAMOPS",
            head,
            [writer_task("W1", "a.txt", "modify"), writer_task("W2", "b.txt", "modify")],
        )
        frozen, is_err = arch.call_tool("mr_plan", {"plan": plan})
        self.assertFalse(is_err, frozen)
        binding = frozen["binding"]

        wave, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "WTAMOPS", "skill_hash": TEST_SKILL_HASH, "relay_url": cap_url},
        )
        self.assertFalse(is_err, wave)
        self.assertEqual(len(wave["assignments"]), 2)
        p_w1 = wave["assignments"][0]["permit"]
        p_w2 = wave["assignments"][1]["permit"]

        wt1 = self.root / "wt1-amops"
        wt2 = self.root / "wt2-amops"
        subprocess.run(["git", "worktree", "add", "--detach", str(wt1), head], cwd=self.repo, check=True)
        subprocess.run(["git", "worktree", "add", "--detach", str(wt2), head], cwd=self.repo, check=True)

        # Negative gate: amending W1 to touch active parallel sibling W2's b.txt MUST fail closed!
        ov, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "WTAMOPS.W1",
                "plan_hash": binding,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "attempt overlap with active W2",
                "operations": [{"op": "modify", "path": "b.txt"}],
            },
        )
        self.assertTrue(is_err)
        self.assertIn("undeclared_overlap", {e["code"] for e in ov["errors"]})

        # Positive path: amend W1 with disjoint reg.txt in mode="resume", then finish both worktrees.
        ok_am, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "WTAMOPS.W1",
                "plan_hash": binding,
                "revision": 1,
                "scope_reviewed": True,
                "mode": "resume",
                "reason": "grant disjoint reg.txt to W1",
                "operations": [{"op": "modify", "path": "reg.txt"}],
            },
        )
        self.assertFalse(is_err, ok_am)
        self.assertEqual(ok_am["next"], "resume_developer")

        (wt1 / "a.txt").write_text("a1\n", encoding="utf-8")
        (wt1 / "reg.txt").write_text("reg1\n", encoding="utf-8")
        (wt2 / "b.txt").write_text("b1\n", encoding="utf-8")

        sub1, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "WTAMOPS.W1",
                "worktree": str(wt1),
                "outcome": "w1 updated a.txt and reg.txt",
                "checks": {"unit": 0},
                "deliverables": {"code": "a.txt"},
            },
        )
        self.assertFalse(is_err, sub1)
        sub2, is_err = dev.call_tool(
            "mr_submit",
            {
                "assignment": "WTAMOPS.W2",
                "worktree": str(wt2),
                "outcome": "w2 updated b.txt",
                "checks": {"unit": 0},
                "deliverables": {"code": "b.txt"},
            },
        )
        self.assertFalse(is_err, sub2)

        s1, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WTAMOPS.W1",
                "permit": p_w1,
                "native_id": "nw1",
                "child_id": "cw1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, s1)
        s2, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WTAMOPS.W2",
                "permit": p_w2,
                "native_id": "nw2",
                "child_id": "cw2",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, s2)
        self.assertEqual(s2["state"], "verified")

        # Main checkout atomically integrated a.txt, amended reg.txt, AND b.txt!
        self.assertEqual((self.repo / "a.txt").read_text(encoding="utf-8"), "a1\n")
        self.assertEqual((self.repo / "reg.txt").read_text(encoding="utf-8"), "reg1\n")
        self.assertEqual((self.repo / "b.txt").read_text(encoding="utf-8"), "b1\n")

    def test_s34_hash_mixup_and_coordinator_replace_pre_ready_recovery(self):
        hashes = self.install_v34_skills(self.repo)
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.repo, text=True).strip()
        srv, url = start_capacity_server(max_parallel=2)
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)
        permit_dir = self.root / "permits"

        arch = self.open_mcp(role="architect", relay_url=url)
        coord = self.open_mcp(role="coordinator", relay_url=url)
        dev = self.open_mcp(role="developer", relay_url=url)

        plan = make_plan("S34", head, [writer_task("T1", "src.txt", "modify"), reader_task("T2")])
        _, is_err = arch.call_tool("mr_plan", {"plan": plan})
        self.assertFalse(is_err)

        # 1. Reproduce S34 Coordinator-hash mix-up: passing Coordinator hash fails BEFORE reserving!
        mixup, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "batch": "S34",
                "skill_hash": hashes["coordinator"],
                "route": "modelrelay/architect",
                "permit_dir": str(permit_dir),
            },
        )
        self.assertTrue(is_err)
        err_codes = {e["code"] for e in mixup["errors"]}
        self.assertIn("skill_hash_mismatch", err_codes)
        self.assertIn("route_mismatch", err_codes)
        self.assertIn("modelrelay-coordinator", mixup["detail"])
        # Confirm ZERO tasks were reserved and no permit files created.
        st, _ = coord.call_tool("mr_status", {"batch": "S34"})
        self.assertEqual(st["activeAssignments"], [])
        self.assertFalse(permit_dir.exists())

        # 2. Clean 2-slot activation auto-pins verified Developer skill hash from receipt.
        wave, is_err = coord.call_tool("mr_activate_wave", {"batch": "S34", "permit_dir": str(permit_dir)})
        self.assertFalse(is_err, wave)
        self.assertEqual(wave["waveSize"], 2)
        a1, a2 = wave["assignments"]
        self.assertEqual(a1["skillHash"], hashes["developer"])
        self.assertEqual(a1["dispatch"]["skill"], "modelrelay-developer")
        self.assertEqual(a1["dispatch"]["skillHash"], hashes["developer"])
        self.assertEqual(a1["dispatch"]["route"], "modelrelay/developer")
        self.assertEqual(a1["dispatch"]["isolation"], "shared")
        old_permit_file = Path(a1["permitFile"])
        old_permit_val = old_permit_file.read_text(encoding="utf-8").strip()

        # 3. Negative gates on replace_pre_ready:
        # 3a. Stale/wrong permit refused without leaking secret.
        bad_p, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "action": "replace_pre_ready",
                "assignment": "S34.T1",
                "permit": "f" * 32,
                "native_id": "n-fail-1",
                "child_id": "c-fail-1",
                "events": ["HASH", "FAILED"],
                "settled": True,
                "pending": 0,
                "reason": "hash mismatch before READY",
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(bad_p["code"], "dispatcher_required")
        self.assertNotIn(old_permit_val, json.dumps(bad_p))

        # 3b. Attempt that reached READY is refused fail-closed.
        post_ready, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "action": "replace_pre_ready",
                "assignment": "S34.T1",
                "permit_file": str(old_permit_file),
                "native_id": "n-fail-1",
                "child_id": "c-fail-1",
                "events": ["HASH", "READY", "FAILED"],
                "settled": True,
                "pending": 0,
                "reason": "failed after READY",
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(post_ready["code"], "already_ready")

        # 3c. Ambiguous execution/cancellation (pending > 0 or settled == false) refused.
        ambig, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "action": "replace_pre_ready",
                "assignment": "S34.T1",
                "permit_file": str(old_permit_file),
                "native_id": "n-fail-1",
                "child_id": "c-fail-1",
                "events": ["HASH", "FAILED"],
                "settled": False,
                "pending": 1,
                "reason": "still running",
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(ambig["code"], "unsettled")

        # 3d. Bad native identity refused.
        bad_id, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "action": "replace_pre_ready",
                "assignment": "S34.T1",
                "permit_file": str(old_permit_file),
                "native_id": "ses_bad",
                "child_id": "ses_bad",
                "events": ["HASH", "FAILED"],
                "settled": True,
                "pending": 0,
                "reason": "bad id",
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(bad_id["code"], "native_identity")

        # 3e. Checkout drift refused (preserve checkout cleanly after checking!).
        (self.repo / "src.txt").write_text("dirty\n", encoding="utf-8")
        drifted, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "action": "replace_pre_ready",
                "assignment": "S34.T1",
                "permit_file": str(old_permit_file),
                "native_id": "n-fail-1",
                "child_id": "c-fail-1",
                "events": ["HASH", "FAILED"],
                "settled": True,
                "pending": 0,
                "reason": "dirty tree",
            },
        )
        self.assertTrue(is_err)
        self.assertIn("drift", {e["code"] for e in drifted["errors"]})
        # Restore exact baseline and verify reader sibling T2 settles cleanly first (because
        # mutating src.txt modified its mtime for reader_seal; test clean sibling preservation on a fresh batch!).
        subprocess.run(["git", "checkout", "--", "src.txt"], cwd=self.repo, check=True)

        # Fresh batch S34B proving clean Coordinator-only replace_pre_ready with active sibling preserved!
        _, _ = arch.call_tool("mr_close", {"action": "block", "batch": "S34"})
        _, _ = arch.call_tool("mr_close", {"action": "abandon", "batch": "S34", "native_settled": True, "reason": "reset"})
        _, is_err = arch.call_tool("mr_plan", {"plan": make_plan("S34B", head, [writer_task("T1", "src.txt", "modify"), reader_task("T2")])})
        self.assertFalse(is_err)
        pdir2 = self.root / "permits2"
        wave2, is_err = coord.call_tool("mr_activate_wave", {"batch": "S34B", "permit_dir": str(pdir2)})
        self.assertFalse(is_err, wave2)
        b1, b2 = wave2["assignments"]
        old_pf = Path(b1["permitFile"])
        old_p = old_pf.read_text(encoding="utf-8").strip()

        # Coordinator replaces failed pre-READY attempt WITHOUT Architect intervention!
        repl, is_err = coord.call_tool(
            "mr_activate_wave",
            {
                "action": "replace_pre_ready",
                "assignment": "S34B.T1",
                "permit_file": str(old_pf),
                "native_id": "n-bad-hash-1",
                "child_id": "c-bad-hash-1",
                "events": ["HASH", "FAILED"],
                "settled": True,
                "pending": 0,
                "reason": "child aborted on pre-READY hash mismatch",
            },
        )
        self.assertFalse(is_err, repl)
        self.assertTrue(repl["permitFileDeleted"])
        self.assertFalse(old_pf.exists())
        new_a1 = repl["assignments"][0]
        new_pf = Path(new_a1["permitFile"])
        self.assertTrue(new_pf.is_file())
        self.assertEqual(new_a1["skillHash"], hashes["developer"])
        self.assertEqual(new_a1["dispatch"]["route"], "modelrelay/developer")
        self.assertEqual(len(repl["activeAssignments"]), 2)

        # Sibling reader T2 completes and settles undisturbed!
        _, is_err = dev.call_tool(
            "mr_submit",
            {"assignment": "S34B.T2", "outcome": "read ok", "checks": {"inspect": 0}, "deliverables": {"report": "ok"}},
        )
        self.assertFalse(is_err)
        s_t2, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "S34B.T2",
                "permit_file": b2["permitFile"],
                "native_id": "n-t2",
                "child_id": "c-t2",
                "skill_hash": b2["skillHash"],
            },
        )
        self.assertFalse(is_err, s_t2)

        # Replacement Developer T1 completes work and submits.
        (self.repo / "src.txt").write_text("v-recovered\n", encoding="utf-8")
        _, is_err = dev.call_tool(
            "mr_submit",
            {"assignment": "S34B.T1", "outcome": "fixed", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err)

        # Old revoked permit MUST be rejected permanently!
        revoked_try, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "S34B.T1",
                "permit": old_p,
                "native_id": "n-t1-v2",
                "child_id": "c-t1-v2",
                "skill_hash": hashes["developer"],
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(revoked_try["code"], "dispatcher_required")

        # Reusing failed child's native_id/child_id MUST be rejected without bricking the batch!
        reused_id, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "S34B.T1",
                "permit_file": str(new_pf),
                "native_id": "n-bad-hash-1",
                "child_id": "c-t1-v2",
                "skill_hash": hashes["developer"],
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(reused_id["state"], "submitted")
        self.assertIn("native_identity", [f["code"] for f in reused_id["findings"]])

        # Settling with fresh permit + fresh child identity succeeds!
        s_t1, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "S34B.T1",
                "permit_file": str(new_pf),
                "native_id": "n-t1-v2",
                "child_id": "c-t1-v2",
                "skill_hash": hashes["developer"],
            },
        )
        self.assertFalse(is_err, s_t1)
        self.assertEqual(s_t1["state"], "verified")

        # Review exposes redacted failedAttempts (zero permit_digest leak!).
        rev, is_err = arch.call_tool("mr_review", {"batch": "S34B"})
        self.assertFalse(is_err, rev)
        self.assertEqual(len(rev["records"][0]["failedAttempts"]), 1)
        self.assertEqual(rev["records"][0]["failedAttempts"][0]["nativeId"], "n-bad-hash-1")
        self.assertNotIn("permit_digest", json.dumps(rev))
        self.assertNotIn("permitDigest", json.dumps(rev))
        self.assertNotIn(old_p, json.dumps(rev))

    def test_deterministic_dispatch_research_routing_and_cloud_assist_override(self):
        hashes = self.install_v34_skills(self.repo)
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.repo, text=True).strip()
        arch = self.open_mcp(role="architect")

        # 1. Read-only researchRouting on mr_status (1 leaf direct vs 3 leaves coordinated + cloud override).
        st1, is_err = arch.call_tool("mr_status", {"research_tasks": 1, "relay_url": "http://127.0.0.1:1"})
        self.assertFalse(is_err, st1)
        rr1 = st1["researchRouting"]
        self.assertEqual(rr1["mode"], "direct")
        self.assertEqual(rr1["skill"], "modelrelay-architect")
        self.assertEqual(rr1["skillHash"], hashes["architect"])
        self.assertEqual(rr1["route"], "modelrelay/architect")

        st3, is_err = arch.call_tool(
            "mr_status",
            {
                "research_tasks": 3,
                "research_override": {
                    "provider": "anthropic",
                    "model": "claude-opus-4",
                    "options": {"effort": "high"},
                    "reason": "user requested deep audit",
                },
                "relay_url": "http://127.0.0.1:1",
            },
        )
        self.assertFalse(is_err, st3)
        rr3 = st3["researchRouting"]
        self.assertEqual(rr3["mode"], "coordinated")
        self.assertEqual(rr3["skill"], "modelrelay-coordinator")
        self.assertEqual(rr3["skillHash"], hashes["coordinator"])
        # Coordinator stays local!
        self.assertEqual(rr3["route"], "modelrelay/architect")
        self.assertEqual(rr3["leafSkill"], "modelrelay-architect")
        self.assertEqual(rr3["leafSkillHash"], hashes["architect"])
        self.assertEqual(rr3["leafRoute"], "anthropic/claude-opus-4")
        self.assertEqual(rr3["leafOverride"]["provider"], "anthropic")

        # 2. mr_plan workflow selection (coordinated vs prefer_direct) + cloud-assist task override.
        cloud_writer = writer_task("T1", "src.txt", "modify")
        cloud_writer["override"] = {
            "provider": "openai",
            "model": "gpt-5.4",
            "options": {"reasoningEffort": "high"},
            "reason": "user authorized cloud assist",
        }
        plan = make_plan("CL1", head, [cloud_writer, reader_task("T2")])
        dry_coord, is_err = arch.call_tool("mr_plan", {"plan": plan, "validate_only": True})
        self.assertFalse(is_err, dry_coord)
        self.assertEqual(dry_coord["workflow"]["mode"], "coordinated")
        self.assertEqual(dry_coord["workflow"]["skill"], "modelrelay-coordinator")
        self.assertEqual(dry_coord["workflow"]["skillHash"], hashes["coordinator"])
        self.assertEqual(dry_coord["workflow"]["route"], "modelrelay/developer")
        self.assertIn(f"READY {WS_VER} CL1/C/1", dry_coord["workflow"]["readyLine"])

        frozen, is_err = arch.call_tool("mr_plan", {"plan": plan, "prefer_direct": True})
        self.assertFalse(is_err, frozen)
        self.assertEqual(frozen["workflow"]["mode"], "direct")
        self.assertEqual(frozen["workflow"]["route"], "openai/gpt-5.4")
        self.assertEqual(frozen["workflow"]["override"]["model"], "gpt-5.4")

        # 3. Cloud-override task consumes 0 local GPU slots -> pairs with local reader even when relay capacity=1!
        wave, is_err = arch.call_tool(
            "mr_activate_wave",
            {"batch": "CL1", "max_slots": 2, "relay_url": "http://127.0.0.1:1"},
        )
        self.assertFalse(is_err, wave)
        self.assertEqual(wave["waveSize"], 2)
        w1, w2 = wave["assignments"]
        self.assertEqual(w1["dispatch"]["route"], "openai/gpt-5.4")
        self.assertEqual(w1["dispatch"]["override"]["provider"], "openai")
        self.assertIn(f"READY {WS_VER} CL1.T1 developer openai/gpt-5.4", w1["dispatch"]["brief"])
        self.assertEqual(w2["dispatch"]["route"], "modelrelay/developer")

        # Settle reader T2 first.
        _, is_err = arch.call_tool(
            "mr_submit",
            {"assignment": "CL1.T2", "outcome": "ok", "checks": {"inspect": 0}, "deliverables": {"report": "ok"}},
        )
        self.assertFalse(is_err)
        _, is_err = arch.call_tool(
            "mr_settle",
            {
                "assignment": "CL1.T2",
                "permit": w2["permit"],
                "native_id": "n-cl2",
                "child_id": "c-cl2",
                "skill_hash": hashes["developer"],
            },
        )
        self.assertFalse(is_err)

        # Submit cloud-override T1, prove default local route fails non-destructively, then exact route settles!
        (self.repo / "src.txt").write_text("cloud-fixed\n", encoding="utf-8")
        _, is_err = arch.call_tool(
            "mr_submit",
            {"assignment": "CL1.T1", "outcome": "fixed", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err)

        wrong_route, is_err = arch.call_tool(
            "mr_settle",
            {
                "assignment": "CL1.T1",
                "permit": w1["permit"],
                "native_id": "n-cl1",
                "child_id": "c-cl1",
                "skill_hash": hashes["developer"],
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(wrong_route["state"], "submitted")
        self.assertIn("receipt", [f["code"] for f in wrong_route["findings"]])

        ok_settle, is_err = arch.call_tool(
            "mr_settle",
            {
                "assignment": "CL1.T1",
                "permit": w1["permit"],
                "native_id": "n-cl1",
                "child_id": "c-cl1",
                "skill_hash": hashes["developer"],
                "route": "openai/gpt-5.4",
            },
        )
        self.assertFalse(is_err, ok_settle)
        self.assertEqual(ok_settle["state"], "verified")

        rev, is_err = arch.call_tool("mr_review", {"batch": "CL1"})
        self.assertFalse(is_err)
        self.assertEqual(rev["records"][0]["route"], "openai/gpt-5.4")

    def test_validate_all_before_mutate_multi_blocker_diagnostics(self):
        arch = self.open_mcp(role="architect")

        # 1. mr_plan returns ALL baseline + protected + task blockers in ONE call (zero mutation).
        (self.repo / "src.txt").write_text("dirty-before-plan\n", encoding="utf-8")
        bad_ro = reader_task("T1")
        bad_ro["operations"] = [{"path": "src.txt", "op": "modify"}]
        bad_w = writer_task("T2", "src.txt", "create")
        bad_plan = {
            "schema": 1,
            "batch": "VA1",
            "baseline": "0" * 40,
            "protected": ["does-not-exist.txt"],
            "tasks": [bad_ro, bad_w],
        }
        err_plan, is_err = arch.call_tool("mr_plan", {"plan": bad_plan})
        self.assertTrue(is_err)
        codes = {e["code"] for e in err_plan["errors"]}
        self.assertGreaterEqual(len(err_plan["errors"]), 4)
        self.assertIn("baseline", codes)
        self.assertIn("protected_input", codes)
        self.assertIn("read_only", codes)
        self.assertIn("operation", codes)

        subprocess.run(["git", "checkout", "--", "src.txt"], cwd=self.repo, check=True)

        # 2. mr_settle with multiple recoverable receipt errors discloses ALL blockers WITHOUT blocking batch!
        _, is_err = arch.call_tool("mr_plan", {"plan": make_plan("VA2", self.head, [writer_task("T1")])})
        self.assertFalse(is_err)
        wave, _ = arch.call_tool(
            "mr_activate_wave",
            {"batch": "VA2", "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
        )
        permit = wave["assignments"][0]["permit"]
        (self.repo / "src.txt").write_text("v-va2\n", encoding="utf-8")
        _, is_err = arch.call_tool(
            "mr_submit",
            {"assignment": "VA2.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err)

        multi_bad, is_err = arch.call_tool(
            "mr_settle",
            {
                "assignment": "VA2.T1",
                "permit": permit,
                "native_id": "n-va2",
                "child_id": "c-va2",
                "skill_hash": "b" * 64,
                "route": "wrong/route",
                "events": ["HASH"],
                "pending": 1,
            },
        )
        self.assertTrue(is_err)
        # MUST NOT permanently block the batch on recoverable receipt errors!
        self.assertEqual(multi_bad["state"], "submitted")
        fcodes = {f["code"] for f in multi_bad["findings"]}
        self.assertIn("skill_hash", fcodes)
        self.assertIn("receipt", fcodes)
        self.assertIn("unsettled", fcodes)
        self.assertGreaterEqual(len(multi_bad["errors"]), 4)

        # Clean retry immediately succeeds!
        ok_settle, is_err = arch.call_tool(
            "mr_settle",
            {
                "assignment": "VA2.T1",
                "permit": permit,
                "native_id": "n-va2",
                "child_id": "c-va2",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, ok_settle)
        self.assertEqual(ok_settle["state"], "verified")

        # 3. mr_close discloses ALL missing attestations + drift together in ONE call without mutating state!
        (self.repo / "extra.txt").write_text("drift\n", encoding="utf-8")
        bad_close, is_err = arch.call_tool(
            "mr_close",
            {"action": "accept", "batch": "VA2", "pending": 1},
        )
        self.assertTrue(is_err)
        close_fields = {e.get("field") for e in bad_close["errors"]}
        self.assertIn("pending", close_fields)
        self.assertIn("native_settled", close_fields)
        self.assertIn("reason", close_fields)
        self.assertIn("scope_reviewed", close_fields)
        self.assertIn("checks_passed", close_fields)
        self.assertGreaterEqual(len(bad_close["errors"]), 6)

        # Clean up drift and accept cleanly.
        (self.repo / "extra.txt").unlink()
        closed, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "accept",
                "batch": "VA2",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "verified",
            },
        )
        self.assertFalse(is_err, closed)
        self.assertEqual(closed["state"], "accepted")


class V34Phase3bWorktreeAcceptance(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.cli = skills_cli.package(self.root / "portable", binary=CLI)
        self.repo = self.root / "repo"
        self.head = init_repo(self.repo)
        self.env = dict(os.environ, MODELRELAY_AGENT_HOME=str(self.root / "agent-home"))
        self.worktrees: list[Path] = []
        self.addCleanup(self._cleanup_worktrees)

    def _cleanup_worktrees(self):
        for wt in self.worktrees:
            if wt.exists():
                subprocess.run(
                    ["git", "worktree", "remove", "--force", str(wt)],
                    cwd=self.repo,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )

    def add_worktree(self, name: str, ref=None) -> Path:
        wt = self.root / name
        subprocess.run(
            ["git", "worktree", "add", "--detach", str(wt), ref or self.head],
            cwd=self.repo,
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        self.worktrees.append(wt)
        return wt

    def open_mcp(self, repo=None, role=None, relay_url=None) -> McpClient:
        target = repo or self.repo
        mcp = McpClient(self.cli, self.env, target, role=role, relay_url=relay_url)
        self.addCleanup(mcp.close)
        mcp.request("initialize", {"roots": [{"uri": target.as_uri()}]})
        return mcp

    def test_parallel_worktree_writers_shared_generated_workspace_and_wave2_sync_worktree(self):
        srv, url = start_capacity_server(max_parallel=2)
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)

        gen_ws = [{"path": "ignored-dir", "kind": "generated", "ops": ["create", "modify", "delete"]}]
        t1 = writer_task("T1", "src.txt", "modify")
        t1["workspaces"] = gen_ws
        t2 = writer_task("T2", "second.txt", "create")
        t2["workspaces"] = gen_ws
        t3 = writer_task("T3", "third.txt", "create", deps=[["T1", "completed"], ["T2", "completed"]])
        t4 = writer_task("T4", "fourth.txt", "create", deps=[["T1", "completed"], ["T2", "completed"]])
        plan = make_plan("WT1", self.head, [t1, t2, t3, t4])

        arch = self.open_mcp(role="architect", relay_url=url)
        coord = self.open_mcp(role="coordinator", relay_url=url)

        _, is_err = arch.call_tool("mr_plan", {"plan": plan})
        self.assertFalse(is_err)

        # Wave 1: 2 disjoint writers sharing gitignored generated workspace -> auto worktree isolation!
        wave1, is_err = coord.call_tool("mr_activate_wave", {"batch": "WT1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err, wave1)
        self.assertEqual(wave1["waveSize"], 2)
        self.assertEqual(wave1["maxConcurrentWriters"], 2)
        a1, a2 = wave1["assignments"]
        self.assertEqual(a1["dispatch"]["isolation"], "worktree")
        self.assertEqual(a2["dispatch"]["isolation"], "worktree")
        self.assertNotIn("syncWorktreeRequired", a1["dispatch"])
        self.assertNotIn("syncWorktreeRequired", a2["dispatch"])

        # Main checkout submit MUST fail closed with worktree_required!
        dev_main = self.open_mcp(repo=self.repo, role="developer", relay_url=url)
        bad_main, is_err = dev_main.call_tool(
            "mr_submit",
            {"assignment": "WT1.T1", "outcome": "bad", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(bad_main["code"], "worktree_required")

        # Create real linked worktrees W1 & W2 at baseline HEAD.
        w1 = self.add_worktree("wt-t1")
        w2 = self.add_worktree("wt-t2")
        dev1 = self.open_mcp(repo=w1, role="developer", relay_url=url)
        dev2 = self.open_mcp(repo=w2, role="developer", relay_url=url)

        # Both developers write deliverables AND churn shared gitignored generated workspace ignored-dir/!
        (w1 / "src.txt").write_text("from-w1\n", encoding="utf-8")
        (w1 / "ignored-dir").mkdir()
        (w1 / "ignored-dir/build.o").write_text("w1-obj-v1\n", encoding="utf-8")
        # 6426346 preservation: stray regular create inside worktree is recoverable error (not blocked!).
        (w1 / "stray.tmp").write_text("oops\n", encoding="utf-8")

        rej1, is_err = dev1.call_tool(
            "mr_submit",
            {"assignment": "WT1.T1", "outcome": "w1", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(rej1["state"], "active")
        self.assertEqual(rej1["next"], "correct_submission")
        (w1 / "stray.tmp").unlink()

        sub1, is_err = dev1.call_tool(
            "mr_submit",
            {"assignment": "WT1.T1", "outcome": "w1", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err, sub1)
        self.assertEqual(sub1["state"], "submitted")

        # 42a4f72 preservation: post-submit rebuild inside generated workspace MUST NOT trigger post_submission_drift!
        (w1 / "ignored-dir/build.o").write_text("w1-obj-v2-post-submit\n", encoding="utf-8")

        (w2 / "second.txt").write_text("from-w2\n", encoding="utf-8")
        (w2 / "ignored-dir").mkdir()
        (w2 / "ignored-dir/build.o").write_text("w2-obj-v1\n", encoding="utf-8")
        sub2, is_err = dev2.call_tool(
            "mr_submit",
            {"assignment": "WT1.T2", "outcome": "w2", "checks": {"unit": 0}, "deliverables": {"code": "second.txt"}},
        )
        self.assertFalse(is_err, sub2)
        (w2 / "ignored-dir/build.o").write_text("w2-obj-v2-post-submit\n", encoding="utf-8")

        # Settle T1 with default cleanup_worktree (false) -> deliverables integrated, W1 preserved, generated NOT copied!
        s1, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT1.T1",
                "permit": a1["permit"],
                "native_id": "n-w1",
                "child_id": "c-w1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, s1)
        self.assertEqual(s1["worktreeCleaned"], False)
        self.assertTrue(w1.exists())
        self.assertEqual((self.repo / "src.txt").read_text(encoding="utf-8"), "from-w1\n")
        self.assertFalse((self.repo / "ignored-dir/build.o").exists())

        # Child T2 exits before Coordinator settles with opt-in cleanup_worktree: true!
        dev2.close()
        s2, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT1.T2",
                "permit": a2["permit"],
                "native_id": "n-w2",
                "child_id": "c-w2",
                "skill_hash": TEST_SKILL_HASH,
                "cleanup_worktree": True,
            },
        )
        self.assertFalse(is_err, s2)
        self.assertEqual(s2["worktreeCleaned"], True)
        self.assertFalse(w2.exists())
        self.assertEqual((self.repo / "second.txt").read_text(encoding="utf-8"), "from-w2\n")
        self.assertEqual(s2["state"], "eligible")

        # Wave 2: main checkout now has uncommitted settled edits from Wave 1 -> syncWorktreeRequired == True!
        wave2, is_err = coord.call_tool("mr_activate_wave", {"batch": "WT1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err, wave2)
        self.assertEqual(wave2["waveSize"], 2)
        a3, a4 = wave2["assignments"]
        self.assertEqual(a3["dispatch"]["isolation"], "worktree")
        self.assertEqual(a3["dispatch"]["syncWorktreeRequired"], True)
        self.assertIn("sync_worktree", a3["dispatch"]["brief"])

        w3 = self.add_worktree("wt-t3")
        w4 = self.add_worktree("wt-t4")
        dev3 = self.open_mcp(repo=w3, role="developer", relay_url=url)
        dev4 = self.open_mcp(repo=w4, role="developer", relay_url=url)

        # Attempting submit before sync_worktree fails closed with worktree_sync_required!
        (w3 / "third.txt").write_text("from-w3\n", encoding="utf-8")
        unsynced, is_err = dev3.call_tool(
            "mr_submit",
            {"assignment": "WT1.T3", "outcome": "w3", "checks": {"unit": 0}, "deliverables": {"code": "third.txt"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(unsynced["code"], "worktree_sync_required")
        (w3 / "third.txt").unlink()

        # Sync Wave 1 settled deltas cleanly into W3 & W4.
        sync3, is_err = dev3.call_tool("mr_submit", {"action": "sync_worktree", "assignment": "WT1.T3", "worktree": str(w3)})
        self.assertFalse(is_err, sync3)
        self.assertEqual(sorted(sync3["syncedPaths"]), ["second.txt", "src.txt"])
        self.assertEqual((w3 / "src.txt").read_text(encoding="utf-8"), "from-w1\n")
        self.assertEqual((w3 / "second.txt").read_text(encoding="utf-8"), "from-w2\n")

        sync4, is_err = dev4.call_tool("mr_submit", {"action": "sync_worktree", "assignment": "WT1.T4", "worktree": str(w4)})
        self.assertFalse(is_err, sync4)

        (w3 / "third.txt").write_text("from-w3\n", encoding="utf-8")
        (w4 / "fourth.txt").write_text("from-w4\n", encoding="utf-8")
        _, is_err = dev3.call_tool(
            "mr_submit",
            {"assignment": "WT1.T3", "outcome": "w3", "checks": {"unit": 0}, "deliverables": {"code": "third.txt"}},
        )
        self.assertFalse(is_err)
        _, is_err = dev4.call_tool(
            "mr_submit",
            {"assignment": "WT1.T4", "outcome": "w4", "checks": {"unit": 0}, "deliverables": {"code": "fourth.txt"}},
        )
        self.assertFalse(is_err)

        _, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT1.T3",
                "permit": a3["permit"],
                "native_id": "n-w3",
                "child_id": "c-w3",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err)
        s4, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT1.T4",
                "permit": a4["permit"],
                "native_id": "n-w4",
                "child_id": "c-w4",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, s4)
        self.assertEqual(s4["state"], "verified")
        self.assertEqual((self.repo / "third.txt").read_text(encoding="utf-8"), "from-w3\n")
        self.assertEqual((self.repo / "fourth.txt").read_text(encoding="utf-8"), "from-w4\n")

        rev, is_err = arch.call_tool("mr_review", {"batch": "WT1"})
        self.assertFalse(is_err, rev)
        self.assertEqual(rev["records"][0]["isolation"], "worktree")
        self.assertTrue(rev["records"][0]["worktreePath"])

        closed, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "accept",
                "batch": "WT1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "all 4 parallel worktree tasks verified",
            },
        )
        self.assertFalse(is_err, closed)
        self.assertEqual(closed["state"], "accepted")

    def test_worktree_negative_gates_overlap_reader_active_amend_and_post_drift(self):
        srv, url = start_capacity_server(max_parallel=2)
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)
        arch = self.open_mcp(role="architect", relay_url=url)
        coord = self.open_mcp(role="coordinator", relay_url=url)

        # 1a. Overlapping grants without dependency edge are rejected fail-closed at plan time.
        overlap_plan = make_plan(
            "WT_OV",
            self.head,
            [writer_task("T1", "src.txt", "modify"), writer_task("T2", "src.txt", "modify")],
        )
        ov_err, is_err = arch.call_tool("mr_plan", {"plan": overlap_plan})
        self.assertTrue(is_err)
        self.assertIn("undeclared_overlap", {e["code"] for e in ov_err["errors"]})

        # 1b. Grant-vs-workspace overlap serializes to waveSize == 1 even when max_parallel == 2.
        t1_sub = writer_task("T1", "sub/a.txt", "create")
        t2_ws = writer_task("T2", "second.txt", "create")
        t2_ws["workspaces"] = [{"path": "sub", "kind": "research", "ops": ["create"]}]
        ws_ov_plan = make_plan("WT_WSOV", self.head, [t1_sub, t2_ws])
        _, is_err = arch.call_tool("mr_plan", {"plan": ws_ov_plan})
        self.assertFalse(is_err)
        ov_wave, is_err = coord.call_tool("mr_activate_wave", {"batch": "WT_WSOV", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err, ov_wave)
        self.assertEqual(ov_wave["waveSize"], 1)
        self.assertEqual(ov_wave["assignments"][0]["dispatch"]["isolation"], "shared")
        _, _ = arch.call_tool("mr_close", {"action": "block", "batch": "WT_WSOV"})
        _, _ = arch.call_tool("mr_close", {"action": "abandon", "batch": "WT_WSOV", "native_settled": True, "reason": "reset"})

        # 2. Mixed readOnly + explicit worktree writer: reader_active non-destructive refusal + amend_scope in worktree!
        mix_plan = make_plan(
            "WT_MIX",
            self.head,
            [writer_task("T1", "src.txt", "modify"), reader_task("T2")],
        )
        frozen, is_err = arch.call_tool("mr_plan", {"plan": mix_plan})
        self.assertFalse(is_err, frozen)
        binding = frozen["binding"]
        mix_wave, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "WT_MIX", "skill_hash": TEST_SKILL_HASH, "isolation": "worktree"},
        )
        self.assertFalse(is_err, mix_wave)
        self.assertEqual(mix_wave["waveSize"], 2)
        wa1, wa2 = mix_wave["assignments"]
        self.assertEqual(wa1["dispatch"]["isolation"], "worktree")
        self.assertEqual(wa2["dispatch"]["isolation"], "shared")

        wt = self.add_worktree("wt-mix")
        dev_wt = self.open_mcp(repo=wt, role="developer", relay_url=url)
        dev_ro = self.open_mcp(repo=self.repo, role="developer", relay_url=url)

        # Writer modifies src.txt AND creates an omitted ignored-dir cache file -> triggers blocked + amend_scope in wt!
        (wt / "src.txt").write_text("mix-v1\n", encoding="utf-8")
        (wt / "ignored-dir").mkdir()
        (wt / "ignored-dir/cache.bin").write_text("wt-cache\n", encoding="utf-8")
        # Force critical unexpected by touching a non-ignored nested subdir? Wait: ignored-dir is gitignored and regular
        # create is recoverable; let's create ignored-dir/cache.bin then amend_scope cleanly!
        rej_wt, is_err = dev_wt.call_tool(
            "mr_submit",
            {"assignment": "WT_MIX.T1", "outcome": "mix", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(rej_wt["state"], "active")
        wt_cache_hash = sha256_file(wt / "ignored-dir/cache.bin")

        # Architect amends scope directly against worktree artifact without redispatching Developer!
        amended, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "amend_scope",
                "assignment": "WT_MIX.T1",
                "plan_hash": binding,
                "revision": 1,
                "scope_reviewed": True,
                "reason": "allow generated ignored-dir artifact in worktree",
                "workspaces": [{"path": "ignored-dir", "kind": "generated", "ops": ["create"]}],
                "file_hashes": {"ignored-dir/cache.bin": wt_cache_hash},
            },
        )
        self.assertFalse(is_err, amended)
        self.assertEqual(amended["state"], "submitted")

        # Settling worktree writer while reader T2 is still active refuses non-destructively with reader_active!
        ro_block, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT_MIX.T1",
                "permit": wa1["permit"],
                "native_id": "n-mix1",
                "child_id": "c-mix1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(ro_block["code"], "reader_active")

        # Settle reader T2 first, then worktree writer T1 settles cleanly!
        _, is_err = dev_ro.call_tool(
            "mr_submit",
            {"assignment": "WT_MIX.T2", "outcome": "read", "checks": {"inspect": 0}, "deliverables": {"report": "ok"}},
        )
        self.assertFalse(is_err)
        _, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT_MIX.T2",
                "permit": wa2["permit"],
                "native_id": "n-mix2",
                "child_id": "c-mix2",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err)

        ok_mix, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT_MIX.T1",
                "permit": wa1["permit"],
                "native_id": "n-mix1",
                "child_id": "c-mix1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, ok_mix)
        self.assertEqual(ok_mix["state"], "verified")
        self.assertEqual((self.repo / "src.txt").read_text(encoding="utf-8"), "mix-v1\n")
        _, is_err = arch.call_tool(
            "mr_close",
            {
                "action": "accept",
                "batch": "WT_MIX",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "verified",
            },
        )
        self.assertFalse(is_err)

        # 3. Post-submission drift inside worktree fails closed to blocked without modifying main checkout!
        subprocess.run(["git", "checkout", "--", "src.txt"], cwd=self.repo, check=True)
        drift_plan = make_plan("WT_DRIFT", self.head, [writer_task("T1", "src.txt", "modify")])
        _, is_err = arch.call_tool("mr_plan", {"plan": drift_plan})
        self.assertFalse(is_err)
        dw, is_err = coord.call_tool(
            "mr_activate_wave",
            {"batch": "WT_DRIFT", "skill_hash": TEST_SKILL_HASH, "isolation": "worktree"},
        )
        self.assertFalse(is_err, dw)
        w_drift = self.add_worktree("wt-drift")
        dev_drift = self.open_mcp(repo=w_drift, role="developer", relay_url=url)
        (w_drift / "src.txt").write_text("submitted-v1\n", encoding="utf-8")
        _, is_err = dev_drift.call_tool(
            "mr_submit",
            {"assignment": "WT_DRIFT.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err)
        # Tamper with granted deliverable AFTER submit!
        (w_drift / "src.txt").write_text("tampered-v2\n", encoding="utf-8")
        drifted, is_err = coord.call_tool(
            "mr_settle",
            {
                "assignment": "WT_DRIFT.T1",
                "permit": dw["assignments"][0]["permit"],
                "native_id": "n-dr1",
                "child_id": "c-dr1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(drifted["state"], "blocked")
        self.assertIn("post_submission_drift", [f["code"] for f in drifted["findings"]])
        # Main checkout untouched!
        self.assertEqual((self.repo / "src.txt").read_text(encoding="utf-8"), "v0\n")


class V34Phase4LoggingAcceptance(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.cli = skills_cli.package(self.root / "portable", binary=CLI)
        self.logs_dir = self.cli.parent / "logs"

    def run_cli(self, *args: str) -> subprocess.CompletedProcess:
        return subprocess.run(
            [str(self.cli), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
        )

    def test_modelrelay_logs_cli_filtering_tail_malformed_and_size_bound(self):
        # Empty logs directory returns clean empty result.
        empty = self.run_cli("logs", "--json")
        self.assertEqual(empty.returncode, 0, empty.stderr)
        empty_data = json.loads(empty.stdout)
        self.assertIsNone(empty_data["file"])
        self.assertEqual(empty_data["entries"], [])

        # Populate two structured JSONL operator logs (older & newer) + one malformed line.
        self.logs_dir.mkdir(parents=True, exist_ok=True)
        old_log = self.logs_dir / "operator-20260101T000001Z-100.jsonl"
        new_log = self.logs_dir / "operator-20260102T000002Z-200.jsonl"
        old_log.write_text(
            json.dumps(
                {
                    "schema": 1,
                    "ts": "2026-01-01T00:00:01.000Z",
                    "level": "info",
                    "component": "operator",
                    "event": "startup",
                    "pid": 100,
                    "run_id": "run-old",
                }
            )
            + "\n",
            encoding="utf-8",
        )
        records = [
            {
                "schema": 1,
                "ts": "2026-01-02T00:00:02.001Z",
                "level": "debug",
                "component": "proxy",
                "event": "accept",
                "pid": 200,
                "run_id": "run-new",
            },
            {
                "schema": 1,
                "ts": "2026-01-02T00:00:02.100Z",
                "level": "info",
                "component": "operator",
                "event": "ready",
                "pid": 200,
                "run_id": "run-new",
            },
            {
                "schema": 1,
                "ts": "2026-01-02T00:00:03.250Z",
                "level": "warn",
                "component": "operator",
                "event": "client_disconnected",
                "pid": 200,
                "run_id": "run-new",
            },
            {
                "schema": 1,
                "ts": "2026-01-02T00:00:04.500Z",
                "level": "error",
                "component": "scheduler",
                "event": "blocked",
                "pid": 200,
                "run_id": "run-new",
                "reason": "QuiescenceUnverified",
                "detail": "prediction config drift",
            },
        ]
        new_log.write_text(
            "\n".join(json.dumps(r) for r in records) + "\n{corrupt-json-line\n",
            encoding="utf-8",
        )

        # Default selects newest log, counts malformed lines, preserves all 4 valid entries.
        res = self.run_cli("logs", "--json")
        self.assertEqual(res.returncode, 0, res.stderr)
        data = json.loads(res.stdout)
        self.assertTrue(data["file"].endswith("operator-20260102T000002Z-200.jsonl"))
        self.assertEqual(len(data["available_files"]), 2)
        self.assertEqual(data["total_parsed"], 4)
        self.assertEqual(data["malformed_lines"], 1)
        self.assertEqual(len(data["entries"]), 4)

        # Filter by --level warn --component scheduler --run run-new --tail 1.
        filt = self.run_cli(
            "logs",
            "--json",
            "--level",
            "warn",
            "--component",
            "scheduler",
            "--run",
            "run-new",
            "--tail",
            "1",
        )
        self.assertEqual(filt.returncode, 0, filt.stderr)
        fdata = json.loads(filt.stdout)
        self.assertEqual(len(fdata["entries"]), 1)
        self.assertEqual(fdata["entries"][0]["event"], "blocked")
        self.assertEqual(fdata["entries"][0]["reason"], "QuiescenceUnverified")

        # Human-readable output includes structured fields and malformed summary.
        text_res = self.run_cli("logs", "--level", "warn")
        self.assertEqual(text_res.returncode, 0, text_res.stderr)
        self.assertIn("client_disconnected", text_res.stdout)
        self.assertIn("QuiescenceUnverified", text_res.stdout)
        self.assertIn("1 malformed lines skipped", text_res.stdout)

        # Explicit --file reads older log cleanly.
        old_res = self.run_cli("logs", "--json", "--file", str(old_log))
        self.assertEqual(old_res.returncode, 0, old_res.stderr)
        odata = json.loads(old_res.stdout)
        self.assertEqual(len(odata["entries"]), 1)
        self.assertEqual(odata["entries"][0]["run_id"], "run-old")

        # Oversized (> 16 MiB) log file is refused fail-closed.
        big = self.root / "huge.jsonl"
        with big.open("wb") as f:
            f.truncate(16 * 1024 * 1024 + 1)
        bad_big = self.run_cli("logs", "--file", str(big))
        self.assertNotEqual(bad_big.returncode, 0)
        self.assertIn("16 MiB", bad_big.stderr)


if __name__ == "__main__":
    unittest.main()
