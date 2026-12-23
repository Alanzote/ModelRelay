//! Only linked into the dedicated qualification executable.
use super::lifecycle::detail;
use crate::Profile;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    endpoint: SocketAddr,

    exclusive_use: bool,
    identifier_unload_race: bool,
    experimental_idle: bool,
}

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
        && profile.load.get("llm.load.llama.cpuThreadPoolSize") == Some(&json!(8))
        && load["fields"].as_array().is_some_and(|fields| {
            fields.len() == 39
                && fields.iter().all(|f| {
                    let Some(key) = f["key"].as_str() else {
                        return false;
                    };
                    // Only the two reviewed 128K/2 expert splits are eligible.
                    match (context, key) {
                        (131072, "llm.load.contextLength") => {
                            profile.load.get(key) == Some(&json!(131072))
                        }
                        (131072, "llm.load.numParallelSessions") => {
                            profile.load.get(key) == Some(&json!(2))
                        }
                        (131072, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&f["value"]) || ratio == Some(&json!(19.0_f64 / 41.0))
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
    pub(super) fn hello() -> Value {
        json!({"plugin":"native-live","version":1,"capabilities":["validate","inspect","qualification"]})
    }
    pub(super) fn setup(
        &mut self,
        method: &str,
        profiles: &[Profile],
        params: &Value,
    ) -> Result<(SocketAddr, Value), Option<String>> {
        let mut params = params.clone();
        let limits = match method {
            "operator_begin" => None,
            "qualify_begin" => {
                let fields = params.as_object_mut().ok_or(None)?;
                let count = fields
                    .remove("max_requests")
                    .and_then(|v| v.as_u64())
                    .filter(|n| (1..=32).contains(n))
                    .ok_or(None)?;
                let ms = fields
                    .remove("remaining_ms")
                    .and_then(|v| v.as_u64())
                    .filter(|n| (1..=1_800_000).contains(n))
                    .ok_or(None)?;
                Some((Instant::now() + Duration::from_millis(ms), count))
            }
            _ => return Err(None),
        };
        let b: Begin = serde_json::from_value(params).map_err(|_| None)?;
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
        Ok((b.endpoint, json!({"endpoint":b.endpoint,"run":self.run})))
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
