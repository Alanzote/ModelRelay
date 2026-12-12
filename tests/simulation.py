"""Black-box checks for the Windows simulation CLI. No live endpoints."""
import hashlib
import concurrent.futures
import http.client
import json
import shutil
import socket
import subprocess
import tempfile
import time
import unittest
from contextlib import contextmanager
from pathlib import Path

FIXTURE = Path("fixtures/mock-backend")
CLI = Path("target/debug/modelrelay.exe")
CHAT = "/v1/chat/completions"
FIRST = b'data: {"reasoning":"r"}\n\n'
SSE = (FIRST + b'data: {"id":"call_7","tool":"t"}\n\n'
       b'data: {"usage":3,"finish":"stop"}\n\ndata: [DONE]\n\n')


class Client:
    def __init__(self, address, directory):
        self.address = address
        self.directory = directory
        self.connections = []

    def fault(self, mode):
        (self.directory / "fault.txt").write_text(mode)

    def trace(self):
        return (self.directory / "calls.txt").read_text().splitlines()

    def send(self, route=None, path=CHAT, raw=None, **kwargs):
        conn = http.client.HTTPConnection(self.address, timeout=5)
        self.connections.append(conn)
        if path == CHAT:
            data = raw or json.dumps(dict(model=route, **kwargs))
            conn.request("POST", path, data, {"Content-Type": "application/json"})
        else:
            conn.request("GET", path)
        return conn

    def read(self, conn, expected=200):
        with conn.getresponse() as res:
            data = res.read()
            if res.status != expected:
                raise AssertionError((res.status, expected, data[:120]))
            return data

    def get(self, path="/metrics"):
        return json.loads(self.read(self.send(path=path)))

    def until(self, **fields):
        deadline = time.monotonic() + 3
        while True:
            m = self.get()
            if all(m[k] == v for k, v in fields.items()):
                return m
            if time.monotonic() > deadline:
                raise AssertionError((fields, m))
            time.sleep(.01)

    def hold(self):
        self.fault("hold")
        res = self.send("deep", stream=True).getresponse()
        self.connections.append(res)
        if res.read(len(FIRST)) != FIRST:
            raise AssertionError("first event changed")
        return res


@contextmanager
def running(conflict=False):
    with tempfile.TemporaryDirectory(dir="local") as temp:
        root = Path(temp)
        directory = root / "plugins" / "fixture"
        directory.mkdir(parents=True)
        shutil.copy(FIXTURE / "plugin.json", directory)
        exe = Path(shutil.copy("local/mock-build/debug/mock-backend.exe", directory))
        config = json.loads((FIXTURE / "relay.example.json").read_text())
        config["profiles"].append(dict(id="large", model="sample", backend="local",
                                       context=8192, settings=dict(lanes=4)))
        config["routes"].append(dict(id="deep", profile="large", output_cap=1024))
        with socket.socket() as port:
            port.bind(("127.0.0.1", 0))
            config["backends"][0].update(endpoint="127.0.0.1:%d" % port.getsockname()[1],
                                         sha256=hashlib.sha256(exe.read_bytes()).hexdigest())
            (root / "relay.json").write_text(json.dumps(config))
            if not conflict:
                port.close()
            with subprocess.Popen([CLI, "simulate", root], stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True) as proc:
                client = None
                try:
                    if conflict:
                        out, err = proc.communicate(timeout=5)
                        if proc.returncode == 0 or out or "Rejected" not in err:
                            raise AssertionError("failed to reject port conflict")
                        yield None
                    else:
                        with concurrent.futures.ThreadPoolExecutor(1) as reader:
                            try:
                                line = reader.submit(proc.stdout.readline).result(timeout=8).strip()
                            except concurrent.futures.TimeoutError:
                                proc.terminate()
                                raise
                        if not line.startswith("simulation http://127.0.0.1:"):
                            raise AssertionError("no simulation listener")
                        client = Client(line.split("//")[1], directory)
                        yield client
                finally:
                    if client:
                        for conn in client.connections:
                            conn.close()
                    if proc.poll() is None:
                        proc.terminate()
                    proc.wait(timeout=5)
                    # The owned plugin exits on stdin EOF. Allow Windows to
                    # release its image before temporary directory cleanup.
                    for _ in range(100):
                        try:
                            exe.unlink()
                            break
                        except PermissionError:
                            time.sleep(.02)


class Simulation(unittest.TestCase):
    def test_verified_start_and_two_transitions(self):
        with running() as c:
            self.assertEqual(len(c.get("/v1/models")["data"]), 2)
            self.assertEqual(c.get()["startup"], 0)
            self.assertEqual(json.loads(c.read(c.send("deep")))["profile"], "large")
            base = c.until(active=0)
            self.assertEqual(base["startup"], 1)
            start = len(c.trace())
            for route in ("deep", "fast", "fast", "deep"):
                data = json.loads(c.read(c.send(route, max_tokens=20, extra=True,
                                                tools=[{"type": "function"}])))
                self.assertEqual(data, dict(profile="large" if route == "deep" else "compact",
                                            context=8192 if route == "deep" else 4096,
                                            limit=20, extra=True, tools_preserved=True))
            c.until(startup=1, transitions=2, reloads=0, reused=2, active=0, queued=0,
                    attempts=5, completed=5)
            self.assertEqual([m for m in c.trace()[start:] if m != "snapshot"],
                             ["inference", "sim_unload", "sim_load", "inference",
                              "inference", "sim_unload", "sim_load", "inference"])
            self.assertEqual(json.loads(c.read(c.send("fast", max_tokens=900)))["limit"], 512)

    def test_invalid_input_and_entity_parity(self):
        with running() as c:
            before = c.trace()
            for raw in ['{"model":"absent"}', '{"model":"fast","model":"deep"}',
                        '{"model":"fast","max_tokens":0}']:
                c.read(c.send(raw=raw), 400)
            self.assertEqual(c.trace(), before)
            self.assertEqual(c.read(c.send("deep", stream=True)), SSE)
            c.fault("http-error")
            self.assertEqual(c.read(c.send("fast"), 429), b"limited")

    def test_fifo_and_canceled_waiter(self):
        with running() as c:
            stream = c.hold()
            before = c.trace()
            canceled = c.send("fast")
            c.until(queued=1)
            same = c.send("deep")
            c.until(queued=2)
            next_route = c.send("fast")
            c.until(queued=3)
            canceled.close()
            c.until(queued=2)
            self.assertEqual(c.trace(), before)
            c.fault("")
            self.assertEqual(FIRST + stream.read(), SSE)
            self.assertEqual(json.loads(c.read(same))["profile"], "large")
            self.assertEqual(json.loads(c.read(next_route))["profile"], "compact")
            c.until(active=0, queued=0, transitions=1, attempts=3, canceled_waiters=1)

    def test_overflow_and_active_disconnect(self):
        with running() as c:
            stream = c.hold()
            waiting = [c.send("fast") for _ in range(8)]
            c.until(queued=8)
            c.read(c.send("fast"), 429)
            stream.close()
            c.until(blocked=True, active=0, queued=0, attempts=1,
                    canceled_waiters=0, blocked_waiters=8, overflow=1)
            for conn in waiting:
                c.read(conn, 503)
            self.assertEqual(c.trace().count("sim_load"), 1)

    def test_unverified_operation_blocks_without_replay(self):
        safe = ("foreign", "drift", "unknown", "restart", "busy")
        for mode in safe + ("load-fail", "unload-fail", "lost-load", "lost-unload",
                            "wrong-loaded", "stuck"):
            with self.subTest(mode=mode), running() as c:
                c.read(c.send("deep"))
                c.until(active=0)
                c.fault(mode)
                c.read(c.send("fast"), 502)
                trace = c.trace()
                if mode in safe:
                    self.assertNotIn("sim_unload", trace)
                if mode in ("lost-unload", "unload-fail", "stuck"):
                    self.assertEqual(trace.count("sim_load"), 1)
                if mode == "wrong-loaded":
                    self.assertEqual(trace.count("sim_load"), 2)
                    self.assertEqual(c.get()["transitions"], 0)
                self.assertEqual(trace.count("inference"), 1)
                c.fault("")
                c.read(c.send("fast"), 503)
                self.assertEqual(c.trace(), trace)

    def test_truncation(self):
        with running() as c:
            c.fault("short")
            with self.assertRaises(http.client.HTTPException):
                c.read(c.send("deep"))
            c.until(blocked=True, attempts=1)

    def test_slow_reader_holds_gate_through_large_response(self):
        with running() as c:
            c.fault("large")
            conn = c.send("fast", stream=True)
            with conn.getresponse() as stream:
                self.assertEqual(stream.read(len(FIRST)), FIRST)
                waiting = c.send("deep")
                c.until(active=1, queued=1, attempts=1)
                expected = (b":" + b"x" * 16384 + b"\n\n") * 512 + SSE[len(FIRST):]
                self.assertEqual(hashlib.sha256(stream.read()).digest(),
                                 hashlib.sha256(expected).digest())
            self.assertEqual(json.loads(c.read(waiting))["profile"], "large")
            c.until(active=0, completed=2, transitions=1)

    def test_completed_http_requires_same_idle_resident(self):
        with running() as c:
            stream = c.hold()
            waiting = c.send("fast")
            c.until(queued=1)
            c.fault("drift")
            self.assertEqual(FIRST + stream.read(), SSE)
            c.read(waiting, 503)
            c.until(active=0, blocked=True, attempts=1, completed=0, failed=1)
            self.assertNotIn("sim_unload", c.trace())

    def test_port_conflict(self):
        with running(conflict=True):
            pass


if __name__ == "__main__":
    unittest.main()
