"""Black-box diagnostics acceptance. Only our simulation PID and disposable data root."""
import json
import os
from pathlib import Path
import sys
import time
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import diagnostics_env
for _sub in ("fixtures", "desktop"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / _sub))
from operator_cli import serving, command
from simulation import CLI, SSE, installation
from supervised import setup


class Diagnostics(unittest.TestCase):
    def action(self, *args, ok=True):
        result = command("diagnostics", "--run", self.client.run_id, "--json", *args, ok=ok)
        if ok:
            return json.loads(result.stdout)["diagnostics"]

    def wait(self, phase):
        deadline = time.monotonic() + 4
        while True:
            state = self.action("status")
            if state.startswith(phase + " "):
                return state
            if time.monotonic() >= deadline:
                self.fail(state)
            time.sleep(.03)

    def test_supervised_stream(self):
        with setup() as (peer, argv):
            root = argv[2]
            with patch.dict(os.environ, diagnostics_env(root)), serving(root, argv=argv) as client:
                self.client = client
                self.action("start")
                self.wait("recording")
                chunks = [{"reasoning_content": "PRIVATE_REASON"}, {"content": "PRIVATE_TEXT"},
                          {"tool_calls": [{"id": "PRIVATE_ID", "function": {"arguments": "PRIVATE_ARGS"}}]}]
                events = [dict(choices=[dict(delta=delta, finish_reason=None)]) for delta in chunks]
                events.extend([dict(choices=[dict(delta={}, finish_reason="tool_calls")]),
                               dict(choices=[], usage=dict(prompt_tokens=70, completion_tokens=12,
                                                          prompt_tokens_details=dict(cached_tokens=40)),
                                    timings=dict(prompt_per_second=1420, predicted_per_second=20))])
                peer.stream_body = b"".join(b"data: " + json.dumps(e).encode() + b"\r\n\r\n"
                                            for e in events) + b"data: [DONE]\r\n\r\n"
                self.assertEqual(client.read(client.send("fast", stream=True)), peer.stream_body)
                client.until(completed=1, active=0, blocked=False)
                command("stop", "--run", client.run_id)
                source, = (root / "ModelRelay" / "diagnostics-v1").glob("*.jsonl")
                data = source.read_bytes()
                self.assertNotIn(b"PRIVATE", data)
                _, row, footer = map(json.loads, data.splitlines())
                self.assertEqual(footer["summary"]["startup"], 1)
                self.assertEqual(row["engine_prompt_tps"], 1420)
                self.assertEqual(row["engine_generation_tps"], 20)
                self.assertEqual(row["cached_tokens"], 40)
                self.assertEqual(row["completion_tokens"], 12)
                self.assertLessEqual(row["first_reasoning_us"], row["first_text_us"])

    def test_capture(self):
        with installation() as root, patch.dict(os.environ, diagnostics_env(root)),                 serving(root, argv=[CLI, "simulate", root]) as client:
            self.client = client
            folder = root / "ModelRelay" / "diagnostics-v1"
            self.assertEqual(self.action("status"), "off")
            client.read(client.send("fast"))
            client.until(completed=1)
            self.assertFalse(folder.exists())
            folder.parent.write_text("occupied")
            self.action("start")
            self.wait("failed")
            client.read(client.send("fast"))
            client.until(completed=2)
            folder.parent.unlink()
            self.action("start", "standard")
            self.wait("recording")
            self.action("start", ok=False)
            self.action("export", ok=False)
            secret = "SENTINEL_DIAG_7"
            for i, route in enumerate(["deep", "deep", "fast"]):
                body = client.read(client.send(route, messages=[dict(content=secret), dict(arguments=secret)],
                                               stream=True, api_key=secret))
                self.assertEqual(body, SSE)
                client.until(completed=i+3)
            self.action("stop")
            self.wait("stopped")
            source, = folder.glob("*.jsonl")
            data = source.read_bytes()
            for forbidden in [secret, "call_7", "api_key", "arguments", "synthetic/small", "deep"]:
                self.assertNotIn(forbidden.encode(), data)
            header, *rows, footer = map(json.loads, data.splitlines())
            self.assertFalse(header["detailed"])
            self.assertEqual([r["lifecycle"] for r in rows], ["transition", "reuse", "transition"])
            self.assertEqual([r["context"] for r in rows], [8192, 8192, 4096])
            for row in rows:
                self.assertEqual(row["messages"], 2)
                self.assertEqual(row["outcome"], "completed")
                self.assertIsNone(row["engine_prompt_tps"])
                self.assertLessEqual(row["sent_us"], row["first_frame_us"])
                self.assertLessEqual(row["last_frame_us"], row["end_us"])
            self.assertEqual(footer["summary"]["samples"], 0)
            self.assertEqual(footer["summary"]["transition"], 2)
            self.action("export")
            self.wait("exported")
            exported = source.with_suffix(".export.jsonl")
            self.assertEqual(exported.read_bytes(), data)
            report = json.loads(command("diagnostics", "report", str(exported), "--json").stdout)
            self.assertTrue(report["sealed"])
            self.assertEqual(report["requests"], 3)
            self.assertEqual(report["completed"], 3)
            self.assertEqual(report["lifecycle"]["transition"], 2)
            self.assertEqual(report["lifecycle"]["reuse"], 1)
            self.assertEqual(report["lifecycle"]["short_residency_switches"], 1)
            text = command("diagnostics", "report", str(exported)).stdout.decode()
            self.assertIn("Diagnostics report | schema 1", text)
            self.assertIn("Requests: 3 total (3 completed", text)
            for _ in range(9):
                self.action("start")
                self.wait("recording")
                self.action("stop")
                self.wait("stopped")
            self.assertEqual(len(list(folder.glob("session-?.jsonl"))), 8)
            client.read(client.send("fast"))
            client.until(completed=6)
            command("stop", "--run", client.run_id)


if __name__ == "__main__":
    unittest.main()
