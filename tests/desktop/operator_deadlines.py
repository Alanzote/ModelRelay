"""Operator timing regression using a private copy with isolated controls and scaled wall-clock values."""
import http.client
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

for _sub in ("fixtures", "offline"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / _sub))
import supervised
from isolated_controls import copy_operator_sources, isolate_control
from live_cli import package, started, invoke
from supervised_peer import EVENTS


def scaled_binary(root):
    copy_operator_sources(root)
    isolate_control(root)
    source = root / "crates/modelrelay-core/src/proxy.rs"
    text, marker, tests = source.read_text(encoding="utf8").partition("#[cfg(test)]\nmod deadline_tests")
    assert marker, "missing deadline_tests section"
    # Fail on policy changes. No run-time timeout override in the shipped binary.
    for seconds, millis, expected_count in (
        ("30 * 60", 2000, 1),
        ("300", 900, 1),
        ("600", 1300, 1),
        ("120", 600, 1),
        ("3600", 3500, 2),
    ):
        token = f"Duration::from_secs({seconds})"
        assert text.count(token) == expected_count, (token, text.count(token))
        text = text.replace(token, f"Duration::from_millis({millis})")
    source.write_bytes((text + marker + tests).encode())
    target = Path("target/deadline-acceptance").resolve()
    subprocess.run(["cargo", "build", "--locked", "--offline", "--bin", "modelrelay",
                    "--manifest-path", root / "Cargo.toml", "--target-dir", target],
                   check=True, timeout=180)
    return target / "debug/modelrelay.exe"


def schedule(peer, chunks):
    peer.response_chunks = chunks
    peer.stream_body = b"".join(data for _, data in chunks)
    return peer.stream_body


FIRST, REST = EVENTS.split(b"\n\n", 1)
FIRST += b"\n\n"


class Deadlines(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory(dir="local") as tmp:
            cli = scaled_binary(Path(tmp))
        override = patch.object(supervised, "CLI", cli)
        override.start()
        cls.addClassCleanup(override.stop)

    def test_fifo_time_does_not_consume_first_response(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            schedule(peer, [(.9, EVENTS)])
            a = c.send("deep", stream=True)
            c.until(attempts=1)
            b = c.send("deep", stream=True)
            c.until(queued=1)
            self.assertEqual(c.read(a), EVENTS)
            self.assertEqual(c.read(b), EVENTS)
            c.until(completed=2, blocked=False, failed=0, reused=1)
            invoke(cli, "stop", success=True)

    def test_expired_waiter_never_reaches_backend_and_progress_renews_idle(self):
        with package() as (peer, cli, _), started(cli) as (c, _):
            expected = schedule(peer, [(.25, FIRST)] * 10 + [(0, REST)])
            a = c.send("deep", stream=True)
            c.until(attempts=1)
            b = c.send("fast")
            c.until(queued=1)
            self.assertEqual(json.loads(c.read(b, 504))["error"]["code"], "queue_timeout")
            self.assertEqual(c.read(a), expected)
            m = c.until(completed=1, failed=0, blocked=False, queued=0, admitted=1)
            self.assertEqual(m["pre_admission_rejections"]["queue_timeout"], 1)
            self.assertEqual(peer.calls.count("inference"), 1)
            peer.response_chunks = None
            c.read(c.send("deep"))
            c.until(completed=2, reused=1)
            invoke(cli, "stop", success=True)

    def blocked(self, reason, chunks, load_delay=0):
        with package() as (peer, cli, _), started(cli) as (c, _):
            peer.load_delay = load_delay
            schedule(peer, chunks)
            conn = c.send("deep", stream=True)
            with self.assertRaises((http.client.IncompleteRead, http.client.RemoteDisconnected,
                                    ConnectionResetError, ConnectionAbortedError)):
                c.read(conn)
            m = c.until(active=0, blocked=True, failed=1)
            row = json.loads(invoke(cli, "status", "--json", success=True))
            self.assertEqual(m["blocked_reason"], reason)
            self.assertEqual(row["blocked_reason"], reason)
            c.read(c.send("fast"), 503)
            self.assertEqual(peer.calls.count("inference"), 0 if load_delay else 1)
            invoke(cli, "stop", "--run", c.run_id)
            self.assertNotIn("unloadModel", peer.calls)

    def test_preparation(self):
        self.blocked("preparation_timeout", [(0, EVENTS)], 1.4)

    def test_comments_do_not_start_stream(self):
        self.blocked("first_body_timeout", [(.25, b": ping\n\n")] * 7 + [(0, EVENTS)])

    def test_comments_do_not_extend_stream(self):
        self.blocked("inactivity_timeout", [(0, FIRST)] + [(.25, b": ping\n\n")] * 4 + [(0, REST)])

    def test_absolute_limit_even_during_progress(self):
        self.blocked("absolute_inference_timeout", [(.25, FIRST)] * 16 + [(0, REST)])


if __name__ == "__main__":
    unittest.main()
