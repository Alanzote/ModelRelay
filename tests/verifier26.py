"""Independent black-box v2.6 fixtures. No live project, provider or agent."""
import copy
import hashlib
import shutil
import sys
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import verifier_path

EXE = Path("target/debug/modelrelay-verify" + (".exe" if os.name == "nt" else "")).resolve()
HASH = "7538ed4cae7f7eb5ec0008b5e63cd1fad638a09340a22f2787022d30bf2756d2"


class Acceptance(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name) / "repo"
        self.repo.mkdir()
        self.git("init", "-q")
        self.git("config", "core.hooksPath", "../empty-hooks")
        for path in ("CMakeLists.txt", "accept.cpp", "old.cpp"):
            (self.repo / path).write_bytes(b"original\n")
        self.git("add", ".")
        self.git("-c", "user.name=Fixture", "-c", "user.email=f@example.invalid",
                 "commit", "--no-gpg-sign", "-qm", "fixture")
        self.assignment = self.repo.parent / "plan.json"
        self.result = self.repo.parent / "result.json"
        self.plan = dict(
            reference="B/T62/1", baseline=self.git("rev-parse", "HEAD"), role="developer",
            route="modelrelay/developer", skillHash=HASH,
            protected=["accept.cpp"], inputs=["CMakeLists.txt"],
            dependencies=[["B/T61/1", "settled-61"]], deliverables=["suite"],
            checks=["ctest"], milestone="reproduced",
            operations=[dict(op="create", path="suite.cpp"),
                        dict(op="modify", path="CMakeLists.txt",
                             predicate="unregistered suite, registration and count only")],
            needs=[dict(op="create", path="suite.cpp"), dict(op="modify", path="CMakeLists.txt")],
            batchStart=900, batchDeadline=4000, firstDispatch=1000, deadlineUtc=2800,
            workMinutes=30, investigateMinutes=8, checkpointMinutes=10,
            attempts=1, justification="")
        self.e = dict(nativeId="task1", childId="child1", settled=True, pending=0,
                      conflict=False, attempt=1, finished=1800,
                      progress=[[1300, "reproduced"], [1600, "corrected compile error"]],
                      predicates=[[self.plan["operations"][1]["predicate"], "before: L4"]],
                      checks=[["ctest", 0, "passed after correction"]], delivered=[["suite", "suite.cpp"]],
                      changes=copy.deepcopy(self.plan["needs"]), minorDeviations=["extra narration"],
                      events=["HASH " + HASH, "READY v2.6 B/T62/1 developer modelrelay/developer " + HASH[:8],
                              "WORK", "DONE B/T62/1"])

    def invoke(self, code=0, result=False, now=None):
        self.assignment.write_text(json.dumps(self.plan))
        args = ["plan", self.assignment, str(now or 1000)]
        if result:
            self.result.write_text(json.dumps(self.e))
            args = ["result", self.assignment, str(now or 5000), self.pin, self.result]
        proc = subprocess.run([EXE, *args], cwd=self.repo, capture_output=True, timeout=15)
        self.assertEqual(proc.returncode, code, proc.stdout)
        report = json.loads(proc.stdout)
        self.assertEqual(report["ok"], code == 0)
        return report

    def implement(self):
        self.pin = self.invoke()["plan"]
        self.e["plan"] = self.pin
        (self.repo / "suite.cpp").write_bytes(b"suite\n")
        (self.repo / "CMakeLists.txt").write_bytes(b"registered\n")

    @unittest.skipUnless(os.name == "nt", "Windows PATH deployment")
    def test_discovery(self):
        folder = self.repo.parent / "user bin"
        folder.mkdir()
        binary = folder / verifier_path.NAME
        pin = hashlib.sha256(EXE.read_bytes()).hexdigest()
        with patch.dict(os.environ, PATH=str(folder)):
            def manage(action, expected=pin):
                return verifier_path.manage(action, EXE, folder, expected)
            self.assertIn(pin, manage("plan"))
            self.assertFalse(binary.exists())
            self.assertRaises(ValueError, manage, "install", "wrong")
            binary.write_bytes(b"unowned")
            self.assertRaises(ValueError, manage, "install")
            self.assertEqual(binary.read_bytes(), b"unowned")
            binary.unlink()
            self.assertEqual(manage("install"), "installed")
            self.assertEqual(manage("install"), "current")
            resolved = shutil.which("modelrelay-verify")
            self.assertEqual(Path(resolved), binary)
            help_text = subprocess.check_output([resolved, "--help"], cwd=self.repo, text=True)
            for token in ("Architect", "plan ASSIGNMENT", "result ASSIGNMENT", "Manual review"):
                self.assertIn(token, help_text)
            binary.write_bytes(b"changed")
            self.assertRaises(ValueError, manage, "remove")
            binary.write_bytes(EXE.read_bytes())
            self.assertEqual(manage("remove"), "removed")
            self.assertFalse(list(folder.iterdir()))

    def test_release_and_serial_batch(self):
        bundle = self.repo.parent / "rendered"
        subprocess.run([sys.executable, "-B", "tools/render_roles_v2_6.py", bundle], check=True)
        self.assertEqual(hashlib.sha256((bundle / "modelrelay-developer/SKILL.md").read_bytes()).hexdigest(), HASH)
        second = dict(self.plan, reference="B/T63/1", dependencies=[["B/T62/1", "prior"]],
                      firstDispatch=1900, deadlineUtc=3700,
                      operations=[dict(op="delete", path="old.cpp")])
        second["needs"] = second["operations"]
        self.plan = [self.plan, second]
        self.plan.reverse()
        self.invoke(1)
        self.plan.reverse()
        self.implement()
        (self.repo / "old.cpp").unlink()
        other = dict(self.e, nativeId="task2", childId="child2", changes=second["needs"],
                     events=[s.replace("T62", "T63") for s in self.e["events"]],
                     progress=[[2000, "reproduced"]], finished=2100, predicates=[])
        self.e = [self.e, other]
        self.invoke(result=True)
        other["nativeId"] = "task1"
        self.invoke(1, True)

    def test_t62_preflight(self):
        for key, value in (("operations", self.plan["operations"][:1]),
                           ("protected", ["CMakeLists.txt"]), ("inputs", ["missing"]),
                           ("dependencies", [["previous", ""]]), ("attempts", 2),
                           ("workMinutes", 45), ("batchDeadline", 2700), ("baseline", "other")):
            old = self.plan[key]
            self.plan[key] = value
            self.invoke(1)
            self.plan[key] = old
        self.plan["operations"][0]["path"] = "../escape"
        self.invoke(1)

    def test_correction_late_wake_and_minor_deviation(self):
        self.implement()
        self.assertEqual(self.invoke(result=True)["minorDeviations"], 1)
        self.git("add", "suite.cpp")
        self.invoke(result=True)
        (self.repo / "suite.cpp").write_bytes(b"partial staging\n")
        self.invoke(1, True)

    def test_receipt_settlement_conflicts_and_t52(self):
        self.implement()
        events = self.e["events"]
        for key, value in (("events", events[::-1]), ("events", events[:1]+events),
                           ("events", [events[0], events[1]+" extra", *events[2:]]),
                           ("events", events[:-1]), ("pending", 1), ("settled", False),
                           ("conflict", True), ("attempt", 2), ("finished", 3000),
                           ("progress", [[1600, "reproduced"]]), ("progress", [[1300, "reproduced"]]*2),
                           ("progress", [[1100, "reproduced"]]), ("checks", []),
                           ("checks", [["ctest", 1, "failed"]]), ("delivered", []),
                           ("predicates", []), ("changes", []), ("plan", "replacement")):
            old = self.e[key]
            self.e[key] = value
            with self.subTest(key=key):
                self.invoke(1, True)
            self.e[key] = old
        self.plan["firstDispatch"] += 60
        self.invoke(1, True)
        del self.e["settled"]
        self.plan["firstDispatch"] -= 60
        self.invoke(2, True)

    def test_unauthorized_effects(self):
        self.implement()
        extra = self.repo / "extra"
        extra.write_bytes(b"unexpected")
        self.invoke(1, True)
        extra.unlink()
        (self.repo / "accept.cpp").write_bytes(b"weakened")
        self.invoke(1, True)
        self.git("add", "accept.cpp")
        (self.repo / "accept.cpp").write_bytes(b"original\n")
        self.invoke(1, True)

    def test_rename_requires_both_operations(self):
        self.plan["operations"].append(dict(op="delete", path="old.cpp"))
        self.pin = self.invoke()["plan"]
        self.e["plan"] = self.pin
        self.git("mv", "old.cpp", "suite.cpp")
        (self.repo / "CMakeLists.txt").write_bytes(b"registered\n")
        self.invoke(1, True)
        self.e["changes"].append(dict(op="delete", path="old.cpp"))
        self.invoke(result=True)


if __name__ == "__main__":
    unittest.main()
