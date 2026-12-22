"""Black-box checks for `modelrelay agent` safe PATH installation and removal."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

CLI = Path("target/debug/modelrelay.exe").resolve()
AGENT = Path("target/debug/modelrelay-agent.exe").resolve()


class AgentInstall(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.bin = self.root / "user-bin"
        self.bin.mkdir()
        self.env = os.environ.copy()
        self.env["PATH"] = str(self.bin) + os.pathsep + self.env.get("PATH", "")

    def run_cli(self, *args, answer="", ok=True, env=None):
        result = subprocess.run(
            [str(CLI), "agent", *args],
            input=answer,
            capture_output=True,
            text=True,
            env=env or self.env,
            timeout=15,
        )
        out = result.stdout + result.stderr
        if (result.returncode == 0) != ok:
            raise AssertionError((args, result.returncode, out[-400:]))
        return out

    def test_plan_install_status_drift_and_remove(self):
        pin = hashlib.sha256(AGENT.read_bytes()).hexdigest()
        self.assertIn("Not installed", self.run_cli("status", "--dir", str(self.bin), "--source", str(AGENT)))
        plan = self.run_cli("plan", "--dir", str(self.bin), "--source", str(AGENT))
        self.assertIn(pin, plan)

        # Wrong digest fails closed.
        self.run_cli(
            "install", "--dir", str(self.bin), "--source", str(AGENT),
            "--sha256", "0" * 64, ok=False,
        )
        self.assertFalse((self.bin / "modelrelay-agent.exe").exists())

        # Exact digest installs binary and receipt.
        self.run_cli(
            "install", "--dir", str(self.bin), "--source", str(AGENT),
            "--sha256", pin,
        )
        installed = self.bin / "modelrelay-agent.exe"
        receipt = self.bin / "modelrelay-agent.exe.modelrelay.json"
        self.assertEqual(hashlib.sha256(installed.read_bytes()).hexdigest(), pin)
        record = json.loads(receipt.read_bytes())
        self.assertEqual(record, dict(version=1, path=str(installed), sha256=pin))
        self.assertIn("receipt verified", self.run_cli("status", "--dir", str(self.bin), "--source", str(AGENT)))

        # Idempotent reinstall with same digest succeeds.
        self.run_cli(
            "install", "--dir", str(self.bin), "--source", str(AGENT),
            "--sha256", pin,
        )

        # Drift blocks status and remove.
        saved = installed.read_bytes()
        installed.write_bytes(saved + b"tampered")
        self.run_cli("status", "--dir", str(self.bin), "--source", str(AGENT), ok=False)
        self.run_cli("remove", "--dir", str(self.bin), "--sha256", pin, ok=False)
        installed.write_bytes(saved)

        # Wrong remove digest blocks removal; exact digest removes both cleanly.
        self.run_cli("remove", "--dir", str(self.bin), "--sha256", "f" * 64, ok=False)
        self.run_cli("remove", "--dir", str(self.bin), "--sha256", pin)
        self.assertFalse(installed.exists())
        self.assertFalse(receipt.exists())

    def test_refuses_unowned_conflict_off_path_and_shadowing(self):
        pin = hashlib.sha256(AGENT.read_bytes()).hexdigest()

        # Off-PATH directory rejected.
        off = self.root / "not-on-path"
        off.mkdir()
        self.run_cli("plan", "--dir", str(off), "--source", str(AGENT), ok=False)

        # Unowned existing file rejected without overwriting.
        target = self.bin / "modelrelay-agent.exe"
        target.write_bytes(b"unowned")
        self.run_cli("install", "--dir", str(self.bin), "--source", str(AGENT), "--sha256", pin, ok=False)
        self.assertEqual(target.read_bytes(), b"unowned")
        target.unlink()

        # Shadowing executable earlier on PATH rejected.
        shadow_dir = self.root / "shadow"
        shadow_dir.mkdir()
        (shadow_dir / "modelrelay-agent.exe").write_bytes(b"shadow")
        shadow_env = self.env.copy()
        shadow_env["PATH"] = str(shadow_dir) + os.pathsep + self.env["PATH"]
        self.run_cli("plan", "--dir", str(self.bin), "--source", str(AGENT), env=shadow_env, ok=False)

        # Interactive install requires APPLY confirmation.
        self.run_cli("install", "--dir", str(self.bin), "--source", str(AGENT), answer="no\n", ok=False)
        self.assertFalse(target.exists())
        self.run_cli("install", "--dir", str(self.bin), "--source", str(AGENT), answer="APPLY\n")
        self.assertTrue(target.exists())


if __name__ == "__main__":
    unittest.main()
