"""Exclusive offline tests of pinned routes, local control and managed provider sync."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import unittest

import skills_cli
from supervised import IS_WINDOWS, setup, running


class Presets(unittest.TestCase):
    def command(self, *args, ok=True, answer=""):
        result = subprocess.run([self.cli, "preset", *args, "--install-dir", self.cli.parent, "--json"],
                                text=True, input=answer, capture_output=True, timeout=12)
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        return json.loads(result.stdout) if ok else result.stderr

    def stage(self, argv):
        root = argv[2]
        self.cli = skills_cli.package((root / "portable").resolve())
        self.cli.chmod(0o755)
        argv[0] = self.cli
        plugins = self.cli.parent / "plugins"
        backend, = (root / "plugins").iterdir()
        shutil.copytree(backend, plugins / backend.name)
        pins = json.loads((plugins / "pins.json").read_bytes())
        relay = json.loads((root / "relay.json").read_bytes())
        pins["plugins"][backend.name] = dict(kind="backend",
            executable_sha256=relay["backends"][0]["sha256"],
            manifest_sha256=skills_cli.sha256_file(backend / "plugin.json"))
        (plugins / "pins.json").write_text(json.dumps(pins), encoding="utf8")
        relay["presets"] = [
            dict(id="base", routes=relay["routes"]),
            dict(id="compact", routes=[dict(id="deep", profile="developer", output_cap=100),
                                       dict(id="fast", profile="developer", output_cap=250)])]
        relay["default_preset"] = "base"
        raw = json.dumps(relay).encode()
        argv[3] = hashlib.sha256(raw).hexdigest()
        (root / "relay.json").write_bytes(raw)
        self.config = self.cli.parent / "config"
        self.config.mkdir()
        self.relay = self.config / "relay.json"
        self.relay.write_bytes(raw)
        self.pins = self.config / "pins.json"
        self.pins.write_text(json.dumps(dict(relay_sha256=argv[3])), encoding="utf8")
        self.provider = self.cli.parent / "isolated" / "provider.json"
        result = subprocess.run([self.cli, "provider", "install", "opencode", "--target", "provider",
                                 "--config", self.provider], input="APPLY\n", capture_output=True,
                                text=True, timeout=12)
        self.assertEqual(result.returncode, 0, result.stderr)

    def files(self):
        return self.relay.read_bytes(), self.pins.read_bytes(), self.provider.read_bytes()

    @unittest.skipUnless(IS_WINDOWS, "verified control requires Windows named pipes")
    def test_idle_switch_and_reset(self):
        with setup() as (peer, argv):
            self.stage(argv)
            before = self.files()
            with running(argv) as client:
                self.assertEqual(self.command("list")["available_presets"], ["base", "compact"])
                self.assertIn("Rejected", self.command("use", "absent", ok=False))
                selected = self.command("use", "compact")
                self.assertEqual(selected["active_preset"], "compact")
                self.assertTrue(selected["advisory"])
                route = client.get("/status")["capacity"]["routes"]["deep"]
                self.assertEqual((route["profile"], route["output_cap"]), ("developer", 100))
                self.assertNotIn("loadModel", peer.calls)
                self.command("set-default", "compact", ok=False, answer="APPLY\n")
                peer.fault = "hold"
                request = client.send("deep")
                client.until(active=1)
                self.assertIn("Rejected", self.command("reset", ok=False))
                peer.release.set()
                client.read(request)
                client.until(active=0)
                self.assertEqual(self.command("reset")["active_preset"], "base")
                self.assertEqual(client.get("/status")["capacity"]["routes"]["deep"]["profile"], "architect")
                self.assertEqual(self.files(), before)

    def test_confirm_backup_repin_and_sync(self):
        with setup() as (_, argv):
            self.stage(argv)
            before = self.files()
            self.command("set-default", "compact", ok=False, answer="NO\n")
            self.assertEqual(self.files(), before)
            report = self.command("set-default", "compact", answer="APPLY\n")
            self.assertEqual(report["default_preset"], "compact")
            self.assertTrue(report["advisory"])
            backup = Path(report["applied"]["backup_dir"])
            self.assertEqual((backup / "relay.json").read_bytes(), before[0])
            self.assertEqual((backup / "pins.json").read_bytes(), before[1])
            self.assertEqual(self.provider.read_bytes(), before[2])
            relay = json.loads(self.relay.read_bytes())
            self.assertEqual(relay["routes"], relay["presets"][1]["routes"])
            self.assertEqual(json.loads(self.pins.read_bytes())["relay_sha256"],
                             skills_cli.sha256_file(self.relay))
            synced = self.command("set-default", "compact", "--sync-provider", answer="APPLY\n")
            self.assertIsNone(synced["advisory"])
            self.assertNotEqual(self.provider.read_bytes(), before[2])
            self.provider.write_text("{}", encoding="utf8")
            drifted = self.files()
            self.command("set-default", "base", "--sync-provider", answer="APPLY\n", ok=False)
            self.assertEqual(self.files(), drifted)


if __name__ == "__main__":
    unittest.main()
