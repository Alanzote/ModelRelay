"""Offline checks only. No subprocess, inference, or real server."""
import contextlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import prefill as p


def stream(count=8, completed=True):
    yield b'data: {"content":"DO_NOT_SAVE"}\n'
    if completed:
        timings = dict(prompt_n=count, prompt_ms=40, predicted_n=32, predicted_ms=500)
        yield b"data: " + json.dumps(dict(stop=True, timings=timings)).encode() + b"\n"


class Response(list):
    status = 200


class Offline(unittest.TestCase):
    def test_profiles(self):
        for name, ctx, moe in [("developer", "65536", "17"), ("architect", "524288", "31")]:
            args, template = p.profile(name)
            self.assertTrue(template)
            for flag, value in [("--ctx-size", ctx), ("--n-cpu-moe", moe),
                                ("--ubatch-size", "2560"), ("--fit", "off")]:
                self.assertEqual(args[args.index(flag)+1], value)
            self.assertIn("--offline", args)

    def test_busy_refusal(self):
        with patch.object(p, "ps", return_value="llama-server"), patch.object(p.subprocess, "Popen") as proc:
            with self.assertRaises(p.Problem), p.server({}, {}):
                self.fail()
            proc.assert_not_called()

    def test_wrong_dll(self):
        with patch.object(p, "ps", return_value="wrong/cudart64_12.dll"):
            with self.assertRaises(p.Problem):
                p.verify_modules(1, {"version": "2.89.0", "cuda": 11})

    def test_incomplete_or_cached_cold(self):
        for events in [stream(2), stream(completed=False)]:
            with patch.object(p, "request", return_value=contextlib.nullcontext(Response(events))):
                with self.assertRaises(p.Problem):
                    p.measure(0, "", list(range(8)), False, p.Monitor())

    def test_stop_and_resume(self):
        config = dict(arms=[dict(label="one"), dict(label="two")], sizes=[8], rounds=2)
        self.assertEqual([a["label"] for _, a in p.schedule(config)], ["one", "two", "two", "one"])
        state = {}
        calls = []

        def fake(port, key, path, payload):
            calls.append(payload["cache_prompt"])
            if len(calls) == 3:
                raise KeyboardInterrupt
            return contextlib.nullcontext(Response(stream(64 if payload["cache_prompt"] else 8)))

        with tempfile.TemporaryDirectory() as tmp, patch.object(p, "say"), \
                patch.object(p.Monitor, "watch"), patch.object(p, "tokens", return_value=list(range(72))), \
                patch.object(p, "server", return_value=contextlib.nullcontext((0, "PRIVATE", 2, []))), \
                patch.object(p, "request", side_effect=fake):
            folder = Path(tmp)
            with self.assertRaises(KeyboardInterrupt):
                p.run(folder, config, state)
            self.assertTrue((folder / "1-one-8.json").is_file())
            self.assertFalse((folder / "1-two-8.json").exists())
            p.run(folder, config, state)
            self.assertEqual(len(calls), 9)
            self.assertEqual(state["status"], "complete")
            rows = json.loads((folder / "summary.json").read_bytes())
            self.assertEqual(len(rows), 2)
            for row in rows:
                self.assertEqual(row["pairs"], 2)
                self.assertEqual(row["cold_prompt_tps_median"], 200)
                self.assertEqual(row["warm_evaluated_median"], 64)
            for path in folder.iterdir():
                self.assertNotIn("DO_NOT_SAVE", path.read_text())
                self.assertNotIn("PRIVATE", path.read_text())

    def test_cancellation_reaps_only_child(self):
        arm = dict(version="2.89.0", cuda=11)
        with patch.object(p, "idle"), patch.object(p, "request", side_effect=KeyboardInterrupt), \
                patch.object(p.subprocess, "Popen") as proc, patch.object(p.subprocess, "CREATE_NEW_PROCESS_GROUP", 512, create=True):
            proc.return_value.poll.return_value = None
            with self.assertRaises(KeyboardInterrupt), p.server(arm, dict(profile="developer", flags=[])):
                self.fail()
            proc.return_value.terminate.assert_called_once()
            proc.return_value.wait.assert_called_once()
            cmd = proc.call_args.args[0]
            self.assertIn("--mmproj", cmd)
            self.assertNotIn("--no-mmproj", cmd)

    def test_no_mmproj_flag(self):
        arm = dict(version="2.90.0", cuda=11)
        with patch.object(p, "idle"), patch.object(p, "request", side_effect=KeyboardInterrupt), \
                patch.object(p.subprocess, "Popen") as proc, patch.object(p.subprocess, "CREATE_NEW_PROCESS_GROUP", 512, create=True):
            proc.return_value.poll.return_value = None
            with self.assertRaises(KeyboardInterrupt), p.server(arm, dict(profile="developer", mmproj=False, flags=[])):
                self.fail()
            cmd = proc.call_args.args[0]
            self.assertIn("--no-mmproj", cmd)
            self.assertNotIn("--mmproj", cmd)


if __name__ == "__main__":
    unittest.main()
