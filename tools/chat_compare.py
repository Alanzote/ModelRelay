"""Matched loopback chat timing. Plan by default. See docs/chat-comparison.md."""
import argparse
import datetime
import http.client
import json
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time

from prefill import (ROOT, Monitor, Problem, check, command, digest, ps, runtime,
                     save, say, smi, verify_modules)

SDK = Path("<prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs")
PROBE = ROOT / "tests/chat_resident.mjs"
OUT = ROOT / "local/chat-comparison"
PORT = {"relay": 1236, "direct": 1234}
CONTEXT = {"developer": 65536, "architect": 524288}
COUNTERS = ("admitted", "attempts", "completed", "reused", "startup", "transitions",
            "reloads", "failed", "canceled_active", "canceled_waiters", "blocked_waiters", "overflow")
TIMES = ("queue_us", "prepare_us", "response_us", "verified_load_us", "verified_unload_us")
clock = time.monotonic


def engine():
    info = json.loads(ps("$p = @(Get-Process -Name llama-server); "
                         "if ($p.Count -ne 1) { exit 2 }; "
                         "$p[0] | Select-Object Id,Path | ConvertTo-Json -Compress"))
    exe = Path(info["Path"])
    match = re.fullmatch(r"llama\.cpp-win-x86_64-nvidia-cuda(12|13)?-avx2-(\d+\.\d+\.\d+)",
                         exe.parent.name)
    check(match, "Unrecognized NVIDIA server package")
    arm = dict(version=match[2], cuda=int(match[1] or 11))
    check(exe == runtime(arm["version"], arm["cuda"])[0], "Unexpected server path")
    arm["modules"] = verify_modules(info["Id"], arm)
    arm["exe_sha256"] = digest(exe.read_bytes())
    return arm


def resident():
    try:
        return json.loads(command(["node", str(PROBE), "--exclusive-local-test", str(SDK)]))
    except (subprocess.SubprocessError, ValueError):
        raise Problem("Could not verify sole idle backend resident via read-only SDK probe") from None


def get(path):
    conn = http.client.HTTPConnection("127.0.0.1", PORT["relay"], timeout=5)
    try:
        conn.request("GET", path)
        response = conn.getresponse()
        check(response.status == 200, "Operator GET failed " + path)
        return json.load(response)
    finally:
        conn.close()


def metrics(settle=False):
    until = clock() + (30 if settle else 0)
    while True:
        data = get("/metrics")
        check(not data["blocked"] and not data["draining"] and data["queued"] == 0
              and not data["startup_resident"], "Operator blocked, draining, queued or unclean")
        if data["active"] == 0 and data["phase"] == "idle":
            return data
        check(clock() < until, "Operator still active")
        time.sleep(.1)


def verify(before, after, route, profile, loading):
    changes = {k: after[k] - before[k] for k in COUNTERS + TIMES}
    expected = dict.fromkeys(COUNTERS, 0)
    if route == "relay":
        expected.update(admitted=1, attempts=1, completed=1)
        key = "reused"
        if loading:
            key = "transitions" if before["startup"] else "startup"
        expected[key] = 1
    check(all(changes[k] == v for k, v in expected.items())
          and after["last_loaded_profile"] == profile
          and before["pre_admission_rejections"] == after["pre_admission_rejections"],
          "Unexpected operator activity or profile change")
    return {k: changes[k] for k in TIMES}


def fresh():
    check(get("/health")["mode"] == "operator", "Expected a live operator on port 1236")
    check(set(CONTEXT) <= {v["id"] for v in get("/v1/models")["data"]}, "Missing routes")
    m = metrics()
    check(all(m[k] == 0 for k in COUNTERS) and m["last_loaded_profile"] is None,
          "Start a fresh, unused operator with an empty backend")
    check(resident() is None, "Backend must start empty")
    return m


def messages(rows, marker):
    # Qwen splits decimal digits individually. Change one early digit, never the body.
    body = "".join(f"int item_{i:04d} = {i%10} + {i%7};\n" for i in range(rows))
    return [{"role": "system", "content": f"Trial {marker:04d}. Answer concisely."},
            {"role": "user", "content": body + "Reply with only the word ready."}]


def read_stream(response, start):
    check(response.status == 200, f"Chat HTTP {response.status}")
    check("text/event-stream" in response.getheader("Content-Type", ""), "Expected SSE")
    first = event_ms = usage = None
    done = finished = False
    chunks = 0
    for line in response:
        elapsed = (clock()-start)*1000
        check(elapsed < 1200000, "Stream deadline exceeded")
        if not line.startswith(b"data:"):
            continue
        raw = line[5:].strip()
        if raw == b"[DONE]":
            done = True
            continue
        check(not done, "Data after terminal event")
        event = json.loads(raw)
        check("error" not in event, "Error in stream")
        if event_ms is None:
            event_ms = elapsed
        if event.get("usage"):
            usage = event["usage"]
        for choice in event.get("choices", []):
            delta = choice.get("delta") or {}
            if any(delta.get(k) for k in ("reasoning_content", "reasoning", "content")):
                chunks += 1
                if first is None:
                    first = elapsed
            if choice.get("finish_reason") is not None:
                check(choice["finish_reason"] in ("stop", "length"), "Unexpected finish reason")
                finished = True
    check(done and finished and first is not None, "Incomplete SSE response")
    check(usage and all(type(usage.get(k)) is int and usage[k] > 0
                        for k in ("prompt_tokens", "completion_tokens")), "Missing SSE usage")
    cached = (usage.get("prompt_tokens_details") or {}).get("cached_tokens")
    check(cached is None or type(cached) is int, "Invalid cache count")
    return dict(first_event_ms=round(event_ms, 2), first_text_ms=round(first, 2),
                total_ms=round((clock()-start)*1000, 2), text_chunks=chunks,
                prompt_tokens=usage["prompt_tokens"], completion_tokens=usage["completion_tokens"],
                cached_tokens=cached)


def chat(route, model, content, monitor):
    body = json.dumps(dict(model=model, messages=content, stream=True,
                           stream_options={"include_usage": True}, temperature=0,
                           max_tokens=32), separators=(",", ":")).encode()
    conn = http.client.HTTPConnection("127.0.0.1", PORT[route], timeout=1200)
    try:
        start = clock()
        conn.request("POST", "/v1/chat/completions", body,
                     {"Content-Type": "application/json", "Connection": "close"})
        sent = clock()
        response = conn.getresponse()
        headers = clock()
        row = read_stream(response, start)
        row.update(send_ms=round((sent-start)*1000, 2), headers_ms=round((headers-start)*1000, 2),
                   body_bytes=len(body), start_s=round(start-monitor.start, 3))
        row["samples"] = [s for s in monitor.samples if row["start_s"] <= s["s"] <= clock()-monitor.start]
        return row
    finally:
        conn.close()


def schedule(profiles, sizes, rounds):
    for profile in profiles:
        yield profile, 0, 0, "relay", "load", 0
        for r in range(1, rounds+1):
            for size in sizes:
                for j, route in enumerate(("direct", "relay") if r % 2 else ("relay", "direct")):
                    marker = (j+1)*1000 + r*100 + size
                    for kind in ("fresh", "repeat"):
                        yield profile, r, size, route, kind, marker


def summarize(rows):
    pairs = {}
    for row in rows:
        if row["kind"] != "load":
            key = row["profile"], row["size_k"], row["kind"], row["round"]
            pairs.setdefault(key, {})[row["route"]] = row
    groups = {}
    for (profile, size, kind, _), pair in pairs.items():
        if len(pair) != 2:
            continue
        a, b = pair["direct"], pair["relay"]
        check(a["prompt_tokens"] == b["prompt_tokens"], "Prompt token count differs across routes")
        groups.setdefault((profile, size, kind), []).append(
            (a["first_text_ms"], b["first_text_ms"], b["first_text_ms"]-a["first_text_ms"],
             b["operator_us"]["prepare_us"]/1000, a["prompt_tokens"]))
    return [dict(profile=k[0], size_k=k[1], kind=k[2], pairs=len(values),
                 **dict(zip(("direct_ms", "relay_ms", "paired_delta_ms", "relay_prepare_ms",
                             "prompt_tokens"), (round(statistics.median(col), 2) for col in zip(*values)))))
            for k, values in groups.items()]


def run(folder, cases, state):
    baseline = fresh()
    current = None
    rows = []
    with Monitor() as monitor:
        for index, (profile, r, size, route, kind, marker) in enumerate(cases, 1):
            loading = kind == "load"
            name = f"{index:03d}-{profile}-{route}-{kind}"
            label = f"[{index}/{len(cases)}] {profile} {route} {kind}"
            if not loading:
                label += f" ~{size}K round {r}"
            monitor.stage = label
            say(label)
            state.update(stage=name, status="checking")
            save(folder / "status.json", state)
            check(resident() == current, "Unexpected resident before request")
            before = metrics()
            check(before == baseline, "Operator changed between requests")
            model = profile if route == "relay" else current["id"]
            state["status"] = "in_flight"
            save(folder / "status.json", state)
            row = chat(route, model, messages(size*64, marker), monitor)
            after = metrics(settle=True)
            row["operator_us"] = verify(before, after, route, profile, loading)
            observed = resident()
            check(observed and observed["context"] == CONTEXT[profile], "Wrong resident context")
            if loading:
                check(observed["id"].endswith("-" + str(after["startup"] + after["transitions"]))
                      and (not current or (observed["ref"] != current["ref"] and
                           observed["id"].rsplit("-", 1)[0] == current["id"].rsplit("-", 1)[0])),
                      "Unexpected load identity")
                row["engine"] = engine()
                say(f"Verified runtime {row['engine']['version']} CUDA {row['engine']['cuda']}")
            else:
                check(observed == current, "Resident changed during comparison")
            current, baseline = observed, after
            row.update(profile=profile, round=r, size_k=size, route=route, kind=kind)
            save(folder / (name + ".json"), row)
            rows.append(row)
            save(folder / "summary.json", summarize(rows))
            state.update(status="verified", completed=index)
            save(folder / "status.json", state)
            say(f"{row['prompt_tokens']} input tokens | first text {row['first_text_ms']} ms | "
                f"total {row['total_ms']} ms | {row['completion_tokens']} output tokens")
    state["status"] = "complete"
    save(folder / "status.json", state)
    say(f"Complete. Last profile left under operator control. See {folder / 'summary.json'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run", action="store_true", help="exclusive live test on ports 1236 and 1234")
    parser.add_argument("--profile", choices=["both", *CONTEXT], default="both")
    parser.add_argument("--rounds", type=int, choices=range(1, 5), default=2)
    parser.add_argument("--long", action="store_true", help="add ~64K and ~128K for Architect only")
    args = parser.parse_args()
    if args.long and args.profile != "architect":
        parser.error("--long requires --profile architect")
    profiles = list(CONTEXT) if args.profile == "both" else [args.profile]
    sizes = [4, 16, 32] + ([64, 128] if args.long else [])
    cases = list(schedule(profiles, sizes, args.rounds))
    state = {"completed": 0, "status": "preflight"}
    folder = None
    try:
        sdk = digest(SDK.read_bytes())
        check(sdk == "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66",
              "Unexpected SDK version")
        command(["node", "--check", str(PROBE)])
        say(f"{' then '.join(profiles)} | approximate K {sizes} | {args.rounds} rounds | "
            f"{len(cases)} requests including profile setup")
        if not args.run:
            say("Plan only. No network or inference.")
            return 0
        gpu, driver = smi("name,driver_version")
        path = OUT / datetime.datetime.now().strftime("%Y%m%d%H%M%S%f")
        path.mkdir(parents=True)
        folder = path
        say(f"Reports: {folder}")
        save(folder / "plan.json", dict(schema=1, profiles=profiles, sizes_k=sizes,
             rounds=args.rounds, requests=len(cases), gpu=gpu, driver=driver,
             script=digest(Path(__file__).read_bytes()), observer=digest(PROBE.read_bytes()),
             sdk=sdk, ports=PORT))
        run(folder, cases, state)
        return 0
    except (Exception, KeyboardInterrupt) as exc:
        reason = str(exc) if isinstance(exc, Problem) else type(exc).__name__
        say("Stopped: " + reason)
        if folder:
            state.update(last_state=state["status"], status="stopped", reason=reason)
            save(folder / "status.json", state)
            say("No retry. Verify operator and backend idle before further use.")
        return 130 if isinstance(exc, KeyboardInterrupt) else 1


if __name__ == "__main__":
    sys.exit(main())
