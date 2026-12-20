"""Black-box v2.7 settlement checks, sharing only disposable setup with v2.6."""
import json
import subprocess
import time
import unittest


import verifier26 as old

HASH = "504629cbd03c3731c1af1a1f04c2d78f4de33a139636ded9eda277fa31b5dd74"


class Timing(unittest.TestCase):
    git = old.Acceptance.git

    def setUp(self):
        old.Acceptance.setUp(self)
        for key in ("batchStart", "firstDispatch", "batchDeadline", "deadlineUtc",
                    "investigateMinutes", "checkpointMinutes", "milestone"):
            del self.plan[key]
        self.plan.update(schema="v2.7", skillHash=HASH, batchMinutes=60)
        del self.e["progress"]
        self.e.update(outcome="suite registered", events=["HASH " + HASH,
                      "READY v2.7 B/T62/1 developer modelrelay/developer " + HASH[:8],
                      "WORK", "DONE B/T62/1"])

    def invoke(self, mode, *args, code=0):
        self.assignment.write_text(json.dumps(self.plan))
        self.result.write_text(json.dumps(self.e))
        r = subprocess.run([old.EXE, mode, self.assignment, *args], cwd=self.repo,
                           capture_output=True, timeout=15)
        self.assertEqual(r.returncode, code, r.stdout)
        record = json.loads(r.stdout)
        self.assertEqual(record["ok"], code == 0)
        return record

    def begin(self):
        plan = self.invoke("plan")
        self.assertEqual(plan["batchDeadline"] - plan["batchStart"], 3600)
        self.pin = plan["plan"]
        now = int(time.time())
        self.e.update(plan=self.pin, dispatched=now, finished=now)
        (self.repo / "suite.cpp").write_text("suite")
        (self.repo / "CMakeLists.txt").write_text("registered")

    def test_settlement(self):
        self.begin()
        self.invoke("result", self.pin, self.result)
        for key, value in (("dispatched", 0), ("finished", 1), ("outcome", ""),
                           ("pending", 1), ("attempt", 2), ("checks", [])):
            previous = self.e[key]
            self.e[key] = value
            self.invoke("result", self.pin, self.result, code=1)
            self.e[key] = previous
        self.git("add", "suite.cpp")
        self.invoke("result", self.pin, self.result, code=1)
        self.git("-c", "user.name=Fixture", "-c", "user.email=f@example.invalid",
                 "commit", "--no-gpg-sign", "-qm", "premature")
        self.invoke("result", self.pin, self.result, code=1)

    def test_budget(self):
        self.begin()
        ref = self.plan["reference"]
        a = self.invoke("budget", self.pin, ref)
        self.assertTrue(a["conservative"])
        b = self.invoke("budget", self.pin, ref, str(self.e["dispatched"]))
        self.assertEqual(b["deadlineUtc"], self.e["dispatched"] + 1800)
        self.assertLessEqual(b["remainingSeconds"], 1800)
        self.invoke("budget", self.pin, ref, str(self.e["dispatched"]+600), code=2)
        self.invoke("budget", "1."+self.pin.split(".", 1)[1], ref, code=1)
        self.plan["batchMinutes"] += 1
        self.invoke("budget", self.pin, ref, code=1)
        self.invoke("result", self.pin, self.result, code=1)

    def test_serial_batch(self):
        second = dict(self.plan, reference="B/T63/1", dependencies=[["B/T62/1", "prior"]],
                      operations=[dict(op="delete", path="old.cpp")])
        second["needs"] = second["operations"]
        self.plan = [self.plan, second]
        self.begin()
        (self.repo / "old.cpp").unlink()
        other = dict(self.e, nativeId="task2", childId="child2", changes=second["needs"],
                     events=[s.replace("T62", "T63") for s in self.e["events"]], predicates=[])
        self.e = [self.e, other]
        self.invoke("result", self.pin, self.result)
        other["dispatched"] -= 1
        self.invoke("result", self.pin, self.result, code=1)

    def test_invalid_limits(self):
        for key, value in (("workMinutes", 0), ("batchMinutes", 10), ("workMinutes", 45),
                           ("attempts", 2), ("schema", "v2.6"), ("skillHash", old.HASH)):
            previous = self.plan[key]
            self.plan[key] = value
            self.invoke("plan", code=1)
            self.plan[key] = previous
        self.plan.update(workMinutes=45, justification="extended fixture")
        self.invoke("plan")
        self.plan["checkpointMinutes"] = 10
        self.invoke("plan", code=2)


if __name__ == "__main__":
    unittest.main()
