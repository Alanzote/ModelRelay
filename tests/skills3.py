"""Explicit Alpha package selection, consent, integrity and rollback."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from skills_cli import package, command, snapshot, FILES


class Upgrade(unittest.TestCase):
    def test_alpha(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cli, _ = package(root / "portable")
            project = root / "project"
            project.mkdir()
            command(cli, "install", project, "APPLY\n")
            before = snapshot(project)
            bundle = cli.parent / "skills-v3-alpha5"
            subprocess.run([sys.executable, "-B", "tools/render_roles_v3_alpha5.py", bundle], check=True)

            def alpha(action, answer="", ok=True):
                p = subprocess.run([cli, "skills", action, "--alpha", project], input=answer,
                                   text=True, capture_output=True)
                self.assertEqual(p.returncode == 0, ok, p.stdout + p.stderr)
                return p.stdout

            self.assertIn("v3-alpha", alpha("plan"))
            alpha("update", ok=False)
            self.assertEqual(snapshot(project), before)
            alpha("update", "APPLY\n")
            for name in FILES:
                raw = (project / ".opencode/skills" / name).read_bytes()
                self.assertEqual(raw, (bundle / name).read_bytes())
                self.assertIn(b"ModelRelay v3 Alpha", raw)
                self.assertNotIn(b"AWAITING_", raw)
            command(cli, "update", project, "APPLY\n", ok=False)
            alpha("rollback", "APPLY\n")
            self.assertEqual(snapshot(project), before)
            (bundle / FILES[0]).write_text("tampered")
            alpha("update", "APPLY\n", ok=False)
            self.assertEqual(snapshot(project), before)


if __name__ == "__main__":
    unittest.main()
