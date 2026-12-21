"""Compare Developer context and prediction slots on the isolated local engine."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from itertools import groupby
import csv
import datetime
import json
from pathlib import Path
from statistics import median
import threading

import prefill as p

OUT = p.ROOT / "local/parallel"
K = 1024


def cases(context, suite):
    # Leave space for both completions even at the smallest allocation.
    yield "single", [16]
    pairs = [(16, 16)]
    if suite == "full":
        pairs += [(8, 8), (30, 30), (32, 32), (48, 48), (80, 16)]
        yield "single", [context - 8]
    for a, b in pairs:
        if a + b + 2 < context:
            yield "serial", [a, b]
            yield "together", [a, b]


def plan(args):
    config = p.plan("developer", args.rounds, runtimes=[("2.89.0", 11)])
    base = config.pop("flags")
    config.pop("sizes")
    profiles = []
    for ctx in dict.fromkeys(args.contexts):
        for slots in (1, 2):
            # Keep the historical baseline even in a higher-offload sweep.
            for layers in dict.fromkeys(([17] if ctx == 64 else []) + args.layers):
                flags = base.copy()
                for flag, value in [("--ctx-size", ctx*K), ("--parallel", slots),
                                    ("--n-cpu-moe", layers)]:
                    flags[flags.index(flag)+1] = str(value)
                profiles.append(dict(profile="developer", label=f"{ctx}k-p{slots}-cpu{layers}", context=ctx,
                                     slots=slots, layers=layers, flags=flags))
    config.update(harness=p.digest(Path(__file__).read_bytes()), profiles=profiles,
                  suite=args.suite, output=args.output)
    return config


def inputs(port, key):
    banks = []
    for j, size in enumerate((120, 48)):
        text = "".join(f"series{j}_item_{i} = ({i*37+j}, {i%257}, {(i*101)%7919})\n"
                       for i in range(8500))
        with p.request(port, key, "/tokenize", dict(content=text, add_special=True)) as resp:
            p.check(resp.status == 200, f"Tokenizer HTTP {resp.status}")
            ids = json.load(resp)["tokens"][:size*K]
        p.check(len(ids) == size*K and all(type(x) is int for x in ids), "Bad token bank")
        banks.append(ids)
    p.check(banks[0][:K] != banks[1][:K], "Identical input prefixes")
    return banks


def trial(port, key, banks, monitor, mode, sizes, output):
    prompts = [banks[i][:n*K] for i, n in enumerate(sizes)]
    barrier = threading.Barrier(2, timeout=15) if mode == "together" else None

    def predict(ids):
        if barrier:
            barrier.wait()
        return p.measure(port, key, ids, False, monitor, output=output, precise=True)

    begin = len(monitor.samples)
    if barrier:
        pool = ThreadPoolExecutor(max_workers=2)
        try:
            jobs = [pool.submit(predict, ids) for ids in prompts]
            rows = [job.result(timeout=1250) for job in jobs]
        finally:
            # Let the enclosing server context reap the child on interruption.
            pool.shutdown(wait=False, cancel_futures=True)
    else:
        rows = [predict(ids) for ids in prompts]
    starts = [r["start_s"] for r in rows]
    ends = [r["start_s"] + r["wall_ms"]/1000 for r in rows]
    elapsed = max(ends) - min(starts)
    p.check(elapsed > 0, "Invalid elapsed time")
    overlap = max(0, min(ends) - max(r["first_s"] for r in rows)) if barrier else 0
    return dict(mode=mode, sizes_k=sizes, requests=rows, makespan_s=round(elapsed, 4),
                output_per_wall_s=round(output*len(rows)/elapsed, 2),
                output_overlap_s=round(overlap, 4), launch_skew_ms=round(1000*(max(starts)-min(starts)), 2)
                if barrier else None, gpu=monitor.samples[begin:])


def schedule(config):
    for r in range(1, config["rounds"]+1):
        profiles = config["profiles"]
        for profile in profiles if r % 2 else reversed(profiles):
            tasks = list(cases(profile["context"], config["suite"]))
            for mode, sizes in tasks if r % 2 else reversed(tasks):
                name = f"{r}-{profile['label']}-{mode}-" + "x".join(map(str, sizes))
                yield r, profile, mode, sizes, name


def report(folder, config):
    groups, serial, baseline = {}, {}, {}
    for r, profile, mode, sizes, name in schedule(config):
        path = folder / (name + ".json")
        if not path.exists():
            continue
        data = json.loads(path.read_bytes())
        p.check(data["case"] == name and data["sizes_k"] == sizes and data["mode"] == mode
                and len(data["requests"]) == len(sizes), "Invalid saved case")
        label = profile["label"]
        key = (label, "x".join(map(str, sizes)))
        groups.setdefault((*key, mode), []).append((r, data))
        if mode == "serial":
            serial[key, r] = data["makespan_s"]
        if label == "64k-p1-cpu17" and mode != "together":
            baseline[key[1], r] = data["makespan_s"]
    summary = []
    for (label, sizes, mode), group in groups.items():
        rows = [d for _, d in group]
        speedups = [serial[(label, sizes), r]/d["makespan_s"] for r, d in group
                    if mode == "together" and ((label, sizes), r) in serial]
        relative = [baseline[sizes, r]/d["makespan_s"] for r, d in group if (sizes, r) in baseline]
        vram = [s["memory.used"] for d in rows for s in d["gpu"] if s.get("memory.used") is not None]
        row = dict(profile=label, inputs_k=sizes, mode=mode, runs=len(rows),
                   baseline_pairs=len(relative), vs_64k_serial=round(median(relative), 3) if relative else None,
                   paired_runs=len(speedups), speedup=round(median(speedups), 3) if speedups else None,
                   peak_vram_mib=max(vram, default=None))
        for field in ("makespan_s", "output_per_wall_s", "output_overlap_s"):
            row[field] = round(median(d[field] for d in rows), 3)
        for i in range(2):
            for field in ("ttft_ms", "prompt_tps", "predicted_tps"):
                row[f"{field}_{i+1}"] = (round(median(d["requests"][i][field] for d in rows), 2)
                                         if i < len(rows[0]["requests"]) else None)
        summary.append(row)
    p.save(folder / "summary.json", summary)
    if summary:
        tmp = folder / "summary.csv.tmp"
        with tmp.open("w", newline="", encoding="utf8") as f:
            writer = csv.DictWriter(f, fieldnames=summary[0])
            writer.writeheader()
            writer.writerows(summary)
        tmp.replace(folder / "summary.csv")
    return summary


def run(folder, config, state):
    state.pop("reason", None)
    report(folder, config)
    for (r, label), tasks in groupby(schedule(config), lambda t: (t[0], t[1]["label"])):
        todo = [t for t in tasks if not (folder / (t[-1] + ".json")).exists()]
        if not todo:
            continue
        profile = todo[0][1]
        state.update(status="running", stage=f"round {r} {label} loading")
        p.save(folder / "status.json", state)
        p.say(state["stage"])
        with p.Monitor() as mon, p.server(config["arms"][0], profile) as (port, key, load, modules):
            mon.stage = "tokenizing"
            banks = inputs(port, key)
            token_hash = p.digest(json.dumps(banks).encode())
            p.check(state.setdefault("tokens_sha256", token_hash) == token_hash, "Tokenization changed")
            for _, _, mode, sizes, name in todo:
                mon.stage = state["stage"] = name
                p.save(folder / "status.json", state)
                result = trial(port, key, banks, mon, mode, sizes, config["output"])
                result.update(case=name, load_s=load, modules=modules, tokens_sha256=token_hash)
                p.save(folder / (name + ".json"), result)
                report(folder, config)
                p.say(f"{name}: {result['makespan_s']}s | {result['output_per_wall_s']} output t/s wall")
    state.update(status="complete", stage="finished")
    p.save(folder / "status.json", state)
    for row in report(folder, config):
        if row["speedup"]:
            p.say(f"{row['profile']} {row['inputs_k']}K serial/together: {row['speedup']}x")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", action="store_true", help="load isolated servers and run inference")
    parser.add_argument("--resume", metavar="RUN_ID")
    parser.add_argument("--suite", choices=["quick", "full"], default="quick")
    parser.add_argument("--rounds", type=int, choices=range(1, 6), default=2)
    parser.add_argument("--contexts", nargs="+", type=int, choices=[64, 96, 128], default=[64, 96, 128])
    parser.add_argument("--layers", nargs="+", type=int, choices=[17, 19, 21, 23], default=[17])
    parser.add_argument("--output", type=int, choices=[128, 256, 512, 1024], default=256)
    args = parser.parse_args()
    folder, state = None, {}
    try:
        config = plan(args)
        for profile in config["profiles"]:
            p.say(profile["label"] + " | " + str(list(cases(profile["context"], args.suite))))
        count = sum(len(sizes) for _, _, _, sizes, _ in schedule(config))
        p.say(f"{args.rounds} rounds, {count} cold requests, {args.output} output tokens each")
        if not args.run:
            p.say("Preview only. No model loaded.")
            return 0
        p.idle()
        if args.resume:
            p.check(args.resume.isascii() and args.resume.isdecimal(), "Invalid run ID")
            path = OUT / args.resume
            p.check(json.loads((path / "plan.json").read_bytes()) == config, "Original plan required")
            state = json.loads((path / "status.json").read_bytes())
        else:
            path = OUT / datetime.datetime.now().strftime("%Y%m%d%H%M%S%f")
            path.mkdir(parents=True)
            p.save(path / "plan.json", config)
        folder = path
        p.say(f"Reports: {folder} | resume with same options plus --resume {folder.name}")
        run(folder, config, state)
        p.say(f"Complete: {folder / 'summary.csv'}")
        return 0
    except (Exception, KeyboardInterrupt) as exc:
        reason = str(exc) if isinstance(exc, p.Problem) else type(exc).__name__
        p.say("Stopped: " + reason)
        if folder:
            state.update(status="interrupted" if isinstance(exc, KeyboardInterrupt) else "failed",
                         reason=reason)
            p.save(folder / "status.json", state)
        return 130 if isinstance(exc, KeyboardInterrupt) else 1


if __name__ == "__main__":
    raise SystemExit(main())
