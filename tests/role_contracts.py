"""Independent offline acceptance for the v1 role release. No installation."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SOURCE = Path("roles/v1")
SCRIPT = Path("tools/render_roles.py")
NAMES = ("architect", "coordinator", "developer")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Contracts(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        shutil.copytree(SOURCE, self.root / SOURCE)
        (self.root / "tools").mkdir()
        shutil.copyfile(SCRIPT, self.root / SCRIPT)

    def render(self, name="output", success=True):
        dest = self.root / name
        result = subprocess.run([sys.executable, "-B", SCRIPT, dest], cwd=self.root,
                                timeout=10, capture_output=True)
        self.assertEqual(result.returncode == 0, success)
        return dest

    def test_bundle_and_role_boundaries(self):
        first = self.render()
        second = self.render("another")
        paths = {f"modelrelay-{role}/SKILL.md" for role in NAMES}
        for dest in (first, second):
            self.assertEqual({p.relative_to(dest).as_posix() for p in dest.rglob("*")
                              if p.is_file()}, paths | {"manifest.json"})
        for path in paths | {"manifest.json"}:
            self.assertEqual(sha(first / path), sha(second / path))
        manifest = json.loads((first / "manifest.json").read_bytes())
        self.assertEqual(manifest["version"], "v1")
        self.assertEqual(manifest["binding"], "t3-opencode")
        self.assertEqual(manifest["inputs"], {p.as_posix(): sha(p)
                                              for p in [SCRIPT, *SOURCE.iterdir()]})
        self.assertEqual(manifest["outputs"], {key: sha(first / key) for key in paths})
        self.assertEqual(manifest["routes"], {
            "architect": "modelrelay/qwen-architect",
            "coordinator": "modelrelay/qwen-developer",
            "developer": "modelrelay/qwen-developer"})
        for index, role in enumerate(NAMES):
            name = "modelrelay-" + role
            doc = (first / name / "SKILL.md").read_text(encoding="utf8")
            self.assertTrue(doc.startswith("---\nname: " + name + "\ndescription: "))
            self.assertEqual(doc.count("Active role:"), 1)
            self.assertIn("Active role: " + role.title(), doc)
            for key, route in manifest["routes"].items():
                self.assertIn(f"- {key.title()}: {route}\n", doc)
            for item in ("shared", "t3-opencode", *NAMES):
                text = (SOURCE / (item + ".md")).read_text(encoding="utf8")
                self.assertEqual(doc.count(text), int(item not in NAMES[:index]))
                if item != "t3-opencode":
                    for vendor in ("OpenCode", "T3 Code", "qwen-", "LM Studio"):
                        self.assertNotIn(vendor, text)

    def test_preserve_existing_destination_and_reject_nested_source(self):
        target = self.root / "output"
        target.mkdir()
        (target / "custom").write_bytes(b"sentinel")
        self.render(success=False)
        self.assertEqual(list(target.iterdir()), [target / "custom"])
        self.assertEqual((target / "custom").read_bytes(), b"sentinel")
        for invalid in ("missing/output", SOURCE / "generated"):
            self.assertFalse(self.render(invalid, False).exists())

    def test_changed_missing_and_unexpected_inputs(self):
        src = self.root / SOURCE
        path = src / "routes.json"
        original = path.read_bytes()
        for bad in [original.replace(b"qwen-architect", b"qwen-developer"),
                    b'{"architect":"a","architect":"b"}', original + b" "]:
            path.write_bytes(bad)
            self.assertFalse(self.render(success=False).exists())
        path.unlink()
        self.assertFalse(self.render(success=False).exists())
        path.write_bytes(original)
        (src / "extra.md").write_bytes(b"unexpected")
        self.assertFalse(self.render(success=False).exists())

    def test_identical_bytes_with_hard_link_are_rejected(self):
        os.link(self.root / SOURCE / "shared.md", self.root / "alias")
        self.assertFalse(self.render(success=False).exists())


if __name__ == "__main__":
    unittest.main()
