//! Audit the ordered, durable batch observations. A malformed or truncated
//! window can still report event counts, but never qualifies the full trace.
use super::{TOTAL, start_event};
use crate::{Error, profile::fingerprint, r02_executor::valid_identity, r02_observer};
use serde_json::{Value, json};
use std::{io::Write, path::Path, slice::Iter};

const INITIAL: &str = "initial_architect";
const NORMAL: &str = "developer_normal";
const FIFO: &str = "developer_fifo";
const FINAL: &str = "final_architect_active_disconnect";

pub(crate) fn write_result(directory: &Path, report: &Value) -> Result<(), Error> {
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(directory.join("result.json"))
        .map_err(|_| Error::State)?;
    serde_json::to_writer(&mut file, report).map_err(|_| Error::State)?;
    file.flush()
        .and_then(|_| file.sync_data())
        .map_err(|_| Error::State)
}

struct Window<'a>(Iter<'a, Value>);
struct Terminal {
    interrupted: bool,
    candidate_idle: Option<bool>,
}
fn timed(event: &Value, field: &str) -> bool {
    event[field]
        .as_u64()
        .is_some_and(|us| us <= TOTAL * 1_000_000)
}
impl<'a> Window<'a> {
    fn take(&mut self, name: &str) -> Option<&'a Value> {
        self.0.next().filter(|v| v["event"] == name)
    }
    fn verified(&mut self, name: &str, identity: &Value) -> Option<&'a Value> {
        self.take(name)
            .filter(|v| &v["identity"] == identity && timed(v, "verification_us"))
    }
    fn load(&mut self, m: &Value, index: usize) -> Option<&'a Value> {
        let profile = &m["profiles"][index];
        let intent = self.take("load_intent")?;
        (intent["identifier"] == profile["temporary_identifier"]
            && intent["model_key"] == m["model_key"]
            && intent["role"] == profile["role"]
            && intent["ownership"] == false)
            .then_some(())?;
        let success = self.take("load_success_unverified")?;
        let identity = &success["identity"];
        (success["ownership"] == false
            && valid_identity(
                identity,
                m["model_key"].as_str()?,
                intent["identifier"].as_str()?,
            ))
        .then_some(())?;
        let verified = self.verified("verified_config", identity)?;
        (timed(verified, "load_us")
            && fingerprint(&verified["loadKV"]).ok()?
                == fingerprint(&profile["native_40_fields"]).ok()?)
        .then_some(())?;
        let parity = self.verified("sdk_parity_verified", identity)?;
        r02_observer::compare(
            &parity["observation"],
            &m["observer"],
            identity,
            &verified["loadKV"],
            &parity["basePredictionKV"],
        )
        .ok()?;
        Some(identity)
    }
    fn unload(&mut self, identity: &Value) -> Option<()> {
        let intent = self.verified("unload_intent", identity)?;
        (intent["processing_state"] == json!({"status":"idle","queued":0})).then_some(())?;
        self.take("unload_acknowledged")
            .filter(|v| &v["identity"] == identity && timed(v, "unload_us"))?;
        self.verified("unloaded_verified_empty", identity)?;
        Some(())
    }
    fn intent(&mut self, phase: &str) -> Option<()> {
        let v = self.take("batch_inference_intent")?;
        (v["phase"] == phase
            && if phase == FIFO {
                v["local_max"] == 3 && v["upstream_max"] == 2
            } else {
                v["count"] == 1
            })
        .then_some(())
    }
    fn http(&mut self, name: &str, phase: &str, id: usize) -> Option<()> {
        let v = self.take(name)?;
        (v["phase"] == phase
            && v["admission_id"] == id
            && timed(v, "duration_us")
            && (!matches!(name, "request_admitted" | "upstream_attempt") || v["duration_us"] == 0))
            .then_some(())
    }
    fn exchange(&mut self, phase: &str, id: usize) -> Option<()> {
        if phase != FIFO || id == 1 {
            self.http("request_admitted", phase, id)?;
        }
        self.http("queue_acquired", phase, id)?;
        self.http("upstream_attempt", phase, id)?;
        if phase != FINAL {
            self.http("response_complete", phase, id)?;
        }
        Some(())
    }
    fn accepted(&mut self, name: &str) -> Option<&'a Value> {
        self.take(name).filter(|v| {
            v["status"] == 200
                && v["same_exchange_entity_equal"] == true
                && v["bytes"]
                    .as_u64()
                    .is_some_and(|n| (1..=1048576).contains(&n))
                && v["diagnostics"]["accepted"] == true
                && v["diagnostics"]["reasons"] == json!([])
        })
    }
    fn observed(&mut self, phase: &str, id: usize) -> Option<()> {
        self.exchange(phase, id)?;
        let v = self.accepted("batch_http_observation")?;
        (v["phase"] == phase && v["exchange"] == id).then_some(())
    }
    fn phase(&mut self, phase: &str) -> Option<&'a Value> {
        self.take("batch_phase_verified")
            .filter(|v| v["phase"] == phase && v["verdict"] == "PASS")
    }
    fn developer(&mut self, identity: &Value) -> Option<()> {
        self.verified("idle_verified", identity)?;
        for (i, scenario) in [
            "proxy_nonstream",
            "proxy_sse",
            "proxy_tool",
            "proxy_followup",
        ]
        .iter()
        .enumerate()
        {
            let id = i + 1;
            let intent = self.take("inference_intent")?;
            (intent["scenario"] == *scenario && intent["request"] == id).then_some(())?;
            self.exchange(NORMAL, id)?;
            self.verified("idle_verified", identity)?;
            let verdict = self.accepted("scenario_verdict")?;
            (verdict["scenario"] == *scenario
                && verdict["request"] == id
                && verdict["verdict"] == "PASS"
                && verdict["schema"] == true
                && (*scenario != "proxy_tool" || verdict["tool_fixture_mapping"] == true))
                .then_some(())?;
        }
        let summary = &self.take("inference_summary")?["summary"];
        (summary["requests_sent"] == 4
            && summary["scenarios_passed"] == 4
            && summary["scenarios_planned"] == 4
            && summary["experiment_mode"] == "proxy-four"
            && summary["verdict"] == "PASS under experimental operator policy")
            .then_some(())?;

        // The first lease remains held until the third client leaves the queue.
        self.verified("idle_verified", identity)?;
        self.intent(FIFO)?;
        self.observed(FIFO, 1)?;
        self.http("request_admitted", FIFO, 2)?;
        self.http("request_admitted", FIFO, 3)?;
        self.http("queue_abandoned", FIFO, 3)?;
        self.verified("idle_verified", identity)?;
        self.observed(FIFO, 2)?;
        self.verified("idle_verified", identity)?;
        (self.phase(FIFO)?["fifo_exchange_order"] == json!([1, 2])).then_some(())
    }
    fn validate(mut self, m: &Value) -> Option<Terminal> {
        (self.0.next()? == &start_event(m)).then_some(())?;
        let initial = self.load(m, 0)?;
        self.verified("idle_verified", initial)?;
        self.intent(INITIAL)?;
        self.observed(INITIAL, 1)?;
        self.verified("idle_verified", initial)?;
        self.phase(INITIAL)?;
        self.unload(initial)?;
        let developer = self.load(m, 1)?;
        self.developer(developer)?;
        self.unload(developer)?;
        let identity = self.load(m, 2)?;
        self.verified("idle_verified", identity)?;
        self.intent(FINAL)?;
        self.exchange(FINAL, 1)?;
        let interrupted = self.0.as_slice().first()?["event"] == "response_interrupted";
        self.http(
            if interrupted {
                "response_interrupted"
            } else {
                "response_complete"
            },
            FINAL,
            1,
        )?;
        let cancel = self.take("cancellation_summary")?;
        (cancel["prepared"] == 1
            && cancel["gate_uncertain"] == true
            && cancel["automatic_unload"] == false
            && cancel["engine_quiescence"] == "UNSUPPORTED"
            && cancel["trigger_observed"] == interrupted
            && cancel["p04_fail_closed"] == interrupted
            && cancel["active_cancellation"]
                == if interrupted {
                    "observed HTTP disconnect"
                } else {
                    "NOT_EXERCISED: entity completed or completion raced disconnect"
                })
        .then_some(())?;
        let snapshot = self.take("post_cancel_snapshot")?;
        (snapshot["release_authority"] == false && timed(snapshot, "verification_us"))
            .then_some(())?;
        let candidate_idle = if snapshot["observation"] == "unavailable" {
            (snapshot.as_object()?.len() == 4).then_some(())?;
            None
        } else {
            (&snapshot["identity"] == identity
                && snapshot["same_identity_full40"] == true
                && snapshot["cancellation_correlation"] == "UNSUPPORTED"
                && snapshot.get("observation").is_none())
            .then_some(())?;
            Some(snapshot["candidate_idle_only"].as_bool()?)
        };
        (self.take("blocked_uncertain")?["backend_stop_requested"] == false).then_some(())?;
        self.0.next().is_none().then_some(Terminal {
            interrupted,
            candidate_idle,
        })
    }
}

pub(crate) fn report(m: &Value, events: &[Value]) -> Value {
    let count = |name: &str| events.iter().filter(|v| v["event"] == name).count();
    let mut previous = None;
    let (mut startup, mut transitions, mut reloads) = (0usize, 0usize, 0usize);
    for v in events.iter().filter(|v| v["event"] == "verified_config") {
        if let Ok(profile) = fingerprint(&v["loadKV"]) {
            match previous.replace(profile.clone()) {
                None => startup += 1,
                Some(p) if p == profile => reloads += 1,
                Some(_) => transitions += 1,
            }
        }
    }
    let queued_upstream = events
        .iter()
        .filter(|v| {
            v["event"] == "upstream_attempt" && v["phase"] == FIFO && v["admission_id"] == 3
        })
        .count();
    let queued_loads = events
        .iter()
        .skip_while(|v| {
            !(v["event"] == "request_admitted" && v["phase"] == FIFO && v["admission_id"] == 3)
        })
        .take_while(|v| v["event"] != "queue_abandoned")
        .filter(|v| v["event"] == "load_intent")
        .count();
    let mut phases = Vec::new();
    for v in events {
        match v["event"].as_str() {
            Some("batch_phase_verified") if v["phase"] == FIFO => {
                let mut fifo = v.clone();
                fifo["queued_cancel_upstream"] = json!(queued_upstream);
                fifo["queued_cancel_loads"] = json!(queued_loads);
                phases.push(fifo);
            }
            Some("batch_phase_verified" | "cancellation_summary") => phases.push(v.clone()),
            Some("inference_summary") => phases.push(v["summary"].clone()),
            _ => {}
        }
    }
    let observed = json!({
        "startup_loads":startup,"true_profile_transitions_target":transitions,"same_profile_reloads":reloads,
        "loads":count("verified_config"),"load_intents":count("load_intent"),"sdk_observations":count("sdk_parity_verified"),
        "normal_unloads_before_cancel":count("unloaded_verified_empty"),"unload_intents":count("unload_intent"),
        "unload_acknowledgements":count("unload_acknowledged"),"queued_cancel_loads":queued_loads,
        "queued_cancel_upstream":queued_upstream,"local_requests":count("request_admitted"),
        "upstream_attempts":count("upstream_attempt"),"queue_abandoned":count("queue_abandoned"),
        "response_complete":count("response_complete"),"response_interrupted":count("response_interrupted")
    });
    let terminal = Window(events.iter()).validate(m);
    let candidate = terminal.as_ref().and_then(|v| v.candidate_idle);
    let (functional, normal, active, efficiency) = match &terminal {
        None => ("BLOCKED", "BLOCKED", "BLOCKED", "BLOCKED"),
        Some(t) if !t.interrupted => ("NOT_EXERCISED", "PASS", "NOT_EXERCISED", "PARTIAL"),
        Some(_) => (
            "PARTIAL",
            "PASS",
            "PASS",
            if candidate.is_none() {
                "PARTIAL"
            } else if observed == m["expected_metrics"] {
                "PASS"
            } else {
                "FAIL"
            },
        ),
    };
    json!({"schema":"modelrelay-qualification-batch-result-v2","functional":functional,
        "normal_and_fifo":normal,"active_http_fail_closed":active,"engine_cancellation":"UNSUPPORTED","full_r03":if terminal.is_some() {"PARTIAL"} else {"BLOCKED"},
        "efficiency":{"verdict":efficiency,"startup_loads":startup,"true_profile_transitions":transitions,"same_profile_reloads":reloads,
            "load_intents":observed["load_intents"],"loads":observed["loads"],"unload_intents":observed["unload_intents"],
            "unload_acknowledgements":observed["unload_acknowledgements"],"unloads":observed["normal_unloads_before_cancel"],"sdk_observations":observed["sdk_observations"]},
        "local_requests":observed["local_requests"],"upstream_inferences":observed["upstream_attempts"],"queue_abandoned":observed["queue_abandoned"],
        "response_complete":observed["response_complete"],"response_interrupted":observed["response_interrupted"],
        "phases":phases,"backend_stop_requested":false,"automatic_cleanup":false,
        "final_residency":if candidate.is_some() {"observed_same_identity_full40"} else {"unknown"},"candidate_idle_only":candidate})
}
