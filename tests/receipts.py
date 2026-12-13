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


if __name__ == "__main__":
    unittest.main()
