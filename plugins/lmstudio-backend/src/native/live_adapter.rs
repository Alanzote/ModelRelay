//! Only linked into the dedicated qualification executable.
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
    max_requests: u64,
    remaining_ms: u64,
    exclusive_use: bool,
    identifier_unload_race: bool,
    experimental_idle: bool,
}

// The operator pins the model and all nine prediction values in relay.json.
// Match the two reviewed SDK-derived load maps independently before connecting.
fn reviewed(profile: &Profile) -> bool {
    let Some(context) = profile
        .load
        .get("llm.load.contextLength")
        .and_then(Value::as_u64)
    else {
        return false;
    };
    let native = match context {
        524288 => include_str!(
            "../../../../spikes/lmstudio-readonly/tests/fixtures/architect-sdk-native.json"
        ),
        65536 => include_str!(
            "../../../../spikes/lmstudio-readonly/tests/fixtures/developer-sdk-native.json"
        ),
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
                    f["key"]
                        .as_str()
                        .is_some_and(|k| profile.load.get(k) == Some(&f["value"]))
                })
        })
}

pub(super) struct Adapter {
    run: String,
    expires: Instant,
    remaining: u64,
    next: u64,
}
impl Adapter {
    pub(super) fn new() -> Self {
        Self {
            run: super::wire::random_hex(),
            expires: Instant::now(),
            remaining: 0,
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
    ) -> Result<(SocketAddr, Value), ()> {
        if method != "qualify_begin" {
            return Err(());
        }
        let b: Begin = serde_json::from_value(params.clone()).map_err(|_| ())?;
        let [a, d] = profiles else { return Err(()) };
        if !b.exclusive_use
            || !b.identifier_unload_race
            || !b.experimental_idle
            || b.endpoint.ip() != Ipv4Addr::LOCALHOST
            || b.endpoint.port() == 0
            || !(1..=32).contains(&b.max_requests)
            || !(1..=1_800_000).contains(&b.remaining_ms)
            || a.model != d.model
            || a.load == d.load
            || !reviewed(a)
            || !reviewed(d)
        {
            return Err(());
        }
        self.expires = Instant::now() + Duration::from_millis(b.remaining_ms);
        self.remaining = b.max_requests;
        Ok((b.endpoint, json!({"endpoint":b.endpoint,"run":self.run})))
    }
    pub(super) fn operation(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<(&'static str, Instant), ()> {
        let now = Instant::now();
        if now >= self.expires {
            return Err(());
        }
        let (op, seconds) = match method {
            "snapshot" => ("snapshot", 10),
            "qualify_load"
                if self.remaining > 0
                    && params["resident"]["instance"]
                        == format!("mr-{}-{}", self.run, self.next) =>
            {
                self.remaining -= 1;
                self.next += 1;
                ("load", 120)
            }
            "qualify_unload" if self.remaining > 0 => ("unload", 30),
            _ => return Err(()),
        };
        Ok((op, self.expires.min(now + Duration::from_secs(seconds))))
    }
}
