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
        if b"ModelRelay-test-" not in Path("crates/modelrelay-core/src/control.rs").read_bytes():
            raise RuntimeError("Run via isolated_controls.py")
        cls.build = tempfile.TemporaryDirectory(dir="local")
        cls.addClassCleanup(cls.build.cleanup)
        cls.fixture = Path(cls.build.name).resolve() / "Synthetic Desktop.exe"
        subprocess.run(["rustc", "--edition=2024",
                        Path(__file__).resolve().parents[1] / "fixtures" / "desktop_fixture.rs",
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
            invoke(cli, "start", "--port", "0")
            self.assertFalse((self.fixture.parent / "launched").exists())
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))
            self.assertFalse(list(cli.parent.glob("runs/*")))

    def test_pin_drift(self):
        with package() as (peer, cli, live):
            image = cli.with_name("changed.exe")
            shutil.copyfile(self.fixture, image)
            configure(live, image)
            with image.open("ab") as f:
                f.write(b"changed")
            invoke(cli, "doctor", "--port", "0")
            invoke(cli, "start", "--port", "0")
            self.assertFalse(list(cli.parent.glob("runs/*")))
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))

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
            text = invoke(cli, "doctor", "--port", "0", success=True)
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


    def test_invalid_launch_flags(self):
        with package() as (peer, cli, live):
            configure(live, self.fixture)
            file = live / "pins.json"
            pins = json.loads(file.read_bytes())
            for flags in (None, "bad", ["--a --b"], ["--a&b"], ["--a=1"],
                          ["--a\n"], ["--"], ["--a"] * 100):
                with self.subTest(flags=flags):
                    pins["desktop"]["launch_args"] = flags
                    file.write_text(json.dumps(pins))
                    invoke(cli, "doctor", "--port", "0")
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))

    def test_interrupted_service_recovery(self):
        with package() as (peer, cli, live):
            root = cli.parent
            image = root / "Background.exe"
            probe = root / "Manager.exe"
            for path in (image, probe):
                shutil.copyfile(self.fixture, path)
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                addr = sock.getsockname()
            endpoint = "%s:%d" % addr
            configure(live, image, endpoint)
            file = live / "pins.json"
            pins = json.loads(file.read_bytes())
            service = dict(status_args=["status"], start_args=["enable"])
            service["stop_args"] = ["disable"]
            pins["desktop"].update(launch_args=["--run-as-service"], close=dict(
                window_class="NoSuchWindow", probe_image=str(probe),
                probe_sha256=hashlib.sha256(probe.read_bytes()).hexdigest(),
                probe_args=["probe"], service=service))
            file.write_text(json.dumps(pins))
            (root / "ports").write_text(endpoint + " 127.0.0.1:%d" % peer.server_address[1])
            (root / "reply").write_text("[]")
            (root / "require-service").touch()
            def shutdown_fixture():
                (root / "exit").touch()
                for _ in range(120):
                    if (root / "done").exists():
                        time.sleep(.2)
                        return
                    time.sleep(.04)
                self.fail("fixture did not exit")

            try:
                with started(cli):
                    pass  # context terminates the disposable operator
                journal = next(root.glob("runs/*/.modelrelay/*/history"))
                original = journal.read_bytes()
                receipt = journal.with_name("recovered.sha256")
                invoke(cli, "start", "--port", "0")  # runtime survived
                self.assertFalse(receipt.exists())
                shutdown_fixture()
                for name in ("exit", "done", "runtime"):
                    (root / name).unlink()
                with started(cli) as (client, _):
                    self.assertEqual(receipt.read_text(), hashlib.sha256(original).hexdigest())
                    self.assertEqual(journal.read_bytes(), original)
                    self.assertNotIn("loadModel", peer.calls)
                    invoke(cli, "stop", "--run", client.run_id, success=True)
                logs = "".join(f.read_text() for f in (root / "logs").glob("operator-*.jsonl"))
                for event in ("ready", "recovery_requires_service_reset", "recovery_verified",
                              "stop_requested", "drain_complete", "exit_ok"):
                    self.assertIn(event, logs)
                invoke(cli, "doctor", "--port", "0", success=True)
            finally:
                shutdown_fixture()

    def test_controlled_listener(self):
        for mode in ("cold", "restored", "changed", "preserve", "external"):
            with self.subTest(mode=mode), package() as (peer, cli, live):
                root = cli.parent
                image = root / "Background.exe"
                probe = root / "Manager.exe"
                for path in (image, probe):
                    shutil.copyfile(self.fixture, path)
                with socket.socket() as sock:
                    sock.bind(("127.0.0.1", 0))
                    addr = sock.getsockname()
                endpoint = "%s:%d" % addr
                configure(live, image, endpoint)
                file = live / "pins.json"
                pins = json.loads(file.read_bytes())
                service = dict(status_args=["status"], start_args=["enable"])
                if mode != "preserve":
                    service["stop_args"] = ["disable"]
                pins["desktop"].update(launch_args=["--run-as-service"], close=dict(
                    window_class="NoSuchWindow", probe_image=str(probe),
                    probe_sha256=hashlib.sha256(probe.read_bytes()).hexdigest(),
                    probe_args=["probe"], service=service))
                file.write_text(json.dumps(pins))
                (root / "ports").write_text(endpoint + " 127.0.0.1:%d" % peer.server_address[1])
                (root / "reply").write_text("[]")
                (root / "require-service").touch()
                if mode not in ("restored", "external"):
                    (root / "offline").touch()
                commands = root / "commands"
                external = None
                try:
                    if mode == "external":
                        external = subprocess.Popen([image, "--run-as-service"], cwd=root,
                                         creationflags=subprocess.CREATE_NO_WINDOW)
                        for _ in range(100):
                            if (root / "runtime").exists():
                                break
                            time.sleep(.04)
                        self.assertTrue((root / "runtime").exists())
                    rounds = 2 if mode == "cold" else 1
                    for i in range(rounds):
                        with started(cli) as (client, _):
                            if mode == "changed":
                                (root / "wrong").write_text("1")
                            invoke(cli, "stop", "--run", client.run_id, success=mode != "changed")
                        self.assertEqual((root / "launched").read_bytes(), b"x")
                        self.assertFalse((root / "closed").exists())
                        self.assertFalse((root / "done").exists())
                        if mode in ("cold", "restored"):
                            self.assertEqual(commands.read_text(),
                                "enabledisable" * (i + 1) if mode == "cold" else "disable")
                            with self.assertRaises(OSError):
                                socket.create_connection(addr, timeout=.2)
                        else:
                            if mode == "external":
                                self.assertFalse(commands.exists())
                            else:
                                self.assertEqual(commands.read_text(), "enable")
                            with socket.create_connection(addr, timeout=2):
                                pass
                finally:
                    (root / "exit").touch()
                    if external:
                        external.wait(timeout=6)
                    for _ in range(120):
                        if not (root / "launched").exists() or (root / "done").exists():
                            break
                        time.sleep(.04)
                    time.sleep(.1)

    def test_service_launch(self):
        self.close_case("clean", service=True)

    def close_case(self, mode, service=False):
        with package() as (peer, cli, live):
            root = cli.parent
            image = root / "Managed Fixture.exe"
            probe = root / "Probe.exe"
            for dest in (image, probe):
                shutil.copyfile(self.fixture, dest)
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                addr = sock.getsockname()
            endpoint = "%s:%d" % addr
            configure(live, image, endpoint)
            file = live / "pins.json"
            pins = json.loads(file.read_bytes())
            if service:
                pins["desktop"]["launch_args"] = ["--run-as-service"]
                (root / "require-service").touch()
            pins["desktop"]["close"] = dict(window_class="Static", probe_image=str(probe),
                probe_sha256=hashlib.sha256(probe.read_bytes()).hexdigest(), probe_args=["probe"])
            file.write_text(json.dumps(pins))
            (root / "ports").write_text(endpoint + " 127.0.0.1:%d" % peer.server_address[1])
            (root / "reply").write_text({"resident": "[{}]", "malformed": "[] trailing"}.get(mode, "[]\n"))
            if mode == "late":
                (root / "late").touch()
            if mode == "ignore":
                (root / "ignore").touch()
            if service:
                preview = invoke(cli, "doctor", "--port", "0", success=True)
                self.assertIn("--run-as-service", preview)
                self.assertFalse((root / "service").exists())
            done = root / "done"
            closed = root / "closed"
            probed = root / "probed"
            exit_file = root / "exit"
            def wait_file(path):
                for _ in range(120):
                    if path.exists():
                        return
                    time.sleep(.04)
                self.fail("missing fixture marker " + path.name)
            def external():
                process = subprocess.Popen([image], cwd=root, creationflags=subprocess.CREATE_NO_WINDOW)
                for _ in range(100):
                    try:
                        with socket.create_connection(addr, timeout=.1):
                            return process
                    except OSError:
                        time.sleep(.04)
                self.fail("fixture listener not ready")
            conn = other = None
            try:
                if mode == "attached":
                    other = external()
                with started(cli) as (client, _):
                    if service:
                        self.assertEqual((root / "service").read_bytes(), b"verified")
                    if mode == "replacement":
                        exit_file.touch()
                        wait_file(done)
                        time.sleep(.15)
                        exit_file.unlink()
                        done.unlink()
                        other = external()
                    if mode == "connected":
                        conn = socket.create_connection(addr, timeout=2)
                    result = subprocess.run([cli, "stop", "--run", client.run_id],
                                            text=True, capture_output=True, timeout=40)
                    if mode in ("clean", "attached"):
                        self.assertEqual(result.returncode, 0, result.stderr)
                    else:
                        if mode == "replacement":
                            self.assertNotEqual(result.returncode, 0)
                        else:
                            self.assertEqual(result.returncode, 3, result.stderr)
                            self.assertIn("desktop", result.stderr.lower())
                if mode == "clean":
                    self.assertEqual(probed.read_bytes(), b"pp")
                    wait_file(done)
                else:
                    self.assertFalse(done.exists())
                    with socket.create_connection(addr, timeout=2):
                        pass
                if mode in ("clean", "ignore"):
                    self.assertEqual(closed.read_bytes(), b"c")
                else:
                    self.assertFalse(closed.exists())
                if mode == "attached":
                    self.assertFalse(probed.exists())
                if mode == "late":
                    self.assertEqual(probed.read_bytes(), b"pp")
            finally:
                if conn:
                    conn.close()
                exit_file.touch()
                if other:
                    other.wait(timeout=6)
                if (root / "launched").exists():
                    wait_file(done)
                time.sleep(.12)

    def test_owned_shutdown(self):
        for mode in ("clean", "attached", "replacement", "resident", "late", "malformed", "connected", "ignore"):
            with self.subTest(mode=mode):
                self.close_case(mode)


if __name__ == "__main__":
    unittest.main()
