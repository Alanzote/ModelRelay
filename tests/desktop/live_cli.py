"""Direct supervised operator workflow against a private synthetic backend."""
import _winapi
import concurrent.futures
import ctypes
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import signal
import shutil
import socket
import subprocess
import sys
import unittest

for _sub in ("fixtures", "offline"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / _sub))
from supervised_peer import EVENTS

from simulation import Client
from supervised import setup, profile


@contextmanager
def package():
    with setup() as (peer, argv):
        root = argv[2].resolve()
        cli = root / "modelrelay.exe"
        shutil.copyfile(argv[0], cli)
        tray_src = Path(argv[0]).with_name("modelrelay-tray.exe")
        if tray_src.exists():
            shutil.copyfile(tray_src, root / "modelrelay-tray.exe")
        config = root / "config"
        config.mkdir()
        (root / "relay.json").rename(config / "relay.json")
        plugins = root / "plugins"
        manifest = (plugins / "lmstudio/plugin.json").read_bytes()
        exe = (plugins / "lmstudio/lmstudio-backend.exe").read_bytes()
        (plugins / "pins.json").write_text(json.dumps(dict(
            schema=1,
            plugins=dict(
                lmstudio=dict(
                    kind="backend",
                    manifest_sha256=hashlib.sha256(manifest).hexdigest(),
                    executable_sha256=hashlib.sha256(exe).hexdigest(),
                )
            ),
        )))
        (config / "pins.json").write_text(json.dumps(dict(relay_sha256=argv[3])))
        yield peer, cli, config


def invoke(cli, *args, answer="", success=False):
    result = subprocess.run([cli, *args], input=answer, text=True, capture_output=True,
                            timeout=16)
    if (result.returncode == 0) != success:
        raise AssertionError((result.returncode, result.stderr[:400]))
    return (result.stdout + result.stderr).lower()


@contextmanager
def started(cli):
    # A foreground server would never return, or would keep a capture pipe open.
    with subprocess.Popen([cli, "start", "--port", "0"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
        try:
            out, err = proc.communicate(timeout=20)
        except subprocess.TimeoutExpired:
            proc.kill()
            raise
        if proc.returncode:
            raise AssertionError((out[:300], err[-450:]))
    row = json.loads(invoke(cli, "status", "--json", success=True))
    assert row["pid"] != proc.pid and row["mode"] == "operator"
    assert row["run_id"] in out + err and row["listener"] in out + err
    client = Client(row["listener"], cli.parent)
    client.run_id = row["run_id"]
    # Pin the test-owned process before verifying the generation a second time.
    handle = _winapi.OpenProcess(0x100001, False, row["pid"])
    try:
        assert json.loads(invoke(cli, "status", "--run", row["run_id"], "--json",
                                 success=True))["pid"] == row["pid"]
        try:
            yield client, handle
        finally:
            for conn in client.connections:
                conn.close()
            if _winapi.WaitForSingleObject(handle, 0) != 0:
                _winapi.TerminateProcess(handle, 1)
                assert _winapi.WaitForSingleObject(handle, 5000) == 0
    finally:
        _winapi.CloseHandle(handle)


class Direct(unittest.TestCase):
    def test_ctrl_c_leaves_background_running(self):
        info = subprocess.STARTUPINFO()
        info.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        info.wShowWindow = subprocess.SW_HIDE
        subprocess.run([sys.executable, "-B", __file__, "--monitor-console"],
                       check=True, timeout=30, creationflags=subprocess.CREATE_NEW_CONSOLE,
                       startupinfo=info, capture_output=True)

    def test_internal_verb_does_not_authorize_execution(self):
        with package() as (peer, cli, live):
            invoke(cli, "__operator", "0-0000000000000000")
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))
            self.assertFalse((live.parent / "runs").exists())

    def test_start_does_not_wait_for_input(self):
        with package() as (peer, cli, _), subprocess.Popen(
                [cli, "start", "--port", "0"], stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
            try:
                # Keep the write end open with no input until the launcher exits.
                self.assertEqual(proc.wait(timeout=15), 0)
                row = json.loads(invoke(cli, "status", "--json", success=True))
                try:
                    out, err = proc.communicate(timeout=3)
                    self.assertIn(row["run_id"], out + err)
                    self.assertNotIn("type start", (out + err).lower())
                    self.assertNotIn("sha-256", (out + err).lower())
                    self.assertIsNone(peer.info)
                finally:
                    invoke(cli, "stop", "--run", row["run_id"], success=True)
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_doctor_reviews_plan_offline(self):
        with package() as (peer, cli, live):
            self.assertIn("doctor", invoke(cli, "help", "doctor", success=True))
            text = invoke(cli, "doctor", "--port", "0", success=True)
            for word in ("deep", "fast", "sha-256", "idle", "identifier", "stop"):
                self.assertIn(word, text)
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))
            self.assertFalse(list(live.parent.glob("runs/*")))
            self.assertFalse((live / ".modelrelay").exists())

    def test_missing_and_modified_preset(self):
        with package() as (peer, cli, live):
            for path in (
                live / "pins.json",
                live / "relay.json",
                cli.parent / "plugins/pins.json",
                cli.parent / "plugins/lmstudio/plugin.json",
                cli.parent / "plugins/lmstudio/lmstudio-backend.exe",
            ):
                data = path.read_bytes()
                path.write_bytes(data + b"x")
                invoke(cli, "doctor", "--port", "0")
                invoke(cli, "start", "--port", "0")
                path.write_bytes(data)
            live.rename(cli.parent / "other")
            self.assertIn("config", invoke(cli, "doctor", "--port", "0"))
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))

    def test_occupied_port_before_plugin(self):
        with package() as (peer, cli, _), socket.socket() as listener:
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            port = str(listener.getsockname()[1])
            for action in ("doctor", "start"):
                self.assertIn(port, invoke(cli, action, "--port", port))
            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))

    def test_foreign_resident_untouched(self):
        with package() as (peer, cli, _):
            peer.info = dict(type="llm", modelKey="other", identifier="foreign",
                             instanceReference="foreign-ref", deviceIdentifier=None)
            peer.load = profile("architect")["settings"]["load"]
            text = invoke(cli, "start", "--port", "0")
            self.assertIn("empty", text)
            self.assertIn("listLoaded", peer.calls)
            self.assertNotIn("unloadModel", peer.calls)
            self.assertNotIn("loadModel", peer.calls)
            invoke(cli, "doctor", "--port", "0", success=True)
            self.assertEqual(peer.sessions, 1)

    def test_interruption_requires_resolution(self):
        with package() as (peer, cli, _):
            with started(cli) as (_, handle):
                _winapi.TerminateProcess(handle, 1)
                self.assertEqual(_winapi.WaitForSingleObject(handle, 5000), 0)
            for action in ("doctor", "start"):
                report = invoke(cli, action, "--port", "0")
                self.assertIn("interrupted", report)
            self.assertEqual(peer.sessions, 1)

    def test_direct_route_status_stop_and_fresh_run(self):
        with package() as (peer, cli, live):
            for turn in range(2):
                with started(cli) as (client, handle):
                    self.assertEqual(client.get("/health")["mode"], "operator")
                    self.assertNotIn("loadModel", peer.calls)
                    if turn:
                        result = json.loads(client.read(client.send("fast")))
                        self.assertEqual(result["context"], 65536)
                        client.until(completed=1, active=0)
                    text = invoke(cli, "stop", success=True)
                    self.assertIn("empty", text)
                    self.assertEqual(_winapi.WaitForSingleObject(handle, 0), 0)
                    self.assertIsNone(peer.info)
                    invoke(cli, "stop", "--run", client.run_id)
            self.assertEqual(peer.calls.count("inference"), 1)
            self.assertEqual(peer.calls.count("unloadModel"), 1)
            self.assertFalse((live / ".modelrelay").exists())
            self.assertEqual(len(list(cli.parent.glob("runs/*/.modelrelay"))), 2)
            history = next(cli.parent.glob("runs/*/.modelrelay/*/history"))
            with history.open("ab") as stream:
                stream.write(b"changed")
            invoke(cli, "doctor", "--port", "0")


    def test_continues_past_legacy_limit_and_cleans_last_profile(self):
        with package() as (peer, cli, _), started(cli) as (client, _):
            for i in range(35):
                route = "fast" if i < 33 else "deep"
                reply = json.loads(client.read(client.send(route)))
                self.assertEqual(reply["context"], 65536 if i < 33 else 524288)
            client.until(completed=35, blocked=False)
            self.assertEqual(peer.calls.count("unloadModel"), 1)
            invoke(cli, "stop", "--run", client.run_id, success=True)
            self.assertIsNone(peer.info)
            self.assertEqual(peer.calls.count("unloadModel"), 2)
            self.assertEqual(len(peer.ids), 2)

    def test_stop_rejects_lost_unload_and_changed_or_busy_resident(self):
        for fault in ("lost-unload", "queued", "drift", "replacement"):
            with self.subTest(fault=fault), package() as (peer, cli, _), started(cli) as (c, _):
                c.read(c.send("fast"))
                c.until(active=0, completed=1)
                if fault == "replacement":
                    peer.info["instanceReference"] = "someone-else"
                else:
                    peer.fault = fault
                text = invoke(cli, "stop", "--run", c.run_id)
                self.assertNotIn("verified empty", text)
                self.assertEqual(peer.calls.count("unloadModel"), int(fault == "lost-unload"))
                invoke(cli, "doctor", "--port", "0")

    def test_no_cleanup_after_disconnect(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            peer.fault = "hold"
            conn = c.send("deep", stream=True)
            with conn.getresponse() as response:
                self.assertEqual(response.read(17), EVENTS[:17])
            conn.close()
            c.until(active=0, blocked=True)
            peer.release.set()
            invoke(cli, "stop", "--run", c.run_id)
            self.assertNotIn("unloadModel", peer.calls)
            self.assertIsNotNone(peer.info)

    def test_disconnect_keeps_gate_until_terminal_and_idle(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            peer.fault = "hold"
            conn = c.send("deep", stream=True)
            with conn.getresponse() as response:
                self.assertEqual(response.read(17), EVENTS[:17])
            conn.close()
            waiter = c.send("fast")
            c.until(active=1, queued=1, attempts=1, blocked=False)
            self.assertNotIn("unloadModel", peer.calls)
            peer.fault = ""
            peer.release.set()
            c.read(waiter)
            c.until(active=0, canceled_active=1, completed=1, attempts=2,
                    failed=0, blocked=False)
            self.assertEqual(peer.calls.count("inference"), 2)
            invoke(cli, "stop", success=True)
            invoke(cli, "doctor", "--port", "0", success=True)

    def test_canceled_waiter_during_active_drain(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            first, rest = EVENTS.split(b"\n\n", 1)
            first += b"\n\n"
            peer.response_chunks = [(0, first), (2.3, rest)]
            conn = c.send("deep", stream=True)
            with conn.getresponse() as response:
                self.assertEqual(response.read(len(first)), first)
            conn.close()
            waiter = c.send("fast")
            c.until(active=1, queued=1)
            waiter.close()
            c.until(canceled_waiters=1, queued=0, attempts=1)
            c.until(canceled_active=1, active=0, completed=0, failed=0, blocked=False)
            self.assertEqual(peer.calls.count("inference"), 1)
            self.assertNotIn("unloadModel", peer.calls)
            peer.response_chunks = None
            c.read(c.send("deep"))
            c.until(completed=1, reused=1)
            invoke(cli, "stop", success=True)
            log = next((cli.parent / "logs").glob("operator-*.jsonl")).read_text()
            self.assertIn("client_disconnected", log)
            self.assertIn("cancellation_settled", log)
            self.assertNotIn("call_7", log)

    def test_disconnect_during_load_skips_dispatch(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            peer.load_delay = .5
            conn = c.send("deep")
            c.until(active=1, attempts=0)
            conn.close()
            c.until(active=0, canceled_active=1, attempts=0, completed=0, blocked=False)
            self.assertNotIn("inference", peer.calls)
            c.read(c.send("deep"))
            c.until(completed=1, reused=1)
            invoke(cli, "stop", success=True)

    def test_disconnect_before_headers(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            def reply(req, context):
                self.assertTrue(peer.release.wait(5))
                return b'{"choices":[{"finish_reason":"stop","message":{"role":"assistant"}}]}'
            peer.chat_reply = reply
            conn = c.send("deep")
            c.until(attempts=1)
            conn.close()
            waiter = c.send("deep")
            c.until(queued=1)
            peer.release.set()
            c.read(waiter)
            c.until(canceled_active=1, completed=1, attempts=2, failed=0, blocked=False)
            invoke(cli, "stop", success=True)

    def test_disconnect_requires_terminal_and_verified_idle(self):
        for fault in ("queued", "missing-terminal"):
            with self.subTest(fault=fault), package() as (peer, cli, _), started(cli) as (c, _):
                if fault == "missing-terminal":
                    peer.stream_body = EVENTS.split(b"data: [DONE]")[0]
                peer.fault = "hold"
                conn = c.send("deep", stream=True)
                with conn.getresponse() as response:
                    self.assertEqual(response.read(17), EVENTS[:17])
                conn.close()
                peer.fault = fault
                peer.release.set()
                c.until(blocked=True, failed=1, canceled_active=0)
                c.read(c.send("fast"), 503)
                self.assertEqual(peer.calls.count("inference"), 1)
                invoke(cli, "stop")
                self.assertNotIn("unloadModel", peer.calls)

    def test_stop_drains_before_unload(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            peer.fault = "hold"
            with c.send("fast", stream=True).getresponse() as response:
                prefix = response.read(17)
                with concurrent.futures.ThreadPoolExecutor(1) as pool:
                    stopping = pool.submit(invoke, cli, "stop", "--run", c.run_id, success=True)
                    try:
                        with self.assertRaises(concurrent.futures.TimeoutError):
                            stopping.result(timeout=.3)
                        self.assertNotIn("unloadModel", peer.calls)
                    finally:
                        peer.release.set()
                    self.assertEqual(prefix + response.read(), EVENTS)
                    self.assertIn("empty", stopping.result(timeout=15))
            self.assertEqual(peer.calls.count("unloadModel"), 1)
            self.assertIsNone(peer.info)


def monitor_console():
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    ids = (ctypes.c_uint32 * 8)()
    assert kernel.GetConsoleProcessList(ids, len(ids)) == 1 and ids[0] == os.getpid()
    signal.signal(signal.SIGINT, lambda *_: None)
    with package() as (peer, cli, _), started(cli) as (client, _):
        with subprocess.Popen([cli, "watch", "--run", client.run_id],
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as monitor:
            try:
                assert client.run_id.encode() in monitor.stdout.readline()
                count = kernel.GetConsoleProcessList(ids, len(ids))
                if count != 2 or set(ids[:count]) != {os.getpid(), monitor.pid}:
                    raise RuntimeError("Unexpected console participants")
                if not kernel.GenerateConsoleCtrlEvent(0, 0):
                    raise ctypes.WinError(ctypes.get_last_error())
                monitor.wait(timeout=5)
            finally:
                if monitor.poll() is None:
                    monitor.kill()
        client.read(client.send("fast"))
        client.until(active=0, completed=1)
        invoke(cli, "stop", "--run", client.run_id, success=True)
        assert peer.info is None and peer.calls.count("unloadModel") == 1


if __name__ == "__main__":
    if sys.argv[1:] == ["--monitor-console"]:
        monitor_console()
    else:
        unittest.main()
