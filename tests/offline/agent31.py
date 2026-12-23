"""Black-box v3.1 assignment and capacity checks using disposable Git roots."""
import json
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import subprocess
import threading
import unittest
from unittest.mock import patch
import zipfile

import agent3

V31 = "3240a8e1d6d718a8fb095456709aaab456acce2710d49051cbba6df0e0f79d99"
ALPHA6 = "10e046f8d886a2bafd452d5598afeb1def8671c1c099478c2745fc8bdd09514b"


class Assignments(unittest.TestCase):
    setUp = agent3.Contract.setUp
    git = agent3.Contract.git
    write = agent3.Contract.write
    file = agent3.Contract.file
    call = agent3.Contract.call
    approval = agent3.Contract.approval

    def reader(self, index):
        return dict(self.task, id=f"T{index}", objective="Inspect renderer", readOnly=True,
                    needs=[], operations=[], workspaces=[])

    def start(self, *tasks):
        self.call("plan", self.file(dict(self.plan, tasks=tasks)))
        return self.reserve()

    def reserve(self, ok=True):
        a = self.call("activate-next", "B", "--max-slots", "2", ok=ok)
        if ok:
            self.assertEqual(a["skillHash"], V31)
        return a

    def submit(self, a, ok=True):
        ref = a["assignment"]
        return self.call("submit", ref, self.file(dict(self.result, assignment=ref)), ok=ok)

    def settle(self, a, permit=None, ok=True):
        ref = a["assignment"]
        return self.call("settle", ref, "--permit", permit or a["permit"], "--hash", a["skillHash"],
                         "--native", "n" + ref[-1], "--child", "c" + ref[-1], ok=ok)

    def test_alpha_snapshot(self):
        # Exercise the actual pre-upgrade writer, including its checksum and permit format.
        archive = self.base / "alpha.zip"
        subprocess.run(["git", "archive", "-o", archive, "a76e137", "Cargo.lock", "Cargo.toml",
                        "src", "contracts", "integrations/verifier", "plugins/windows-monitor"],
                       check=True)
        old = self.base / "alpha"
        with zipfile.ZipFile(archive) as z:
            z.extractall(old)
        subprocess.run(["cargo", "build", "--locked", "--offline", "--quiet", "-p",
                        "modelrelay-verify", "--bin", "modelrelay-agent"], cwd=old, check=True)
        with patch.object(agent3, "CLI", old / "target/debug" / agent3.CLI.name):
            self.call("plan", self.file(self.plan))
            a = self.call("activate-next", "B")
        self.assertEqual(a["skillHash"], ALPHA6)
        self.assertEqual(self.call("resume", "B.T1")["state"], "active")
        self.write("src", "updated")
        self.submit(a)
        self.assertEqual(self.settle(a)["state"], "verified")

    def test_read_only_grants(self):
        for field in ("operations", "needs", "workspaces"):
            task = self.reader(1)
            task[field] = self.task[field]
            self.call("plan", self.file(dict(self.plan, tasks=[task])), ok=False)

    def test_no_slot_escalation(self):
        self.call("plan", self.file(dict(self.plan, tasks=[self.reader(1), self.reader(2)])))
        self.call("activate-next", "B", "--max-slots", "1")
        self.reserve(ok=False)

    def test_reverted_write(self):
        a = self.start(self.reader(1), self.reader(2))
        self.reserve()
        self.write("src", "transient")
        self.write("src", "initial")
        self.submit(a, ok=False)
        self.assertEqual(self.call("status", "B")["state"], "blocked")

    def test_serial_writers(self):
        other = dict(self.task, id="T2")
        rejected = self.call("plan", self.file(dict(self.plan, tasks=[self.task, other])), ok=False)
        self.assertEqual(rejected["code"], "undeclared_overlap")
        other.update(operations=[dict(path="second", op="create")], needs=["second"], workspaces=[])
        a = self.start(self.task, other)
        self.assertFalse(a["canPair"])
        self.reserve(ok=False)
        self.write("src", "first")
        self.submit(a)
        self.reserve(ok=False)
        self.settle(a)
        self.assertEqual(self.reserve()["assignment"], "B.T2")

    def test_dependency(self):
        a = self.start(self.reader(1), dict(self.reader(2), dependencies=[["T1", "verified"]]))
        self.assertFalse(a["canPair"])
        self.reserve(ok=False)
        self.submit(a)
        self.settle(a)
        self.assertEqual(self.reserve()["assignment"], "B.T2")

    def test_reader_pair(self):
        a = self.start(self.reader(1), self.reader(2), self.reader(3))
        self.assertTrue(a["canPair"])
        self.call("activate-next", "B", ok=False)
        self.call("activate-next", "B", "--max-slots", "3", ok=False)
        b = self.reserve()
        self.assertNotEqual(a["permit"], b["permit"])
        self.reserve(ok=False)
        status = self.call("status", "B")
        self.assertEqual(len(status["activeAssignments"]), 2)
        for worker in (a, b):
            self.assertIn("readOnly", worker["dispatch"]["brief"])
            for view in (status, self.call("review", "B"), self.call("task", worker["assignment"])):
                self.assertNotIn(worker["permit"], json.dumps(view))
            self.submit(worker)
        self.settle(b, permit=a["permit"], ok=False)
        self.settle(b)
        self.settle(b, ok=False)
        self.assertEqual(self.call("status", "B")["activeAssignments"][0]["assignment"], "B.T1")
        self.settle(a)
        c = self.reserve()
        self.submit(c)
        self.assertEqual(self.settle(c)["state"], "verified")
        self.assertEqual(self.call("accept", "B", self.approval())["state"], "accepted")

    def test_mixed(self):
        writer = self.start(self.task, self.reader(2))
        reader = self.reserve()
        self.submit(reader)
        self.settle(reader)
        self.write("src", "updated")
        self.submit(writer)
        self.assertEqual(self.settle(writer)["state"], "verified")

    def drift(self, path):
        self.start(self.task, self.reader(2))
        b = self.reserve()
        self.write(path, "drift")
        failure = self.submit(b, ok=False)
        self.assertIn("read_only_drift", [f["code"] for f in failure["findings"]])
        self.assertEqual(self.call("status", "B")["state"], "blocked")

    def test_tracked(self):
        self.drift("src")

    def test_untracked(self):
        self.drift("unexpected")

    def test_ignored(self):
        self.drift("build/cache")

    def test_late_edit(self):
        a = self.start(self.reader(1), self.reader(2))
        self.reserve()
        self.submit(a)
        self.write("build/late", "drift")
        self.settle(a, ok=False)
        self.assertEqual(self.call("status", "B")["state"], "blocked")

    def test_capacity(self):
        requests = []
        route = dict(profile="fast", context=131072, output_cap=8192, max_parallel=2,
                     unified_kv_cache=True, switch_grace_ms=0)
        payload = dict(blocked=False, draining=False,
                       capacity=dict(max_resident_profiles=1, routes=dict(developer=route),
                                     resident_profile=None, active=0, peak_active=0,
                                     reserved_kv_tokens=0, queued=0))

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                requests.append(self.path)
                body = json.dumps(payload).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        with HTTPServer(("127.0.0.1", 0), Handler) as server:
            url = f"http://127.0.0.1:{server.server_port}"
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                info = self.call("capacity", "--url", url)
                self.assertTrue(info["verified"])
                self.assertEqual(info["maxConcurrentInference"], 2)
                self.assertEqual(info["maxConcurrentWriters"], 1)
                self.assertEqual(info["recommendedParallelTasks"], 2)
                self.assertEqual(info["sharedContextTokens"], route["context"])
                self.assertTrue(info["unifiedKvCache"])
                self.assertEqual(info["roleRoutes"]["coordinator"], "modelrelay/developer")
                self.assertEqual(info["roleRoutes"]["research"]["coordinator"], "modelrelay/architect")
                payload["blocked"] = True
                self.assertEqual(self.call("capacity", "--url", url)["maxConcurrentInference"], 1)
                payload["blocked"] = False
                route["unified_kv_cache"] = False
                self.assertFalse(self.call("capacity", "--url", url)["verified"])
                self.assertEqual(requests, ["/status"] * 3)
            finally:
                server.shutdown()
                thread.join()
        fallback = self.call("capacity", "--url", url)
        self.assertFalse(fallback["verified"])
        self.assertEqual(fallback["maxConcurrentInference"], 1)
        self.assertEqual(fallback["roleRoutes"]["coordinator"], "modelrelay/developer")
        help_doc = self.call("help")
        self.assertIn("modelrelay/developer", help_doc["coordinator"])


if __name__ == "__main__":
    unittest.main()
