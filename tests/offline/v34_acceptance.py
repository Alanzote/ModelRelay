"""Independent offline acceptance tests for ModelRelay v3.4 Phase 3a:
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
from v33_acceptance import (
    CLI,
    McpClient,
    TEST_SKILL_HASH,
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
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "install v3.4 skills"],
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
        self.assertIn("READY v3.4 CL1/C/1", dry_coord["workflow"]["readyLine"])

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
        self.assertIn("READY v3.4 CL1.T1 developer openai/gpt-5.4", w1["dispatch"]["brief"])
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
            "schema": "v3-alpha",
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


if __name__ == "__main__":
    unittest.main()
