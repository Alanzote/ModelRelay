"""Windows operator acceptance. Only control processes launched by this test."""
import concurrent.futures
from contextlib import contextmanager
import ctypes
import http.client
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import time
import unittest

for _sub in ("fixtures", "offline"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / _sub))
from simulation import CLI, Client, FIRST, SSE, installation
from supervised import setup


def command(*args, ok=True):
    result = subprocess.run([CLI, *args], capture_output=True, timeout=16)
    if (result.returncode == 0) != ok:
        raise AssertionError((args[0] if args else "help", result.returncode,
                              result.stderr[:240]))
    return result


def owned_status(client):
    """Resolve by the test-owned PID. Never issue stop by PID or port."""
    row = json.loads(command("status", "--run", client.run_id, "--json").stdout)
    if (row["pid"] != client.process.pid or row["run_id"] != client.run_id
            or row["listener"] != client.address):
        raise AssertionError("Control record did not match the test listener")
    return row


@contextmanager
def serving(root, *args, argv=None):
    argv = argv or [CLI, "start", root, *args]
    directory = root / "plugins" / "fixture"
    with subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        client = None
        try:
            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                try:
                    line = pool.submit(proc.stdout.readline).result(timeout=8).decode().strip()
                except concurrent.futures.TimeoutError:
                    proc.kill()
                    raise
            if not line.startswith(("simulation http://127.0.0.1:",
                                    "qualification http://127.0.0.1:")):
                raise AssertionError("No loopback startup announcement")
            client = Client(line.split("//")[1], directory)
            client.process = proc
            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                try:
                    hint = pool.submit(proc.stderr.readline).result(timeout=3).decode().strip()
                except concurrent.futures.TimeoutError:
                    proc.kill()
                    raise
            if "Ctrl+C" not in hint or "stop --run " not in hint:
                raise AssertionError("Missing shutdown instructions")
            client.run_id = hint.split("stop --run ")[1].split()[0]
            yield client
        finally:
            if client:
                for conn in client.connections:
                    conn.close()
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=5)
            image, = root.glob("plugins/*/*.exe")
            deadline = time.monotonic() + 5
            while True:
                try:
                    with image.open("r+b"):
                        break
                except PermissionError:
                    if time.monotonic() > deadline:
                        raise
                    time.sleep(.025)


class Operator(unittest.TestCase):
    def test_help_without_configuration(self):
        commands = "logs diagnostics mcp provider tray skills doctor start status watch stop simulate qualify check discover observe".split()
        self.assertEqual(command().stdout.strip(), command("--help").stdout.strip())
        for invocation in [(), ("help",), ("--help",), ("-h",)]:
            top = command(*invocation)
            self.assertFalse(top.stderr)
            self.assertIn(b"Usage:", top.stdout)
            self.assertIn(b"Commands:", top.stdout)
            self.assertNotIn(b"__operator", top.stdout)
            self.assertNotIn(b"tray-host", top.stdout)
            self.assertNotIn(b"\x1b[", top.stdout)
            for name in commands:
                self.assertIn(name, top.stdout.decode().lower())
        for name in commands:
            for invocation in (("help", name), (name, "--help"), (name, "-h")):
                text = command(*invocation).stdout.decode().lower()
                self.assertIn(name, text)
                self.assertIn("modelrelay", text)
        for flag in ("--exclusive-use", "--accept-identifier-unload-race",
                     "--accept-experimental-idle"):
            self.assertIn(flag.encode(), command("help", "qualify").stdout)

    def test_version_and_suggestions(self):
        version = command("--version")
        self.assertRegex(version.stdout.strip(), rb"^modelrelay \d+\.\d+\.\d+")
        self.assertEqual(command("-V").stdout, version.stdout)
        self.assertFalse(version.stderr)
        typo = command("staart", ok=False)
        self.assertEqual(typo.returncode, 2)
        self.assertIn(b"start", typo.stderr)
        self.assertIn(b"Usage:", typo.stderr)
        self.assertNotIn(b"__operator", typo.stderr)

    def test_argument_errors_before_execution(self):
        for args in [("tray", "unexpected"), ("watch", "--json"), ("stop", "--json"), ("status", "--json", "--json"),
                     ("start", "--port", "0", "--port", "0"), ("start", "--port", "65536"),
                     ("doctor", "--port", "-1"), ("start", "one", "two"),
                     ("simulate", "one", "--port", "0"), ("check",), ("observe",)]:
            with self.subTest(args=args):
                result = command(*args, ok=False)
                self.assertEqual(result.returncode, 2)
                self.assertFalse(result.stdout)
                self.assertIn(b"error:", result.stderr)
                self.assertNotIn(b"Type START", result.stderr)

    def test_invalid_usage_is_nonzero(self):
        for args in [("help", "unrecognized"), ("staart",), ("start",),
                     ("start", "absent", "--port", "65536"), ("status", "--run"),
                     ("stop", "--run", "invalid/path"), ("qualify", "absent")]:
            result = command(*args, ok=False)
            self.assertFalse(result.stdout)
            self.assertTrue(result.stderr)

    def test_occupied_listener_not_displaced(self):
        with installation() as root, socket.socket() as listener:
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            port = str(listener.getsockname()[1])
            result = command("start", root, "--port", port, ok=False)
            self.assertFalse(result.stdout)
            with socket.create_connection(listener.getsockname(), timeout=2):
                listener.settimeout(2)
                listener.accept()[0].close()
        with installation() as root, serving(root, "--port", port) as client:
            self.assertEqual(client.address, "127.0.0.1:" + port)
            self.assertEqual(client.get()["admitted"], 0)

    def test_targeted_stop_and_stale_identifier(self):
        with installation() as a, installation() as b:
            with serving(a) as first, serving(b) as second:
                one = owned_status(first)["run_id"]
                two = owned_status(second)["run_id"]
                self.assertNotEqual(one, two)
                listed = json.loads(command("status", "--json").stdout)
                self.assertTrue({one, two} <= {row["run_id"] for row in listed})
                command("stop", ok=False)
                self.assertEqual(first.get()["admitted"], 0)
                self.assertEqual(second.get()["admitted"], 0)
                command("stop", "--run", one)
                self.assertEqual(first.process.wait(timeout=6), 0)
                command("stop", "--run", one, ok=False)
                self.assertEqual(second.get()["admitted"], 0)
                second.process.kill()
                second.process.wait(timeout=5)
            with installation() as fresh, serving(fresh) as replacement:
                self.assertNotIn(owned_status(replacement)["run_id"], (one, two))
                command("stop", "--run", two, ok=False)
                self.assertEqual(replacement.get()["admitted"], 0)

    def test_drain_preserves_stream_and_rejects_waiter(self):
        with installation() as root, serving(root) as client:
            response = client.hold()
            waiter = client.send("fast")
            client.until(active=1, queued=1)
            row = owned_status(client)
            self.assertEqual((row["active"], row["queued"]), (1, 1))
            self.assertEqual(row["last_verified_profile"], "large")
            self.assertFalse(row["blocked"] or row["draining"])
            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                stop = pool.submit(command, "stop", "--run", row["run_id"])
                try:
                    client.read(waiter, 503)
                    self.assertIsNone(client.process.poll())
                    self.assertTrue(owned_status(client)["draining"])
                finally:
                    client.fault("")
                self.assertEqual(FIRST + response.read(), SSE)
                stop.result(timeout=8)
            self.assertEqual(client.process.wait(timeout=5), 0)
            self.assertEqual(client.trace().count("inference"), 1)
            self.assertNotIn("sim_unload", client.trace())

    def test_other_executable_cannot_stop_this_run(self):
        with installation() as root, serving(root) as client:
            row = owned_status(client)
            other = shutil.copyfile(CLI, root / "another.exe")
            attempt = subprocess.run([other, "stop", "--run", row["run_id"]],
                                     timeout=6, capture_output=True)
            self.assertNotEqual(attempt.returncode, 0)
            self.assertFalse(owned_status(client)["draining"])
            self.assertEqual(client.get()["admitted"], 0)
            client.read(client.send(path="/stop"), 404)
            self.assertIsNone(client.process.poll())

    def test_slow_reader_exceeds_drain_deadline(self):
        with installation() as root:
            with serving(root) as client:
                client.fault("large")
                conn = client.send("deep", stream=True)
                with conn.getresponse() as response:
                    self.assertEqual(response.read(len(FIRST)), FIRST)
                    client.until(active=1)
                    row = owned_status(client)
                    started = time.monotonic()
                    command("stop", "--run", row["run_id"], ok=False)
                    self.assertNotEqual(client.process.wait(timeout=5), 0)
                    self.assertGreaterEqual(time.monotonic() - started, 9)
                    self.assertLess(time.monotonic() - started, 16)
                self.assertNotIn("sim_unload", client.trace())
            with serving(root) as recovered:
                self.assertTrue(recovered.get()["blocked"])
                recovered.read(recovered.send("fast"), 503)

    def test_block_remains_after_shutdown(self):
        with installation() as root:
            with serving(root) as client:
                client.fault("short")
                with self.assertRaises(http.client.HTTPException):
                    client.read(client.send("deep"))
                client.until(blocked=True, active=0)
                row = owned_status(client)
                self.assertTrue(row["blocked"])
                command("stop", "--run", row["run_id"])
                client.process.wait(timeout=6)
            with serving(root) as recovered:
                self.assertTrue(recovered.get()["blocked"])
                recovered.read(recovered.send("fast"), 503)
                self.assertNotIn("sim_unload", recovered.trace())

    def test_qualification_stop_leaves_external_peer_running(self):
        with setup() as (peer, argv), serving(argv[2], argv=argv) as client:
            client.read(client.send("deep", messages=[dict(role="user", content="PRIVATE_CLI")]))
            client.until(active=0, completed=1)
            row = owned_status(client)
            self.assertEqual(row["mode"], "qualification")
            self.assertNotIn("PRIVATE_CLI", json.dumps(row))
            command("stop", "--run", row["run_id"])
            self.assertEqual(client.process.wait(timeout=6), 0)
            self.assertEqual(peer.calls.count("inference"), 1)
            self.assertNotIn("unloadModel", peer.calls)
            self.assertGreaterEqual(peer.fileno(), 0)

    def test_console_interrupt(self):
        # Never broadcast on the terminal running this test suite.
        info = subprocess.STARTUPINFO()
        info.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        info.wShowWindow = subprocess.SW_HIDE
        subprocess.run([sys.executable, "-B", __file__, "--isolated-console"],
                       check=True, timeout=25, creationflags=subprocess.CREATE_NEW_CONSOLE,
                       startupinfo=info, capture_output=True)


def console_interrupt():
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    ids = (ctypes.c_uint32 * 8)()
    if kernel.GetConsoleProcessList(ids, len(ids)) != 1 or ids[0] != os.getpid():
        raise RuntimeError("Expected a private console")
    signal.signal(signal.SIGINT, lambda *_: None)
    with installation() as root, serving(root) as client:
        proc = client.process
        response = client.hold()
        count = kernel.GetConsoleProcessList(ids, len(ids))
        if count not in (2, 3) or not {proc.pid, os.getpid()} <= set(ids[:count]):
            raise RuntimeError("Unexpected console participants")
        if not kernel.GenerateConsoleCtrlEvent(0, 0):
            raise ctypes.WinError(ctypes.get_last_error())
        time.sleep(.2)
        client.fault("")
        if FIRST + response.read() != SSE:
            raise RuntimeError("Ctrl+C interrupted a held stream")
        if proc.wait(timeout=10) != 0:
            raise RuntimeError("Ctrl+C did not shut down gracefully")


if __name__ == "__main__":
    if sys.argv[1:] == ["--isolated-console"]:
        console_interrupt()
    else:
        unittest.main()
