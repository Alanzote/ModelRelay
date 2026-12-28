"""Cold catalog and 19/41 profile gates, using only the disposable native peer."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "fixtures"))
from supervised import setup, running, reject
from supervised_peer import parallel_profile, EVENTS


def preset(peer, argv, layers):
    path = argv[2] / "relay.json"
    config = json.loads(path.read_bytes())
    peer.parallel = True
    peer.layers = layers
    config["profiles"][1] = parallel_profile(layers)
    path.write_bytes(json.dumps(config).encode())
    argv[3] = hashlib.sha256(path.read_bytes()).hexdigest()


class Readiness(unittest.TestCase):
    def test_late_index_then_immediate_prediction(self):
        with setup() as (peer, argv):
            preset(peer, argv, 19)
            ready = peer.catalog
            peer.catalog = lambda: ready() if peer.catalog_queries >= 3 else []
            with running(argv) as c:
                self.assertEqual((peer.sessions, peer.catalog_sessions, peer.catalog_queries), (1, 1, 3))
                self.assertEqual(c.get()["attempts"], 0)
                self.assertNotIn("loadModel", peer.calls)
                self.assertEqual(c.read(c.send("fast", stream=True)), EVENTS)
                c.until(active=0, completed=1, blocked=False)
                self.assertEqual(peer.calls.count("loadModel"), 1)

    def test_missing_never_admits(self):
        with setup() as (peer, argv):
            argv[5] = "2"
            peer.catalog = lambda: [dict(type="llm", modelKey="other", deviceIdentifier=None)]
            result = subprocess.run(argv, timeout=6, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(result.stdout)
            self.assertIn(
                b"configured model not found in LM Studio catalog (check LM Studio and relay.json)",
                result.stderr,
            )
            for secret in (b"synthetic/model", b"other"):
                self.assertNotIn(secret, result.stderr)
            self.assertGreater(peer.catalog_queries, 1)
            self.assertEqual(peer.calls, [])

    def test_uncertain_catalog_immediately_rejected(self):
        expected = {
            "None": b"invalid LM Studio catalog response (check LM Studio)",
            "[{}]": b"invalid LM Studio catalog response (check LM Studio)",
            "duplicate": b"multiple matching models in LM Studio catalog (check LM Studio and relay.json)",
            "remote": b"configured model in LM Studio catalog is not local (check LM Studio and relay.json)",
            "embedding": b"configured model in LM Studio catalog is not an LLM (check LM Studio and relay.json)",
        }
        for bad in (None, [{}], "duplicate", "remote", "embedding"):
            with self.subTest(bad=bad), setup() as (peer, argv):
                model, = peer.catalog()
                data = {"duplicate": [model, model], "remote": [dict(model, deviceIdentifier="other")],
                        "embedding": [dict(model, type="embedding")]}.get(str(bad), bad)
                peer.catalog = lambda: data
                proc = subprocess.run(argv, timeout=7, capture_output=True)
                self.assertNotEqual(proc.returncode, 0)
                self.assertFalse(proc.stdout)
                self.assertIn(b"blocked", proc.stderr)
                self.assertIn(expected[str(bad)], proc.stderr)
                for secret in (b"synthetic/model", b"other"):
                    self.assertNotIn(secret, proc.stderr)
                self.assertEqual(peer.catalog_queries, 1)
                self.assertEqual(peer.calls, [])

    def test_invalid_structural_split_rejected_before_contact(self):
        with setup() as (peer, argv):
            preset(peer, argv, 42)
            reject(argv)
            self.assertEqual((peer.catalog_queries, peer.sessions), (0, 0))


if __name__ == "__main__":
    unittest.main()
