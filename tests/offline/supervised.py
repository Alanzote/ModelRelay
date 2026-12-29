"""Black-box acceptance of operator qualification, exclusively on owned loopback peers."""
import concurrent.futures
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "fixtures"))
from _platform import IS_WINDOWS, exe_name, plugin_bin, stage_manifest
from native_inspection import CLI, profile
from simulation import Client
from supervised_peer import backend, EVENTS

PLUGIN = Path("plugins/lmstudio-backend")
FLAGS = ["--exclusive-use", "--accept-identifier-unload-race", "--accept-experimental-idle"]


@contextmanager
def setup(limit=8):
    with backend() as peer, tempfile.TemporaryDirectory(dir="local") as tmp:
        root = Path(tmp)
        directory = root / "plugins" / "lmstudio"
        directory.mkdir(parents=True)
        manifest = PLUGIN / "plugin.json"
        staged_manifest = stage_manifest(manifest, directory / "plugin.json")
        spec = json.loads(staged_manifest.read_bytes())
        image = Path(shutil.copy(plugin_bin("local/lmstudio-plugin", spec["executable"]),
                                 directory))
        cfg = dict(schema=1, models=[dict(id="sample", key="synthetic/model")],
                   backends=[dict(id="local", plugin=spec["id"],
                                  endpoint="127.0.0.1:%d" % peer.server_address[1],
                                  sha256=hashlib.sha256(image.read_bytes()).hexdigest())],
                   profiles=[profile("architect"), profile("developer")],
                   roles=[dict(id="review", route="deep"), dict(id="write", route="fast")],
                   routes=[dict(id="deep", profile="architect", output_cap=500),
                           dict(id="fast", profile="developer", output_cap=250)])
        raw = json.dumps(cfg).encode()
        (root / "relay.json").write_bytes(raw)
        argv = [CLI, "qualify", root, hashlib.sha256(raw).hexdigest(), str(limit), "30", *FLAGS]
        yield peer, argv


@contextmanager
def running(argv):
    with subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
        client = None
        try:
            with concurrent.futures.ThreadPoolExecutor(1) as reader:
                try:
                    line = reader.submit(proc.stdout.readline).result(timeout=7).strip()
                except concurrent.futures.TimeoutError:
                    proc.kill()
                    raise
            if not line.startswith("qualification http://127.0.0.1:"):
                raise AssertionError("no operator listener")
            client = Client(line.split("//")[1], argv[2])
            yield client
        finally:
            if client:
                for conn in client.connections:
                    conn.close()
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=5)
            if IS_WINDOWS:
                image, = argv[2].glob("plugins/*/*.exe")
                deadline = time.monotonic() + 5
                while True:
                    try:
                        with image.open("r+b"):
                            break
                    except PermissionError:
                        if time.monotonic() > deadline:
                            raise
                        time.sleep(.02)


def reject(argv):
    proc = subprocess.run(argv, timeout=7, capture_output=True)
    assert proc.returncode != 0 and not proc.stdout and b"blocked" in proc.stderr


class Supervised(unittest.TestCase):
    def test_no_contact_without_authority_and_no_second_use(self):
        with setup() as (s, argv):
            for args in [argv[:3] + ["0"*64] + argv[4:], [CLI, "simulate", argv[2]]]:
                reject(args)
            self.assertEqual((s.sessions, s.catalog_sessions), (0, 0))
            with running(argv) as c:
                self.assertEqual(c.get("/health")["mode"], "qualification")
                self.assertEqual(c.get()["attempts"], 0)
                c.read(c.send("absent"), 400)
                self.assertNotIn("loadModel", s.calls)
                reject(argv)
            reject(argv)
            self.assertEqual(s.sessions, 1)

    def test_invalid_qualification_rejected_by_parser(self):
        with setup() as (s, argv):
            invalid = [argv[:i] + argv[i+1:] for i in range(6, 9)]
            invalid.extend([argv + [FLAGS[0]], argv + ["--unknown"]])
            for index, value in [(4, "0"), (4, "33"), (5, "0"), (5, "1801")]:
                invalid.append(argv[:index] + [value] + argv[index+1:])
            for args in invalid:
                proc = subprocess.run(args, timeout=5, capture_output=True)
                self.assertEqual(proc.returncode, 2, proc.stderr[:240])
                self.assertFalse(proc.stdout)
                self.assertIn(b"error:", proc.stderr)
                self.assertFalse((argv[2] / ".modelrelay").exists())
                self.assertEqual((s.sessions, s.catalog_sessions), (0, 0))

    def test_refuse_foreign_instance(self):
        with setup() as (s, argv):
            s.info = dict(type="llm", modelKey="other", identifier="foreign",
                          instanceReference="foreign-ref", deviceIdentifier=None)
            s.load = profile("architect")["settings"]["load"]
            reject(argv)
            self.assertIn("listLoaded", s.calls)
            self.assertNotIn("unloadModel", s.calls)
            self.assertNotIn("loadModel", s.calls)

    def test_concurrent_directory_cannot_use_same_backend(self):
        with setup() as (s, argv), running(argv), setup() as (_, second):
            raw = (argv[2] / "relay.json").read_bytes()
            (second[2] / "relay.json").write_bytes(raw)
            second[3] = argv[3]
            reject(second)
            self.assertEqual(s.sessions, 1)

    def test_wrong_load_map_and_expired_window(self):
        with setup() as (s, argv):
            path = argv[2] / "relay.json"
            cfg = json.loads(path.read_bytes())
            cfg["profiles"][0]["settings"]["load"]["fields"][-1]["value"] = 0
            path.write_bytes(json.dumps(cfg).encode())
            argv[3] = hashlib.sha256(path.read_bytes()).hexdigest()
            reject(argv)
            self.assertEqual((s.sessions, s.catalog_sessions), (0, 0))
        with setup() as (s, argv):
            argv[5] = "1"
            proc = subprocess.run(argv, timeout=5, capture_output=True)
            self.assertTrue(proc.stdout.startswith(b"qualification http://127.0.0.1:"))
            self.assertNotEqual(proc.returncode, 0)
            self.assertEqual(s.sessions, 1)
            self.assertNotIn("loadModel", s.calls)
            reject(argv)

    def test_routing_metrics_budget_and_redaction(self):
        with setup(5) as (s, argv):
            with running(argv) as c:
                for name, ctx in [("deep", 524288), ("deep", 524288), ("fast", 65536),
                                  ("fast", 65536), ("deep", 524288)]:
                    result = c.read(c.send(name, messages=[dict(role="user", content="PRIVATE_MARK")]))
                    self.assertEqual(json.loads(result)["context"], ctx)
                    c.until(active=0)
                c.until(startup=1, transitions=2, reused=2, reloads=0, queued=0,
                        attempts=5, completed=5, blocked=True)
                c.read(c.send("fast"), 503)
                self.assertEqual(s.calls.count("inference"), 5)
                self.assertEqual(s.calls.count("unloadModel"), 2)
                self.assertEqual(len(set(s.ids)), 3)
                self.assertEqual(s.sessions, 1)
            for file in argv[2].rglob("*"):
                if file.is_file() and file.name != exe_name("lmstudio-backend"):
                    self.assertNotIn(b"PRIVATE_MARK", file.read_bytes())

    def test_stream_and_fifo(self):
        with setup() as (s, argv), running(argv) as c:
            s.fault = "hold"
            with c.send("deep", stream=True).getresponse() as response:
                prefix = response.read(17)
                waiter = c.send("fast")
                c.until(queued=1)
                same = c.send("deep")
                c.until(queued=2)
                switch = c.send("fast")
                c.until(queued=3)
                waiter.close()
                c.until(queued=2, attempts=1, canceled_waiters=1)
                self.assertEqual(len(s.ids), 1)
                s.release.set()
                self.assertEqual(prefix + response.read(), EVENTS)
            self.assertEqual(json.loads(c.read(same))["context"], 524288)
            self.assertEqual(json.loads(c.read(switch))["context"], 65536)
            c.until(active=0, queued=0, completed=3, transitions=1, reused=1)

    def test_lost_or_ambiguous_work_stays_blocked(self):
        expected_detail = {
            "lost-load": "load: load stream interrupted",
            "lost-unload": "unload: unload request failed",
            "drift": "prediction config drift (0 vs 9 fields): missing prediction.0, prediction.1, prediction.2 (+6 more)",
            "queued": "backend not idle (status=idle, queued=1)",
            "incomplete": "stream ended without [DONE] sentinel",
            "error": "backend returned HTTP 429",
        }
        for fault in ["lost-load", "lost-unload", "drift", "queued", "incomplete", "error"]:
            with self.subTest(fault=fault), setup() as (s, argv), running(argv) as c:
                if fault == "lost-unload":
                    c.read(c.send("deep"))
                    c.until(completed=1)
                s.fault = fault
                if fault == "error":
                    self.assertEqual(c.read(c.send("fast"), 429), b'{"error":"busy"}')
                elif fault == "incomplete":
                    self.assertEqual(c.read(c.send("fast", stream=True)), EVENTS.split(b"data: [DONE]")[0])
                else:
                    trigger_body = json.loads(c.read(c.send("fast"), 502))
                    self.assertEqual(trigger_body["error"]["code"], "modelrelay_blocked")
                    self.assertIn(expected_detail[fault], trigger_body["error"]["message"])
                    self.assertIn("Next step:", trigger_body["error"]["message"])
                m = c.until(active=0, blocked=True)
                self.assertIn(expected_detail[fault], m.get("blocked_detail", ""))
                for secret in ("synthetic/model", "resident-", "call_7", "guest:", '"busy"'):
                    self.assertNotIn(secret, m.get("blocked_detail", ""))
                calls = s.calls.copy()
                s.fault = ""
                blocked_body = json.loads(c.read(c.send("deep"), 503))
                self.assertEqual(blocked_body["error"]["code"], "modelrelay_blocked")
                self.assertEqual(blocked_body["error"]["type"], "server_error")
                self.assertIn(expected_detail[fault], blocked_body["error"]["message"])
                self.assertIn("Next step:", blocked_body["error"]["message"])
                for secret in ("synthetic/model", "resident-", "call_7", "guest:", '"busy"'):
                    self.assertNotIn(secret, blocked_body["error"]["message"])
                self.assertEqual(calls, s.calls)
                self.assertEqual(s.sessions, 1)
                self.assertEqual(len(s.ids), 1)

    def test_active_disconnect_stays_blocked(self):
        with setup() as (s, argv), running(argv) as c:
            s.fault = "hold"
            conn = c.send("deep", stream=True)
            with conn.getresponse() as response:
                self.assertEqual(response.read(17), EVENTS[:17])
                waiter = c.send("fast")
                c.until(queued=1)
            conn.close()
            c.until(active=0, blocked=True)
            s.release.set()
            c.read(waiter, 503)
            c.read(c.send("deep"), 503)
            self.assertEqual(s.calls.count("inference"), 1)
            self.assertNotIn("unloadModel", s.calls)

    def test_ambiguous_success_never_releases_gate(self):
        for mode in ("empty-finish", "no-result"):
            with self.subTest(mode=mode), setup() as (s, argv), running(argv) as c:
                s.fault = mode
                c.read(c.send("deep", stream=mode == "empty-finish"))
                m = c.until(active=0)
                self.assertTrue(m["blocked"])
                self.assertEqual(m["completed"], 0)
                c.read(c.send("fast"), 503)
                self.assertNotIn("unloadModel", s.calls)

    def test_tool_fragments_and_usage_remain_byte_exact(self):
        with setup() as (s, argv), running(argv) as c:
            chunks = [
                {"reasoning_content": "step"},
                {"tool_calls": [{"index": 0, "id": "call_91", "type": "function",
                                 "function": {"name": "probe", "arguments": "{"}}]},
                {"tool_calls": [{"index": 0, "function": {"arguments": "}"}}]},
            ]
            parts = [dict(choices=[dict(index=0, delta=d, finish_reason=None)]) for d in chunks]
            parts += [dict(choices=[dict(index=0, delta={}, finish_reason="tool_calls")]),
                      dict(choices=[], usage=dict(prompt_tokens=10, completion_tokens=8,
                                                  total_tokens=18))]
            s.stream_body = b"".join(b"data: " + json.dumps(v).encode() + b"\r\n\r\n"
                                     for v in parts) + b"data: [DONE]\r\n\r\n"
            self.assertEqual(c.read(c.send("fast", stream=True)), s.stream_body)
            c.until(active=0, completed=1, blocked=False)

    def test_session_loss_before_switch_never_reconnects(self):
        with setup() as (s, argv), running(argv) as c:
            c.read(c.send("fast"))
            c.until(active=0, completed=1)
            s.disconnect.set()
            c.read(c.send("deep"), 502)
            c.until(active=0, blocked=True, failed=1)
            s.disconnect.clear()
            c.read(c.send("deep"), 503)
            self.assertEqual(s.sessions, 1)
            self.assertEqual(s.calls.count("loadModel"), 1)
            self.assertEqual(s.calls.count("inference"), 1)
            self.assertNotIn("unloadModel", s.calls)


if __name__ == "__main__":
    unittest.main()
