"""Run against a fresh export from qualification_batch::tests::export_mock_journals."""
import sys
from copy import deepcopy
from pathlib import Path

from verify_batch import evidence, parse, require, verify


def rejects(call, *args):
    try:
        call(*args)
    except (ValueError, IndexError, KeyError, TypeError):
        return
    raise AssertionError("accepted invalid evidence")


def check_export(root):
    def load(case):
        return evidence(root / "manifest.json", root / case / "journal.jsonl",
                        root / case / "result.json")

    plan, events, result = load("complete")
    require(plan["model_key"] == "synthetic/model")
    full = verify(plan, events, result)
    require(full["observed_resident"] and full["disconnect_exercised"])
    require(full["local"] == 9 and full["attempts"] == 8)
    require(full["counts"]["true_profile_transitions"] == 2)
    require(full["counts"]["same_profile_reloads"] == 0)
    require(not verify(*load("unavailable"))["observed_resident"])
    require(not verify(*load("eof"))["disconnect_exercised"])
    early = load("early")
    rejects(verify, *early)
    partial = early[2]
    require(partial["functional"] == partial["efficiency"]["verdict"] == "BLOCKED")
    require(partial["local_requests"] == partial["upstream_inferences"] == 4)
    require(partial["efficiency"]["loads"] == 2 and partial["efficiency"]["unloads"] == 1)
    require(partial["final_residency"] == "unknown" and partial["automatic_cleanup"] is False)
    for i in range(len(events)):
        rejects(verify, plan, events[:i] + events[i + 1:], result)
        rejects(verify, plan, events[:i + 1] + events[i:], result)
    for name, key, value in [
        ("queue_abandoned", "admission_id", 2),
        ("upstream_attempt", "duration_us", -1),
        ("verified_config", "loadKV", plan["profiles"][1]["native_40_fields"]),
        ("unload_acknowledged", "identity", {}),
        ("scenario_verdict", "same_exchange_entity_equal", False),
        ("post_cancel_snapshot", "release_authority", True),
        ("blocked_uncertain", "backend_stop_requested", True),
    ]:
        altered = deepcopy(events)
        next(e for e in altered if e["event"] == name)[key] = value
        rejects(verify, plan, altered, result)
    rejects(verify, plan, events, dict(result, upstream_inferences=9))
    rejects(verify, plan, events, dict(result, final_residency="unknown"))
    rejects(parse, b'{"event":"one","event":"two"}')
    print(f"PASS: four mock outcomes, {len(events)} omissions, {len(events)} duplicates and contradictory evidence")


if __name__ == "__main__":
    check_export(Path(sys.argv[1]))
