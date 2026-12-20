"""Isolated HTTP peers only. Never contacts installed services."""
import contextlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import chat_compare as c


class Peer(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        data = {"/metrics": self.server.lab.m, "/health": {"mode": "operator"},
                "/v1/models": {"data": [{"id": k} for k in c.CONTEXT]}}[self.path]
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_POST(self):
        lab = self.server.lab
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        lab.assertEqual(self.path, "/v1/chat/completions")
        lab.assertTrue(body["stream_options"]["include_usage"])
        lab.calls.append((self.server.route, body))
        m = lab.m
        if self.server.route == "relay":
            profile = body["model"]
            if m["last_loaded_profile"] != profile:
                m["transitions" if m["startup"] else "startup"] += 1
                idx = str(1 + m["transitions"])
                lab.current = dict(id="mr-"+"a"*48+"-"+idx, ref="PRIVATE"+idx,
                                   context=c.CONTEXT[profile])
                m["last_loaded_profile"] = profile
            else:
                m["reused"] += 1
            for k in ("admitted", "completed", "attempts"):
                m[k] += 1
            m["prepare_us"] += 3000
        else:
            lab.assertEqual(body["model"], lab.current["id"])
            if lab.fault == "drift":
                lab.current = dict(lab.current, ref="other")
            if lab.fault == "race":
                m["attempts"] += 1
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event in [{"choices": [{"delta": {"role": "assistant"}}]},
                      {"choices": [{"delta": {"reasoning_content": "SECRET"}}]},
                      {"choices": [{"delta": {}, "finish_reason": "length"}]},
                      {"choices": [], "usage": {"prompt_tokens": 4096, "completion_tokens": 32}}]:
            self.wfile.write(b"data: " + json.dumps(event).encode() + b"\n\n")
        if lab.fault != "disconnect":
            self.wfile.write(b"data: [DONE]\n\n")


class Offline(unittest.TestCase):
    def setUp(self):
        self.current = self.fault = None
        self.calls = []
        self.m = dict.fromkeys(c.COUNTERS+c.TIMES, 0)
        self.m.update(phase="idle", last_loaded_profile=None, active=0, queued=0,
                      blocked=False, draining=False, startup_resident=False, pre_admission_rejections={})
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.folder = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        ports = {}
        for route in ("direct", "relay"):
            srv = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Peer))
            srv.lab, srv.route = self, route
            ports[route] = srv.server_port
            threading.Thread(target=srv.serve_forever, args=(.02,), daemon=True).start()
            stack.callback(srv.shutdown)
        stack.enter_context(patch.object(c, "PORT", ports))
        stack.enter_context(patch.object(c, "resident", side_effect=lambda: self.current))
        stack.enter_context(patch.object(c, "engine", return_value=dict(version="fixture", cuda=11)))
        stack.enter_context(patch.object(c.Monitor, "watch"))
        stack.enter_context(patch.object(c, "say"))

    def execute(self):
        c.run(self.folder, list(c.schedule(list(c.CONTEXT), [4], 2)), {})

    def test_both(self):
        self.execute()
        self.assertEqual(len(self.calls), 18)
        self.assertEqual(self.m["transitions"], 1)
        self.assertEqual([r for r, _ in self.calls[1:9:2]], ["direct", "relay", "relay", "direct"])
        for i in (1, 3, 5, 7):
            self.assertEqual(self.calls[i], self.calls[i+1])
        self.assertNotEqual(self.calls[1][1]["messages"][0], self.calls[3][1]["messages"][0])
        self.assertEqual(self.calls[1][1]["messages"][1], self.calls[3][1]["messages"][1])
        rows = json.loads((self.folder / "summary.json").read_bytes())
        self.assertEqual(len(rows), 4)
        for row in rows:
            self.assertEqual(row["pairs"], 2)
            self.assertEqual(row["relay_prepare_ms"], 3)
        for f in self.folder.iterdir():
            self.assertNotRegex(f.read_text(), "SECRET|PRIVATE|int item|mr-aaaa")

    def test_foreign(self):
        self.current = {"ref": "external"}
        with self.assertRaises(c.Problem):
            self.execute()
        self.assertFalse(self.calls)

    def test_disconnect(self):
        self.fault = "disconnect"
        with self.assertRaises(c.Problem):
            self.execute()
        self.assertEqual(len(self.calls), 1)

    def test_changed_instance(self):
        self.fault = "drift"
        with self.assertRaises(c.Problem):
            self.execute()
        self.assertEqual(len(self.calls), 2)

    def test_concurrent_client(self):
        self.fault = "race"
        with self.assertRaises(c.Problem):
            self.execute()
        self.assertEqual(len(self.calls), 2)

    def test_blocked(self):
        self.m["blocked"] = True
        with self.assertRaises(c.Problem):
            self.execute()
        self.assertFalse(self.calls)


if __name__ == "__main__":
    unittest.main()
