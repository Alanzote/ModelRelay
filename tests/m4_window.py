"""Exercise the operator port bridge on an OS-assigned port and a private peer."""
import concurrent.futures
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
import unittest
from contextlib import contextmanager
from pathlib import Path

from simulation import Client
from supervised import setup
from supervised_peer import EVENTS


def plan(argv):
    cli = argv[2].resolve() / "modelrelay.exe"
    if not cli.exists():
        shutil.copyfile(argv[0], cli)
    return dict(cli=str(cli), cli_sha256=hashlib.sha256(cli.read_bytes()).hexdigest(),
                directory=str(argv[2].resolve()), relay_sha256=argv[3], port=0,
                requests=int(argv[4]), seconds=30, expires_unix=int(time.time()) + 120,
                exclusive_use=True, accept_identifier_unload_race=True,
                accept_experimental_idle=True)


def command(path, spec):
    data = json.dumps(spec).encode()
    path.write_bytes(data)
    return [sys.executable, "-B", "tools/m4_window.py", "--plan", path,
            "--sha256", hashlib.sha256(data).hexdigest()]


@contextmanager
def window(argv, path, cmd):
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        client = None
        try:
            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                try:
                    line = pool.submit(proc.stdout.readline).result(timeout=10)
                except concurrent.futures.TimeoutError:
                    proc.kill()
                    raise
            assert line, "window did not report readiness"
            ready = json.loads(line)
            assert ready["ready"] and ready["port"] != ready["upstream_port"]
            assert Path(str(path)+".consumed").read_text().strip() == cmd[-1]
            client = Client("127.0.0.1:%d" % ready["port"], argv[2])
            client.ready = ready
            client.launcher = proc
            yield client
        finally:
            if client:
                for connection in client.connections:
                    connection.close()
            Path(str(path)+".stop").touch(exist_ok=False)
            out, err = proc.communicate(timeout=10)
            if client:
                assert not proc.returncode and not out and not err, "unclean shutdown"


class Window(unittest.TestCase):
    def test_hard_link_diagnostic_before_contact(self):
        with setup() as (peer, argv):
            spec = plan(argv)
            os.link(spec["cli"], argv[2] / "second.exe")
            path = argv[2] / "plan.json"
            result = subprocess.run(command(path, spec), capture_output=True, timeout=7)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"hard-linked", result.stderr)
            self.assertIn(b"standalone", result.stderr)
            self.assertFalse(Path(str(path) + ".consumed").exists())
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))

    def test_second_terminal_stop_releases_bridge(self):
        with setup() as (s, argv):
            path = argv[2] / "plan.json"
            spec = plan(argv)
            with window(argv, path, command(path, spec)) as c:
                cli = spec["cli"]
                run = c.ready["run_id"]
                status = subprocess.run([cli, "status", "--json", "--run", run],
                                        capture_output=True, timeout=5, check=True)
                row = json.loads(status.stdout)
                self.assertEqual(row["listener"], "127.0.0.1:%d" % c.ready["upstream_port"])
                self.assertEqual(row["pid"], c.ready["pid"])
                self.assertNotEqual(row["listener"], c.address)
                self.assertEqual(c.read(c.send("fast", stream=True)), EVENTS)
                c.until(completed=1, active=0)
                subprocess.run([cli, "stop", "--run", run], check=True,
                               capture_output=True, timeout=15)
                self.assertEqual(c.launcher.wait(timeout=4), 0)
                with self.assertRaises(OSError):
                    c.get()
                self.assertNotIn("unloadModel", s.calls)

    def test_rejection_before_contact(self):
        with setup() as (s, argv):
            path = argv[2] / "plan.json"
            for change in [dict(requests=True), dict(requests=0), dict(port=1234),
                           dict(expires_unix=1), dict(exclusive_use=False),
                           dict(relay_sha256="0"*64), dict(extra=True), {}]:
                cmd = command(path, dict(plan(argv), **change))
                if not change:
                    cmd[-1] = "0"*64
                result = subprocess.run(cmd, timeout=6, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(Path(str(path)+".consumed").exists())
                self.assertEqual((s.sessions, s.catalog_sessions), (0, 0))

    def test_raw_stream_then_switch_and_single_use(self):
        with setup() as (s, argv):
            path = argv[2] / "plan.json"
            cmd = command(path, plan(argv))
            with window(argv, path, cmd) as c:
                self.assertEqual(c.read(c.send("fast", stream=True)), EVENTS)
                self.assertEqual(json.loads(c.read(c.send("deep")))["context"], 524288)
                c.until(completed=2, active=0, startup=1, transitions=1, blocked=False)
            self.assertNotEqual(subprocess.run(cmd, timeout=6, capture_output=True).returncode, 0)
            self.assertEqual(s.sessions, 1)
            self.assertEqual(s.calls.count("inference"), 2)

    def test_disconnect_propagates(self):
        with setup() as (s, argv):
            path = argv[2] / "plan.json"
            with window(argv, path, command(path, plan(argv))) as c:
                s.fault = "hold"
                conn = c.send("deep", stream=True)
                with conn.getresponse() as response:
                    self.assertEqual(response.read(17), EVENTS[:17])
                conn.close()
                c.until(blocked=True, active=0)
                s.release.set()
                c.read(c.send("fast"), 503)
                self.assertNotIn("unloadModel", s.calls)


if __name__ == "__main__":
    unittest.main()
