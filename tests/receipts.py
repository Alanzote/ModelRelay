"""Adversarial CLI checks for role receipts using disposable files."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

PIN = "0d0879975691e1ec768dc1ad6b5c4644ca5dae6d9a6b60b6fd45d8771ba16ed5"


class Receipts(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(folder.cleanup)
        root = Path(folder.name).absolute()
        self.bundle = root / "roles"
        self.expected = root / "expected.json"
        self.actual = root / "actual.json"
        subprocess.run([sys.executable, "-B", "tools/render_roles.py", self.bundle],
                       check=True, timeout=10)
        self.record = self.fields("Developer")
        self.expected.write_text(json.dumps(self.record))
        self.actual.write_text(json.dumps(self.record))

    def fields(self, role):
        skill = self.bundle / ("modelrelay-" + role.lower()) / "SKILL.md"
        return dict(contractVersion="v1", contractSha256=hashlib.sha256(skill.read_bytes()).hexdigest(),
                    role=role, route="modelrelay/qwen-" + ("architect" if role == "Architect"
                                                          else "developer"),
                    batchId="batch-01", taskId="t1", attemptId="try-1")

    def check(self, *files, ok=False, pin=PIN):
        paths = files or [self.actual]
        r = subprocess.run([sys.executable, "-B", "tools/verify_receipt.py",
                            self.bundle, pin, self.expected, *paths],
                           timeout=8, capture_output=True)
        if ok:
            self.assertEqual(r.returncode, 0)
            self.assertFalse(r.stderr)
            self.assertEqual(json.loads(r.stdout), dict(verified=True, duplicates=len(paths)-1))
        else:
            self.assertNotEqual(r.returncode, 0)
            self.assertFalse(r.stdout)
            self.assertEqual(r.stderr.strip(), b"Receipt verification blocked.")

    def test_exact_roles_and_equivalent_events(self):
        for role in ("Developer", "Architect", "Coordinator"):
            fields = self.fields(role)
            self.expected.write_text(json.dumps(fields))
            self.actual.write_text(json.dumps(fields, sort_keys=True))
            second = self.actual.with_suffix(".duplicate")
            second.write_text(json.dumps(fields, indent=2))
            self.check(self.actual, second, ok=True)
        self.check(self.expected)
        self.check(*([self.actual] * 65))

    def test_previous_omissions_and_individual_fields(self):
        for missing in [("contractSha256", "taskId"), *((k,) for k in self.record)]:
            self.actual.write_text(json.dumps({k:v for k,v in self.record.items() if k not in missing}))
            self.check()

    def test_identical_but_untrusted_mapping(self):
        for key, value in [("contractVersion", "v2"), ("contractSha256", "0"*64),
                           ("route", "modelrelay/qwen-architect"), ("role", "Coordinator"),
                           ("attemptId", "../x"), ("taskId", ""), ("batchId", "x"*97)]:
            for path in (self.expected, self.actual):
                path.write_text(json.dumps(dict(self.record, **{key:value})))
            self.check()

    def test_conflict_stale_and_malformed(self):
        other = self.actual.with_suffix(".second")
        for raw in [b"{", b"\xff", b" "*4097, b"[]",
                    b'{"role":"Developer",' + self.actual.read_bytes()[1:],
                    *(json.dumps(dict(self.record, **change)).encode() for change in
                      [dict(extra="private_value"), dict(taskId=3), dict(attemptId="try-2"),
                       dict(batchId="other"), dict(taskId="t2")])]:
            other.write_bytes(raw)
            self.check(self.actual, other)

    def test_bundle_pin_drift_and_links(self):
        self.check(pin="0"*64)
        alias = self.actual.with_suffix(".linked")
        os.link(self.actual, alias)
        self.check()
        alias.unlink()
        self.check(ok=True)
        (self.bundle / "modelrelay-architect/SKILL.md").write_text("changed")
        self.check()

    def evidence(self, role="Developer"):
        record = self.fields(role)
        self.expected.write_text(json.dumps(record))
        self.actual.write_text(json.dumps(record))
        skill = self.bundle / ("modelrelay-" + role.lower()) / "SKILL.md"
        body = skill.read_text(encoding="utf-8").split("\n---\n", 1)[1].strip()
        suffix = "Frozen assignment\nRead only. Fixture Ω."
        binding = {k: record[k] for k in ("batchId", "taskId", "attemptId", "route")}
        binding["workerRef"] = "batch-01-t1-try-1"
        dispatch = dict(binding, nativeId="node:delegated-task:fixture%3A1")
        return dict(delivered=body + "\n\n" + suffix,
                    assignmentSha256=hashlib.sha256(suffix.encode()).hexdigest(),
                    dispatch=dispatch, completion=dict(dispatch, status="completed"),
                    result=dict(binding, status="succeeded"))

    def handoff(self, evidence, ok=False):
        data = evidence if isinstance(evidence, bytes) else json.dumps(evidence).encode()
        r = subprocess.run([sys.executable, "-B", "tools/verify_handoff.py", self.bundle,
                            PIN, self.expected, self.actual], input=data,
                           capture_output=True, timeout=8)
        if ok:
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertFalse(r.stderr)
            self.assertEqual(json.loads(r.stdout), {"verified": True})
        else:
            self.assertNotEqual(r.returncode, 0)
            self.assertFalse(r.stdout)
            self.assertEqual(r.stderr.strip(), b"Handoff verification blocked.")

    def test_delivered_roles_and_frozen_assignment(self):
        for role in ("Architect", "Coordinator", "Developer"):
            e = self.evidence(role)
            self.handoff(e, ok=True)
            msg = e["delivered"]
            self.handoff(dict(e, delivered=msg.replace("\n", "\r\n")), ok=True)
            # Reproduce the nested failure while preserving a valid receipt and suffix.
            missing = msg[:msg.index("# Developer\n")].rstrip() + msg[msg.index("\n\nFrozen assignment"):]
            self.check(ok=True)
            self.handoff(dict(e, delivered=missing))
        for changed in (" " + msg, msg + " ", msg.replace("## Route table", "# Route table"),
                        msg.replace("Read only", "Write"), msg.replace("\n", "\r"),
                        msg.replace("assignment\nRead", "assignment\n\nRead")):
            self.handoff(dict(e, delivered=changed))
        self.handoff(dict(e, assignmentSha256="0" * 64))
        self.actual.write_text(json.dumps(dict(self.record, attemptId="other")))
        self.handoff(e)

    def test_native_and_reported_identity(self):
        e = self.evidence()
        for section, key, bad in [
                ("result", "workerRef", "batch-01-coord-1"),
                ("completion", "nativeId", "node:foreign"),
                ("dispatch", "nativeId", ""), ("completion", "status", "failed"),
                ("result", "status", "blocked"), ("dispatch", "workerRef", None),
                ("result", "route", "other"), ("result", "extra", "private_value")]:
            self.handoff({**e, section: {**e[section], key: bad}})
        for key in ("batchId", "taskId", "attemptId", "route", "workerRef"):
            other = {**e}
            for section in ("dispatch", "completion", "result"):
                other[section] = {**e[section], key: "bad ref" if key == "workerRef" else "stale"}
            self.handoff(other)

    def test_private_malformed_handoff(self):
        e = self.evidence()
        raw = json.dumps(e).encode()
        for data in (raw.replace(b'"dispatch": {', b'"dispatch": {"taskId":"t1",'),
                     b'{"delivered":"private_value",' + raw[1:], raw + b'\xff',
                     raw + b' ' * (2 * 1024 * 1024), b'[]', b'{}'):
            self.handoff(data)


if __name__ == "__main__":
    unittest.main()
