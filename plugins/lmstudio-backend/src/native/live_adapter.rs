//! Linked only into the primary supervised LM Studio lifecycle executable (`lmstudio-backend`).
use super::lifecycle::detail;
use crate::Profile;
use modelrelay_plugin_sdk::{
    backend::{BeginReply, OperatorBeginParams, QualifyBeginParams},
    manifest::HelloReply,
};
use serde_json::Value;
use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

fn is_nommproj_override(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj.len() != 4
        || obj.get("enabled") != Some(&Value::Bool(true))
        || obj.get("excludeAllConfig") != Some(&Value::Bool(false))
    {
        return false;
    }
    let disabled_ok = obj
        .get("disabledParameters")
        .and_then(Value::as_array)
        .is_some_and(|a| a.len() == 1 && a[0].as_str() == Some("--mmproj"));
    let overrides_ok = obj
        .get("overrideParameters")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.len() == 2
                && a[0].as_object().is_some_and(|o| {
                    o.len() == 2
                        && o.get("key").and_then(Value::as_str) == Some("-ot")
                        && o.get("value").and_then(Value::as_str)
                            == Some("per_layer_token_embd=CPU")
                })
                && a[1].as_object().is_some_and(|o| {
                    o.len() == 2
                        && o.get("key").and_then(Value::as_str) == Some("--no-mmproj")
                        && o.get("value").and_then(Value::as_str) == Some("")
                })
        });
    disabled_ok && overrides_ok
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
        393216 | 524288 => include_str!("../../fixtures/architect-sdk-native.json"),
        65536 | 131072 | 196608 | 262144 => {
            include_str!("../../fixtures/developer-sdk-native.json")
        }
        _ => return false,
    };
    let Ok(load) = serde_json::from_str::<Value>(native) else {
        return false;
    };
    let load_mode_none = profile.load.get("llm.load.llama.tryMmap") == Some(&Value::from(false))
        && profile.load.get("llm.load.llama.keepModelInMemory") == Some(&Value::from(false));
    let mtp_enabled =
        profile.load.get("llm.load.speculativeDecoding.draftMtp") == Some(&Value::from(true));
    let extra_dspark_false = mtp_enabled
        && matches!(context, 131072 | 196608 | 262144 | 393216 | 524288)
        && profile.load.get("llm.load.speculativeDecoding.draftDspark")
            == Some(&Value::from(false));
    let expected_load_len = if extra_dspark_false { 41 } else { 40 };
    profile.prediction.len() == 9
        && profile.load.len() == expected_load_len
        && profile.load.get("llm.load.llama.cpuThreadPoolSize") == Some(&Value::from(8))
        && load["fields"].as_array().is_some_and(|fields| {
            fields.len() == 39
                && fields.iter().all(|f| {
                    let Some(key) = f["key"].as_str() else {
                        return false;
                    };
                    // Only benchmarked, reviewed Architect/Developer context/layer/flag profiles are eligible.
                    match (context, key) {
                        (131072 | 196608 | 262144 | 393216, "llm.load.contextLength") => {
                            profile.load.get(key) == Some(&Value::from(context))
                        }
                        (131072 | 196608 | 262144, "llm.load.numParallelSessions") => {
                            profile.load.get(key) == Some(&Value::from(2))
                        }
                        (131072, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&f["value"])
                                || ratio == Some(&Value::from(19.0_f64 / 41.0))
                        }
                        (196608, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&Value::from(19.0_f64 / 41.0))
                                || ratio == Some(&Value::from(21.0_f64 / 41.0))
                        }
                        (262144, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&Value::from(21.0_f64 / 41.0))
                                || ratio == Some(&Value::from(23.0_f64 / 41.0))
                        }
                        (393216, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&f["value"])
                                || ratio == Some(&Value::from(27.0_f64 / 41.0))
                        }
                        (524288, "llm.load.numCpuExpertLayersRatio") => {
                            let ratio = profile.load.get(key);
                            ratio == Some(&f["value"])
                                || ratio == Some(&Value::from(33.0_f64 / 41.0))
                        }
                        (
                            131072 | 196608 | 262144 | 393216 | 524288,
                            "llm.load.llama.tryMmap" | "llm.load.llama.keepModelInMemory",
                        ) => profile.load.get(key) == Some(&f["value"]) || load_mode_none,
                        (
                            131072 | 196608 | 262144 | 393216 | 524288,
                            "llm.load.speculativeDecoding.draftMtp",
                        ) => {
                            profile.load.get(key) == Some(&Value::from(false))
                                || profile.load.get(key) == Some(&Value::from(true))
                        }
                        (131072 | 196608 | 262144, "llm.load.llama.argumentsOverride") => {
                            profile.load.get(key) == Some(&f["value"])
                                || profile.load.get(key).is_some_and(is_nommproj_override)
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
                "settings_schema".into(),
                "discover_models".into(),
                "starter_presets".into(),
                "http_cancel".into(),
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
                    allow_remote_backend: false,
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
            || !super::lifecycle::bridge::metadata::allowed(b.endpoint, b.allow_remote_backend)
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
            "qualify_wait_idle" => {
                let wait_ms = params["timeout_ms"].as_u64().ok_or(())?.clamp(100, 120_000);
                let deadline = now + Duration::from_millis(wait_ms) + Duration::from_secs(5);
                return Ok((
                    "wait_idle",
                    self.limits.map_or(deadline, |(end, _)| end.min(deadline)),
                ));
            }
            _ => return Err(()),
        };
        let deadline = now + Duration::from_secs(seconds);
        Ok((
            op,
            self.limits.map_or(deadline, |(end, _)| end.min(deadline)),
        ))
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::*;
    use serde_json::json;

    fn profiles() -> Vec<Profile> {
        let reply = super::super::lifecycle::bridge::metadata::presets().unwrap();
        assert!(
            serde_json::to_vec(&reply).unwrap().len() + 128
                < modelrelay_plugin_sdk::framing::COMPACT_MAX_FRAME
        );
        reply.presets[0]
            .profiles
            .iter()
            .map(|p| {
                Profile::parse(
                    &json!({"model":"local","context":p.context,"settings":p.settings,
                "max_parallel":p.max_parallel,"unified_kv_cache":p.unified_kv_cache})
                    .to_string(),
                )
                .unwrap()
            })
            .collect()
    }

    #[test]
    fn starter_profiles_pass_review() {
        let profiles = profiles();
        assert_eq!(profiles.len(), 2);
        for p in profiles {
            assert!(reviewed(&p));
            assert_eq!(
                p.prediction["llm.prediction.promptTemplate"]["jinjaPromptTemplate"],
                p.load["llm.load.promptTemplate"]["jinjaPromptTemplate"]
            );
        }
    }

    #[test]
    fn reviewed_admits_combo_b_and_rejects_unreviewed_combinations() {
        let make_combo_b = || {
            let mut dev = profiles().remove(1);
            dev.load
                .insert("llm.load.contextLength".into(), json!(262_144));
            dev.load.insert(
                "llm.load.numCpuExpertLayersRatio".into(),
                json!(21.0_f64 / 41.0),
            );
            dev.load
                .insert("llm.load.llama.tryMmap".into(), json!(false));
            dev.load
                .insert("llm.load.llama.keepModelInMemory".into(), json!(false));
            dev.load
                .insert("llm.load.speculativeDecoding.draftMtp".into(), json!(true));
            dev.load.insert(
                "llm.load.speculativeDecoding.draftDspark".into(),
                json!(false),
            );
            dev.load.insert(
                "llm.load.llama.argumentsOverride".into(),
                json!({
                    "disabledParameters": ["--mmproj"],
                    "enabled": true,
                    "excludeAllConfig": false,
                    "overrideParameters": [
                        {"key": "-ot", "value": "per_layer_token_embd=CPU"},
                        {"key": "--no-mmproj", "value": ""}
                    ]
                }),
            );
            dev
        };
        assert!(reviewed(&make_combo_b()));

        // Mismatched tryMmap=false + keepModelInMemory=true is rejected.
        let mut mismatched_load = make_combo_b();
        mismatched_load
            .load
            .insert("llm.load.llama.keepModelInMemory".into(), json!(true));
        assert!(!reviewed(&mismatched_load));

        // Unreviewed 256K + 19/41 split is rejected fail-closed.
        let mut bad_split = make_combo_b();
        bad_split.load.insert(
            "llm.load.numCpuExpertLayersRatio".into(),
            json!(19.0_f64 / 41.0),
        );
        assert!(!reviewed(&bad_split));

        // Enabling draftDspark is rejected fail-closed.
        let mut bad_dspark = make_combo_b();
        bad_dspark.load.insert(
            "llm.load.speculativeDecoding.draftDspark".into(),
            json!(true),
        );
        assert!(!reviewed(&bad_dspark));

        // Unknown argumentsOverride flag is rejected fail-closed.
        let mut bad_override = make_combo_b();
        bad_override.load.insert(
            "llm.load.llama.argumentsOverride".into(),
            json!({
                "disabledParameters": ["--other"],
                "enabled": true,
                "excludeAllConfig": false,
                "overrideParameters": []
            }),
        );
        assert!(!reviewed(&bad_override));
    }

    #[test]
    fn reviewed_admits_benchmarked_architect_profiles_and_preserves_mmproj() {
        let make_opt_arch = || {
            let mut arch = profiles().remove(0);
            arch.load
                .insert("llm.load.llama.tryMmap".into(), json!(false));
            arch.load
                .insert("llm.load.llama.keepModelInMemory".into(), json!(false));
            arch.load
                .insert("llm.load.speculativeDecoding.draftMtp".into(), json!(true));
            arch.load.insert(
                "llm.load.speculativeDecoding.draftDspark".into(),
                json!(false),
            );
            arch
        };
        assert!(reviewed(&make_opt_arch()));

        // High-headroom 512K cpu33 fallback is admitted.
        let mut arch_cpu33 = make_opt_arch();
        arch_cpu33.load.insert(
            "llm.load.numCpuExpertLayersRatio".into(),
            json!(33.0_f64 / 41.0),
        );
        assert!(reviewed(&arch_cpu33));

        // Benchmarked 384K cpu27 profile is admitted.
        let mut arch_384k = make_opt_arch();
        arch_384k
            .load
            .insert("llm.load.contextLength".into(), json!(393_216));
        arch_384k.load.insert(
            "llm.load.numCpuExpertLayersRatio".into(),
            json!(27.0_f64 / 41.0),
        );
        assert!(reviewed(&arch_384k));

        // 512K cpu29 (WDDM spill cliff) is rejected fail-closed.
        let mut arch_spill = make_opt_arch();
        arch_spill.load.insert(
            "llm.load.numCpuExpertLayersRatio".into(),
            json!(29.0_f64 / 41.0),
        );
        assert!(!reviewed(&arch_spill));

        // Architect must preserve mmproj (image viewing); --no-mmproj is rejected.
        let mut arch_nommproj = make_opt_arch();
        arch_nommproj.load.insert(
            "llm.load.llama.argumentsOverride".into(),
            json!({
                "disabledParameters": ["--mmproj"],
                "enabled": true,
                "excludeAllConfig": false,
                "overrideParameters": [
                    {"key": "-ot", "value": "per_layer_token_embd=CPU"},
                    {"key": "--no-mmproj", "value": ""}
                ]
            }),
        );
        assert!(!reviewed(&arch_nommproj));
    }

    #[test]
    fn operator_rejects_unauthorized_endpoints_before_connecting() {
        let profiles = profiles();
        for (endpoint, remote) in [("192.0.2.1:1234", false), ("0.0.0.0:1234", true)] {
            let params = json!({"endpoint":endpoint,"allow_remote_backend":remote,"experimental_idle":true,"exclusive_use":true,"identifier_unload_race":true});
            assert_eq!(
                Adapter::new().setup("operator_begin", &profiles, &params.to_string()),
                Err(None)
            );
        }
    }
}
