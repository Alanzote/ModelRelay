"""Black-box checks for the Windows simulation CLI. No live endpoints."""
import hashlib
import concurrent.futures
import http.client
import json
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import IS_WINDOWS, cli_bin, exe_name, plugin_bin, stage_manifest

FIXTURE = Path("tests/fixtures/mock-backend")
CLI = cli_bin()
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
def installation(conflict=False):
    with tempfile.TemporaryDirectory(dir="local") as temp:
        root = Path(temp)
        directory = root / "plugins" / "fixture"
        directory.mkdir(parents=True)
        stage_manifest(FIXTURE / "plugin.json", directory / "plugin.json")
        exe = Path(shutil.copy(plugin_bin("local/mock-build", "mock-backend"), directory))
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
            yield root


@contextmanager
def launch(root, conflict=False, image=None):
    if image is None:
        image = exe_name("mock-backend")
    else:
        image = exe_name(image)
    directory = root / "plugins" / "fixture"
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
                client.process = proc
                yield client
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=5)
            if client:
                for conn in client.connections:
                    conn.close()
            # Wait for Windows to release the executable mapping. No write occurs.
            if IS_WINDOWS:
                deadline = time.monotonic() + 5
                while True:
                    try:
                        with (directory / image).open("r+b"):
                            break
                    except PermissionError:
                        if time.monotonic() > deadline:
                            raise
                        time.sleep(.02)


@contextmanager
def running(conflict=False):
    with installation(conflict) as root, launch(root, conflict) as client:
        yield client


class Simulation(unittest.TestCase):
    def test_serialized_body_boundary_and_recovery(self):
        limit = 8 * 1024 * 1024
        prefix = b'{"model":"deep","messages":[{"role":"user","content":"'
        suffix = b'"}]}'

        def body(n):
            return prefix + b"x" * (n - len(prefix) - len(suffix)) + suffix

        with running() as c:
            for chunked in (False, True):
                def post(size):
                    if not chunked:
                        return c.send(raw=body(size))
                    conn = http.client.HTTPConnection(c.address, timeout=10)
                    c.connections.append(conn)
                    data = memoryview(body(size))
                    chunks = (data[i:i+65536] for i in range(0, size, 65536))
                    conn.request("POST", CHAT, chunks, {"Content-Type": "application/json"},
                                 encode_chunked=True)
                    return conn

                for n in (1048577, limit - 1, limit):
                    self.assertEqual(json.loads(c.read(post(n)))["profile"], "large")
                c.until(active=0)
                before, trace = c.get(), c.trace()
                error = json.loads(c.read(post(limit + 1), 413))["error"]
                self.assertEqual(error["code"], "request_too_large")
                self.assertIn(str(limit), error["message"])
                self.assertRegex(error["message"].lower(), "compact|new session|fresh")
                after = c.get()
                self.assertEqual(after["pre_admission_rejections"],
                                 {"request_too_large": 2 if chunked else 1})
                self.assertEqual(c.trace(), trace)
                for key in ("admitted", "attempts", "failed", "completed", "blocked"):
                    self.assertEqual(after[key], before[key])
                c.read(post(500))
            c.until(completed=8, active=0, queued=0, failed=0, blocked=False)

    def test_distinct_private_request_errors(self):
        with running() as c:
            codes = set()
            trace = c.trace()
            for raw in ('{"private-marker":', '{"model":"private-marker"}',
                        '{"model":"fast","max_tokens":0,"extra":"private-marker"}'):
                data = c.read(c.send(raw=raw), 400)
                self.assertNotIn(b"private-marker", data)
                error = json.loads(data)["error"]
                self.assertTrue(error["message"])
                codes.add(error["code"])
            self.assertEqual(codes, {"invalid_json", "unknown_route", "invalid_generation"})
            self.assertEqual(c.get()["pre_admission_rejections"], dict.fromkeys(codes, 1))
            self.assertEqual(c.trace(), trace)
            self.assertNotIn("private-marker", json.dumps(c.get()))

    def test_field_budget_applies_only_to_top_level(self):
        with running() as c:
            fields = {str(i): i for i in range(4096)}
            payload = dict(model="fast", **fields)
            data = c.read(c.send(raw=json.dumps(payload)), 400)
            self.assertEqual(json.loads(data)["error"]["code"], "invalid_json")
            del payload["0"]
            c.read(c.send(raw=json.dumps(payload)))
            c.read(c.send("fast", extra=fields))
            c.until(completed=2, failed=0, active=0)

    def test_upload_budget_and_timeout(self):
        with running() as c:
            def partial():
                conn = http.client.HTTPConnection(c.address, timeout=9)
                c.connections.append(conn)
                conn.putrequest("POST", CHAT)
                conn.putheader("Content-Length", "100")
                conn.endheaders(b"{")
                return conn

            # Read all eleven responses. Scheduling may reorder which one loses.
            readers = [partial() for _ in range(11)]
            counts = {}
            for conn in readers:
                with conn.getresponse() as r:
                    code = json.loads(r.read())["error"]["code"]
                    self.assertEqual(r.status, {"body_timeout": 408,
                                                "body_budget_exhausted": 429}[code])
                    counts[code] = counts.get(code, 0) + 1
            self.assertEqual(counts, {"body_timeout": 10, "body_budget_exhausted": 1})
            self.assertEqual(c.get()["pre_admission_rejections"], counts)
            self.assertEqual(c.get()["admitted"], 0)
            c.read(c.send("fast"))
            c.until(completed=1, active=0)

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


class Recovery(unittest.TestCase):
    @staticmethod
    def history(root):
        return root / ".modelrelay" / "simulation-v1" / "history"

    def assert_recovery(self, root, stage, occupied):
        directory = root / "plugins" / "fixture"
        history = self.history(root).read_bytes()
        self.assertEqual(json.loads(history.splitlines()[-1]), stage)
        self.assertNotIn(b"private-request", history)
        saved = (directory / "resident.json").read_bytes()
        self.assertEqual(json.loads(saved) is not None, occupied)
        self.assertNotIn(b"private-request", saved)
        before = (directory / "calls.txt").read_text().splitlines()
        (directory / "fault.txt").write_text("")
        with launch(root) as fresh:
            m = fresh.get("/status")
            self.assertTrue(m["blocked"])
            self.assertEqual((m["startup_stage"], m["startup_resident"]), (stage, occupied))
            fresh.read(fresh.send("fast"), 503)
            fresh.read(fresh.send("deep"), 503)
            self.assertEqual(fresh.get()["attempts"], 0)
            self.assertEqual(fresh.trace()[len(before):],
                             ["hello", "validate", "validate", "sim_listen", "snapshot"])
        self.assertEqual(self.history(root).read_bytes(), history)
        self.assertEqual((directory / "resident.json").read_bytes(), saved)

    def test_host_killed_after_backend_commit_before_ack(self):
        for operation in ("load", "unload"):
            with self.subTest(operation=operation), installation() as root:
                with launch(root) as c:
                    if operation == "unload":
                        c.read(c.send("deep"))
                        c.until(active=0)
                    c.fault("pause-" + operation)
                    c.send("fast", messages=[{"content": "private-request"}])
                    paused = c.directory / "paused.txt"
                    deadline = time.monotonic() + 3
                    while not paused.exists() or not paused.read_text():
                        if time.monotonic() > deadline:
                            self.fail("no synchronization after synthetic mutation")
                        time.sleep(.01)
                    self.assertEqual(paused.read_text(), "sim_" + operation)
                    self.assertIsNone(c.process.poll())
                    c.process.kill()
                    c.process.wait(timeout=3)
                    self.assertEqual(c.trace().count("sim_" + operation), 1)
                self.assert_recovery(root, operation + "ing", operation == "load")

    def test_plugin_exit_after_mutation(self):
        for operation in ("load", "unload"):
            with self.subTest(operation=operation), installation() as root:
                with launch(root) as c:
                    if operation == "unload":
                        c.read(c.send("deep"))
                        c.until(active=0)
                    c.fault("lost-" + operation)
                    c.read(c.send("fast"), 502)
                    c.until(blocked=True, active=0)
                    c.read(c.send("deep"), 503)
                    self.assertEqual(c.trace().count("sim_" + operation), 1)
                self.assert_recovery(root, operation + "ing", operation == "load")

    def test_crash_during_active_stream(self):
        for process in ("host", "plugin"):
            with self.subTest(process=process), installation() as root:
                with launch(root) as c:
                    if process == "host":
                        c.hold()
                        c.send("fast")
                        c.until(queued=1)
                        c.process.kill()
                        c.process.wait(timeout=3)
                    else:
                        c.fault("crash-stream")
                        with c.send("deep", stream=True).getresponse() as stream:
                            self.assertEqual(stream.read(len(FIRST)), FIRST)
                            c.fault("")
                            with self.assertRaises(http.client.IncompleteRead) as lost:
                                stream.read()
                            self.assertEqual(lost.exception.partial, b"")
                        c.until(blocked=True, completed=0, active=0)
                    self.assertEqual(c.trace().count("inference"), 1)
                self.assert_recovery(root, "serving", True)

    def test_normal_response_does_not_transfer_ownership(self):
        with installation() as root:
            with launch(root) as c:
                c.read(c.send("deep", messages=[{"content": "private-request"}]))
                c.until(active=0, completed=1)
            self.assert_recovery(root, "resident", True)
            check = subprocess.run([CLI, "check", root], capture_output=True, timeout=5)
            self.assertNotEqual(check.returncode, 0)

    def test_clean_empty_restart_and_exclusive_host(self):
        with installation() as root:
            with launch(root) as c:
                trace = c.trace()
                self.reject_start(root)
                self.assertEqual(c.trace(), trace)
            with launch(root) as c:
                self.assertFalse(c.get()["blocked"])
                c.read(c.send("deep"))
                c.until(completed=1)

    def reject_start(self, root):
        proc = subprocess.run([CLI, "simulate", root], capture_output=True, timeout=5)
        self.assertNotEqual(proc.returncode, 0)
        self.assertFalse(proc.stdout)
        self.assertIn(b"blocked", proc.stderr)

    def test_invalid_persisted_state_cannot_start(self):
        with installation() as root:
            with launch(root) as c:
                before = c.trace()
            history = self.history(root)
            header = history.read_bytes()
            for suffix in (b'"loading"', b'"resident"\n', b'unknown\n', b'x' * 1048577):
                history.write_bytes(header + suffix)
                self.reject_start(root)
            history.unlink()
            self.reject_start(root)
            self.assertEqual(c.trace(), before)
            history.write_bytes(header)
            (c.directory / "resident.json").write_bytes(b'{"profile":')
            self.reject_start(root)
            self.assertNotIn("sim_load", c.trace())


if __name__ == "__main__":
    unittest.main()
