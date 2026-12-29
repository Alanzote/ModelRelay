"""Drive the real scheduler through the simulation adapter and native wire peer."""
import hashlib
import json
import shutil
import socket
import sys
import tempfile
import unittest
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import plugin_bin, stage_manifest
from native_inspection import profile
from simulation import launch, FIRST, SSE

IMAGE = plugin_bin("local/lmstudio-plugin", "lmstudio-fixture", example=True)
MANIFEST = Path("plugins/lmstudio-backend/fixture.json")
VERIFY = ["listLoaded", "getInstanceProcessingState", "getLoadConfig",
          "getBasePredictionConfig", "listLoaded"]


@contextmanager
def prepared():
    with tempfile.TemporaryDirectory(dir="local") as tmp:
        root = Path(tmp)
        plugin = root / "plugins" / "fixture"
        plugin.mkdir(parents=True)
        stage_manifest(MANIFEST, plugin / "plugin.json")
        image = Path(shutil.copy(IMAGE, plugin))
        with socket.socket() as port:
            port.bind(("127.0.0.1", 0))
            endpoint = "127.0.0.1:%d" % port.getsockname()[1]
        cfg = dict(schema=1, models=[dict(id="sample", key="synthetic/model")],
                   backends=[dict(id="local", plugin="lmstudio-fixture", endpoint=endpoint,
                                  sha256=hashlib.sha256(image.read_bytes()).hexdigest())],
                   profiles=[profile("architect"), profile("developer")],
                   roles=[dict(id="review", route="deep"), dict(id="write", route="fast")],
                   routes=[dict(id="deep", profile="architect", output_cap=500),
                           dict(id="fast", profile="developer", output_cap=250)])
        (root / "relay.json").write_text(json.dumps(cfg))
        yield root


@contextmanager
def routed():
    with prepared() as root, launch(root, image=IMAGE.name) as client:
        yield client


def actions(c):
    return [m for m in c.trace() if m in ("loadModel", "unloadModel", "inference")]


class NativeRouting(unittest.TestCase):
    def test_verified_start_two_switches_and_full_observations(self):
        with prepared() as root:
            with launch(root, image=IMAGE.name) as c:
                self.assertEqual(actions(c), [])
                c.read(c.send("absent"), 400)
                self.assertEqual(actions(c), [])
                for route, generation in [("deep", 1), ("deep", 1), ("fast", 2),
                                          ("fast", 2), ("deep", 3)]:
                    data = json.loads(c.read(c.send(route, max_tokens=400)))
                    self.assertEqual(data, dict(generation=generation, threads=8,
                        context=524288 if route == "deep" else 65536,
                        limit=400 if route == "deep" else 250))
                    c.until(active=0)
                    self.assertEqual(c.trace()[-len(VERIFY):], VERIFY)
                c.until(active=0, queued=0, completed=5, attempts=5, startup=1,
                        transitions=2, reused=2, reloads=0, blocked=False)
                self.assertEqual(actions(c), [
                    "loadModel", "inference", "inference", "unloadModel", "loadModel",
                    "inference", "inference", "unloadModel", "loadModel", "inference"])
                trace = c.trace()
                for i, method in enumerate(trace):
                    if method in ("unloadModel", "inference"):
                        self.assertEqual(trace[i-len(VERIFY):i], VERIFY)
                    if method == "unloadModel":
                        self.assertEqual(trace[i+1], "listLoaded")
            history = (c.directory / "native.history").read_text()
            self.assertEqual(history,
                "start\n" + "load\nverified\nunload\nempty\n" * 2 + "load\nverified\n")

    def test_active_stream_queued_cancel_and_switch(self):
        with routed() as c:
            stream = c.hold()
            canceled = c.send("fast")
            c.until(queued=1)
            same = c.send("deep")
            c.until(queued=2)
            other = c.send("fast")
            c.until(queued=3)
            canceled.close()
            c.until(queued=2, attempts=1, canceled_waiters=1)
            self.assertEqual(actions(c), ["loadModel", "inference"])
            c.fault("")
            self.assertEqual(FIRST + stream.read(), SSE)
            self.assertEqual(json.loads(c.read(same))["context"], 524288)
            self.assertEqual(json.loads(c.read(other))["context"], 65536)
            c.until(active=0, completed=3, transitions=1, reused=1)
            self.assertEqual(actions(c), ["loadModel", "inference", "inference",
                                          "unloadModel", "loadModel", "inference"])

    def test_active_disconnect_blocks_other_route(self):
        with routed() as c:
            stream = c.hold()
            waiting = c.send("fast")
            c.until(queued=1, attempts=1)
            stream.close()
            c.read(waiting, 503)
            c.until(blocked=True, completed=0, queued=0, active=0, attempts=1)
            c.fault("")
            c.read(c.send("deep"), 503)
            self.assertEqual(actions(c), ["loadModel", "inference"])

    def test_uncertain_switch_blocks_without_replay(self):
        for fault in ("lost-unload", "stuck", "bad-ack", "foreign", "reference",
                      "busy", "queued", "drift", "prediction", "reset"):
            with self.subTest(fault=fault), routed() as c:
                c.read(c.send("deep"))
                c.until(completed=1)
                c.fault(fault)
                c.read(c.send("fast"), 502)
                c.until(blocked=True, attempts=1, transitions=0, active=0)
                expected = ["loadModel", "inference"]
                if fault in ("lost-unload", "stuck", "bad-ack"):
                    expected.append("unloadModel")
                self.assertEqual(actions(c), expected)
                before = c.trace()
                c.fault("")
                c.read(c.send("deep"), 503)
                self.assertEqual(c.trace(), before)

    def test_unverified_load_never_reaches_http(self):
        for fault in ("lost-load", "lost-close", "wrong-id", "wrong-success", "prediction", "drift"):
            with self.subTest(fault=fault), routed() as c:
                c.fault(fault)
                c.read(c.send("deep"), 502)
                c.until(blocked=True, attempts=0, startup=0)
                self.assertEqual(actions(c), ["loadModel"])
                c.read(c.send("fast"), 503)
                self.assertEqual(actions(c), ["loadModel"])

    def test_lost_authority_after_stream_prevents_queued_mutation(self):
        with routed() as c:
            stream = c.hold()
            waiting = c.send("fast")
            c.until(queued=1)
            c.fault("drift")
            self.assertEqual(FIRST + stream.read(), SSE)
            body = json.loads(c.read(waiting, 503))
            self.assertEqual(body["error"]["code"], "modelrelay_blocked")
            self.assertIn("QuiescenceUnverified", body["error"]["message"])
            self.assertIn(
                "load config drift (40 vs 40 fields): changed llm.load.contextLength",
                body["error"]["message"],
            )
            self.assertIn("Next step:", body["error"]["message"])
            m = c.until(blocked=True, active=0, queued=0, completed=0, attempts=1)
            self.assertEqual(m["blocked_reason"], "quiescence_unverified")
            self.assertEqual(
                m.get("blocked_detail"),
                "load config drift (40 vs 40 fields): changed llm.load.contextLength",
            )
            self.assertEqual(actions(c), ["loadModel", "inference"])


if __name__ == "__main__":
    unittest.main()
