"""Local Windows experiment. No inference without --run. See docs/prefill.md."""
import argparse
import contextlib
import ctypes
import datetime
import hashlib
import http.client
import json
import math
import os
from pathlib import Path
import platform
import secrets
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "local" / "prefill"
BACKENDS = Path.home() / ".lmstudio/extensions/backends"
MODEL = Path("<models-dir>/unsloth/Qwen4-35B-A3B-GGUF")
SHARD = "Qwen4-35B-A3B-UD-Q6_K_XL-0000{}-of-00002.gguf"
ARMS = [("2.90.0", 11), ("2.90.0", 12), ("2.89.0", 11), ("2.86.0", 11), ("2.87.1", 11),
        ("2.89.0", 12), ("2.89.0", 13)]
SIZES = [4096, 16384, 32768]
GPU = "utilization.gpu,utilization.memory,memory.used,power.draw,temperature.gpu,clocks.sm,pcie.link.gen.current,pcie.link.width.current"
CLOCK = time.monotonic


class Problem(Exception):
    pass


def check(condition, message):
    if not condition:
        raise Problem(message)


def say(message):
    print(time.strftime("%H:%M:%S"), message, flush=True)


def save(path, value):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(value, indent=2, allow_nan=False), encoding="utf8")
    tmp.replace(path)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def command(args, **kwargs):
    return subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          timeout=30, check=True, text=True, errors="replace",
                          **kwargs).stdout.strip()


def ps(script):
    return command(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                    "$ErrorActionPreference='Stop'; " + script])


def idle():
    busy = ps("Get-CimInstance Win32_Process | Where-Object { "
              "$n = [IO.Path]::GetFileNameWithoutExtension($_.Name); "
              "$n -in @('LM Studio','llama-server','llmster','modelrelay','prior host','lms') "
              "-and -not ($n -eq 'modelrelay' -and $_.CommandLine -match '(?:^|\\s)mcp(?:\\s|$)') "
              "} | ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_.Name) } "
              "| Select-Object -Unique")
    check(not busy, "Close or safely stop these first: " + busy.replace("\n", ", "))


def smi(fields):
    rows = command(["nvidia-smi", "--query-gpu=" + fields,
                    "--format=csv,noheader,nounits"]).splitlines()
    check(len(rows) == 1, "Expected a single NVIDIA GPU")
    return [v.strip() for v in rows[0].split(",")]


def runtime(version, cuda):
    variant = "cuda" if cuda == 11 else f"cuda{cuda}"
    folder = BACKENDS / f"llama.cpp-win-x86_64-nvidia-{variant}-avx2-{version}"
    vendor = BACKENDS / "vendor" / f"win-llama-{variant}-vendor-v2"
    return folder / "llama-server.exe", vendor


def environment(vendor):
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("LLAMA_", "GGML_", "CUDA_", "HF_"))}
    env["PATH"] = str(vendor) + os.pathsep + env["PATH"]
    return env


def profile(name):
    length = 65536 if name == "developer" else 524288
    path = ROOT / f"reference/lmstudio/qwen4-q6-{length // 1024}k.load.json"
    data = json.loads(path.read_bytes())
    layers = round(data["gpu"]["numCpuExpertLayersRatio"] * 41)
    check(data["contextLength"] == length and layers == (17 if length == 65536 else 31)
          and data["flashAttention"] and data["offloadKVCacheToGpu"]
          and data["useUnifiedKvCache"] and data["maxParallelPredictions"] == 1
          and data["llamaCppArgumentsOverride"]["overrideParameters"] ==
          [{"key": "-ot", "value": "per_layer_token_embd=CPU"}], "Unexpected profile")
    flags = ["--ctx-size", str(length), "--n-gpu-layers", "999999",
             "--n-cpu-moe", str(layers), "--main-gpu", "0", "--tensor-split", "0",
             "--split-mode", "layer", "--ctx-checkpoints", str(data["contextCheckpoints"]),
             "--batch-size", str(data["evalBatchSize"]), "--ubatch-size", str(data["physicalBatchSize"]),
             "--threads", "8", "--parallel", "1", "--cache-type-k", data["llamaKCacheQuantizationType"],
             "--cache-type-v", data["llamaVCacheQuantizationType"], "--flash-attn", "on",
             "--kv-offload", "--kv-unified", "--lazy-mode", data["lazyMode"],
             "--load-mode", "mmap+mlock", "-ot", "per_layer_token_embd=CPU",
             "--jinja", "--no-webui", "--offline", "--fit", "off"]
    return flags, data["promptTemplate"]["jinjaPromptTemplate"]["template"]


def plan(name, rounds, *, runtimes=None):
    flags, template = profile(name)
    files = [MODEL / SHARD.format(i) for i in (1, 2)] + [MODEL / "mmproj-F32.gguf"]
    gpu, driver, total = smi("name,driver_version,memory.total")
    check("4090" in gpu, "Expected RTX 4090")
    result = dict(schema=1, script=digest(Path(__file__).read_bytes()), profile=name,
                  rounds=rounds, sizes=SIZES, gpu=gpu, driver=driver, vram_mib=int(total),
                  os=platform.platform(), cpu=platform.processor(), flags=flags,
                  template_sha256=digest(template.encode()), arms=[], skipped=[],
                  files={p.name: [p.stat().st_size, p.stat().st_mtime_ns] for p in files})
    for version, cuda in (ARMS if runtimes is None else runtimes):
        exe, vendor = runtime(version, cuda)
        label = f"{version}-cuda{cuda}"
        if not exe.is_file() or not vendor.is_dir():
            result["skipped"].append(label)
            continue
        build = command([str(exe), "--version"], env=environment(vendor))
        check("commit" in build, "Cannot identify " + label)
        result["arms"].append(dict(label=label, version=version, cuda=cuda,
                                   build=build, exe_sha256=digest(exe.read_bytes())))
    if runtimes is None:
        check(len(result["arms"]) >= 2, "Need at least two installed runtimes")
    else:
        check(result["arms"] and not result["skipped"], "Requested runtime unavailable")
    return result


def verify_modules(pid, arm):
    paths = ps(f"(Get-Process -Id {pid}).Modules | Where-Object "
               "{ $_.ModuleName -match '^(ggml-cuda|cudart64_.*|cublas64_.*)\\.dll$' } "
               "| ForEach-Object { $_.FileName }")
    modules = [Path(s) for s in paths.splitlines()]
    exe, vendor = runtime(arm["version"], arm["cuda"])
    for prefix, folder in [("ggml-cuda", exe.parent), ("cudart64_", vendor), ("cublas64_", vendor)]:
        found = [p for p in modules if p.name.lower().startswith(prefix)]
        check(len(found) == 1 and found[0].parent == folder, "Unverified DLL: " + prefix)
    return [p.name for p in modules]


@contextlib.contextmanager
def request(port, key, route, payload=None, timeout=1200):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    try:
        conn.request("GET" if payload is None else "POST", route,
                     None if payload is None else json.dumps(payload),
                     {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
        yield conn.getresponse()
    finally:
        conn.close()


@contextlib.contextmanager
def server(arm, config):
    idle()
    exe, vendor = runtime(arm["version"], arm["cuda"])
    with tempfile.TemporaryDirectory() as tmp:
        auth, template = Path(tmp) / "access", Path(tmp) / "template.jinja"
        key = secrets.token_hex(32)
        auth.write_text(key + "\n", encoding="ascii")
        template.write_bytes(profile(config["profile"])[1].encode())
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        args = [str(exe), "--host", "127.0.0.1", "--port", str(port),
                "--api-key-file", str(auth), "--model", str(MODEL / SHARD.format(1)),
                *(["--mmproj", str(MODEL / "mmproj-F32.gguf")] if config.get("mmproj", True) else ["--no-mmproj"]),
                "--chat-template-file", str(template),
                *config["flags"]]
        start = CLOCK()
        child = subprocess.Popen(args, env=environment(vendor), cwd=tmp,
                                 creationflags=subprocess.CREATE_NEW_PROCESS_GROUP,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL)
        try:
            while CLOCK() - start < 600:
                check(child.poll() is None, f"Server exited during load ({child.returncode})")
                try:
                    with request(port, key, "/health", timeout=2) as response:
                        if response.status == 200:
                            break
                except (OSError, http.client.HTTPException):
                    pass
                time.sleep(1)
            else:
                raise Problem("Server startup timeout")
            load = CLOCK() - start
            modules = verify_modules(child.pid, arm)
            check(child.poll() is None, "Server exited")
            yield port, key, load, modules
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=30)


class Traffic:
    """Optional NVML PCIe counters. Each reading covers only a short sample window."""
    def __init__(self):
        self.lib = None
        self.previous = None
        try:
            lib = ctypes.WinDLL(str(Path(os.environ["SystemRoot"]) / "System32/nvml.dll"))
            self.device = ctypes.c_void_p()
            if lib.nvmlInit_v2() == 0:
                self.lib = lib
                if lib.nvmlDeviceGetHandleByIndex_v2(0, ctypes.byref(self.device)):
                    self.close()
        except (OSError, KeyError, AttributeError):
            self.close()

    def read(self, direction):
        value = ctypes.c_uint()
        if self.lib and hasattr(self.lib, "nvmlDeviceGetPcieThroughput"):
            if self.lib.nvmlDeviceGetPcieThroughput(self.device, direction, ctypes.byref(value)) == 0:
                return value.value
        return None

    def cpu(self):
        counters = [ctypes.c_ulonglong() for _ in range(3)]
        if not ctypes.windll.kernel32.GetSystemTimes(*(ctypes.byref(v) for v in counters)):
            return None
        idle, kernel, user = (v.value for v in counters)
        total = kernel + user
        previous, self.previous = self.previous, (idle, total)
        if previous and total > previous[1]:
            return round(100 * (1 - (idle - previous[0]) / (total - previous[1])), 2)
        return None

    def close(self):
        if self.lib:
            self.lib.nvmlShutdown()
            self.lib = None


class Monitor:
    def __init__(self):
        self.stop = threading.Event()
        self.samples = []
        self.stage = "loading"
        self.start = CLOCK()
        self.thread = threading.Thread(target=self.watch, daemon=True)

    def watch(self):
        with contextlib.closing(Traffic()) as traffic:
            self.sample(traffic)

    def sample(self, traffic):
        last = 0
        while not self.stop.is_set():
            try:
                values = smi(GPU)
                row = {k: float(v) if v.replace(".", "", 1).isdigit() else None
                       for k, v in zip(GPU.split(","), values)}
                row["s"] = round(CLOCK() - self.start, 3)
                row["pcie_rx_kB_s"] = traffic.read(1)
                row["pcie_tx_kB_s"] = traffic.read(0)
                row["system_cpu_pct"] = traffic.cpu()
                self.samples.append(row)
                if CLOCK() - last >= 10:
                    say(f"{self.stage} | {row['s']:.0f}s elapsed | GPU {values[0]}% | "
                        f"VRAM {values[2]} MiB | {values[3]} W | {values[4]} C")
                    last = CLOCK()
            except (OSError, Problem, subprocess.SubprocessError):
                if CLOCK() - last >= 10:
                    say(f"{self.stage} | {CLOCK() - self.start:.0f}s | GPU sampling unavailable")
                    last = CLOCK()
            self.stop.wait(0.5)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *args):
        self.stop.set()
        self.thread.join(timeout=31)


def tokens(port, key):
    # Unique lines avoid repeated short prefixes inside the generated workload.
    text = "".join(f"record_{i} = ({i*37}, {i%257}, {(i*101)%7919})\n" for i in range(4096))
    with request(port, key, "/tokenize", {"content": text, "add_special": True}) as response:
        check(response.status == 200, f"Tokenization HTTP {response.status}")
        ids = json.load(response)["tokens"]
    check(len(ids) >= max(SIZES) + 64 and all(type(i) is int for i in ids),
          "Insufficient synthetic token IDs")
    return ids[:max(SIZES) + 64]


def measure(port, key, ids, warm, monitor, *, output=32, precise=False):
    payload = dict(prompt=ids, n_predict=output, seed=42, temperature=0, stream=True,
                   cache_prompt=warm, ignore_eos=True)
    start, first, timings = CLOCK(), None, None
    with request(port, key, "/completion", payload) as response:
        check(response.status == 200, f"Completion HTTP {response.status}")
        for line in response:
            check(CLOCK() - start < 1200, "Stream deadline exceeded")
            if not line.startswith(b"data:"):
                continue
            data = line[5:].strip()
            if data == b"[DONE]":
                break
            event = json.loads(data)
            check("error" not in event, "Server stream error")
            if first is None and event.get("content"):
                first = CLOCK()
            if event.get("stop"):
                check(not event.get("truncated"), "Truncated stream")
                timings = event.get("timings")
                break
    end = CLOCK()
    check(first is not None and timings, "Incomplete stream or missing timings")
    n = timings["prompt_n"]
    check(0 < n <= len(ids) and timings["predicted_n"] == output, "Unexpected token count")
    if not warm:
        check(n == len(ids), f"Cold request evaluated {n} of {len(ids)} tokens")
    result = dict(input_tokens=len(ids), evaluated=n, reused=len(ids)-n,
                  ttft_ms=round((first-start)*1000, 2), wall_ms=round((end-start)*1000, 2),
                  start_s=round(start-monitor.start, 3), first_s=round(first-monitor.start, 3))
    if precise:
        result.update(start_s=start-monitor.start, first_s=first-monitor.start, wall_ms=(end-start)*1000)
    for phase in ("prompt", "predicted"):
        ms = timings[phase + "_ms"]
        check(math.isfinite(ms) and ms > 0, "Invalid engine timings")
        result[phase + "_ms"] = ms
        result[phase + "_tps"] = round(timings[phase + "_n"] * 1000 / ms, 2)
    samples = [r for r in monitor.samples if result["start_s"] <= r["s"] <= result["first_s"]]
    util = [r["utilization.gpu"] for r in samples if r.get("utilization.gpu") is not None]
    result.update(gpu_samples=len(util), gpu_zero_samples=util.count(0),
                  gpu_mean_pct=round(statistics.mean(util), 2) if util else None)
    say(f"{monitor.stage} | {result['prompt_tps']} prompt t/s | "
        f"{result['predicted_tps']} decode t/s | first text {result['ttft_ms']} ms | "
        f"{result['reused']} reused")
    return result


def schedule(config):
    arms = config["arms"]
    for i in range(config["rounds"]):
        for arm in (arms if i % 2 == 0 else reversed(arms)):
            yield i+1, arm


def summarize(folder, config):
    groups = {}
    hashes = set()
    for r, arm in schedule(config):
        for size in config["sizes"]:
            path = folder / f"{r}-{arm['label']}-{size}.json"
            if not path.exists():
                continue
            pair = json.loads(path.read_bytes())
            hashes.add(pair["tokens_sha256"])
            check(len(hashes) == 1, "Inconsistent token IDs")
            groups.setdefault((arm["label"], size), []).append(pair)
    rows = []
    for (label, size), pairs in groups.items():
        row = dict(runtime=label, tokens=size, pairs=len(pairs))
        for phase in ("cold", "warm"):
            for key in ("ttft_ms", "prompt_tps", "predicted_tps", "evaluated"):
                row[f"{phase}_{key}_median"] = statistics.median(p[phase][key] for p in pairs)
        rows.append(row)
    return rows


def run(folder, config, state):
    state.pop("reason", None)
    all_cases = list(schedule(config))
    expected = state.get("tokens_sha256")
    for i, (r, arm) in enumerate(all_cases, 1):
        label = arm["label"]
        paths = {n: folder / f"{r}-{label}-{n}.json" for n in config["sizes"]}
        todo = [n for n, path in paths.items() if not path.exists()]
        if not todo:
            continue
        state.update(stage=f"round {r} {label} loading", status="running")
        save(folder / "status.json", state)
        say(f"[{i}/{len(all_cases)}] {state['stage']}")
        with Monitor() as monitor, server(arm, config) as (port, key, load, modules):
            say(f"Loaded in {load:.1f}s | verified {', '.join(modules)}")
            monitor.stage = "tokenizing"
            ids = tokens(port, key)
            actual = digest(json.dumps(ids).encode())
            check(expected in (None, actual), "Tokenizer differs across runs")
            expected = state["tokens_sha256"] = actual
            for size in todo:
                pair = dict(runtime=label, round=r, load_s=load, modules=modules,
                            tokens_sha256=actual, size=size)
                begin = len(monitor.samples)
                for phase, extra in (("cold", 0), ("warm", 64)):
                    state["stage"] = monitor.stage = f"{label} {size} {phase}"
                    save(folder / "status.json", state)
                    say(monitor.stage)
                    pair[phase] = measure(port, key, ids[:size+extra], bool(extra), monitor)
                pair["gpu"] = monitor.samples[begin:]
                save(paths[size], pair)
                save(folder / "summary.json", summarize(folder, config))
    state.update(stage="finished", status="complete")
    save(folder / "summary.json", summarize(folder, config))
    save(folder / "status.json", state)
    say(f"Complete. Report: {folder / 'summary.json'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", action="store_true", help="start isolated local inference")
    parser.add_argument("--profile", choices=["developer", "architect"], default="developer")
    parser.add_argument("--rounds", type=int, choices=range(1, 6), default=2)
    parser.add_argument("--resume", metavar="RUN_ID", help="reuse a previous report directory")
    args = parser.parse_args()
    folder = None
    state = {}
    try:
        config = plan(args.profile, args.rounds)
        for arm in config["arms"]:
            say(arm["label"] + " | " + " ".join(arm["build"].splitlines()[-2:]))
        for label in config["skipped"]:
            say("SKIP unavailable " + label)
        say(f"{args.profile} | {args.rounds} rounds | {SIZES} tokens | cold + warm")
        if not args.run:
            say("Plan only. No model loaded or inference requested.")
            return 0
        idle()
        if args.resume:
            check(args.resume.isascii() and args.resume.isdecimal(), "Invalid run ID")
            path = OUT / args.resume
            check(json.loads((path / "plan.json").read_bytes()) == config,
                  "Resume requires the original harness, hardware, flags, files and runtimes")
            state = json.loads((path / "status.json").read_bytes())
            summarize(path, config)
            folder = path
        else:
            path = OUT / datetime.datetime.now().strftime("%Y%m%d%H%M%S%f")
            path.mkdir(parents=True)
            save(path / "plan.json", config)
            folder = path
        say(f"Reports: {folder} | resume with the same command plus --resume {folder.name}")
        run(folder, config, state)
        return 0
    except (Exception, KeyboardInterrupt) as exc:
        # Never persist server text, request data, command lines or exception payloads.
        reason = str(exc) if isinstance(exc, Problem) else type(exc).__name__
        if isinstance(exc, FileNotFoundError):
            reason += f" ({Path(exc.filename).name})" if exc.filename else ""
        say("Stopped: " + reason)
        if folder:
            state.update(status="interrupted" if isinstance(exc, KeyboardInterrupt) else "failed",
                         reason=reason)
            save(folder / "status.json", state)
        return 130 if isinstance(exc, KeyboardInterrupt) else 1


if __name__ == "__main__":
    sys.exit(main())
