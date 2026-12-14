"""Direct supervised operator workflow against a private synthetic backend."""
import concurrent.futures
from contextlib import contextmanager
import hashlib
import json
import shutil
import socket
import subprocess
import unittest

from simulation import Client
from supervised import setup, profile


@contextmanager
def package():
    with setup() as (peer, argv):
        root = argv[2].resolve()
        cli = root / "modelrelay.exe"
        shutil.copyfile(argv[0], cli)
        live = root / "live"
        live.mkdir()
        for name in ("relay.json", "plugins"):
            (root / name).rename(live / name)
        manifest = (live / "plugins/test/plugin.json").read_bytes()
        (live / "pins.json").write_text(json.dumps(dict(
            relay_sha256=argv[3], manifest_sha256=hashlib.sha256(manifest).hexdigest())))
        yield peer, cli, live


def invoke(cli, *args, answer="", success=False):
    result = subprocess.run([cli, *args], input=answer, text=True, capture_output=True,
                            timeout=16)
    if (result.returncode == 0) != success:
        raise AssertionError((result.returncode, result.stderr[:400]))
    return (result.stdout + result.stderr).lower()


@contextmanager
def started(cli):
    with subprocess.Popen([cli, "start", "--port", "0"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
        client = None
        try:
            proc.stdin.write("START\n")
            proc.stdin.flush()
            with concurrent.futures.ThreadPoolExecutor(1) as reader:
                try:
                    line = reader.submit(proc.stdout.readline).result(timeout=10).strip()
                except concurrent.futures.TimeoutError:
                    proc.kill()
                    raise
            if not line.startswith("qualification http://127.0.0.1:"):
                if proc.poll() is None:
                    proc.kill()
                raise AssertionError((line, proc.stderr.read()[:800]))
            client = Client(line.split("//")[1], cli.parent)
            yield client, proc
        finally:
            if client:
                for conn in client.connections:
                    conn.close()
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=5)


class Direct(unittest.TestCase):
    def test_no_connections_queued_before_consent(self):
        with package() as (peer, cli, _), subprocess.Popen(
                [cli, "start", "--port", "0"], stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
            try:
                with concurrent.futures.ThreadPoolExecutor(1) as reader:
                    try:
                        line = reader.submit(proc.stderr.readline).result(timeout=5)
                    except concurrent.futures.TimeoutError:
                        proc.kill()
                        raise
                port = int(line.split("127.0.0.1:")[1].split()[0])
                with socket.socket() as client:
                    client.settimeout(.5)
                    self.assertNotEqual(client.connect_ex(("127.0.0.1", port)), 0)
                _, message = proc.communicate("\n", timeout=5)
                self.assertIn("Cancelled", message)
                self.assertNotIn("blocked", message)
                self.assertEqual(peer.sessions, 0)
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_doctor_and_cancel_are_offline(self):
        with package() as (peer, cli, live):
            self.assertIn("doctor", invoke(cli, "help", "doctor", success=True))
            invoke(cli, "doctor", "--port", "0", success=True)
            for answer in ("", "no\n", "START extra\n"):
                text = invoke(cli, "start", "--port", "0", answer=answer)
                for word in ("deep", "fast", "start", "idle", "identifier", "32"):
                    self.assertIn(word, text)
            self.assertEqual(peer.sessions, 0)
            self.assertFalse(list(live.parent.glob("runs/*")))
            self.assertFalse((live / ".modelrelay").exists())

    def test_missing_and_modified_preset(self):
        with package() as (peer, cli, live):
            for name in ("pins.json", "relay.json", "plugins/test/plugin.json",
                         "plugins/test/native-live.exe"):
                path = live / name
                data = path.read_bytes()
                path.write_bytes(data + b"x")
                invoke(cli, "doctor", "--port", "0")
                invoke(cli, "start", "--port", "0", answer="START\n")
                path.write_bytes(data)
            live.rename(cli.parent / "other")
            self.assertIn("live", invoke(cli, "doctor", "--port", "0"))
            self.assertEqual(peer.sessions, 0)

    def test_occupied_port_before_plugin(self):
        with package() as (peer, cli, _), socket.socket() as listener:
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            port = str(listener.getsockname()[1])
            for action in ("doctor", "start"):
                self.assertIn(port, invoke(cli, action, "--port", port, answer="START\n"))
            self.assertEqual(peer.sessions, 0)

    def test_foreign_resident_untouched(self):
        with package() as (peer, cli, _):
            peer.info = dict(type="llm", modelKey="other", identifier="foreign",
                             instanceReference="foreign-ref", deviceIdentifier=None)
            peer.load = profile("architect")["settings"]["load"]
            text = invoke(cli, "start", "--port", "0", answer="START\n")
            self.assertIn("empty", text)
            self.assertIn("listLoaded", peer.calls)
            self.assertNotIn("unloadModel", peer.calls)
            self.assertNotIn("loadModel", peer.calls)
            invoke(cli, "doctor", "--port", "0", success=True)
            self.assertEqual(peer.sessions, 1)

    def test_interruption_requires_resolution(self):
        with package() as (peer, cli, _):
            with started(cli) as (_, proc):
                proc.kill()
                proc.wait(timeout=5)
            for action in ("doctor", "start"):
                report = invoke(cli, action, "--port", "0", answer="START\n")
                self.assertIn("interrupted", report)
            self.assertEqual(peer.sessions, 1)

    def test_direct_route_status_stop_and_fresh_run(self):
        with package() as (peer, cli, live):
            for turn in range(2):
                with started(cli) as (client, proc):
                    self.assertEqual(client.get("/health")["mode"], "qualification")
                    self.assertNotIn("loadModel", peer.calls)
                    if turn:
                        result = json.loads(client.read(client.send("fast")))
                        self.assertEqual(result["context"], 65536)
                        client.until(completed=1, active=0)
                    rows = json.loads(invoke(cli, "status", "--json", success=True))
                    rows = rows if isinstance(rows, list) else [rows]
                    row, = [r for r in rows if r["pid"] == proc.pid]
                    self.assertEqual(row["listener"], client.address)
                    invoke(cli, "stop", "--run", row["run_id"], success=True)
                    self.assertEqual(proc.wait(timeout=12), 0)
            self.assertEqual(peer.calls.count("inference"), 1)
            self.assertNotIn("unloadModel", peer.calls)
            self.assertFalse((live / ".modelrelay").exists())
            self.assertEqual(len(list(cli.parent.glob("runs/*/.modelrelay"))), 2)
            history = next(cli.parent.glob("runs/*/.modelrelay/qualification-v1/history"))
            with history.open("ab") as stream:
                stream.write(b"changed")
            invoke(cli, "doctor", "--port", "0")


if __name__ == "__main__":
    unittest.main()
