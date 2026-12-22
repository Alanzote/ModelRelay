"""Independent offline acceptance for pinned v3.2 role rendering, upgrade, and rollback."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import skills_cli

V31_PIN = "fa6b262849de7b8e42c20e8eccaa244b56788ecb4601e860757def2abb58f598"
V32_PIN = "aeb4d1e11ec8706e8c7ed2a96c147cb3c16e80aa1b8b6a6f2b6ffc31913ea7ff"
V32_OUTPUTS = {
    "modelrelay-architect/SKILL.md": "125e022fd07eb83eace26d3d9045e17dbe6b98e90b881564794792cc4e1f2b33",
    "modelrelay-coordinator/SKILL.md": "938ad7a8459516ed7d2e10a837a31ea4ab3be8f88b6debaa94e17b479bd9f788",
    "modelrelay-developer/SKILL.md": "b0e33694a2d723a6a554fd1ec66f0dff8a55aa9e8ca58bc7000441fbd9f6519e",
}


class SkillsV32(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.cli, _ = skills_cli.package(self.root / "portable")
        for tag, script in (("v3.1", "tools/render_roles_v3_1.py"), ("v3.2", "tools/render_roles_v3_2.py")):
            subprocess.run(
                [sys.executable, "-B", script, str(self.cli.parent / f"skills-{tag}")],
                check=True,
                capture_output=True,
                timeout=10,
            )
        self.project = self.root / "project"
        self.project.mkdir()
        self.other = self.project / ".opencode/skills/unrelated/SKILL.md"
        self.other.parent.mkdir(parents=True)
        self.other.write_bytes(b"unrelated user skill bytes")

    def run_skills(self, *args, answer="", ok=True):
        result = subprocess.run(
            [self.cli, "skills", *args, self.project],
            input=answer,
            capture_output=True,
            text=True,
            cwd=self.cli.parent,
            timeout=10,
        )
        out = result.stdout + result.stderr
        if (result.returncode == 0) != ok:
            raise AssertionError((args, result.returncode, out[-400:]))
        return out

    def test_v32_manifest_hashes_and_contract_clauses(self):
        bundle = self.cli.parent / "skills-v3.2"
        raw = (bundle / "manifest.json").read_bytes()
        self.assertEqual(hashlib.sha256(raw).hexdigest(), V32_PIN)
        manifest = json.loads(raw)
        self.assertEqual(manifest["version"], "v3.2")
        self.assertEqual(manifest["outputs"], V32_OUTPUTS)
        for rel, expected in V32_OUTPUTS.items():
            self.assertEqual(hashlib.sha256((bundle / rel).read_bytes()).hexdigest(), expected)

        architect = (bundle / "modelrelay-architect/SKILL.md").read_text(encoding="utf-8")
        coordinator = (bundle / "modelrelay-coordinator/SKILL.md").read_text(encoding="utf-8")
        developer = (bundle / "modelrelay-developer/SKILL.md").read_text(encoding="utf-8")

        self.assertIn(V32_OUTPUTS["modelrelay-coordinator/SKILL.md"], architect)
        self.assertIn(V32_OUTPUTS["modelrelay-developer/SKILL.md"], architect)
        for clause in (
            "READY Architect v3.2",
            "ZERO tool calls after delegate_task",
            "AG plan --validate FILE",
            "undeclared_ignored_dirs",
            "AG accept-settled",
            "never dispatch parallel direct research leaves",
            "never run skill and hash in parallel",
            "Never inspect external repositories",
            "--permit-file",
            "ModelRelay-Agent (AG) role boundaries",
            "### Recovery paths",
            "Lost one-use permit on a submitted assignment",
            "AG abandon BATCH --native-settled",
            "AG approve REF --native-settled",
        ):
            self.assertIn(clause, architect)
        for clause in (
            "never run skill and hash in parallel",
            "ZERO tool calls after delegate_task",
            "--permit-file",
            "ModelRelay-Agent (AG) role boundaries",
            "### Coordinator escalations and recovery",
            "architect_approval",
            "AG block BATCH (no extra flags)",
        ):
            self.assertIn(clause, coordinator)
        for clause in (
            "check AG status <BATCH> once",
            "never run skill and hash in parallel",
            "Write large command or probe outputs to external scratch",
            "ModelRelay-Agent (AG) role boundaries",
            "Developer recovery paths and stopping rules",
            "correct_submission",
            "AG resume REF",
        ):
            self.assertIn(clause, developer)

    def test_v31_to_v32_upgrade_and_exact_rollback(self):
        # Install v3.1 cleanly.
        out = self.run_skills("install", "--v3-1", answer="APPLY\n")
        self.assertIn(f"Installed v3.1  {V31_PIN}", out)
        v31_snap = skills_cli.snapshot(self.project)

        # Plan and apply v3.2 upgrade.
        plan = self.run_skills("plan", "--v3-2")
        self.assertIn(f"Available release v3.2  {V32_PIN}", plan)
        out = self.run_skills("update", "--v3-2", answer="APPLY\n")
        self.assertIn(f"Installed v3.2  {V32_PIN}", out)
        self.assertEqual(self.other.read_bytes(), b"unrelated user skill bytes")

        # Verify installed bytes match pinned v3.2 outputs.
        for rel, expected in V32_OUTPUTS.items():
            p = self.project / ".opencode/skills" / rel
            self.assertEqual(hashlib.sha256(p.read_bytes()).hexdigest(), expected)

        # Silent downgrade via update --v3-1 or default update must be rejected.
        self.run_skills("update", "--v3-1", answer="APPLY\n", ok=False)
        self.run_skills("update", answer="APPLY\n", ok=False)

        # Explicit rollback restores exact v3.1 bytes.
        rb = self.run_skills("rollback", "--v3-2", answer="APPLY\n")
        self.assertIn(f"Installed v3.1  {V31_PIN}", rb)
        self.assertEqual(skills_cli.snapshot(self.project), v31_snap)


if __name__ == "__main__":
    unittest.main()
