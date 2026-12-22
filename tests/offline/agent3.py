"""Offline black-box contract for the alpha. No installed operator or platform."""
import concurrent.futures
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

CLI = Path("target/debug/modelrelay-agent.exe" if os.name == "nt" else "target/debug/modelrelay-agent").resolve()


class Contract(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.repo = self.base / "project"
        self.repo.mkdir()
        self.env = dict(os.environ, MODELRELAY_AGENT_HOME=str(self.base / "state"))
        self.git("init", "-q")
        self.write(".gitignore", "build/\n.tools/\n_rea/\n")
        self.write("src", "initial")
        self.write("original", "pin")
        self.git("add", ".")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "base")
        self.head = self.git("rev-parse", "HEAD").strip()
        self.task = dict(id="T1", objective="Update renderer", operations=[dict(path="src", op="modify")],
                         checks=["test"], deliverables=["renderer"], dependencies=[], needs=["src"],
                         workspaces=[dict(path="build", kind="generated", ops=["create", "modify"]),
                                     dict(path="_rea/probes", kind="research", ops=["create"])])
        self.plan = dict(schema="v3-alpha", batch="B", baseline=self.head,
                         protected=["original"], tasks=[self.task])
        self.result = dict(assignment="B.T1", outcome="updated", checks={"test": 0},
                           delivered={"renderer": "src"}, predicates={})

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True)

    def write(self, name, data):
        path = self.repo / name
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(data)

    def file(self, data):
        p = self.base / "input.json"
        p.write_text(json.dumps(data))
        return str(p)

    def call(self, *args, ok=True):
        p = subprocess.run([CLI, *args], cwd=self.repo, env=self.env, capture_output=True, text=True, timeout=30)
        v = json.loads(p.stdout)
        self.assertEqual(v["schema"], "v3-alpha")
        self.assertEqual(v["ok"], p.returncode == 0)
        if ok is not None:
            self.assertEqual(v["ok"], ok, v)
        return v

    def activate(self):
        self.call("plan", self.file(self.plan))
        active = self.call("activate-next", "B")
        self.assertTrue(Path(active["scratch"]).is_dir())
        self.assertEqual(active["assignment"], "B.T1")
        self.receipt = dict(assignment="B.T1", nativeId="n1", childId="c1", settled=True, pending=0,
                            permit=active["permit"],
                            route="modelrelay/developer", hash=active["skillHash"],
                            events=["HASH", "READY", "WORK", "DONE"])

    def test_sequential(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "verified"]]))
        self.activate()
        self.call("activate-next", "B", ok=False)
        self.write("src", "delta")
        self.write("build/output", "generated")
        self.write("_rea/probes/test.py", "pass")
        self.call("progress", "B.T1", "implemented")
        self.call("submit", "B.T1", self.file(dict(self.result, checks={})), ok=False)
        self.call("submit", "B.T1", self.file(self.result))
        self.call("settle", "B.T1", self.file(dict(self.receipt, pending=1)), ok=False)
        self.call("activate-next", "B", ok=False)
        self.call("settle", "B.T1", self.file(self.receipt))
        self.assertEqual(self.call("activate-next", "B")["assignment"], "B.T2")
        self.call("submit", "B.T1", self.file(self.result), ok=False)
        self.call("submit", "B.T2", self.file(dict(self.result, assignment="B.T2")), ok=False)

    def test_self_settlement_and_clock_injection(self):
        self.activate()
        self.write("src", "delta")
        response = self.call("submit", "B.T1", self.file(self.result))
        self.assertEqual(response["next"], "stop_and_return_done")
        for view in (self.call("task","B.T1"),self.call("review","B"),response):
            self.assertNotIn(self.receipt["permit"],json.dumps(view))
        for bad in (dict(permit=""),dict(permit="0"*32),dict(dispatched=1,finished=1)):
            self.call("settle","B.T1",self.file({**self.receipt,**bad}),ok=False)
            self.assertEqual(self.call("status","B")["state"],"submitted")
        self.call("settle","B.T1",self.file(self.receipt))
        r = self.call("review","B.T1")["records"]
        self.assertLessEqual(r["activated"],r["submitted_at"])
        self.assertLessEqual(r["submitted_at"],r["settled_at"])
        self.assertNotIn(self.receipt["permit"],json.dumps(r))

    def test_masked_receipt(self):
        self.activate()
        self.write("src", "done")
        self.call("submit", "B.T1", self.file(self.result))
        self.write(".tools/cmake-deps/sdl.obj", "churn")
        self.write("original", "changed")
        v = self.call("settle", "B.T1", self.file(dict(self.receipt, hash=self.head)), ok=False)
        codes = {i["code"] for i in v["findings"]}
        self.assertTrue({"protected", "unexpected", "skill_hash"} <= codes)
        self.call("activate-next", "B", ok=False)

    def test_preflight(self):
        self.task["needs"].append("CMakeLists.txt")
        self.call("plan", self.file(self.plan), ok=False)
        self.task["needs"].pop()
        self.task["dependencies"] = [["T1", "verified"]]
        self.call("plan", self.file(self.plan), ok=False)
        self.task["dependencies"] = []
        self.task["workspaces"][0]["path"] = "../escape"
        self.call("plan", self.file(self.plan), ok=False)

    def test_reservation(self):
        self.call("plan", self.file(self.plan))
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            results = list(pool.map(lambda _: self.call("activate-next", "B", ok=None), range(2)))
        self.assertEqual(sum(r["ok"] for r in results), 1)
        self.assertEqual(self.call("resume", "B.T1")["state"], "active")
        self.call("plan", self.file(dict(self.plan, batch="other")), ok=False)


    def approval(self, **overrides):
        a = dict(batch="B", nativeSettled=True, pending=0, scopeReviewed=True,
                 checksPassed=True, reason="independent tests and diff")
        return self.file({**a, **overrides})

    def finish(self):
        self.write("src", "delta")
        self.call("submit", "B.T1", self.file(self.result))
        return self.call("settle", "B.T1", self.file(self.receipt))

    def test_acceptance_and_previews(self):
        self.task["previewPaths"] = ["src"]
        self.activate()
        self.assertEqual(self.finish()["state"], "verified")
        self.assertNotIn("before", self.call("review", "B.T1")["records"])
        patch = self.call("diff", "B.T1")["patches"][0]
        self.assertIn("-initial", patch)
        self.assertIn("+delta", patch)
        self.assertEqual(subprocess.check_output([CLI, "diff", "B.T1", "--raw"],
                         cwd=self.repo, env=self.env, text=True), patch)
        self.call("accept", "B", self.approval(checksPassed=False), ok=False)
        self.assertEqual(self.call("accept", "B", self.approval())["state"], "accepted")
        self.call("activate-next", "B", ok=False)
        self.assertEqual(self.git("rev-parse", "HEAD").strip(), self.head)

    def test_cancel_and_recovery(self):
        self.activate()
        state = next((self.base / "state").glob("*/current.json"))
        state.with_name("pending.json").write_text("partial")
        self.call("block", "B.T1")
        self.call("abandon", "B", self.approval(pending=1), ok=False)
        self.call("abandon", "B", self.approval())
        self.call("plan", self.file(dict(self.plan, batch="new")))
        self.call("activate-next", "B", ok=False)
        state.write_text("broken")
        self.call("activate-next", "new", ok=False)

    def test_conditional_and_drift(self):
        self.task["operations"][0]["predicate"] = "registration_only"
        self.activate()
        self.write("src", "registered")
        self.call("submit", "B.T1", self.file(self.result), ok=False)
        self.result["predicates"] = {"registration_only": "one entry"}
        self.call("submit", "B.T1", self.file(self.result))
        self.write("src", "unreviewed change")
        v = self.call("settle", "B.T1", self.file(self.receipt), ok=False)
        self.assertIn("post_submission_drift", [f["code"] for f in v["findings"]])

    def test_decision_dependency(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "decision"]]))
        self.activate()
        self.assertEqual(self.finish()["state"], "review_required")
        self.call("activate-next", "B", ok=False)
        self.call("approve", "B.T1", self.approval())
        active = self.call("activate-next", "B")
        self.write("src", "second")
        self.call("submit", "B.T2", self.file(dict(self.result, assignment="B.T2")))
        bad = dict(self.receipt, assignment="B.T2", permit=active["permit"])
        v = self.call("settle", "B.T2", self.file(bad), ok=False)
        self.assertIn("native_identity", [f["code"] for f in v["findings"]])

    def test_rename_and_untracked(self):
        self.activate()
        (self.repo / "src").rename(self.repo / "renamed")
        self.write("stray", "unexpected")
        v = self.call("submit", "B.T1", self.file(self.result), ok=False)
        self.assertEqual(v["state"], "blocked")
        self.assertEqual({c["path"] for c in self.call("diff", "B.T1", "--unexpected")["changes"]},
                         {"src", "renamed", "stray"})

    def test_committed_dependency(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "committed"]]))
        self.activate()
        self.finish()
        self.call("approve", "B.T1", self.approval(), ok=False)
        self.git("add", "src")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "verified")
        self.call("approve", "B.T1", self.approval())
        active = self.call("activate-next", "B")
        self.assertEqual(active["assignment"], "B.T2")
        self.write("src", "independent second change")
        self.call("submit", "B.T2", self.file(dict(self.result, assignment="B.T2")))
        receipt = dict(self.receipt, assignment="B.T2", permit=active["permit"], nativeId="n2", childId="c2")
        self.assertEqual(self.call("settle", "B.T2", self.file(receipt))["state"], "verified")
        self.write("stray", "unexpected")
        self.assertEqual(self.call("review", "B", ok=False)["drift"][0]["path"], "stray")
        self.call("accept", "B", self.approval(), ok=False)

    def test_help(self):
        v = self.call("help")
        self.assertEqual(v["plan"]["schema"], "v3-alpha")
        self.assertIn("settle", v)

    def test_settle_next_chains_activation_and_respects_gates(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "verified"]]))
        self.activate()
        p1 = self.receipt["permit"]
        self.write("src", "step 1")
        self.call("submit", "B.T1", self.file(self.result))
        # Invalid permit fails closed and never advances or activates T2.
        bad = dict(self.receipt, permit="0" * 32)
        self.call("settle", "B.T1", self.file(bad), "--next", ok=False)
        self.assertEqual(self.call("status", "B")["state"], "submitted")
        # Valid settle --next atomically settles T1 and activates T2 with a fresh permit.
        chained = self.call("settle", "B.T1", self.file(self.receipt), "--next")
        self.assertEqual(chained["settled"], "B.T1")
        self.assertEqual(chained["assignment"], "B.T2")
        self.assertEqual(chained["next"], "delegate")
        self.assertNotEqual(chained["permit"], p1)
        self.assertIn("1) Load modelrelay-developer", chained["dispatch"]["brief"])
        # Reusing T1's permit for T2 must fail.
        self.write("src", "step 2")
        self.call("submit", "B.T2", self.file(dict(self.result, assignment="B.T2")))
        self.call("settle", "B.T2", self.file(dict(self.receipt, assignment="B.T2", permit=p1, nativeId="n2", childId="c2")), "--next", ok=False)
        # Final task with --next settles cleanly and stops at independent_review.
        done = self.call("settle", "B.T2", self.file(dict(self.receipt, assignment="B.T2", permit=chained["permit"], nativeId="n2", childId="c2")), "--next")
        self.assertEqual(done["state"], "verified")
        self.assertEqual(done["next"], "independent_review")
        self.assertNotIn("permit", done)

    def test_settle_next_stops_at_approval_gate(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "accepted"]]))
        self.activate()
        self.write("src", "step 1")
        self.call("submit", "B.T1", self.file(self.result))
        waiting = self.call("settle", "B.T1", self.file(self.receipt), "--next")
        self.assertEqual(waiting["state"], "review_required")
        self.assertEqual(waiting["next"], "architect_approval")
        self.assertNotIn("permit", waiting)

    def test_flag_submit_settle_and_inline_brief(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "verified"]]))
        self.call("plan", self.file(self.plan))
        a1 = self.call("activate-next", "B")
        brief = a1["dispatch"]["brief"]
        self.assertIn("Objective: Update renderer", brief)
        self.assertIn("Ops: modify src", brief)
        self.assertIn("Checks: test", brief)
        self.assertIn("Deliverables: renderer", brief)
        self.assertIn("Protected: original", brief)
        self.assertIn("Workspaces: build(generated:create,modify)", brief)
        self.assertNotIn(a1["permit"], brief)
        self.write("src", "flag step 1")
        # Reject missing outcome or invalid check exit code.
        self.call("submit", "B.T1", "--check", "test=0", "--deliver", "renderer=src", ok=False)
        self.call("submit", "B.T1", "--outcome", "ok", "--check", "test=bad", "--deliver", "renderer=src", ok=False)
        # Flag-based submit succeeds.
        sub1 = self.call("submit", "B.T1", "--outcome", "flag step 1", "--check", "test=0", "--deliver", "renderer=src")
        self.assertEqual(sub1["next"], "stop_and_return_done")
        # Flag-based settle rejects bad permit and unsettled flag.
        h = a1["skillHash"]
        self.call("settle", "B.T1", "--permit", "0" * 32, "--native", "n1", "--child", "c1", "--hash", h, "--next", ok=False)
        self.call("settle", "B.T1", "--permit", a1["permit"], "--native", "n1", "--child", "c1", "--hash", h, "--unsettled", ok=False)
        # Flag-based settle --next atomically settles T1 and activates T2.
        a2 = self.call("settle", "B.T1", "--permit", a1["permit"], "--native", "n1", "--child", "c1", "--hash", h, "--next")
        self.assertEqual(a2["settled"], "B.T1")
        self.assertEqual(a2["assignment"], "B.T2")
        self.assertEqual(a2["next"], "delegate")
        self.assertNotIn(a2["permit"], a2["dispatch"]["brief"])
        self.write("src", "flag step 2")
        self.call("submit", "B.T2", "--outcome", "flag step 2", "--check", "test=0", "--deliver", "renderer=src")
        done = self.call("settle", "B.T2", "--permit", a2["permit"], "--native", "n2", "--child", "c2", "--hash", h, "--next")
        self.assertEqual(done["state"], "verified")
        self.assertEqual(done["next"], "independent_review")

    def test_unchanged_declarations_and_verify_only_tasks(self):
        # Reject empty operations even when needs is empty.
        bad_plan = dict(self.plan, tasks=[dict(self.task, operations=[], needs=[])])
        self.call("plan", self.file(bad_plan), ok=False)

        # Verify-or-fix task with needs: [] succeeds with zero edits + --unchanged audit trail.
        verify_task = dict(self.task, id="V1", needs=[])
        needed_task = dict(self.task, id="V2", dependencies=[["V1", "verified"]])
        self.plan["tasks"] = [verify_task, needed_task]
        self.call("plan", self.file(self.plan))
        a1 = self.call("activate-next", "B")
        self.assertIn("Needs: none (verify/fix only)", a1["dispatch"]["brief"])
        self.assertIn("--unchanged path=reason", a1["dispatch"]["brief"])
        sub1 = self.call(
            "submit", "B.V1",
            "--outcome", "verified already compliant",
            "--check", "test=0",
            "--deliver", "renderer=src",
            "--unchanged", "src=already compliant with standard",
        )
        self.assertEqual(sub1["next"], "stop_and_return_done")
        self.assertEqual(sub1["findings"][0]["code"], "unchanged_claimed")
        self.assertEqual(sub1["findings"][0]["severity"], "info")
        self.assertEqual(sub1["findings"][0]["path"], "src")
        self.assertEqual(sub1["findings"][0]["reason"], "already compliant with standard")
        h = a1["skillHash"]
        a2 = self.call("settle", "B.V1", "--permit", a1["permit"], "--native", "n1", "--child", "c1", "--hash", h, "--next")
        self.assertEqual(a2["assignment"], "B.V2")
        self.assertIn("Needs: src", a2["dispatch"]["brief"])

        # For needs: ["src"], omitting --unchanged still fails closed with missing_change.
        missing = self.call("submit", "B.V2", "--outcome", "checked", "--check", "test=0", "--deliver", "renderer=src", ok=False)
        self.assertIn("missing_change", [f["code"] for f in missing["findings"]])
        # Out-of-scope or whitespace-only unchanged reasons fail closed.
        oob = self.call("submit", "B.V2", "--outcome", "checked", "--check", "test=0", "--deliver", "renderer=src",
                        "--unchanged", "other=not granted", ok=False)
        self.assertIn("unchanged_outside_scope", [f["code"] for f in oob["findings"]])
        blank = self.call("submit", "B.V2", "--outcome", "checked", "--check", "test=0", "--deliver", "renderer=src",
                          "--unchanged", "src=   ", ok=False)
        self.assertIn("unchanged_reason", [f["code"] for f in blank["findings"]])
        # Modifying src AND claiming --unchanged src fails closed against disk reality.
        self.write("src", "actually modified")
        contradiction = self.call("submit", "B.V2", "--outcome", "checked", "--check", "test=0", "--deliver", "renderer=src",
                                  "--unchanged", "src=claimed untouched", ok=False)
        self.assertIn("changed_but_claimed_unchanged", [f["code"] for f in contradiction["findings"]])
        # Restoring src to baseline and declaring --unchanged passes and surfaces in review.
        self.write("src", "initial")
        sub2 = self.call("submit", "B.V2", "--outcome", "verified compliant", "--check", "test=0", "--deliver", "renderer=src",
                         "--unchanged", "src=no style defects found")
        self.assertEqual(sub2["findings"][0]["code"], "unchanged_claimed")
        done = self.call("settle", "B.V2", "--permit", a2["permit"], "--native", "n2", "--child", "c2", "--hash", h, "--next")
        self.assertEqual(done["state"], "verified")
        self.assertEqual(done["next"], "independent_review")
        self.assertIn("AG accept", done["action"])
        rev = self.call("review", "B.V2")["records"]
        self.assertEqual(rev["submitted"]["unchanged"], {"src": "no style defects found"})
        self.assertEqual(rev["findings"][0]["code"], "unchanged_claimed")

    def test_flag_accept_approve_and_abandon(self):
        self.plan["tasks"].append(dict(self.task, id="T2", dependencies=[["T1", "decision"]]))
        self.activate()
        self.write("src", "step 1")
        self.call("submit", "B.T1", "--outcome", "done 1", "--check", "test=0", "--deliver", "renderer=src")
        h = self.receipt["hash"]
        wait = self.call("settle", "B.T1", "--permit", self.receipt["permit"], "--native", "n1", "--child", "c1", "--hash", h, "--next")
        self.assertEqual(wait["state"], "review_required")
        # Flag approve rejects missing attestations or false checks.
        self.call("approve", "B.T1", "--reason", "missing flags", ok=False)
        self.call("approve", "B.T1", "--native-settled", "--scope-reviewed", "--checks-passed", "false", "--reason", "failed", ok=False)
        self.call("approve", "B.T1", "--native-settled", "--scope-reviewed", "--checks-passed", "--reason", "verified T1")
        a2 = self.call("activate-next", "B")
        self.write("src", "step 2")
        self.call("submit", "B.T2", "--outcome", "done 2", "--check", "test=0", "--deliver", "renderer=src")
        done = self.call("settle", "B.T2", "--permit", a2["permit"], "--native", "n2", "--child", "c2", "--hash", h, "--next")
        self.assertEqual(done["state"], "verified")
        self.assertIn("AG accept", done["action"])
        # Flag accept rejects missing flags or pending > 0.
        self.call("accept", "B", "--native-settled", "--scope-reviewed", "--reason", "missing checks", ok=False)
        self.call("accept", "B", "--native-settled", "--scope-reviewed", "--checks-passed", "--pending", "1", "--reason", "pending", ok=False)
        accepted = self.call("accept", "B", "--native-settled", "--scope-reviewed", "--checks-passed", "--reason", "independent checks passed")
        self.assertEqual(accepted["state"], "accepted")
        self.assertEqual(self.call("review", "B")["acceptance"]["reason"], "independent checks passed")

        # Flag accept on a verified batch whose exact verified tree was already committed cleanly.
        self.git("add", "src")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "landed")
        new_head = self.git("rev-parse", "HEAD").strip()
        self.call("plan", self.file(dict(self.plan, batch="B_POST", baseline=new_head, tasks=[self.task])))
        ap = self.call("activate-next", "B_POST")
        self.write("src", "post-commit verified")
        self.call("submit", "B_POST.T1", "--outcome", "verified", "--check", "test=0", "--deliver", "renderer=src")
        self.call("settle", "B_POST.T1", "--permit", ap["permit"], "--native", "np1", "--child", "cp1", "--hash", ap["skillHash"])
        self.git("add", "src")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "post-verify commit")
        # Dirty extra edit after commit still fails closed (files != s.base).
        self.write("src", "post-commit drift")
        self.call("accept", "B_POST", "--native-settled", "--scope-reviewed", "--checks-passed", "--reason", "drifted", ok=False)
        # Restoring exact verified tree allows post-commit accept cleanly.
        self.write("src", "post-commit verified")
        post_ok = self.call("accept", "B_POST", "--native-settled", "--scope-reviewed", "--checks-passed", "--reason", "exact verified tree committed")
        self.assertEqual(post_ok["state"], "accepted")

        # Backwards compatibility: an alpha5-era current.json without "unchanged" key in submitted must still verify.
        compat_head = self.git("rev-parse", "HEAD").strip()
        self.call("plan", self.file(dict(self.plan, batch="B_A5", baseline=compat_head, tasks=[self.task])))
        aa = self.call("activate-next", "B_A5")
        self.write("src", "alpha5 body")
        self.call("submit", "B_A5.T1", "--outcome", "done", "--check", "test=0", "--deliver", "renderer=src")
        self.call("settle", "B_A5.T1", "--permit", aa["permit"], "--native", "na5", "--child", "ca5", "--hash", aa["skillHash"])
        state_file = next((self.base / "state").glob("*/current.json"))
        raw_text = state_file.read_text(encoding="utf-8")
        self.assertNotIn('"unchanged"', raw_text)
        # Re-read via status and accept via flags to prove byte-identical alpha5 checksum compatibility.
        self.assertEqual(self.call("status", "B_A5")["state"], "verified")
        self.assertEqual(
            self.call("accept", "B_A5", "--native-settled", "--scope-reviewed", "--checks-passed", "--reason", "alpha5 state accepted")["state"],
            "accepted",
        )
        self.git("add", "src")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "alpha5-compat")

        # Flag abandon on a blocked batch.
        new_head = self.git("rev-parse", "HEAD").strip()
        self.call("plan", self.file(dict(self.plan, batch="B2", baseline=new_head, tasks=[self.task])))
        self.call("activate-next", "B2")
        self.call("block", "B2.T1")
        self.call("abandon", "B2", "--reason", "missing native settle", ok=False)
        abandoned = self.call("abandon", "B2", "--native-settled", "--reason", "blocked cleanly")
        self.assertEqual(abandoned["state"], "abandoned")

    def test_outside_and_dirty(self):
        self.write("input.json", json.dumps(self.plan))
        self.call("plan", "input.json", ok=False)
        self.call("plan", self.file(self.plan), ok=False)

if __name__ == "__main__":
    unittest.main()
