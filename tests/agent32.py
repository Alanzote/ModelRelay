"""Independent black-box v3.2 acceptance for modelrelay-agent and short-residency switch telemetry."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import agent3
import simulation

V31 = "3240a8e1d6d718a8fb095456709aaab456acce2710d49051cbba6df0e0f79d99"
V32 = "b0e33694a2d723a6a554fd1ec66f0dff8a55aa9e8ca58bc7000441fbd9f6519e"


class AgentV32(unittest.TestCase):
    setUp = agent3.Contract.setUp
    git = agent3.Contract.git
    write = agent3.Contract.write
    file = agent3.Contract.file
    call = agent3.Contract.call
    approval = agent3.Contract.approval

    def test_v31_snapshot_backward_compat(self):
        # Build the exact pre-change v3.1 binary from commit b5566b5 and read its live snapshot.
        archive = self.base / "v31.zip"
        subprocess.run(
            [
                "git",
                "archive",
                "-o",
                archive,
                "b5566b5",
                "Cargo.lock",
                "Cargo.toml",
                "src",
                "contracts",
                "integrations/verifier",
                "plugins/windows-monitor",
            ],
            check=True,
        )
        old = self.base / "v31"
        with zipfile.ZipFile(archive) as z:
            z.extractall(old)
        subprocess.run(
            [
                "cargo",
                "build",
                "--locked",
                "--offline",
                "--quiet",
                "-p",
                "modelrelay-verify",
                "--bin",
                "modelrelay-agent",
            ],
            cwd=old,
            check=True,
        )
        with patch.object(agent3, "CLI", old / "target/debug" / agent3.CLI.name):
            self.call("plan", self.file(self.plan))
            a = self.call("activate-next", "B", "--max-slots", "1")
        self.assertEqual(a["skillHash"], V31)
        self.assertEqual(self.call("status", "B")["state"], "active")
        self.assertEqual(self.call("resume", "B.T1")["state"], "active")
        self.write("src", "updated")
        self.call("submit", "B.T1", self.file(self.result))
        settled = self.call(
            "settle",
            "B.T1",
            "--permit",
            a["permit"],
            "--hash",
            V31,
            "--native",
            "n1",
            "--child",
            "c1",
        )
        self.assertEqual(settled["state"], "verified")
        self.assertEqual(self.call("accept", "B", self.approval())["state"], "accepted")

    def test_structured_errors_and_no_content_leak(self):
        sentinel = "PRIVATE_OBJECTIVE_SENTINEL_9911"
        t2 = dict(
            self.task,
            id="T2",
            objective=sentinel,
            operations=[dict(path="second", op="create")],
            needs=["second"],
            workspaces=[],
            dependencies=["T1"],
        )
        bad_plan = self.file(dict(self.plan, tasks=[self.task, t2]))
        err = self.call("plan", "--validate", bad_plan, ok=False)
        self.assertEqual(err["code"], "schema")
        self.assertIn("tasks[1].dependencies[0]", err["detail"])
        self.assertIn("help", err["hint"])
        self.assertNotIn(sentinel, json.dumps(err))

        overlap_t2 = dict(self.task, id="T2", dependencies=[])
        err = self.call("plan", "--validate", self.file(dict(self.plan, tasks=[self.task, overlap_t2])), ok=False)
        self.assertEqual(err["code"], "undeclared_overlap")
        self.assertIn("T2", err["detail"])
        self.assertIn("T1", err["detail"])
        self.assertIn("src", err["detail"])
        self.assertIn("dependencies", err["hint"])

        self.call("plan", self.file(self.plan))
        # Literal BATCH placeholder gets an explicit hint.
        ref_err = self.call("status", "BATCH", ok=False)
        self.assertEqual(ref_err["code"], "reference")
        self.assertIn("BATCH", ref_err["hint"])

        # block with extra --reason flag gives explicit usage hint.
        blk_err = self.call("block", "B", "--reason", "extra", ok=False)
        self.assertEqual(blk_err["code"], "usage")
        self.assertIn("--reason", blk_err["hint"])

        # abandon before block gives explicit state hint.
        ab_err = self.call("abandon", "B", "--native-settled", "--reason", "cleanup", ok=False)
        self.assertEqual(ab_err["code"], "state")
        self.assertIn("block", ab_err["hint"])

        # plan while another batch is open gives pending_work detail + hint.
        open_err = self.call("plan", self.file(dict(self.plan, batch="B2")), ok=False)
        self.assertEqual(open_err["code"], "pending_work")
        self.assertIn("B", open_err["detail"])
        self.assertIn("--validate", open_err["hint"])

        # progress invalid milestone gives hint.
        self.call("activate-next", "B", "--max-slots", "1")
        ms_err = self.call("progress", "B.T1", "multi word milestone", ok=False)
        self.assertEqual(ms_err["code"], "milestone")
        self.assertIn("single token", ms_err["hint"])

        # abandon after block without --native-settled gives approval detail.
        self.call("block", "B")
        appr_err = self.call("abandon", "B", "--reason", "cleanup", ok=False)
        self.assertEqual(appr_err["code"], "approval")
        self.assertIn("--native-settled", appr_err["detail"])

    def test_plan_validate_is_read_only_and_warns_ignored_dirs(self):
        # Create an ignored directory not declared in plan workspaces.
        self.write(".gitignore", "build/\nlegacy-build/\n")
        self.git("add", ".gitignore")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "ignore legacy-build")
        self.plan["baseline"] = self.git("rev-parse", "HEAD").strip()
        self.write("legacy-build/cache.obj", "artifact")

        state_home = self.base / "state"
        plan_file = self.file(self.plan)
        before_entries = list(state_home.rglob("*")) if state_home.exists() else []
        dry = self.call("plan", "--validate", plan_file)
        self.assertTrue(dry["validated"])
        self.assertTrue(dry["storeClear"])
        self.assertIsNone(dry["activeBatch"])
        self.assertEqual(dry["warnings"], ["undeclared_ignored_dirs: legacy-build"])
        after_entries = list(state_home.rglob("*")) if state_home.exists() else []
        self.assertEqual(before_entries, after_entries)

        # Actual plan also emits the non-blocking warning.
        planned = self.call("plan", plan_file)
        self.assertEqual(planned["warnings"], ["undeclared_ignored_dirs: legacy-build"])

        # Validate a draft B2 while B is open: succeeds read-only and reports activeBatch=B.
        t_with_ws = dict(
            self.task,
            workspaces=self.task["workspaces"]
            + [dict(path="legacy-build", kind="generated", ops=["create", "modify", "delete"])],
        )
        dry2 = self.call("plan", "--validate", self.file(dict(self.plan, batch="B2", tasks=[t_with_ws])))
        self.assertTrue(dry2["validated"])
        self.assertFalse(dry2["storeClear"])
        self.assertEqual(dry2["activeBatch"], "B")
        self.assertEqual(dry2["warnings"], [])
        self.assertEqual(self.call("status", "B")["state"], "eligible")

    def test_inline_brief_batch_id_and_v32_skill_pin(self):
        self.call("plan", self.file(dict(self.plan, batch="S14")))
        a14 = self.call("activate-next", "S14", "--max-slots", "1")
        self.assertEqual(a14["skillHash"], V31)
        self.assertIn("Check AG status S14 before edits.", a14["dispatch"]["brief"])
        self.call("block", "S14")
        self.call("abandon", "S14", "--native-settled", "--reason", "done checking v31 brief")

        # Install rendered v3.2 Developer skill into repo, commit clean, and verify auto-pin to V32.
        rendered = self.base / "skills-v3.2"
        subprocess.run(
            [sys.executable, "-B", "tools/render_roles_v3_2.py", str(rendered)],
            check=True,
            capture_output=True,
            timeout=10,
        )
        dst = self.repo / ".opencode/skills/modelrelay-developer/SKILL.md"
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_bytes((rendered / "modelrelay-developer/SKILL.md").read_bytes())
        self.assertEqual(hashlib.sha256(dst.read_bytes()).hexdigest(), V32)
        self.git("-c", "core.autocrlf=false", "add", ".opencode/skills/modelrelay-developer/SKILL.md")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "install v3.2 developer skill")
        self.plan["baseline"] = self.git("rev-parse", "HEAD").strip()

        self.call("plan", self.file(dict(self.plan, batch="S15")))
        a15 = self.call("activate-next", "S15", "--max-slots", "1")
        self.assertEqual(a15["skillHash"], V32)
        self.assertIn(V32, a15["dispatch"]["brief"])
        self.assertIn("Check AG status S15 before edits.", a15["dispatch"]["brief"])
        self.write("src", "updated")
        self.call(
            "submit",
            "S15.T1",
            "--outcome",
            "done",
            "--check",
            "test=0",
            "--deliver",
            "renderer=src",
        )
        # Old v3.1 hash must be rejected on a v3.2-pinned assignment.
        wrong = self.call(
            "settle",
            "S15.T1",
            "--permit",
            a15["permit"],
            "--hash",
            V31,
            "--native",
            "n1",
            "--child",
            "c1",
            ok=False,
        )
        self.assertIn("skill_hash", [f["code"] for f in wrong["findings"]])

    def test_accept_settled_happy_path_and_next_batch(self):
        t1 = dict(
            self.task,
            id="T1",
            operations=[dict(path="src", op="modify"), dict(path="extra", op="modify")],
            needs=["src", "extra"],
        )
        self.write("extra", "keep")
        self.git("add", "extra")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "add extra")
        self.plan["baseline"] = self.git("rev-parse", "HEAD").strip()

        t2 = dict(
            self.task,
            id="T2",
            operations=[dict(path="second", op="create")],
            needs=["second"],
            dependencies=[["T1", "completed"]],
            workspaces=[],
        )
        t3 = dict(
            self.task,
            id="T3",
            operations=[dict(path="third", op="create")],
            needs=["third"],
            dependencies=[["T2", "completed"]],
            workspaces=[],
        )
        self.call("plan", self.file(dict(self.plan, batch="S13", tasks=[t1, t2, t3])))
        a1 = self.call("activate-next", "S13", "--max-slots", "1")
        self.write("src", "v1")
        self.call(
            "submit",
            "S13.T1",
            "--outcome",
            "t1 done",
            "--check",
            "test=0",
            "--deliver",
            "renderer=src",
            "--unchanged",
            "extra=already compliant",
        )
        self.call(
            "settle",
            "S13.T1",
            "--permit",
            a1["permit"],
            "--hash",
            V31,
            "--native",
            "n1",
            "--child",
            "c1",
        )
        # Activate T2, simulate clean provider failure (zero writes, no submit), block batch.
        self.call("activate-next", "S13", "--max-slots", "1")
        self.call("block", "S13")

        rev = self.call("review", "S13")
        ss = rev["settledSummary"]
        self.assertEqual(ss["settledCount"], 1)
        self.assertEqual(ss["settledAssignments"], ["S13.T1"])
        self.assertEqual(ss["unsettledAssignments"], ["S13.T2", "S13.T3"])
        self.assertEqual(len(ss["unchangedClaimed"]), 1)
        self.assertEqual(ss["unchangedClaimed"][0]["path"], "extra")
        self.assertTrue(ss["driftFreeAfterSettled"])
        self.assertTrue(ss["canAcceptSettled"])

        closed = self.call(
            "accept-settled",
            "S13",
            "--native-settled",
            "--scope-reviewed",
            "--checks-passed",
            "--reason",
            "T1 independently verified; T2 failed before edits",
        )
        self.assertEqual(closed["state"], "partially_accepted")
        self.assertEqual(closed["completed"], 1)
        self.assertEqual(closed["total"], 3)
        self.assertEqual(closed["next"], "none")
        self.assertEqual(closed["activeAssignments"], [])
        self.assertIsNone(closed["current"])
        self.assertNotIn("elapsedSinceActivationSec", closed)

        # Commit T1 cleanly and start S14 (T2 only) on new HEAD.
        self.git("add", "src")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "feat: land T1")
        new_head = self.git("rev-parse", "HEAD").strip()
        t2_next = dict(t2, id="T1", dependencies=[])
        s14 = self.call("plan", self.file(dict(self.plan, batch="S14", baseline=new_head, tasks=[t2_next])))
        self.assertEqual(s14["state"], "eligible")
        self.assertTrue((next((self.base / "state").iterdir()) / "batch-S13.json").is_file())

    def test_accept_settled_fail_closed_gates(self):
        t2 = dict(
            self.task,
            id="T2",
            operations=[dict(path="second", op="create")],
            needs=["second"],
            dependencies=[["T1", "completed"]],
            workspaces=[],
        )
        self.call("plan", self.file(dict(self.plan, batch="S20", tasks=[self.task, t2])))

        # 1. Not blocked -> rejected.
        err = self.call(
            "accept-settled",
            "S20",
            "--native-settled",
            "--scope-reviewed",
            "--checks-passed",
            "--reason",
            "too early",
            ok=False,
        )
        self.assertEqual(err["code"], "state")

        # 2. Blocked with cursor == 0 -> rejected.
        self.call("block", "S20")
        err = self.call(
            "accept-settled",
            "S20",
            "--native-settled",
            "--scope-reviewed",
            "--checks-passed",
            "--reason",
            "nothing settled",
            ok=False,
        )
        self.assertEqual(err["code"], "state")
        self.call("abandon", "S20", "--native-settled", "--reason", "cleanup")

        # 3. Settled T1, then T2 leaves drift -> accept-settled MUST fail closed with drift.
        self.call("plan", self.file(dict(self.plan, batch="S21", tasks=[self.task, t2])))
        a1 = self.call("activate-next", "S21", "--max-slots", "1")
        self.write("src", "v1")
        self.call("submit", "S21.T1", self.file(dict(self.result, assignment="S21.T1")))
        self.call(
            "settle",
            "S21.T1",
            "--permit",
            a1["permit"],
            "--hash",
            V31,
            "--native",
            "n1",
            "--child",
            "c1",
        )
        self.call("activate-next", "S21", "--max-slots", "1")
        self.write("second", "partial-t2-mutation")
        self.call("block", "S21")

        rev = self.call("review", "S21")
        self.assertFalse(rev["settledSummary"]["driftFreeAfterSettled"])
        self.assertFalse(rev["settledSummary"]["canAcceptSettled"])

        # Missing review flags rejected first.
        err = self.call(
            "accept-settled",
            "S21",
            "--native-settled",
            "--reason",
            "missing flags",
            ok=False,
        )
        self.assertEqual(err["code"], "review")

        # With all flags, still fails closed on drift!
        err = self.call(
            "accept-settled",
            "S21",
            "--native-settled",
            "--scope-reviewed",
            "--checks-passed",
            "--reason",
            "should fail on drift",
            ok=False,
        )
        self.assertEqual(err["code"], "drift")
        self.assertEqual(self.call("status", "S21")["state"], "blocked")

    def test_permit_file_lifecycle_and_safety(self):
        self.call("plan", self.file(dict(self.plan, batch="P1")))
        store_dir = next((self.base / "state").iterdir())

        # Reject relative path, path inside repo, and path inside AG store with zero state mutation.
        for bad in (
            "relative-permit.txt",
            str(self.repo / "permit.txt"),
            str(store_dir / "permit.txt"),
            str(store_dir / "scratch-P1.T1" / "permit.txt"),
        ):
            err = self.call("activate-next", "P1", "--max-slots", "1", "--permit-file", bad, ok=False)
            self.assertEqual(err["code"], "permit_path")
            self.assertEqual(self.call("status", "P1")["state"], "eligible")

        private_dir = self.base / "private-permits"
        permit_path = private_dir / "P1.T1.permit"
        act = self.call("activate-next", "P1", "--permit-file", str(permit_path), "--max-slots", "1")
        self.assertEqual(act["permitFile"], str(permit_path))
        self.assertNotIn("permit", act)
        self.assertTrue(permit_path.is_file())
        raw_permit = permit_path.read_text(encoding="utf-8").strip()
        self.assertEqual(len(raw_permit), 32)

        self.write("src", "updated-with-permit-file")
        self.call("submit", "P1.T1", self.file(dict(self.result, assignment="P1.T1")))

        # Reject specifying both --permit and --permit-file.
        both = self.call(
            "settle",
            "P1.T1",
            "--permit",
            raw_permit,
            "--permit-file",
            str(permit_path),
            "--native",
            "n1",
            "--child",
            "c1",
            "--hash",
            V31,
            ok=False,
        )
        self.assertEqual(both["code"], "usage")
        self.assertTrue(permit_path.is_file())

        # Settle via --permit-file succeeds and auto-deletes the permit file.
        settled = self.call(
            "settle",
            "P1.T1",
            "--permit-file",
            str(permit_path),
            "--native",
            "n1",
            "--child",
            "c1",
            "--hash",
            V31,
        )
        self.assertEqual(settled["state"], "verified")
        self.assertTrue(settled["permitFileDeleted"])
        self.assertFalse(permit_path.exists())
        self.assertIn("AG accept P1 before committing", settled["action"])
        self.call("accept", "P1", "--native-settled", "--scope-reviewed", "--checks-passed", "--reason", "verified")

        # Reusing an existing permit file on a new batch must fail closed.
        self.git("add", "src")
        self.git("-c", "user.name=Test", "-c", "user.email=a@example.invalid", "commit", "-qm", "commit P1")
        self.plan["baseline"] = self.git("rev-parse", "HEAD").strip()
        self.call("plan", self.file(dict(self.plan, batch="P2")))
        existing = private_dir / "existing.permit"
        existing.write_text("already-here", encoding="utf-8")
        err = self.call("activate-next", "P2", "--max-slots", "1", "--permit-file", str(existing), ok=False)
        self.assertEqual(err["code"], "permit_path")
        self.assertEqual(self.call("status", "P2")["state"], "eligible")

    def test_closed_summary_zero_arg_status_and_archive_reference(self):
        # 0-arg status on an empty store is read-only and reports storeClear.
        state_home = self.base / "state"
        before = list(state_home.rglob("*")) if state_home.exists() else []
        empty = self.call("status")
        self.assertEqual(empty["state"], "none")
        self.assertTrue(empty["storeClear"])
        self.assertIsNone(empty["activeBatch"])
        self.assertEqual(empty["next"], "plan")
        after = list(state_home.rglob("*")) if state_home.exists() else []
        self.assertEqual(before, after)

        # Bare usage errors now include detail + hint.
        usage_err = self.call("block", ok=False)
        self.assertEqual(usage_err["code"], "usage")
        self.assertIn("detail", usage_err)
        self.assertIn("hint", usage_err)

        # Simulate S14: submit, block, abandon -> closed summary MUST have empty activeAssignments & null current.
        self.call("plan", self.file(dict(self.plan, batch="S14")))
        self.call("activate-next", "S14", "--max-slots", "1")
        self.write("src", "s14-work")
        self.call("submit", "S14.T1", self.file(dict(self.result, assignment="S14.T1")))
        self.call("block", "S14")
        abandoned = self.call("abandon", "S14", "--native-settled", "--reason", "permit lost")
        for view in (abandoned, self.call("status", "S14"), self.call("status")):
            self.assertEqual(view["state"], "abandoned")
            self.assertEqual(view["activeAssignments"], [])
            self.assertIsNone(view["current"])
            self.assertNotIn("elapsedSinceActivationSec", view)

        # Reset working tree and plan S15 -> status S14 gives archive-aware reference detail.
        self.git("checkout", "--", "src")
        self.call("plan", self.file(dict(self.plan, batch="S15")))
        cur = self.call("status")
        self.assertEqual(cur["batch"], "S15")
        self.assertEqual(cur["state"], "eligible")
        arch = self.call("status", "S14", ok=False)
        self.assertEqual(arch["code"], "reference")
        self.assertIn("archived", arch["detail"])
        self.assertIn("S15", arch["detail"])


class ShortResidencyTelemetry(unittest.TestCase):
    def test_short_residency_switches_counted_only_for_le_2_requests(self):
        with simulation.installation() as root, simulation.launch(root) as client:
            # 1) Load deep (1 req), switch to fast -> short switch #1.
            client.read(client.send("deep", stream=True))
            client.read(client.send("fast", stream=True))
            # 2) Evict fast after 1 req -> short switch #2.
            client.read(client.send("deep", stream=True))
            # 3) Serve 2 more reuses on deep (total 3 reqs > 2), then switch to fast -> NOT a short switch.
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
