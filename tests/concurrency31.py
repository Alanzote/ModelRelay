"""Offline v3.1 acceptance. Run from a Windows desktop outside nested jobs."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

import supervised
from isolated_controls import copy_operator_sources, isolate_control
from live_cli import package, started, invoke
from native_inspection import PLUGIN
import native_routing
from simulation import FIRST, SSE, installation, launch
from operator_deadlines import scaled_binary
from skills_cli import package as skills_package, snapshot, FILES
from supervised_peer import Handler, EVENTS, parallel_profile


def events(i):
    return EVENTS.replace(b"step", f"PRIVATE_reason_{i}".encode()).replace(
        b"call_7", f"PRIVATE_call_{i}".encode())


@contextmanager
def operator(grace=0, malformed=None):
    gates = [threading.Event() for _ in range(10)]
    order = []

    def stream(handler):
        reader = handler.rfile
        assert reader.readline().startswith(b"POST /v1/chat/completions ")
        headers = dict(line.lower().split(b":", 1) for line in iter(reader.readline, b"\r\n"))
        req = json.loads(reader.read(int(headers[b"content-length"])))
        assert req["model"] == handler.server.info["identifier"]
        i = req["fixture"]
        order.append(i)
        body = events(i)
        if i == malformed:
            body = body.replace(b"[DONE]", b"broken")
        handler.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n"
                            + f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode()
                            + body[:80])
        assert gates[i].wait(12)
        handler.wfile.write(body[80:])

    with package() as (peer, cli, live), patch.object(Handler, "http", stream), \
            patch.dict(os.environ, {"LOCALAPPDATA": str(cli.parent)}):
        peer.parallel = True
        cfg = live / "relay.json"
        config = json.loads(cfg.read_bytes())
        config["profiles"][1] = dict(parallel_profile(), switch_grace_ms=grace)
        cfg.write_bytes(json.dumps(config).encode())
        pins = live / "pins.json"
        pins.write_bytes(json.dumps(dict(json.loads(pins.read_bytes()),
                                        relay_sha256=hashlib.sha256(cfg.read_bytes()).hexdigest())).encode())
        with started(cli) as (c, _):
            c.order, c.gates, c.peer, c.cli = order, gates, peer, cli
            c.request = lambda i, route="fast", size=0: c.send(
                route, fixture=i, stream=True, messages=[dict(content="PRIVATE" + "x"*size)])
            try:
                yield c
            finally:
                for gate in gates:
                    gate.set()


class StreamChecks:
    def begin(self, c, i, conn=None):
        response = (conn or c.request(i)).getresponse()
        c.connections.append(response)
        self.assertEqual(response.status, 200)
        self.assertEqual(response.read(80), events(i)[:80])
        return response

    def finish(self, c, i, response):
        c.gates[i].set()
        self.assertEqual(response.read(), events(i)[80:])


class Streams(StreamChecks, unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory(dir="local") as tmp:
            root = Path(tmp)
            copy_operator_sources(root)
            isolate_control(root)
            target = Path("target/concurrency31").resolve()
            subprocess.run(["cargo", "build", "--locked", "--offline", "--bin", "modelrelay",
                            "--manifest-path", root / "Cargo.toml", "--target-dir", target],
                           check=True, timeout=180)
        override = patch.object(supervised, "CLI", target / "debug/modelrelay.exe")
        override.start()
        cls.addClassCleanup(override.stop)

    def stop(self, c):
        invoke(c.cli, "stop", "--run", c.run_id, success=True)
        self.assertIsNone(c.peer.info)
        history, = (c.cli.parent / "runs").rglob("history")
        self.assertEqual(history.with_name("completed.sha256").read_text().strip(),
                         hashlib.sha256(history.read_bytes()).hexdigest())
        return history.read_text().splitlines()

    def test_fifo_and_diagnostics(self):
        with operator() as c:
            def diag(action):
                return invoke(c.cli, "diagnostics", "--run", c.run_id, action, success=True)
            diag("start")
            for _ in range(40):
                if "recording" in diag("status"):
                    break
                time.sleep(.05)
            a = self.begin(c, 1)
            before = list(c.peer.calls)
            b = self.begin(c, 2)
            cap = c.until(active=2, active_generating=2)["capacity"]
            self.assertEqual(cap, c.get("/status")["capacity"])
            self.assertEqual(cap, json.loads(invoke(c.cli, "status", "--run", c.run_id,
                                                   "--json", success=True))["capacity"])
            self.assertEqual(cap["routes"]["fast"]["max_parallel"], 2)
            third = c.request(3)
            c.until(queued=1)
            fourth = c.request(4)
            c.until(queued=2)
            self.finish(c, 1, a)
            d = self.begin(c, 3, third)
            c.until(active=2, queued=1)
            self.finish(c, 2, b)
            e = self.begin(c, 4, fourth)
            self.assertEqual(c.order, [1, 2, 3, 4])
            self.finish(c, 4, e)
            c.until(active=1)
            self.assertEqual(before, c.peer.calls)
            self.finish(c, 3, d)
            c.until(active=0, completed=4, reused=3, reserved_kv_tokens=0)
            self.assertGreater(len(c.peer.calls), len(before))
            large = self.begin(c, 5, c.request(5, size=140000))
            small = c.request(6)
            c.until(active=1, queued=1, reserved_kv_tokens=131072)
            self.finish(c, 5, large)
            self.finish(c, 6, self.begin(c, 6, small))
            c.until(active=0, completed=6)
            lines = self.stop(c)
            self.assertEqual(lines.count('"serving"'), 3)
            path, = (c.cli.parent / "ModelRelay/diagnostics-v1").glob("*.jsonl")
            data = path.read_bytes()
            self.assertNotIn(b"PRIVATE", data)
            rows = sorted(map(json.loads, data.splitlines()[1:-1]), key=lambda r: r["start_us"])
            self.assertEqual([r["lifecycle"] for r in rows], ["startup"] + ["reuse"]*5)
            self.assertGreater(rows[0]["load_us"], 0)
            self.assertTrue(all(r["load_us"] == r["unload_us"] == 0 for r in rows[1:]))
            self.assertEqual([r["active_slots"] for r in rows], [1, 2, 2, 2, 1, 1])
            self.assertEqual([r["queue_reason"] for r in rows],
                             ["none", "none", "slot_busy", "slot_busy", "none", "kv_budget"])
            self.assertEqual(rows[1]["reserved_kv_tokens"], cap["reserved_kv_tokens"])
            self.assertEqual(rows[4]["reserved_kv_tokens"], 131072)

    def test_join_during_load(self):
        with operator() as c:
            c.peer.load_delay = .35
            first = c.request(1)
            c.until(phase="loading")
            second = c.request(2)
            c.until(queued=1, active=1, attempts=0)
            a, b = self.begin(c, 1, first), self.begin(c, 2, second)
            c.until(active=2, startup=1, reused=1)
            c.gates[1].set()
            c.gates[2].set()
            self.finish(c, 1, a)
            self.finish(c, 2, b)
            c.until(active=0, completed=2)
            self.assertEqual(self.stop(c).count('"serving"'), 1)

    def test_disconnect(self):
        with operator() as c:
            a, b = self.begin(c, 1), self.begin(c, 2)
            a.close()
            c.until(active_draining=1, active_generating=1)
            c.gates[1].set()
            c.until(active=1, canceled_active=1, blocked=False)
            self.finish(c, 2, b)
            c.until(active=0, completed=1, blocked=False)
            self.stop(c)

    def test_poison(self):
        with operator(malformed=1) as c:
            a, b = self.begin(c, 1), self.begin(c, 2)
            c.gates[1].set()
            a.read()
            c.until(active=1, failed=1, blocked=True)
            c.read(c.request(3), 503)
            self.finish(c, 2, b)
            c.until(active=0, completed=1, blocked=True)
            self.assertNotIn("unloadModel", c.peer.calls)

    def test_barrier(self):
        with operator() as c:
            a, b = self.begin(c, 1), self.begin(c, 2)
            other = c.request(3, "deep")
            c.until(queued=1)
            late = c.request(4)
            c.until(queued=2)
            self.finish(c, 1, a)
            c.until(active=1, queued=2)
            self.finish(c, 2, b)
            self.finish(c, 3, self.begin(c, 3, other))
            self.finish(c, 4, self.begin(c, 4, late))
            c.until(active=0, transitions=2)
            self.assertEqual(c.order, [1, 2, 3, 4])
            self.stop(c)

    def test_grace(self):
        for grace, count in [(1800, 2), (200, 0)]:
            with self.subTest(grace=grace), operator(grace) as c:
                a = self.begin(c, 1)
                other = c.request(5, "deep")
                c.until(queued=1)
                self.finish(c, 1, a)
                for i in range(2, 2+count):
                    self.finish(c, i, self.begin(c, i))
                if not count:
                    c.until(active=0, queued=1)
                    time.sleep(.08)
                    self.assertEqual(c.order, [1])
                    time.sleep(.27)
                late = c.request(6)
                self.finish(c, 5, self.begin(c, 5, other))
                self.finish(c, 6, self.begin(c, 6, late))
                c.until(active=0, transitions=2, reused=count)
                self.assertEqual(c.order, list(range(1, 2+count)) + [5, 6])
                self.stop(c)

    def test_shutdown(self):
        with operator() as c, ThreadPoolExecutor(1) as pool:
            a, b = self.begin(c, 1), self.begin(c, 2)
            stop = pool.submit(self.stop, c)
            def draining(active):
                for _ in range(40):
                    status = json.loads(invoke(c.cli, "status", "--run", c.run_id, "--json", success=True))
                    if status["draining"] and status["active"] == active:
                        return
                    time.sleep(.03)
                self.fail(status)
            draining(2)
            self.finish(c, 1, a)
            draining(1)
            self.assertFalse(stop.done())
            self.assertNotIn("unloadModel", c.peer.calls)
            self.finish(c, 2, b)
            self.assertEqual(stop.result()[-6:], ['"loading"', '"resident"', '"serving"',
                                                 '"resident"', '"unloading"', '"empty"'])


class Timed(StreamChecks, unittest.TestCase):
    def test_slot_timeout(self):
        with tempfile.TemporaryDirectory(dir="local") as tmp:
            cli = scaled_binary(Path(tmp))
        with patch.object(supervised, "CLI", cli), operator() as c:
            a = self.begin(c, 1)
            time.sleep(.32)
            b = self.begin(c, 2)
            c.until(active=2)
            c.until(active=1, failed=1, blocked=True, blocked_reason="inactivity_timeout")
            self.finish(c, 2, b)
            c.until(active=0, completed=1, blocked=True)
            a.close()
            c.gates[1].set()


class Contracts(unittest.TestCase):
    def test_config_bounds_before_contact(self):
        with installation() as root:
            path = root / "relay.json"
            config = json.loads(path.read_bytes())
            original = config["profiles"][0]
            for change in [dict(max_parallel=0), dict(max_parallel=5, unified_kv_cache=True),
                           dict(max_parallel=2), dict(switch_grace_ms=15001)]:
                with self.subTest(change=change):
                    config["profiles"][0] = dict(original, **change)
                    path.write_bytes(json.dumps(config).encode())
                    result = subprocess.run([supervised.CLI, "check", root],
                                            capture_output=True, timeout=5)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertFalse((root / "plugins/fixture/calls.txt").exists())

    def test_fixture_concurrency(self):
        for native in [False, True]:
            with self.subTest(native=native), (native_routing.prepared() if native else installation()) as root:
                path = root / "relay.json"
                config = json.loads(path.read_bytes())
                if native:
                    config["profiles"][1] = parallel_profile()
                    image = native_routing.IMAGE.name
                else:
                    config["profiles"][0].update(max_parallel=2, unified_kv_cache=True,
                        settings=dict(lanes=1, maxParallelPredictions=2, useUnifiedKvCache=True))
                    image = "mock-backend.exe"
                path.write_bytes(json.dumps(config).encode())
                with launch(root, image=image) as c:
                    c.fault("hold")
                    a = c.send("fast", stream=True).getresponse()
                    b = c.send("fast", stream=True).getresponse()
                    with a, b:
                        self.assertEqual(a.read(len(FIRST)), FIRST)
                        self.assertEqual(b.read(len(FIRST)), FIRST)
                        c.until(active=2, attempts=2, reused=1)
                        c.fault("")
                        self.assertEqual(FIRST+a.read(), SSE)
                        self.assertEqual(FIRST+b.read(), SSE)
                    c.until(active=0, completed=2, blocked=False)

    def test_validation(self):
        def frame(i, method, params):
            data = json.dumps(dict(id=i, method=method, params=params)).encode()
            return len(data).to_bytes(4, "big") + data
        for image in [PLUGIN, Path("local/mock-build/debug/mock-backend.exe")]:
            for n, unified in [(2, True), (1, True), (2, False)]:
                p = parallel_profile()
                for field in p["settings"]["load"]["fields"]:
                    if field["key"] == "llm.load.numParallelSessions":
                        field.update(key="llm.load.maxParallelPredictions", value=n)
                    if field["key"] == "llm.load.useUnifiedKvCache":
                        field.update(value=unified)
                if image != PLUGIN:
                    p["settings"] = dict(lanes=1, maxParallelPredictions=n, useUnifiedKvCache=unified)
                del p["id"], p["backend"]
                data = frame(1, "hello", dict(min=1, max=1)) + frame(2, "validate", p)
                with tempfile.TemporaryDirectory() as tmp:
                    out = subprocess.run([image.resolve()], input=data, capture_output=True,
                                         cwd=tmp, timeout=5).stdout
                reply = json.loads(out[8+int.from_bytes(out[:4], "big"):])
                self.assertEqual(reply, {"id": 2, "result": {"valid": True}} if n == 2 and unified
                                 else {"id": 2, "error": "rejected"})

    def test_upgrade(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cli, _ = skills_package(root / "portable")
            project = root / "project"
            project.mkdir()
            for flag, version, tool, action in [("--alpha", "v3-alpha6", "v3_alpha6", "install"),
                                                 ("--v3-1", "v3.1", "v3_1", "update")]:
                bundle = cli.parent / ("skills-" + version)
                subprocess.run([sys.executable, "-B", "tools/render_roles_"+tool+".py", bundle], check=True)
                before = snapshot(project)
                subprocess.run([cli, "skills", action, flag, project], input=b"APPLY\n",
                               check=True, capture_output=True)
                for name in FILES:
                    self.assertEqual((project / ".opencode/skills" / name).read_bytes(),
                                     (bundle / name).read_bytes())
            subprocess.run([cli, "skills", "rollback", "--v3-1", project], input=b"APPLY\n",
                           check=True, capture_output=True)
            self.assertEqual(snapshot(project), before)


if __name__ == "__main__":
    unittest.main()
