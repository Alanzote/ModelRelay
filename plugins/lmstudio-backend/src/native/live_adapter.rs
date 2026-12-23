//! Linked only into the primary supervised LM Studio lifecycle executable (`lmstudio-backend`).
use super::lifecycle::detail;
use crate::Profile;
use modelrelay_plugin_sdk::{
    backend::{BeginReply, OperatorBeginParams, QualifyBeginParams},
    manifest::HelloReply,
};
use serde_json::Value;
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

// The operator pins the model and all nine prediction values in relay.json.
// Match the reviewed SDK-derived load maps independently before connecting.
fn reviewed(profile: &Profile) -> bool {
    let Some(context) = profile
        .load
        .get("llm.load.contextLength")
        .and_then(Value::as_u64)
    else {
        return false;
    };
    let native = match context {
        524288 => include_str!("../../fixtures/architect-sdk-native.json"),
        65536 | 131072 => include_str!("../../fixtures/developer-sdk-native.json"),
        _ => return false,
    };
    let Ok(load) = serde_json::from_str::<Value>(native) else {
        return false;
    };
    profile.prediction.len() == 9
        && profile.load.len() == 40
        && profile.load.get("llm.load.llama.cpuThreadPoolSize") == Some(&Value::from(8))
        && load["fields"].as_array().is_some_and(|fields| {
            fields.len() == 39
                && fields.iter().all(|f| {
                    let Some(key) = f["key"].as_str() else {
                        return false;
                    };
                    // Only the two reviewed 128K/2 expert splits are eligible.
                    match (context, key) {
                        (131072, "llm.load.contextLength") => {
                            profile.load.get(key) == Some(&Value::from(131072))
                        }
                        (131072, "llm.load.numParallelSessions") => {
                            profile.load.get(key) == Some(&Value::from(2))
                        }
                        (131072, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&f["value"])
                                || ratio == Some(&Value::from(19.0_f64 / 41.0))
                        }
                        _ => profile.load.get(key) == Some(&f["value"]),
                    }
                })
        })
}

// Listener availability can precede indexing on cold startup. Poll only
// the read-only catalog, never retry a load or an ambiguous exchange.
fn wait_for_model(endpoint: SocketAddr, key: &str, until: Instant) -> Result<(), Option<String>> {
    let mut catalog = super::wire::connect_namespace(endpoint, "system")
        .map_err(|()| detail("could not connect to LM Studio catalog (check LM Studio server)"))?;
    let mut polled_missing = false;
    loop {
        let now = Instant::now();
        if now >= until {
            return Err(detail(
                "configured model not found in LM Studio catalog (check LM Studio and relay.json)",
            ));
        }
        *catalog.deadline() = until.min(now + super::wire::TIMEOUT);
        let models = catalog.rpc("listDownloadedModels", None).map_err(|()| {
            if polled_missing && Instant::now() >= until {
                detail(
                    "configured model not found in LM Studio catalog (check LM Studio and relay.json)",
                )
            } else {
                detail("could not query LM Studio model catalog (check LM Studio server)")
            }
        })?;
        let mut found = false;
        let Some(items) = models.as_array() else {
            return Err(detail(
                "invalid LM Studio catalog response (check LM Studio)",
            ));
        };
        for item in items {
            let Some(candidate) = item["modelKey"].as_str().filter(|k| !k.is_empty()) else {
                return Err(detail(
                    "invalid LM Studio catalog response (check LM Studio)",
                ));
            };
            if candidate == key {
                if found {
                    return Err(detail(
                        "multiple matching models in LM Studio catalog (check LM Studio and relay.json)",
                    ));
                }
                if item["type"] != "llm" {
                    return Err(detail(
                        "configured model in LM Studio catalog is not an LLM (check LM Studio and relay.json)",
                    ));
                }
                if item.get("deviceIdentifier") != Some(&Value::Null) {
                    return Err(detail(
                        "configured model in LM Studio catalog is not local (check LM Studio and relay.json)",
                    ));
                }
                found = true;
            }
        }
        if found && Instant::now() < until {
            return Ok(());
        }
        polled_missing = true;
        std::thread::sleep(
            Duration::from_millis(250).min(until.saturating_duration_since(Instant::now())),
        );
    }
}

pub(super) struct Adapter {
    run: String,
    limits: Option<(Instant, u64)>,
    next: u64,
}
impl Adapter {
    pub(super) fn new() -> Self {
        Self {
            run: super::wire::random_hex(),
            limits: Some((Instant::now(), 0)),
            next: 1,
        }
    }
    pub(super) fn hello() -> HelloReply {
        HelloReply {
            plugin: "lmstudio".to_owned(),
            version: 1,
            capabilities: vec![
                "validate".to_owned(),
                "inspect".to_owned(),
                "lifecycle".to_owned(),
            ],
        }
    }
    pub(super) fn setup(
        &mut self,
        method: &str,
        profiles: &[Profile],
        raw_params: &str,
    ) -> Result<(SocketAddr, Value), Option<String>> {
        let (b, limits) = match method {
            "operator_begin" => {
                let b: OperatorBeginParams = serde_json::from_str(raw_params).map_err(|_| None)?;
                (b, None)
            }
            "qualify_begin" => {
                let q: QualifyBeginParams = serde_json::from_str(raw_params).map_err(|_| None)?;
                if !(1..=32).contains(&q.max_requests) || !(1..=1_800_000).contains(&q.remaining_ms)
                {
                    return Err(None);
                }
                let b = OperatorBeginParams {
                    endpoint: q.endpoint,
                    exclusive_use: q.exclusive_use,
                    identifier_unload_race: q.identifier_unload_race,
                    experimental_idle: q.experimental_idle,
                };
                (
                    b,
                    Some((
                        Instant::now() + Duration::from_millis(q.remaining_ms),
                        q.max_requests,
                    )),
                )
            }
            _ => return Err(None),
        };
        let [a, d] = profiles else { return Err(None) };
        if !b.exclusive_use
            || !b.identifier_unload_race
            || !b.experimental_idle
            || b.endpoint.ip() != Ipv4Addr::LOCALHOST
            || b.endpoint.port() == 0
            || a.model != d.model
            || a.load == d.load
            || !reviewed(a)
            || !reviewed(d)
        {
            return Err(None);
        }
        // Stay inside the host's 15-second begin deadline.
        let until = Instant::now() + Duration::from_secs(12);
        wait_for_model(
            b.endpoint,
            &d.model,
            limits.map_or(until, |(end, _)| end.min(until)),
        )?;
        self.limits = limits;
        let reply = serde_json::to_value(BeginReply {
            endpoint: b.endpoint,
            run: self.run.clone(),
        })
        .map_err(|_| None)?;
        Ok((b.endpoint, reply))
    }
    pub(super) fn operation(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<(&'static str, Instant), ()> {
        let now = Instant::now();
        if self.limits.is_some_and(|(end, _)| now >= end) {
            return Err(());
        }
        let (op, seconds) = match method {
            "snapshot" => ("snapshot", 10),
            "qualify_load"
                if self.limits.is_none_or(|(_, n)| n > 0)
                    && params["resident"]["instance"]
                        == format!("mr-{}-{}", self.run, self.next) =>
            {
                if let Some((_, remaining)) = &mut self.limits {
                    *remaining -= 1;
                }
                self.next = self.next.checked_add(1).ok_or(())?;
                ("load", 120)
            }
            "qualify_unload" if self.limits.is_none_or(|(_, n)| n > 0) => ("unload", 30),
            _ => return Err(()),
        };
        let deadline = now + Duration::from_secs(seconds);
        Ok((
            op,
            self.limits.map_or(deadline, |(end, _)| end.min(deadline)),
        ))
    }
}
