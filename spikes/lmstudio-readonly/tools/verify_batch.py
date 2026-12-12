"""Independent, offline acceptance check for one M1 batch. Never grants authority."""
import json
import sys
from collections import Counter
from pathlib import Path


def require(ok):
    if not ok:
        raise ValueError("inconsistent evidence")


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs))
    return result


def parse(data):
    return json.loads(data.decode("utf-8"), object_pairs_hook=unique,
                      parse_constant=lambda _: require(False))


def read(path, limit=1 << 20):
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    require(0 < len(data) <= limit)
    return data


def fields(config, size):
    pairs = [(f["key"], f["value"]) for f in config["fields"]]
    require(len(pairs) == size and all(isinstance(k, str) and k for k, _ in pairs))
    return unique(pairs)


def identity(info):
    require(info["type"] == "llm" and info["deviceIdentifier"] is None)
    keys = tuple(info[key] for key in ("modelKey", "identifier", "instanceReference"))
    require(all(isinstance(v, str) and v for v in keys))
    return keys


def duration(value):
    require(type(value) is int and 0 <= value <= 1_200_000_000)
    return value


FIRST = "initial_architect"
NORMAL = "developer_normal"
FIFO = "developer_fifo"
FINAL = "final_architect_active_disconnect"
SCENARIOS = ["proxy_nonstream", "proxy_sse", "proxy_tool", "proxy_followup"]


def expected_transport(interrupted):
    # Fixed independent acceptance contract. A canceled waiter has no attempt.
    for phase, count in [(FIRST, 1), (NORMAL, 4), (FIFO, 2), (FINAL, 1)]:
        for number in range(1, count + 1):
            if phase == FIFO and number == 2:
                yield phase, 2, "request_admitted"
                yield phase, 3, "request_admitted"
                yield phase, 3, "queue_abandoned"
            else:
                yield phase, number, "request_admitted"
            yield phase, number, "queue_acquired"
            yield phase, number, "upstream_attempt"
            terminal = "response_interrupted" if phase == FINAL and interrupted else "response_complete"
            yield phase, number, terminal


def expected_events(final_response):
    # Check ordering across the native and HTTP planes, including the held FIFO lease.
    load = ["load_intent", "load_success_unverified", "verified_config", "sdk_parity_verified"]
    unload = ["unload_intent", "unload_acknowledged", "unloaded_verified_empty"]
    ready = load + ["idle_verified"]
    attempt = ["request_admitted", "queue_acquired", "upstream_attempt"]
    complete = attempt + ["response_complete"]
    initial = ready + ["batch_inference_intent"] + complete + [
        "batch_http_observation", "idle_verified", "batch_phase_verified"]
    normal = ready + (["inference_intent"] + complete + ["idle_verified", "scenario_verdict"]) * 4
    fifo = ["inference_summary", "idle_verified", "batch_inference_intent"] + complete + [
        "batch_http_observation", "request_admitted", "request_admitted", "queue_abandoned",
        "idle_verified", "queue_acquired", "upstream_attempt", "response_complete",
        "batch_http_observation", "idle_verified", "batch_phase_verified"]
    final = ready + ["batch_inference_intent"] + attempt + [
        final_response, "cancellation_summary", "post_cancel_snapshot", "blocked_uncertain"]
    return ["approved_batch_start"] + initial + unload + normal + fifo + unload + final


def verify(plan, events, result):
    """Validate a full trace, deriving counts independently of the Rust reducer."""
    require(plan["schema"] == "modelrelay-qualification-batch-v2")
    require(result["schema"] == "modelrelay-qualification-batch-result-v2")
    require(len(plan["profiles"]) == 3)
    require([p["role"] for p in plan["profiles"]] == ["architect", "developer", "architect"])
    require(len({p["temporary_identifier"] for p in plan["profiles"]}) == 3)
    start = events[0]
    require(start["event"] == "approved_batch_start" and start["run_uuid"] == plan["run_uuid"])
    require(start["schema"] == plan["schema"] and start["model_key"] == plan["model_key"])
    require(start["limits"] == plan["limits"])
    for key in ("sdk_sha256", "node_sha256", "sdk_version"):
        require(start["observer_identity"][key] == plan["observer"][key])
    require(events[-4]["event"] in ("response_complete", "response_interrupted"))
    require([e["event"] for e in events] == expected_events(events[-4]["event"]))
    require(events[-1]["backend_stop_requested"] is False)
    counts = Counter(e.get("event") for e in events)
    require([e["phase"] for e in events if e["event"] == "batch_inference_intent"] == [FIRST, FIFO, FINAL])
    require([e["scenario"] for e in events if e["event"] == "inference_intent"] == SCENARIOS)
    transport = []
    configs = []
    timing = {}
    observations = []
    active = None
    phase = None
    current = None
    cancel = snapshot = None
    for e in events:
        name = e.get("event")
        for key in ("load_us", "unload_us", "verification_us"):
            if key in e:
                timing.setdefault(key, []).append(duration(e[key]))
        if name == "load_intent":
            require(active is None)
            current = plan["profiles"][len(configs)]
            require(e["identifier"] == current["temporary_identifier"])
            require(e["model_key"] == plan["model_key"] and e["role"] == current["role"])
        elif name == "load_success_unverified":
            active = identity(e["identity"])
            require(active[:2] == (plan["model_key"], current["temporary_identifier"]))
        elif name == "verified_config":
            duration(e["load_us"])
            duration(e["verification_us"])
            actual = fields(e["loadKV"], 40)
            require(json.dumps(actual, sort_keys=True) ==
                    json.dumps(fields(current["native_40_fields"], 40), sort_keys=True))
            require(actual["llm.load.llama.cpuThreadPoolSize"] == 8)
            configs.append(actual)
        elif name == "sdk_parity_verified":
            duration(e["verification_us"])
            sdk = e["observation"]
            require(identity(sdk["info"]) == active == identity(sdk["afterInfo"]))
            for observed, reference in [(fields(sdk["loadKV"], 40), configs[-1]),
                                        (fields(sdk["basePredictionKV"], 9), fields(e["basePredictionKV"], 9))]:
                require(json.dumps(observed, sort_keys=True) == json.dumps(reference, sort_keys=True))
            for key, attr in [("nodeSHA256", "node_sha256"), ("sdkSHA256", "sdk_sha256"),
                              ("sdkVersion", "sdk_version")]:
                require(sdk[key] == plan["observer"][attr])
            phase = [FIRST, NORMAL, FINAL][len(configs) - 1]
        elif name == "idle_verified":
            duration(e["verification_us"])
        elif name == "unload_intent":
            require(e["processing_state"] == {"status": "idle", "queued": 0})
            duration(e["verification_us"])
        elif name == "unload_acknowledged":
            duration(e["unload_us"])
        elif name == "batch_inference_intent" and e["phase"] == FIFO:
            require(phase == NORMAL)
            phase = FIFO
        elif name == "inference_summary":
            for key in ("scenarios_planned", "scenarios_passed", "requests_sent"):
                require(e["summary"][key] == 4)
        elif name == "batch_phase_verified":
            require(e["phase"] == phase and e["verdict"] == "PASS")
            if phase == FIFO:
                require(e["fifo_exchange_order"] == [1, 2])
        elif name in ("request_admitted", "queue_acquired", "queue_abandoned",
                      "upstream_attempt", "response_complete", "response_interrupted"):
            require(phase == e["phase"] and active is not None)
            require(type(e["admission_id"]) is int)
            transport.append((phase, e["admission_id"], name))
            us = duration(e["duration_us"])
            if name in ("request_admitted", "upstream_attempt"):
                require(us == 0)
            else:
                timing.setdefault(name + "_us", []).append(us)
        elif name in ("scenario_verdict", "batch_http_observation"):
            require(e["status"] == 200 and e["same_exchange_entity_equal"] is True)
            require(e["diagnostics"]["accepted"] is True and e["diagnostics"]["reasons"] == [])
            if name == "scenario_verdict":
                require(phase == NORMAL and e["verdict"] == "PASS" and e["schema"] is True)
                observations.append(e["scenario"])
            else:
                require(e["phase"] == phase)
                observations.append((phase, e["exchange"]))
        elif name == "cancellation_summary":
            cancel = e
            require(phase == FINAL and e["automatic_unload"] is False and e["prepared"] == 1)
        elif name == "post_cancel_snapshot":
            require(cancel is not None and e["release_authority"] is False)
            snapshot = e
        if name in ("verified_config", "sdk_parity_verified", "unload_intent",
                    "unload_acknowledged", "unloaded_verified_empty", "idle_verified"):
            require(identity(e["identity"]) == active)
        if name == "unloaded_verified_empty":
            duration(e["verification_us"])
            active = phase = None

    require(observations == [(FIRST, 1)] + SCENARIOS + [(FIFO, 1), (FIFO, 2)])
    require(configs[0] == configs[2] != configs[1])
    changes = sum(a != b for a, b in zip(configs, configs[1:]))
    interrupted = cancel["trigger_observed"]
    require(type(interrupted) is bool and cancel["gate_uncertain"] is True)
    require(transport == list(expected_transport(interrupted)))
    require(cancel["p04_fail_closed"] is interrupted)
    require(cancel["engine_quiescence"] == "UNSUPPORTED")
    observed = snapshot.get("same_identity_full40") is True
    if observed:
        require(identity(snapshot["identity"]) == active)
        require(type(snapshot["candidate_idle_only"]) is bool)
        duration(snapshot["verification_us"])
    else:
        require(snapshot["observation"] == "unavailable" and set(snapshot) == {
            "event", "observation", "release_authority", "verification_us"})
        duration(snapshot["verification_us"])
    metrics = dict(startup_loads=int(bool(configs)), true_profile_transitions=changes,
                   same_profile_reloads=len(configs) - changes - 1, loads=len(configs),
                   unloads=counts["unloaded_verified_empty"], sdk_observations=counts["sdk_parity_verified"],
                   load_intents=counts["load_intent"], unload_intents=counts["unload_intent"],
                   unload_acknowledgements=counts["unload_acknowledged"])
    for field, value in metrics.items():
        require(type(result["efficiency"][field]) is int and result["efficiency"][field] == value)
    for field, event in [("local_requests", "request_admitted"), ("upstream_inferences", "upstream_attempt"),
                         ("response_complete", "response_complete"), ("response_interrupted", "response_interrupted"),
                         ("queue_abandoned", "queue_abandoned")]:
        require(type(result[field]) is int and result[field] == counts[event])
    require(result["normal_and_fifo"] == "PASS")
    require(result["functional"] == ("PARTIAL" if interrupted else "NOT_EXERCISED"))
    initial, normal, fifo, final = result["phases"]
    phase_records = [e for e in events if e["event"] == "batch_phase_verified"]
    require(initial == phase_records[0])
    require(fifo == dict(phase_records[1], queued_cancel_loads=0, queued_cancel_upstream=0))
    require(normal == next(e["summary"] for e in events if e["event"] == "inference_summary"))
    require(final == cancel)
    require(result["automatic_cleanup"] is False and result["backend_stop_requested"] is False)
    require(result["engine_cancellation"] == "UNSUPPORTED" and result["full_r03"] == "PARTIAL")
    require(result["final_residency"] == ("observed_same_identity_full40" if observed else "unknown"))
    require(result["candidate_idle_only"] is snapshot.get("candidate_idle_only"))
    require(result["active_http_fail_closed"] == ("PASS" if interrupted else "NOT_EXERCISED"))
    require(result["efficiency"]["verdict"] == ("PASS" if interrupted and observed else "PARTIAL"))
    return {"reconciled": True, "counts": metrics, "timing_samples_us": timing,
            "local": counts["request_admitted"], "attempts": counts["upstream_attempt"],
            "observed_resident": observed, "disconnect_exercised": interrupted}


def evidence(plan_file, journal_file, result_file):
    raw = read(journal_file, 16 << 20)
    require(raw.endswith(b"\n"))
    return (parse(read(plan_file)), [parse(row) for row in raw.splitlines()], parse(read(result_file)))


if __name__ == "__main__":
    try:
        require(len(sys.argv) == 4)
        print(json.dumps(verify(*evidence(*map(Path, sys.argv[1:])))))
    except Exception:
        sys.exit("BLOCKED: expected a complete, consistent manifest, journal and result")
