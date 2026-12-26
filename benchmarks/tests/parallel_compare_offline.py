"""Offline parallel prediction tests. No model or external process."""
import contextlib
import json
from itertools import count
from pathlib import Path
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import parallel_compare as bench

p = bench.p


def config():
    base = dict(flags=p.profile("developer")[0], sizes=[], arms=[{}], rounds=1)
    args = SimpleNamespace(contexts=[64, 96, 128], layers=[17], rounds=1, output=256, suite="quick")
    with patch.object(p, "plan", return_value=base):
        return bench.plan(args)


class Offline(unittest.TestCase):
    def test_matrix(self):
        cfg = config()
        self.assertEqual(sum(len(t[3]) for t in bench.schedule(cfg)), 30)
        cfg.update(rounds=2, suite="full")
        tasks = list(bench.schedule(cfg))
        self.assertEqual([x[1:4] for x in tasks if x[0] == 1],
                         [x[1:4] for x in reversed(tasks) if x[0] == 2])
        self.assertTrue(any(s == [120] and a["slots"] == 2 for _, a, _, s, _ in tasks))
        for _, a, _, sizes, _ in tasks:
            self.assertLess(sum(sizes)+len(sizes), a["context"])
            flags = a["flags"]
            self.assertIn("--kv-unified", flags)
            self.assertEqual(int(flags[flags.index("--parallel")+1]), a["slots"])
            self.assertEqual(int(flags[flags.index("--ctx-size")+1]), a["context"]*1024)

    def test_two_clients_and_wall_time(self):
        barrier = threading.Barrier(2, timeout=3)

        def measure(port, key, ids, warm, monitor, output, precise):
            self.assertFalse(warm)
            barrier.wait()
            return dict(start_s=1, first_s=2, wall_ms=3000 if ids[0] else 2000)

        with patch.object(p, "measure", side_effect=measure):
            result = bench.trial(0, "", [[0]*1024, [1]*1024], p.Monitor(), "together", [1, 1], 300)
        self.assertEqual(result["makespan_s"], 3)
        self.assertEqual(result["output_per_wall_s"], 200)
        self.assertEqual(result["output_overlap_s"], 1)

    def test_paired_summary(self):
        cfg = config()
        cfg.update(rounds=2)
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            for r, a, mode, sizes, name in bench.schedule(cfg):
                if a["context"] != 64 or mode == "single" or (mode == "serial" and r == 2):
                    continue
                seconds = (10 if a["slots"] == 1 else 12) if mode == "serial" else 6
                req = dict(ttft_ms=30, prompt_tps=100, predicted_tps=60)
                p.save(folder/(name+".json"), dict(case=name, sizes_k=sizes, mode=mode, requests=[req]*2,
                       gpu=[], makespan_s=seconds, output_per_wall_s=10, output_overlap_s=0))
            row = bench.report(folder, cfg)[-1]
            self.assertEqual(row["runs"], 2)
            self.assertEqual(row["paired_runs"], 1)
            self.assertEqual(row["speedup"], 2)
            self.assertEqual(row["vs_64k_serial"], 1.667)
            self.assertTrue((folder/"summary.csv").is_file())

    def test_stream_validation_and_resume(self):
        cfg = config()
        cfg["profiles"] = cfg["profiles"][:1]
        state, calls = {}, []

        class Response(list):
            status = 200

        def request(port, key, path, payload):
            calls.append(payload["n_predict"])
            timing = dict(prompt_n=len(payload["prompt"]), predicted_n=256, prompt_ms=20, predicted_ms=50)
            event = dict(content="PRIVATE", stop=True, timings=timing, truncated=len(calls) == 3)
            return contextlib.nullcontext(Response([b"data: " + json.dumps(event).encode()]))

        with (
                tempfile.TemporaryDirectory() as tmp,
                patch.object(p, "say"),
                patch.object(p.Monitor, "watch"),
                patch.object(p, "CLOCK", side_effect=count(0, 0.01)),
                patch.object(bench, "inputs", return_value=[[0]*16384, [1]*16384]),
                patch.object(p, "server", return_value=contextlib.nullcontext((0, "SECRET", 1, []))),
                patch.object(p, "request", side_effect=request)
        ):
            folder = Path(tmp)
            with self.assertRaisesRegex(p.Problem, "Truncated"):
                bench.run(folder, cfg, state)
            self.assertFalse(list(folder.glob("*-serial-*.json")))
            bench.run(folder, cfg, state)
            self.assertEqual(calls, [256]*7)
            self.assertEqual(state["status"], "complete")
            for f in folder.iterdir():
                self.assertNotRegex(f.read_text(), "SECRET|PRIVATE")


    def test_history_capacity_and_extended_outputs(self):
        cfg = config()
        cfg.update(suite="pilot project", output=None)
        tasks = list(bench.schedule(cfg))
        self.assertEqual(len(tasks), 30)
        for _, profile, mode, sizes, _ in tasks:
            steps = list(bench.histories(sizes))
            self.assertEqual(len(steps), 12)
            self.assertEqual(sum(t[3] for t in steps), 13696)
            self.assertLess(sum(max(n+o for j, _, n, o, _ in steps if i == j)
                                for i in (0, 1)), profile["context"]*1024)
        cfg.update(history_k=16)
        self.assertEqual(len(list(bench.schedule(cfg))), 18)
        cfg.update(suite="full", output=4096)
        for _, profile, _, sizes, _ in bench.schedule(cfg):
            self.assertLess(sum(sizes)+4*len(sizes), profile["context"])

    def test_history_modes_and_recovery(self):
        cfg = config()
        cfg.update(suite="pilot project", output=None, profiles=cfg["profiles"][:1])
        calls = []
        clock = count()
        failure = [True]

        def fake(port, key, ids, warm, monitor, output, precise):
            if len(calls) == 4 and failure and failure.pop():
                raise p.Problem("interrupted")
            calls.append((ids[0], len(ids), warm, output))
            return dict(start_s=next(clock), first_s=len(calls)-.9, wall_ms=600,
                        input_tokens=len(ids), reused=len(ids)-100 if warm else 0,
                        evaluated=100 if warm else len(ids), ttft_ms=100)

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(p, "say"),
            patch.object(p.Monitor, "watch"),
            patch.object(bench, "inputs", return_value=[[0]*32000, [1]*32000]),
            patch.object(p, "server", side_effect=lambda *a: contextlib.nullcontext((0, "", 1, []))),
            patch.object(p, "measure", side_effect=fake),
            patch.object(bench, "threading", Event=lambda: SimpleNamespace(
                wait=lambda delay: False, is_set=lambda: False, set=lambda: None))
        ):
            folder = Path(tmp)
            state = {}
            with self.assertRaisesRegex(p.Problem, "interrupted"):
                bench.run(folder, cfg, state)
            self.assertFalse(list(folder.glob("*-serial-*.json")))
            bench.run(folder, cfg, state)
            self.assertEqual(len(calls), 40)
            self.assertEqual(calls[0], calls[4])
            self.assertEqual([c[0] for c in calls[16:28]], [0, 1]*6)
            for i in (4, 16, 28):
                for client in range(2):
                    turns = [c for c in calls[i:i+12] if c[0] == client]
                    self.assertEqual([t[2] for t in turns], [False]+[True]*5)
                    self.assertTrue(all(a[1]+a[3] < b[1] for a,b in zip(turns, turns[1:])))
            summary = bench.report(folder, cfg)
            self.assertEqual(len(summary), 3)
            self.assertEqual(summary[1]["followup_evaluated"], 1000)
            self.assertEqual(summary[2]["paired_runs"], 1)
            with patch.object(p, "server") as server:
                bench.run(folder, cfg, state)
                server.assert_not_called()

    def test_preview_never_starts_server(self):
        cfg = config()
        with (
                patch.object(sys, "argv", ["parallel_compare"]),
                patch.object(p, "say"),
                patch.object(bench, "plan", return_value=cfg),
                patch.object(p, "server") as server
        ):
            self.assertEqual(bench.main(), 0)
            server.assert_not_called()

    def test_extended_sweep_flags_and_labels(self):
        base = dict(flags=p.profile("developer")[0], sizes=[], arms=[{}], rounds=1)
        args = SimpleNamespace(
            contexts=[128, 192],
            slots=[2],
            layers=[19],
            load_modes=["mmap+mlock", "none"],
            threads=[8, 12],
            mmproj=["on", "off"],
            mtp=["off", "on"],
            draft_max=2,
            runtime=("2.90.0", 11),
            rounds=1,
            output=512,
            suite="quick",
        )
        with patch.object(p, "plan", return_value=base) as plan_mock:
            cfg = bench.plan(args)
        plan_mock.assert_called_once_with("developer", 1, runtimes=[("2.90.0", 11)])
        # 2 contexts * 1 slot * 1 layer * 2 load_modes * 2 threads * 2 mmproj * 2 mtp = 32 profiles
        self.assertEqual(len(cfg["profiles"]), 32)
        labels = [pr["label"] for pr in cfg["profiles"]]
        self.assertEqual(len(labels), len(set(labels)))
        tuned = next(
            pr for pr in cfg["profiles"]
            if pr["context"] == 192 and pr["load_mode"] == "none"
            and pr["threads"] == 12 and not pr["mmproj"] and pr["mtp"]
        )
        self.assertEqual(tuned["label"], "192k-p2-cpu19-lm-none-t12-nommproj-mtp2")
        flags = tuned["flags"]
        self.assertEqual(flags[flags.index("--ctx-size") + 1], str(192 * 1024))
        self.assertEqual(flags[flags.index("--parallel") + 1], "2")
        self.assertEqual(flags[flags.index("--n-cpu-moe") + 1], "19")
        self.assertEqual(flags[flags.index("--load-mode") + 1], "none")
        self.assertEqual(flags[flags.index("--threads") + 1], "12")
        self.assertEqual(flags[flags.index("--spec-type") + 1], "draft-mtp")
        self.assertEqual(flags[flags.index("--spec-draft-n-max") + 1], "2")

        baseline = next(
            pr for pr in cfg["profiles"]
            if pr["context"] == 128 and pr["load_mode"] == "mmap+mlock"
            and pr["threads"] == 8 and pr["mmproj"] and not pr["mtp"]
        )
        self.assertNotIn("--spec-type", baseline["flags"])
        self.assertEqual(bench.parse_runtime("2.90.0:12"), ("2.90.0", 12))
        with self.assertRaises(bench.argparse.ArgumentTypeError):
            bench.parse_runtime("invalid")

    def test_single_suite_architect_512k(self):
        base = dict(flags=p.profile("developer")[0], sizes=[], arms=[{}], rounds=1)
        args = SimpleNamespace(
            contexts=[512],
            slots=[1],
            layers=[23, 31],
            load_modes=["none"],
            threads=[8],
            mmproj=["on"],
            mtp=["on"],
            draft_max=3,
            runtime=("2.90.0", 11),
            rounds=1,
            output=1024,
            suite="single",
        )
        with patch.object(p, "plan", return_value=base):
            cfg = bench.plan(args)
        tasks = list(bench.schedule(cfg))
        self.assertEqual(len(tasks), 4)
        self.assertEqual([(t[1]["label"], t[2], t[3]) for t in tasks], [
            ("512k-p1-cpu23-lm-none-mtp3", "single", [16]),
            ("512k-p1-cpu23-lm-none-mtp3", "single", [64]),
            ("512k-p1-cpu31-lm-none-mtp3", "single", [16]),
            ("512k-p1-cpu31-lm-none-mtp3", "single", [64]),
        ])


if __name__ == "__main__":
    unittest.main()
