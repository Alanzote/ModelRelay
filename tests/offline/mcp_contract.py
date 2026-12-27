"""Independent offline contract acceptance for `modelrelay mcp` and short-residency switch telemetry."""
import concurrent.futures
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import simulation
from provider_and_mcp_acceptance import CLI, McpClient, init_repo, make_plan, reader_task, start_capacity_server, writer_task

TEST_SKILL_HASH = "a" * 64


class McpContract(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.repo = self.root / "project"
        self.head = init_repo(self.repo)
        self.env = dict(os.environ, MODELRELAY_AGENT_HOME=str(self.root / "state"))

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True)

    def write(self, rel: str, text: str):
        p = self.repo / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8")

    def open_mcp(self, relay_url="http://127.0.0.1:1"):
        mcp = McpClient(CLI, self.env, self.repo, relay_url=relay_url)
        mcp.request("initialize", {"roots": [{"uri": self.repo.as_uri()}]})
        self.addCleanup(mcp.close)
        return mcp

    def test_dependencies_committed_approval_and_atomic_next_chaining(self):
        t1 = writer_task("T1", "src.txt", "modify")
        t2 = writer_task("T2", "second.txt", "create", deps=[["T1", "committed"]])
        t3 = writer_task("T3", "third.txt", "create", deps=[["T2", "verified"]])
        mcp = self.open_mcp()

        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("D1", self.head, [t1, t2, t3])})
        self.assertFalse(is_err)

        # Missing skill receipt + omitted skill_hash fails closed.
        missing, is_err = mcp.call_tool("mr_activate_wave", {"batch": "D1"})
        self.assertTrue(is_err)
        self.assertEqual(missing["code"], "skill_not_installed")

        w1, is_err = mcp.call_tool("mr_activate_wave", {"batch": "D1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        a1 = w1["assignments"][0]
        self.write("src.txt", "v1\n")
        _, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "D1.T1", "outcome": "t1 done", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err)
        s1, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "D1.T1",
                "permit": a1["permit"],
                "native_id": "n1",
                "child_id": "c1",
                "skill_hash": TEST_SKILL_HASH,
                "next": True,
            },
        )
        self.assertFalse(is_err)
        # Committed gate blocks auto-activation until root commits and approves.
        self.assertEqual(s1["state"], "review_required")
        self.assertEqual(s1["next"], "architect_approval")
        self.assertEqual(s1["pendingApproval"], ["T1"])

        # Approving before committing fails closed.
        no_commit, is_err = mcp.call_tool(
            "mr_close",
            {
                "action": "approve",
                "assignment": "D1.T1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "before commit",
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(no_commit["code"], "commit")

        # Commit cleanly (HEAD^ == baseline), then approve D1.T1.
        self.git("add", "src.txt")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "land T1")
        approved, is_err = mcp.call_tool(
            "mr_close",
            {
                "action": "approve",
                "assignment": "D1.T1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "T1 committed and verified",
            },
        )
        self.assertFalse(is_err)
        self.assertEqual(approved["state"], "eligible")

        # Activate T2, settle with next=True -> atomically chains into T3!
        w2, is_err = mcp.call_tool("mr_activate_wave", {"batch": "D1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        a2 = w2["assignments"][0]
        self.write("second.txt", "two\n")
        _, is_err = mcp.call_tool(
            "mr_submit",
            {
                "assignment": "D1.T2",
                "outcome": "t2 done",
                "checks": {"unit": 0},
                "deliverables": {"code": "second.txt"},
            },
        )
        self.assertFalse(is_err)
        chained, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "D1.T2",
                "permit": a2["permit"],
                "native_id": "n2",
                "child_id": "c2",
                "skill_hash": TEST_SKILL_HASH,
                "next": True,
            },
        )
        self.assertFalse(is_err)
        self.assertEqual(chained["settled"], "D1.T2")
        self.assertEqual(chained["waveSize"], 1)
        a3 = chained["assignments"][0]
        self.assertEqual(a3["assignment"], "D1.T3")
        self.assertNotIn(a3["permit"], a3["dispatch"]["brief"])

        self.write("third.txt", "three\n")
        _, is_err = mcp.call_tool(
            "mr_submit",
            {
                "assignment": "D1.T3",
                "outcome": "t3 done",
                "checks": {"unit": 0},
                "deliverables": {"code": "third.txt"},
            },
        )
        self.assertFalse(is_err)
        s3, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "D1.T3",
                "permit": a3["permit"],
                "native_id": "n3",
                "child_id": "c3",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err)
        self.assertEqual(s3["state"], "verified")
        self.assertIn("mr_close", s3["action"])

    def test_predicates_unchanged_verify_only_and_preview_patches(self):
        self.write("reg.txt", "orig\n")
        self.git("add", "reg.txt")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "add reg")
        head = self.git("rev-parse", "HEAD").strip()

        t1 = {
            "id": "T1",
            "objective": "Conditional registration and verify-only check",
            "operations": [
                {"path": "src.txt", "op": "modify"},
                {"path": "reg.txt", "op": "modify", "predicate": "needs_reg"},
            ],
            "needs": ["src.txt", "reg.txt"],
            "checks": ["unit"],
            "deliverables": ["code"],
            "dependencies": [],
            "previewPaths": ["src.txt", "reg.txt"],
        }
        mcp = self.open_mcp()
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("P1", head, [t1])})
        self.assertFalse(is_err)
        w, is_err = mcp.call_tool("mr_activate_wave", {"batch": "P1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        a = w["assignments"][0]

        # Modify reg.txt without predicate fact, omit src.txt without unchanged -> correct_submission (not blocked).
        self.write("reg.txt", "registered\n")
        bad_sub, is_err = mcp.call_tool(
            "mr_submit",
            {
                "assignment": "P1.T1",
                "outcome": "partial",
                "checks": {"unit": 0},
                "deliverables": {"code": "reg.txt"},
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(bad_sub["next"], "correct_submission")
        codes = {f["code"] for f in bad_sub["findings"]}
        self.assertEqual(codes, {"predicate", "missing_change"})

        # Supply predicate + unchanged declaration for src.txt -> succeeds with unchanged_claimed info.
        ok_sub, is_err = mcp.call_tool(
            "mr_submit",
            {
                "assignment": "P1.T1",
                "outcome": "registered and verified src.txt",
                "checks": {"unit": 0},
                "deliverables": {"code": "reg.txt"},
                "predicates": {"needs_reg": "new entry registered"},
                "unchanged": {"src.txt": "already compliant"},
            },
        )
        self.assertFalse(is_err)
        self.assertEqual(ok_sub["findings"][0]["code"], "unchanged_claimed")
        self.assertEqual(ok_sub["findings"][0]["severity"], "info")

        _, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "P1.T1",
                "permit": a["permit"],
                "native_id": "n1",
                "child_id": "c1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err)

        rev, is_err = mcp.call_tool(
            "mr_review",
            {"batch": "P1", "diff_assignment": "P1.T1", "diff_filter": "all", "include_patches": True},
        )
        self.assertFalse(is_err)
        self.assertEqual(rev["settledSummary"]["unchangedClaimed"][0]["path"], "src.txt")
        self.assertIn("+registered", rev["diff"]["patches"][0])

    def test_protected_drift_read_only_reverted_write_and_native_identity_checks(self):
        # 1. Protected path edit blocks submission immediately.
        mcp = self.open_mcp()
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("S1", self.head, [writer_task("T1")])})
        self.assertFalse(is_err)
        mcp.call_tool("mr_activate_wave", {"batch": "S1", "skill_hash": TEST_SKILL_HASH})
        self.write("protected.txt", "tampered\n")
        sub, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "S1.T1", "outcome": "oops", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(sub["state"], "blocked")
        self.assertIn("protected", [f["code"] for f in sub["findings"]])

        # Abandon cleanly, reset working tree.
        _, is_err = mcp.call_tool(
            "mr_close", {"action": "abandon", "batch": "S1", "native_settled": True, "reason": "protected edit"}
        )
        self.assertFalse(is_err)
        self.git("checkout", "--", "protected.txt")

        # 2. Archive-aware reference and batch_reuse refusal.
        srv, url = start_capacity_server(max_parallel=2)
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)
        mcp2 = self.open_mcp(relay_url=url)
        _, is_err = mcp2.call_tool("mr_plan", {"plan": make_plan("S2", self.head, [reader_task("T1"), reader_task("T2")])})
        self.assertFalse(is_err)

        arch, is_err = mcp2.call_tool("mr_status", {"batch": "S1"})
        self.assertTrue(is_err)
        self.assertEqual(arch["code"], "reference")
        self.assertIn("archived", arch["detail"])

        # 3. Reverted write during active reader wave triggers read_only_drift!
        w, is_err = mcp2.call_tool("mr_activate_wave", {"batch": "S2", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        self.assertEqual(w["waveSize"], 2)
        self.write("src.txt", "transient\n")
        self.write("src.txt", "v0\n")
        ro_fail, is_err = mcp2.call_tool(
            "mr_submit",
            {
                "assignment": "S2.T1",
                "outcome": "checked",
                "checks": {"inspect": 0},
                "deliverables": {"report": "ok"},
            },
        )
        self.assertTrue(is_err)
        self.assertIn("read_only_drift", [f["code"] for f in ro_fail["findings"]])
        self.assertEqual(ro_fail["state"], "blocked")

    def test_post_submission_drift_and_invalid_native_ids(self):
        mcp = self.open_mcp()
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("N1", self.head, [writer_task("T1")])})
        self.assertFalse(is_err)
        w, _ = mcp.call_tool("mr_activate_wave", {"batch": "N1", "skill_hash": TEST_SKILL_HASH})
        a = w["assignments"][0]
        self.write("src.txt", "v1\n")
        _, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "N1.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        self.assertFalse(is_err)
        # Mutate after submit and pass ses_ native_id -> both post_submission_drift and native_identity caught!
        self.write("src.txt", "v2-after-submit\n")
        bad, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "N1.T1",
                "permit": a["permit"],
                "native_id": "ses_fake",
                "child_id": "ses_fake",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertTrue(is_err)
        codes = {f["code"] for f in bad["findings"]}
        self.assertIn("post_submission_drift", codes)
        self.assertIn("native_identity", codes)
        self.assertEqual(bad["state"], "blocked")

    def test_accept_settled_fail_closed_on_drift_and_concurrent_mcp_lock(self):
        t1 = writer_task("T1", "src.txt", "modify")
        t2 = writer_task("T2", "second.txt", "create", deps=[["T1", "completed"]])
        mcp = self.open_mcp()
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("A1", self.head, [t1, t2])})
        self.assertFalse(is_err)
        w1, _ = mcp.call_tool("mr_activate_wave", {"batch": "A1", "skill_hash": TEST_SKILL_HASH})
        a1 = w1["assignments"][0]
        self.write("src.txt", "v1\n")
        mcp.call_tool(
            "mr_submit",
            {"assignment": "A1.T1", "outcome": "t1", "checks": {"unit": 0}, "deliverables": {"code": "src.txt"}},
        )
        mcp.call_tool(
            "mr_settle",
            {
                "assignment": "A1.T1",
                "permit": a1["permit"],
                "native_id": "n1",
                "child_id": "c1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        mcp.call_tool("mr_activate_wave", {"batch": "A1", "skill_hash": TEST_SKILL_HASH})
        self.write("second.txt", "drifted-t2\n")
        mcp.call_tool("mr_close", {"action": "block", "batch": "A1"})
        drift_err, is_err = mcp.call_tool(
            "mr_close",
            {
                "action": "accept_settled",
                "batch": "A1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "should fail on drift",
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(drift_err["code"], "drift")

        # Corrupt current.json checksum -> fails closed with binding error.
        current_json = next((self.root / "state").glob("*/current.json"))
        saved = current_json.read_bytes()
        current_json.write_bytes(saved.replace(b'"A1"', b'"AX"', 1))
        corrupt, is_err = mcp.call_tool("mr_status", {})
        self.assertTrue(is_err)
        self.assertEqual(corrupt["code"], "binding")
        current_json.write_bytes(saved)

        # Two concurrent MCP child processes safely serialize over owner.lock.
        def poll_status(_):
            c = McpClient(CLI, self.env, self.repo, relay_url="http://127.0.0.1:1")
            try:
                c.request("initialize", {"roots": [{"uri": self.repo.as_uri()}]})
                res, err = c.call_tool("mr_status", {"batch": "A1"})
                assert not err and res["state"] == "blocked"
                return res["batch"]
            finally:
                c.close()

        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            self.assertEqual(list(pool.map(poll_status, range(4))), ["A1"] * 4)

    def test_plan_schema_diagnostics_and_permit_file_chaining(self):
        mcp = self.open_mcp()
        tools_res = mcp.request("tools/list", {})
        by_name = {t["name"]: t for t in tools_res["result"]["tools"]}
        # mr_plan exposes full nested Plan/Task schema; mr_submit documents exit code 0.
        plan_props = by_name["mr_plan"]["inputSchema"]["properties"]["plan"]["properties"]
        task_req = plan_props["tasks"]["items"]["required"]
        self.assertIn("objective", task_req)
        self.assertIn("0", by_name["mr_submit"]["inputSchema"]["properties"]["checks"]["description"])

        # Missing task field produces actionable content-free diagnostic (no values echoed).
        bad_task = writer_task("T1")
        del bad_task["objective"]
        err, is_err = mcp.call_tool(
            "mr_plan", {"plan": make_plan("C1", self.head, [bad_task]), "validate_only": True}
        )
        self.assertTrue(is_err)
        self.assertEqual(err["code"], "schema")
        self.assertIn("missing required field 'objective'", err["detail"])

        # permit_dir + mr_settle(permit_file, next=True) chains T2 permit file and deletes T1 permit file.
        t1 = reader_task("T1")
        t2 = writer_task("T2", "src.txt", "modify", deps=[["T1", "verified"]])
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("C2", self.head, [t1, t2])})
        self.assertFalse(is_err)
        permit_dir = self.root / "private-permits"
        w1, is_err = mcp.call_tool(
            "mr_activate_wave",
            {"batch": "C2", "max_slots": 1, "permit_dir": str(permit_dir), "skill_hash": TEST_SKILL_HASH},
        )
        self.assertFalse(is_err)
        a1 = w1["assignments"][0]
        self.assertNotIn("permit", a1)
        pf1 = Path(a1["permitFile"])
        self.assertTrue(pf1.is_file())

        _, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "C2.T1", "outcome": "ok", "checks": {"inspect": 0}, "deliverables": {"report": "ok"}},
        )
        self.assertFalse(is_err)

        chained, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "C2.T1",
                "permit_file": str(pf1),
                "native_id": "n1",
                "child_id": "c1",
                "skill_hash": TEST_SKILL_HASH,
                "next": True,
            },
        )
        self.assertFalse(is_err)
        self.assertTrue(chained["permitFileDeleted"])
        self.assertFalse(pf1.exists())
        a2 = chained["assignments"][0]
        self.assertNotIn("permit", a2)
        pf2 = Path(a2["permitFile"])
        self.assertTrue(pf2.is_file())
        self.assertEqual(pf2.parent.resolve(), permit_dir.resolve())

    def test_generated_workspace_churn_does_not_cause_false_post_submission_drift(self):
        # 1. Post-submit & post-settle rebuild churn strictly inside a declared gitignored
        #    `generated` workspace must NOT trigger false post_submission_drift or close failure.
        mcp = self.open_mcp()
        t1 = writer_task("T1", "src.txt", "modify")
        t1["workspaces"] = [{"path": "build", "kind": "generated", "ops": ["create", "modify", "delete"]}]
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("G1", self.head, [t1])})
        self.assertFalse(is_err)

        w1, is_err = mcp.call_tool("mr_activate_wave", {"batch": "G1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        p1 = w1["assignments"][0]["permit"]

        self.write("src.txt", "updated\n")
        self.write("build/cache.o", "obj-v1\n")
        sub, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "G1.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "ok"}},
        )
        self.assertFalse(is_err, sub)

        # Simulate root running an independent verification build BEFORE mr_settle that relinks build/.
        self.write("build/cache.o", "obj-relinked\n")
        self.write("build/extra.o", "obj-extra\n")
        settled, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "G1.T1",
                "permit": p1,
                "native_id": "n-g1",
                "child_id": "c-g1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, settled)
        self.assertEqual(settled["state"], "verified")

        # Simulate another root verification rebuild AFTER mr_settle, before mr_review & mr_close(accept).
        self.write("build/extra.o", "obj-relinked-2\n")
        rev, is_err = mcp.call_tool("mr_review", {"batch": "G1"})
        self.assertFalse(is_err, rev)
        self.assertTrue(rev["settledSummary"]["driftFreeAfterSettled"])

        closed, is_err = mcp.call_tool(
            "mr_close",
            {
                "action": "accept",
                "batch": "G1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "verified with generated build churn",
            },
        )
        self.assertFalse(is_err, closed)
        self.assertEqual(closed["state"], "accepted")

        # Commit G1 and verify post-submit drift OUTSIDE declared generated workspaces still fails closed!
        subprocess.run(["git", "add", "src.txt"], cwd=self.repo, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "g1"],
            cwd=self.repo,
            check=True,
        )
        new_head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.repo, text=True).strip()

        t2 = writer_task("T1", "src.txt", "modify")
        t2["workspaces"] = [{"path": "build", "kind": "generated", "ops": ["create", "modify", "delete"]}]
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("G2", new_head, [t2])})
        self.assertFalse(is_err)
        w2, is_err = mcp.call_tool("mr_activate_wave", {"batch": "G2", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        p2 = w2["assignments"][0]["permit"]

        self.write("src.txt", "updated-2\n")
        _, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "G2.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "ok"}},
        )
        self.assertFalse(is_err)

        # Undeclared gitignored dir (ignored-dir/) edited after submit MUST still fail closed!
        self.write("ignored-dir/rogue.txt", "drift\n")
        bad, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "G2.T1",
                "permit": p2,
                "native_id": "n-g2",
                "child_id": "c-g2",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertTrue(is_err)
        self.assertEqual(bad["state"], "blocked")
        codes = {f["code"] for f in bad["findings"]}
        self.assertIn("post_submission_drift", codes)
        self.assertIn("unexpected", codes)

    def test_stray_writer_create_is_recoverable_while_modify_and_readonly_block(self):
        # 1. Writer creates a stray gitignored __pycache__/*.pyc -> mr_submit rejects with
        #    recoverable error (next=correct_submission, NOT blocked); deleting it lets resubmit pass.
        mcp = self.open_mcp()
        t1 = writer_task("T1", "src.txt", "modify")
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("R1", self.head, [t1])})
        self.assertFalse(is_err)
        w1, is_err = mcp.call_tool("mr_activate_wave", {"batch": "R1", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        p1 = w1["assignments"][0]["permit"]

        self.write("src.txt", "updated-r1\n")
        stray = self.repo / "ignored-dir/__pycache__/probe.cpython-39.pyc"
        self.write("ignored-dir/__pycache__/probe.cpython-39.pyc", "bytecode")

        rej, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "R1.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "ok"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(rej["state"], "active")
        self.assertEqual(rej["next"], "correct_submission")
        self.assertEqual(rej["findings"][0]["code"], "unexpected")
        self.assertEqual(rej["findings"][0]["severity"], "error")
        self.assertEqual(rej["findings"][0]["op"], "create")

        # Cleanup stray .pyc -> resubmit succeeds cleanly!
        stray.unlink()
        ok_sub, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "R1.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "ok"}},
        )
        self.assertFalse(is_err, ok_sub)
        self.assertEqual(ok_sub["state"], "submitted")

        settled, is_err = mcp.call_tool(
            "mr_settle",
            {
                "assignment": "R1.T1",
                "permit": p1,
                "native_id": "n-r1",
                "child_id": "c-r1",
                "skill_hash": TEST_SKILL_HASH,
            },
        )
        self.assertFalse(is_err, settled)
        closed, is_err = mcp.call_tool(
            "mr_close",
            {
                "action": "accept",
                "batch": "R1",
                "native_settled": True,
                "scope_reviewed": True,
                "checks_passed": True,
                "reason": "clean after stray pyc cleanup",
            },
        )
        self.assertFalse(is_err, closed)
        self.write("other.txt", "baseline-other\n")
        subprocess.run(["git", "add", "src.txt", "other.txt"], cwd=self.repo, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "r1"],
            cwd=self.repo,
            check=True,
        )
        h2 = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.repo, text=True).strip()

        # 2. Modifying an existing out-of-scope file MUST STILL hard-block (critical).
        t2 = writer_task("T1", "src.txt", "modify")
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("R2", h2, [t2])})
        self.assertFalse(is_err)
        _, is_err = mcp.call_tool("mr_activate_wave", {"batch": "R2", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        self.write("src.txt", "updated-r2\n")
        self.write("other.txt", "out-of-scope-modify\n")
        blk, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "R2.T1", "outcome": "ok", "checks": {"unit": 0}, "deliverables": {"code": "ok"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(blk["state"], "blocked")
        self.assertTrue(any(f["code"] == "unexpected" and f["severity"] == "critical" for f in blk["findings"]))

        # Reset R2 and prove readOnly task creating a stray .pyc STILL hard-blocks (read_only_drift).
        _, is_err = mcp.call_tool(
            "mr_close",
            {"action": "abandon", "batch": "R2", "native_settled": True, "reason": "reset"},
        )
        self.assertFalse(is_err)
        subprocess.run(["git", "checkout", "--", "src.txt", "other.txt"], cwd=self.repo, check=True)

        t3 = reader_task("T1")
        _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("R3", h2, [t3])})
        self.assertFalse(is_err)
        _, is_err = mcp.call_tool("mr_activate_wave", {"batch": "R3", "skill_hash": TEST_SKILL_HASH})
        self.assertFalse(is_err)
        self.write("ignored-dir/__pycache__/ro.pyc", "bytecode")
        ro_blk, is_err = mcp.call_tool(
            "mr_submit",
            {"assignment": "R3.T1", "outcome": "ok", "checks": {"inspect": 0}, "deliverables": {"report": "ok"}},
        )
        self.assertTrue(is_err)
        self.assertEqual(ro_blk["state"], "blocked")
        self.assertTrue(any(f["code"] == "read_only_drift" and f["severity"] == "critical" for f in ro_blk["findings"]))


class ShortResidencyTelemetry(unittest.TestCase):
    def test_short_residency_switches_counted_only_for_le_2_requests(self):
        with simulation.installation() as root, simulation.launch(root) as client:
            client.read(client.send("deep", stream=True))
            client.read(client.send("fast", stream=True))
            client.read(client.send("deep", stream=True))
            for _ in range(2):
                client.read(client.send("deep", stream=True))
            client.read(client.send("fast", stream=True))

            status = client.get("/status")
            metrics = client.get("/metrics")
            self.assertEqual(status["transitions"], 3)
            self.assertEqual(status["short_residency_switches"], 2)
            self.assertEqual(metrics["short_residency_switches"], 2)


if __name__ == "__main__":
    unittest.main()
