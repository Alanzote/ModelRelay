"""Offline acceptance tests for `modelrelay autostart` / `startup` CLI (read-only; never mutates HKCU Run)."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import IS_WINDOWS, cli_bin, exe_name, tray_bin

MODELRELAY_EXE = cli_bin()
TRAY_EXE = tray_bin()


class AutostartCliAcceptance(unittest.TestCase):
    def setUp(self):
        self.assertTrue(MODELRELAY_EXE.is_file(), f"missing {MODELRELAY_EXE}")
        self.assertTrue(TRAY_EXE.is_file(), f"missing {TRAY_EXE}")

    def run_cli(self, exe, *args):
        return subprocess.run(
            [str(exe), *args],
            capture_output=True,
            text=True,
            timeout=15,
        )

    def test_help_and_startup_alias(self):
        for cmd in ("autostart", "startup"):
            res = self.run_cli(MODELRELAY_EXE, cmd, "--help")
            self.assertEqual(res.returncode, 0, res.stderr)
            for sub in ("plan", "status", "install", "update", "uninstall", "rollback"):
                self.assertIn(sub, res.stdout)

    def test_status_json_and_plan_validation_in_isolated_dir(self):
        with tempfile.TemporaryDirectory(prefix="mr-autostart-cli-") as tmp:
            stage = Path(tmp)
            cli = stage / exe_name("modelrelay")
            tray = stage / exe_name("modelrelay-tray")
            shutil.copy2(MODELRELAY_EXE, cli)
            shutil.copy2(TRAY_EXE, tray)

            # Read-only status --json succeeds and returns structured fields.
            st = self.run_cli(cli, "autostart", "status", "--json")
            self.assertEqual(st.returncode, 0, st.stderr)
            payload = json.loads(st.stdout)
            if IS_WINDOWS:
                self.assertEqual(payload["platform"], "windows-run-key")
                self.assertIn("HKCU\\", payload["target"])
                self.assertIn(
                    payload["status"],
                    {"not_installed", "installed", "conflict_external", "removed_externally"},
                )
                self.assertIn(payload["approval"], {"enabled", "disabled_by_os", "unknown"})
            else:
                self.assertEqual(payload["status"], "unsupported_platform")
                return

            # Validation: --delay without --start-relay fails closed before touching OS.
            bad_delay = self.run_cli(cli, "autostart", "plan", "--delay", "5")
            self.assertNotEqual(bad_delay.returncode, 0)
            self.assertIn("--delay requires --start-relay", bad_delay.stderr)

            # Validation: --delay > 300 rejected by clap range parser (exit 2).
            huge_delay = self.run_cli(cli, "autostart", "plan", "--start-relay", "--delay", "301")
            self.assertEqual(huge_delay.returncode, 2)

            # Validation: --start-relay requires valid config/relay.json + config/pins.json
            # (unless the host already has an external Run entry, in which case conflict fires first).
            no_cfg = self.run_cli(cli, "autostart", "plan", "--start-relay")
            self.assertNotEqual(no_cfg.returncode, 0)
            self.assertTrue(
                "valid operator configuration" in no_cfg.stderr
                or "ownership conflict" in no_cfg.stderr,
                no_cfg.stderr,
            )

            # If no external ModelRelay entry exists on this machine, tray-only plan succeeds
            # without creating any files under autostart-state/.
            if payload["status"] == "not_installed":
                plan = self.run_cli(cli, "autostart", "plan")
                self.assertEqual(plan.returncode, 0, plan.stderr)
                self.assertIn("--login", plan.stdout)
                self.assertNotIn("--start-relay", plan.stdout)
                self.assertFalse((stage / "autostart-state").exists())


if __name__ == "__main__":
    unittest.main()
