"""Black-box Windows desktop launch and verified attachment. Isolated namespace only."""
import hashlib
import json
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest

from live_cli import invoke, package, started


def configure(live, image, endpoint=None):
    path = live / "pins.json"
    pins = json.loads(path.read_bytes())
    pins["desktop"] = dict(image=str(image), sha256=hashlib.sha256(image.read_bytes()).hexdigest())
    if endpoint:
        config = live / "relay.json"
        data = json.loads(config.read_bytes())
        data["backends"][0]["endpoint"] = endpoint
        config.write_bytes(json.dumps(data).encode())
        pins["relay_sha256"] = hashlib.sha256(config.read_bytes()).hexdigest()
    path.write_text(json.dumps(pins))


class Desktop(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if b"ModelRelay-test-" not in Path("src/control.rs").read_bytes():
            raise RuntimeError("Run via isolated_controls.py")
        cls.build = tempfile.TemporaryDirectory(dir="local")
        cls.addClassCleanup(cls.build.cleanup)
        cls.fixture = Path(cls.build.name).resolve() / "Synthetic Desktop.exe"
        subprocess.run(["rustc", "--edition=2024", Path(__file__).with_name("desktop_fixture.rs"),
                        "-o", cls.fixture], check=True, timeout=60)

    def test_external(self):
        with package() as (peer, cli, live):
            configure(live, Path(sys.executable).resolve())
            with started(cli) as (client, _):
                self.assertEqual(client.get()["startup"], 0)
                invoke(cli, "stop", "--run", client.run_id, success=True)
            self.assertGreater(peer.sessions, 0)
            self.assertIsNone(peer.info)

    def test_foreign_listener(self):
        with package() as (peer, cli, live):
            configure(live, self.fixture)
            invoke(cli, "start", "--port", "0", answer="START\n")
            self.assertFalse((self.fixture.parent / "launched").exists())
            self.assertEqual(peer.sessions, 0)
            self.assertFalse(list(cli.parent.glob("runs/*")))

    def test_pin_drift(self):
        with package() as (peer, cli, live):
            image = cli.with_name("changed.exe")
            shutil.copyfile(self.fixture, image)
            configure(live, image)
            with image.open("ab") as f:
                f.write(b"changed")
            invoke(cli, "doctor", "--port", "0")
            invoke(cli, "start", "--port", "0", answer="START\n")
            self.assertFalse(list(cli.parent.glob("runs/*")))
            self.assertEqual(peer.sessions, 0)

    def test_cold_then_attach(self):
        with package() as (peer, cli, live):
            image = cli.with_name("Synthetic Desktop.exe")
            shutil.copyfile(self.fixture, image)
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                addr = "127.0.0.1:%d" % sock.getsockname()[1]
            configure(live, image, addr)
            root = cli.parent
            (root / "ports").write_text(addr + " 127.0.0.1:%d" % peer.server_address[1])
            marker = root / "launched"
            invoke(cli, "doctor", "--port", "0", success=True)
            text = invoke(cli, "start", "--port", "0")
            self.assertIn(str(image).lower(), text)
            self.assertIn(hashlib.sha256(image.read_bytes()).hexdigest(), text)
            self.assertFalse(marker.exists())
            try:
                for _ in range(2):
                    with started(cli) as (client, _):
                        self.assertEqual(client.get()["startup"], 0)
                        invoke(cli, "stop", "--run", client.run_id, success=True)
                    self.assertEqual(marker.read_bytes(), b"x")
                    with socket.create_connection(("127.0.0.1", int(addr.split(":")[1])), 2):
                        pass
            finally:
                (root / "exit").touch()
                for _ in range(100):
                    if not marker.exists() or (root / "done").exists():
                        break
                    time.sleep(.04)
                time.sleep(.1)


if __name__ == "__main__":
    unittest.main()
