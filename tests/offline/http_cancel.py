"""Offline acceptance tests for backend plugin http_cancel / wait_idle contracts."""
import json
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "fixtures"))
from _platform import plugin_bin
from native_inspection import profile
from supervised_peer import backend

LM_BACKEND = plugin_bin("local/lmstudio-plugin", "lmstudio-backend").resolve()
LM_OBSERVER = plugin_bin("local/lmstudio-plugin", "lmstudio-observer").resolve()
MOCK_BACKEND = plugin_bin("local/mock-build", "mock-backend").resolve()


class PluginRpc:
    def __init__(self, exe: Path, cwd: Path):
        self.proc = subprocess.Popen(
            [str(exe)],
            cwd=str(cwd),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.seq = 0

    def call(self, method: str, params: dict):
        self.seq += 1
        req = json.dumps({"id": self.seq, "method": method, "params": params}).encode()
        self.proc.stdin.write(struct.pack(">I", len(req)) + req)
        self.proc.stdin.flush()
        while True:
            hdr = self.proc.stdout.read(4)
            if len(hdr) != 4:
                raise EOFError("plugin stdout closed unexpectedly")
            (length,) = struct.unpack(">I", hdr)
            body = self.proc.stdout.read(length)
            msg = json.loads(body)
            if "progress" in msg:
                continue
            assert msg["id"] == self.seq, msg
            return msg

    def close(self):
        for pipe in (self.proc.stdin, self.proc.stdout, self.proc.stderr):
            try:
                if pipe:
                    pipe.close()
            except Exception:
                pass
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=5)


def begin_lmstudio(rpc: PluginRpc, endpoint: str):
    hello = rpc.call("hello", {"min": 1, "max": 1})
    assert "result" in hello, hello
    assert "http_cancel" in hello["result"]["capabilities"], hello
    for kind in ("architect", "developer"):
        p = profile(kind)
        res = rpc.call(
            "validate",
            {
                "model": "synthetic/model",
                "context": p["context"],
                "settings": p["settings"],
            },
        )
        assert res["result"]["valid"] is True, res
    begin = rpc.call(
        "operator_begin",
        {
            "endpoint": endpoint,
            "exclusive_use": True,
            "identifier_unload_race": True,
            "experimental_idle": True,
        },
    )
    assert "result" in begin, begin
    run = begin["result"]["run"]
    dev = profile("developer")
    instance = f"mr-{run}-1"
    loaded = rpc.call(
        "qualify_load",
        {
            "epoch": 1,
            "resident": {
                "instance": instance,
                "profile": "developer",
                "model": "synthetic/model",
                "context": dev["context"],
                "settings": dev["settings"],
            },
        },
    )
    assert loaded["result"]["applied"] is True, loaded
    return instance


class HttpCancelPluginAcceptance(unittest.TestCase):
    def test_observer_never_advertises_http_cancel(self):
        with tempfile.TemporaryDirectory(dir="local") as tmp:
            rpc = PluginRpc(LM_OBSERVER, Path(tmp))
            try:
                hello = rpc.call("hello", {"min": 1, "max": 1})
                self.assertIn("result", hello)
                self.assertNotIn("http_cancel", hello["result"]["capabilities"])
            finally:
                rpc.close()

    def test_lmstudio_wait_idle_polls_and_enforces_confirmation_dwell(self):
        with backend() as peer, tempfile.TemporaryDirectory(dir="local") as tmp:
            rpc = PluginRpc(LM_BACKEND, Path(tmp))
            try:
                endpoint = f"127.0.0.1:{peer.server_address[1]}"
                instance = begin_lmstudio(rpc, endpoint)

                # 1. Streaming abort: generating -> generating -> idle settles cleanly on poll 3.
                peer.processing_sequence = [
                    ("generating", 0),
                    ("generating", 0),
                    ("idle", 0),
                ]
                reply = rpc.call(
                    "qualify_wait_idle",
                    {
                        "epoch": 1,
                        "instance": instance,
                        "timeout_ms": 5000,
                        "min_idle_checks": 1,
                        "dwell_ms": 0,
                    },
                )
                self.assertIn("result", reply, reply)
                self.assertTrue(reply["result"]["idle"])
                self.assertEqual(reply["result"]["epoch"], 1)
                self.assertEqual(reply["result"]["polls"], 3)
                self.assertEqual(reply["result"]["resident"]["instance"], instance)

                # 2. Pre-start race: transient idle -> processingPrompt -> idle -> idle
                # requires two consecutive idle checks separated by dwell_ms.
                peer.processing_sequence = [
                    ("idle", 0),
                    ("processingPrompt", 0),
                    ("idle", 0),
                    ("idle", 0),
                ]
                reply2 = rpc.call(
                    "qualify_wait_idle",
                    {
                        "epoch": 1,
                        "instance": instance,
                        "timeout_ms": 5000,
                        "min_idle_checks": 2,
                        "dwell_ms": 60,
                    },
                )
                self.assertIn("result", reply2, reply2)
                self.assertEqual(reply2["result"]["polls"], 4)
                self.assertGreaterEqual(reply2["result"]["settled_ms"], 50)

                # 3. Clean unload still works afterward.
                unloaded = rpc.call("qualify_unload", {"epoch": 1, "instance": instance})
                self.assertTrue(unloaded["result"]["applied"])
                self.assertIsNone(peer.info)
            finally:
                rpc.close()

    def test_lmstudio_wait_idle_fails_closed_on_timeout_and_drift(self):
        # Timeout while generating stays fail-closed with sanitized detail.
        with backend() as peer, tempfile.TemporaryDirectory(dir="local") as tmp:
            rpc = PluginRpc(LM_BACKEND, Path(tmp))
            try:
                endpoint = f"127.0.0.1:{peer.server_address[1]}"
                instance = begin_lmstudio(rpc, endpoint)
                peer.fault = "busy"
                reply = rpc.call(
                    "qualify_wait_idle",
                    {
                        "epoch": 1,
                        "instance": instance,
                        "timeout_ms": 250,
                        "min_idle_checks": 1,
                        "dwell_ms": 0,
                    },
                )
                self.assertEqual(reply.get("error"), "rejected", reply)
                self.assertIn("cancel settle timed out", reply.get("detail", ""))
                self.assertIn("status=generating", reply.get("detail", ""))
                self.assertIsNotNone(peer.info)
                self.assertNotIn("unloadModel", peer.calls)
            finally:
                rpc.close()

        # Prediction config drift during cancel settle fails closed without unloading.
        with backend() as peer, tempfile.TemporaryDirectory(dir="local") as tmp:
            rpc = PluginRpc(LM_BACKEND, Path(tmp))
            try:
                endpoint = f"127.0.0.1:{peer.server_address[1]}"
                instance = begin_lmstudio(rpc, endpoint)
                peer.fault = "drift"
                reply = rpc.call(
                    "qualify_wait_idle",
                    {
                        "epoch": 1,
                        "instance": instance,
                        "timeout_ms": 2000,
                        "min_idle_checks": 1,
                        "dwell_ms": 0,
                    },
                )
                self.assertEqual(reply.get("error"), "rejected", reply)
                self.assertIn("prediction config drift", reply.get("detail", ""))
                self.assertIsNotNone(peer.info)
                self.assertNotIn("unloadModel", peer.calls)
            finally:
                rpc.close()

    def test_mock_backend_wait_idle_contract(self):
        with tempfile.TemporaryDirectory(dir="local") as tmp:
            work = Path(tmp)
            rpc = PluginRpc(MOCK_BACKEND, work)
            try:
                hello = rpc.call("hello", {"min": 1, "max": 1})
                self.assertIn("http_cancel", hello["result"]["capabilities"])
                val = rpc.call(
                    "validate",
                    {"model": "fixture", "context": 8192, "settings": {"lanes": 1}},
                )
                self.assertTrue(val["result"]["valid"])
                # Pick a free port for sim_listen.
                import socket
                with socket.socket() as s:
                    s.bind(("127.0.0.1", 0))
                    port = s.getsockname()[1]
                listen = rpc.call("sim_listen", {"endpoint": f"127.0.0.1:{port}"})
                self.assertEqual(listen["result"]["endpoint"], f"127.0.0.1:{port}")
                res = {
                    "instance": "simulation-1",
                    "profile": "fast",
                    "model": "fixture",
                    "context": 8192,
                    "settings": {"lanes": 1},
                }
                self.assertTrue(
                    rpc.call("sim_load", {"epoch": 1, "resident": res})["result"]["applied"]
                )
                settled = rpc.call(
                    "wait_idle",
                    {
                        "epoch": 1,
                        "instance": "simulation-1",
                        "timeout_ms": 1000,
                        "min_idle_checks": 2,
                        "dwell_ms": 40,
                    },
                )
                self.assertTrue(settled["result"]["idle"])
                self.assertEqual(settled["result"]["polls"], 2)
                self.assertEqual(settled["result"]["resident"], res)

                # Wrong instance rejects fail-closed.
                bad = rpc.call(
                    "wait_idle",
                    {
                        "epoch": 1,
                        "instance": "wrong-instance",
                        "timeout_ms": 500,
                        "min_idle_checks": 1,
                        "dwell_ms": 0,
                    },
                )
                self.assertEqual(bad.get("error"), "rejected")
            finally:
                rpc.close()


if __name__ == "__main__":
    unittest.main()
