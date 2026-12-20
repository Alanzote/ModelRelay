"""Exclusive loopback operator test. Output only timings and counters."""
import concurrent.futures
import http.client
import json
import sys
import time


def metrics():
    c = http.client.HTTPConnection("127.0.0.1", 1236, timeout=5)
    c.request("GET", "/metrics")
    data = json.loads(c.getresponse().read())
    c.close()
    assert not data["blocked"] and not data["draining"]
    return data


def settled():
    for _ in range(100):
        data = metrics()
        if not data["active"] and not data["queued"]:
            return data
        time.sleep(0.05)
    raise RuntimeError("operator still active")


def send(tokens, stream):
    c = http.client.HTTPConnection("127.0.0.1", 1236, timeout=120)
    prompt = "List integers from 1 through 1000, one per line." if tokens > 8 else "Say OK."
    c.request("POST", "/v1/chat/completions", json.dumps(dict(model="developer", stream=stream,
              messages=[dict(role="user", content=prompt)], max_tokens=tokens)),
              {"Content-Type":"application/json", "Connection":"close"})
    return c


def get(c):
    r = c.getresponse()
    assert r.status == 200, r.status
    return r


def follow():
    c = send(8, False)
    assert json.loads(get(c).read())["choices"]
    c.close()
    return time.monotonic()


def trial(mode):
    before = metrics()
    assert before["active"] == before["queued"] == 0
    start = time.monotonic()
    c = send(256, mode != "nonstream")
    first = None
    if mode == "nonstream":
        for _ in range(40):
            if metrics()["active"]:
                break
            time.sleep(0.025)
        assert metrics()["active"] == 1
        time.sleep(0.2)
    else:
        r = get(c)
        for line in r:
            if line.startswith(b"data: ") and b"[DONE]" not in line:
                choices = json.loads(line[6:]).get("choices")
                if choices and any(choices[0].get("delta",{}).get(k) for k in ("content","reasoning_content","reasoning")):
                    first = time.monotonic()
                    break
        assert first
        if mode == "baseline":
            assert b"[DONE]" in r.read()
            c.close()
            total = time.monotonic()-start
            settled()
            print(json.dumps(dict(mode=mode, total=round(total,3),
                                  first=round(first-start,3))),flush=True)
            return
        r.close()
    c.close()
    closed = time.monotonic()
    waited = False
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        pending = pool.submit(follow)
        while not pending.done():
            current = metrics()
            waited |= current["queued"] == 1 and current["active"] == 1
            if current["canceled_active"] > before["canceled_active"]:
                break
            time.sleep(0.05)
        observed = time.monotonic()
        end = pending.result()
    final = settled()
    print(json.dumps(dict(mode=mode,queued=waited,closedAt=round(closed-start,3),
                          settledObserved=round(observed-closed,3),followup=round(end-closed,3),
                          cancellations=final["canceled_active"]-before["canceled_active"],
                          failures=final["failed"]-before["failed"],active=final["active"],
                          pending=final["queued"])),flush=True)
    assert not final["active"] and not final["queued"] and final["failed"]==before["failed"]


if __name__=="__main__":
    if sys.argv[1:]!=["--exclusive-local-test"]:
        sys.exit("Requires exclusive approved operator test")
    for mode in ("baseline","stream","stream","nonstream"):
        trial(mode)
