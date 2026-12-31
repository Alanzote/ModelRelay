//! Linked only into the primary supervised LM Studio lifecycle executable (`lmstudio-backend`).
use super::lifecycle::detail;
use super::raw_engine::RawEngineManager;
use crate::Profile;
use modelrelay_plugin_sdk::{
    backend::{
        BeginReply, CAP_PROFILE_CALIBRATION, CAP_RAW_ENGINE_BENCHMARK, CalibrateProfileParams,
        CalibrateProfileReply, OperatorBeginParams, QualifyBeginParams,
    },
    manifest::HelloReply,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::Write,
    net::SocketAddr,
    time::{Duration, Instant},
};

const VALID_KV_CACHE_QUANTS: &[&str] = &[
    "f32", "f16", "bf16", "q8_0", "q4_0", "q4_1", "iq4_nl", "q5_0", "q5_1",
];

const FORBIDDEN_OVERRIDE_FLAGS: &[&str] = &[
    "--host",
    "--port",
    "--api-key",
    "--api-key-file",
    "--model",
    "-m",
    "--webui",
    "--log-file",
    "--ssl-key-file",
    "--ssl-cert-file",
];

fn is_safe_flag_token(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.bytes().all(|b| {
            b.is_ascii_graphic() && !matches!(b, b';' | b'|' | b'&' | b'`' | b'$' | b'>' | b'<')
        })
}

fn validate_arguments_override(val: &Value) -> Result<(), &'static str> {
    let Some(obj) = val.as_object() else {
        return Err("argumentsOverride must be an object");
    };
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "enabled" | "excludeAllConfig" | "disabledParameters" | "overrideParameters"
        ) {
            return Err("unknown key in argumentsOverride");
        }
    }
    if obj.get("enabled").is_some_and(|v| !v.is_boolean())
        || obj.get("excludeAllConfig").is_some_and(|v| !v.is_boolean())
    {
        return Err("invalid boolean in argumentsOverride");
    }
    if let Some(disabled) = obj.get("disabledParameters") {
        let Some(arr) = disabled.as_array() else {
            return Err("disabledParameters must be an array");
        };
        if arr.len() > 32 {
            return Err("too many disabledParameters entries");
        }
        for item in arr {
            let Some(s) = item.as_str() else {
                return Err("disabledParameters entry must be a string");
            };
            if !s.starts_with('-') || !is_safe_flag_token(s, 64) {
                return Err("invalid disabledParameters flag");
            }
        }
    }
    if let Some(overrides) = obj.get("overrideParameters") {
        let Some(arr) = overrides.as_array() else {
            return Err("overrideParameters must be an array");
        };
        if arr.len() > 32 {
            return Err("too many overrideParameters entries");
        }
        for item in arr {
            let Some(o) = item.as_object() else {
                return Err("overrideParameters item must be an object");
            };
            if o.len() != 2 {
                return Err("overrideParameters item must have key and value");
            }
            let Some(k) = o.get("key").and_then(Value::as_str) else {
                return Err("overrideParameters key must be a string");
            };
            let Some(v) = o.get("value").and_then(Value::as_str) else {
                return Err("overrideParameters value must be a string");
            };
            if !k.starts_with('-')
                || !is_safe_flag_token(k, 64)
                || FORBIDDEN_OVERRIDE_FLAGS
                    .iter()
                    .any(|f| k.eq_ignore_ascii_case(f))
            {
                return Err("disallowed flag in overrideParameters");
            }
            if !v.is_empty() && (!is_safe_flag_token(v, 160) || v.contains("..")) {
                return Err("invalid value in overrideParameters");
            }
        }
    }
    Ok(())
}

/// Model-agnostic structural & range validation for LM Studio load and prediction profiles.
/// Exact field-by-field live drift verification remains enforced in `lifecycle.rs`.
pub(super) fn validate_structural(profile: &Profile) -> Result<(), &'static str> {
    if profile.model.trim().is_empty() {
        return Err("profile model key is empty");
    }
    if profile.prediction.is_empty() {
        return Err("load and prediction settings must be non-empty");
    }
    validate_proposal(profile)
}

fn validate_proposal(profile: &Profile) -> Result<(), &'static str> {
    let Some(context) = profile
        .load
        .get("llm.load.contextLength")
        .and_then(Value::as_u64)
    else {
        return Err("missing integer llm.load.contextLength");
    };
    if !(512..=2_097_152).contains(&context) {
        return Err("contextLength out of supported range (512..=2097152)");
    }

    let parallel = match profile.load.get("llm.load.numParallelSessions") {
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=4).contains(n))
            .ok_or("numParallelSessions must be in 1..=4")?,
        None => 1,
    };
    let unified = match profile.load.get("llm.load.useUnifiedKvCache") {
        Some(v) => v.as_bool().ok_or("useUnifiedKvCache must be boolean")?,
        None => false,
    };
    if parallel > 1 && !unified {
        return Err("useUnifiedKvCache must be true when numParallelSessions > 1");
    }

    let try_mmap = match profile.load.get("llm.load.llama.tryMmap") {
        Some(v) => Some(v.as_bool().ok_or("tryMmap must be boolean")?),
        None => None,
    };
    let keep_in_memory = match profile.load.get("llm.load.llama.keepModelInMemory") {
        Some(v) => Some(v.as_bool().ok_or("keepModelInMemory must be boolean")?),
        None => None,
    };
    if try_mmap == Some(false) && keep_in_memory == Some(true) {
        return Err("keepModelInMemory cannot be true when tryMmap is false");
    }

    if let Some(ratio_val) = profile.load.get("llm.load.numCpuExpertLayersRatio") {
        let Some(ratio) = ratio_val.as_f64() else {
            return Err("numCpuExpertLayersRatio must be numeric");
        };
        if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
            return Err("numCpuExpertLayersRatio must be in 0.0..=1.0");
        }
    }

    if let Some(threads_val) = profile.load.get("llm.load.llama.cpuThreadPoolSize") {
        let Some(threads) = threads_val.as_u64() else {
            return Err("cpuThreadPoolSize must be integer");
        };
        if !(1..=256).contains(&threads) {
            return Err("cpuThreadPoolSize must be in 1..=256");
        }
    }

    if let Some(mtp) = profile.load.get("llm.load.speculativeDecoding.draftMtp")
        && !mtp.is_boolean()
    {
        return Err("draftMtp must be boolean");
    }
    if let Some(dspark) = profile.load.get("llm.load.speculativeDecoding.draftDspark")
        && dspark != &Value::Bool(false)
    {
        return Err("draftDspark must be false");
    }

    for quant_key in [
        "llm.load.llama.kCacheQuantizationType",
        "llm.load.llama.vCacheQuantizationType",
    ] {
        if let Some(qval) = profile.load.get(quant_key) {
            let qstr = if let Some(s) = qval.as_str() {
                Some(s)
            } else if let Some(obj) = qval.as_object() {
                let checked = obj
                    .get("checked")
                    .and_then(Value::as_bool)
                    .ok_or("KV cache quantization checked flag must be boolean")?;
                if !checked {
                    None
                } else {
                    Some(
                        obj.get("value")
                            .and_then(Value::as_str)
                            .ok_or("KV cache quantization value must be string")?,
                    )
                }
            } else {
                return Err("KV cache quantization type must be string or checked object");
            };
            if let Some(s) = qstr
                && !VALID_KV_CACHE_QUANTS.contains(&s)
            {
                return Err("unsupported KV cache quantization type");
            }
        }
    }

    if let Some(ov) = profile.load.get("llm.load.llama.argumentsOverride") {
        validate_arguments_override(ov)?;
    }

    if let Some(temp) = profile.prediction.get("llm.prediction.temperature") {
        let Some(t) = temp.as_f64() else {
            return Err("prediction temperature must be numeric");
        };
        if !t.is_finite() || !(0.0..=10.0).contains(&t) {
            return Err("prediction temperature out of range");
        }
    }

    Ok(())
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
    raw: RawEngineManager,
}
impl Adapter {
    pub(super) fn new() -> Self {
        Self {
            run: super::wire::random_hex(),
            limits: Some((Instant::now(), 0)),
            next: 1,
            raw: RawEngineManager::default(),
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
                CAP_RAW_ENGINE_BENCHMARK.into(),
                CAP_PROFILE_CALIBRATION.into(),
            ],
        }
    }
    pub(super) fn calibrate(raw: &str) -> Result<Value, Option<String>> {
        let params: CalibrateProfileParams =
            serde_json::from_str(raw).map_err(|_| detail("invalid calibration parameters"))?;
        serde_json::to_value(calibrate(params)?)
            .map_err(|_| detail("cannot encode calibration result"))
    }
    pub(super) fn raw_engine(
        &mut self,
        method: &str,
        raw: &str,
        req_id: u64,
        output: &mut impl Write,
    ) -> Option<Result<Value, Option<String>>> {
        self.raw.handle(method, raw, req_id, output)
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
        if profiles.is_empty()
            || !b.exclusive_use
            || !b.identifier_unload_race
            || !b.experimental_idle
            || !super::lifecycle::bridge::metadata::allowed(b.endpoint, b.allow_remote_backend)
        {
            return Err(None);
        }
        for profile in profiles {
            validate_structural(profile).map_err(detail)?;
        }
        // Stay inside the host's 15-second begin deadline and verify every distinct configured model.
        let until = Instant::now() + Duration::from_secs(12);
        let effective_until = limits.map_or(until, |(end, _)| end.min(until));
        let distinct_models: BTreeSet<&str> = profiles.iter().map(|p| p.model.as_str()).collect();
        for model_key in distinct_models {
            wait_for_model(b.endpoint, model_key, effective_until)?;
        }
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

fn resolve_key(
    request: &str,
    keys: impl Iterator<Item = String>,
) -> Result<String, Option<String>> {
    if request.trim().is_empty() {
        return Err(detail("empty model key"));
    }
    let mut matches: Vec<_> = keys
        .filter(|key| key.starts_with(request) || key.ends_with(request))
        .collect();
    if matches.iter().any(|key| key == request) {
        matches.retain(|key| key == request);
    }
    if matches.len() != 1 {
        return Err(detail("missing or ambiguous downloaded model key"));
    }
    Ok(matches.remove(0))
}

fn proposal(params: &CalibrateProfileParams, model: String) -> Result<Profile, Option<String>> {
    let mut profile = Profile {
        model,
        load: Default::default(),
        prediction: Default::default(),
    };
    for (key, value) in params
        .settings
        .as_object()
        .ok_or_else(|| detail("expected flat calibration settings"))?
    {
        let key = if key == "llm.load.maxParallelPredictions" {
            "llm.load.numParallelSessions"
        } else {
            key
        };
        let fields = if key.starts_with("llm.load.") || key.starts_with("load.") {
            &mut profile.load
        } else if key.starts_with("llm.prediction.") {
            &mut profile.prediction
        } else {
            return Err(detail(
                "expected load.*, llm.load.* or llm.prediction.* key",
            ));
        };
        if fields.insert(key.to_owned(), value.clone()).is_some() {
            return Err(detail("duplicate calibration field"));
        }
    }
    for (key, value) in [
        ("llm.load.contextLength", Value::from(params.context)),
        (
            "llm.load.numParallelSessions",
            Value::from(params.max_parallel),
        ),
        (
            "llm.load.useUnifiedKvCache",
            Value::from(params.unified_kv_cache),
        ),
    ] {
        if profile
            .load
            .insert(key.into(), value.clone())
            .is_some_and(|v| v != value)
        {
            return Err(detail("conflicting calibration capacity setting"));
        }
    }
    validate_proposal(&profile).map_err(detail)?;
    Ok(profile)
}

fn capture(
    client: &mut super::wire::Client,
    identity: &super::wire::Identity,
    requested: &Profile,
) -> Result<Value, Option<String>> {
    client.check_processing_idle(identity)?;
    let live = Profile {
        model: identity.model_key.clone(),
        load: client
            .config("getLoadConfig", &identity.reference)
            .map_err(|_| detail("calibration load config query failed"))?,
        prediction: client
            .config("getBasePredictionConfig", &identity.reference)
            .map_err(|_| detail("calibration prediction config query failed"))?,
    };
    validate_structural(&live).map_err(detail)?;
    // Prediction settings are shared model defaults. The load channel cannot override them.
    if requested
        .load
        .iter()
        .any(|(k, v)| live.load.get(k) != Some(v))
        || requested
            .prediction
            .iter()
            .any(|(k, v)| live.prediction.get(k) != Some(v))
    {
        return Err(detail(
            "effective settings disagree with requested calibration fields",
        ));
    }
    serde_json::to_value(super::lifecycle::bridge::metadata::Settings::from(&live))
        .map_err(|_| detail("cannot encode effective settings"))
}

fn cleanup(
    client: &mut super::wire::Client,
    identity: &super::wire::Identity,
) -> Result<(), Option<String>> {
    let start = Instant::now();
    *client.deadline() = start + super::wire::TIMEOUT;
    client.check_processing_idle(identity)?;
    client.verify_resident_match(identity, " before calibration unload")?;
    if start.elapsed() > Duration::from_secs(1) {
        return Err(detail("calibration idle check expired"));
    }
    client.unload_verified(identity, true)
}

fn calibrate(params: CalibrateProfileParams) -> Result<CalibrateProfileReply, Option<String>> {
    use super::{lifecycle::bridge::metadata, wire};
    if !metadata::allowed(params.endpoint, params.allow_remote_backend) {
        return Err(detail("invalid calibration endpoint"));
    }
    let connect = |namespace: &str| {
        wire::connect_authorized(params.endpoint, namespace, params.allow_remote_backend)
            .map_err(|_| detail("calibration connection failed"))
    };
    let mut client = connect("llm")?;
    let empty = |c: &mut wire::Client| match c.resident_check() {
        Ok(wire::ResidentCheck::Empty) => Ok(()),
        _ => Err(detail("calibration requires verified empty residency")),
    };
    empty(&mut client)?;
    let catalog = metadata::parse_catalog(
        connect("system")?
            .rpc("listDownloadedModels", None)
            .map_err(|_| detail("calibration catalog query failed"))?,
    )?;
    let model = resolve_key(&params.model, catalog.models.into_iter().map(|m| m.key))?;
    let requested = proposal(&params, model)?;
    empty(&mut client)?;
    let start = Instant::now();
    *client.deadline() = start + Duration::from_secs(600);
    let mut confirmed = None;
    let identity = match client.load(
        &requested,
        format!("mr-cal-{}", wire::random_hex()),
        &mut |_| {},
        &mut confirmed,
    ) {
        Ok(identity) => identity,
        Err(err) => {
            // A correlated success before an interrupted channel close proves ownership.
            if let Some(owned) = confirmed {
                cleanup(&mut connect("llm")?, &owned)?;
            }
            return Err(err);
        }
    };
    let load_ms = start.elapsed().as_millis() as u64;
    *client.deadline() = Instant::now() + wire::TIMEOUT;
    let captured = capture(&mut client, &identity, &requested);
    if captured.is_err() {
        // A failed read may have poisoned the session. Recheck exact identity on a fresh one.
        client = connect("llm")?;
    }
    cleanup(&mut client, &identity)?;
    Ok(CalibrateProfileReply {
        resolved_model_key: requested.model,
        context: params.context,
        max_parallel: params.max_parallel,
        unified_kv_cache: params.unified_kv_cache,
        canonical_settings: captured?,
        load_ms,
    })
}

#[cfg(test)]
mod metadata_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn calibration_resolves_only_unique_keys() {
        let resolve = |s| {
            resolve_key(
                s,
                ["sample", "sample@q4", "other@q4"]
                    .into_iter()
                    .map(String::from),
            )
        };
        assert_eq!(resolve("sample").unwrap(), "sample");
        assert_eq!(resolve("sample@").unwrap(), "sample@q4");
        assert_eq!(resolve("her@q4").unwrap(), "other@q4");
        assert!(resolve("@q4").is_err());
        assert!(resolve("missing").is_err());
    }

    #[test]
    fn calibration_preserves_native_fields_and_rejects_conflicts() {
        let mut params: CalibrateProfileParams = serde_json::from_value(json!({
            "endpoint":"192.0.2.1:1234","model":"sample","context":4096,
            "settings":{"llm.load.flashAttention":true,"llm.load.loadMode":"auto","llm.prediction.temperature":0.2}
        })).unwrap();
        let p = proposal(&params, "sample".into()).unwrap();
        let canonical = serde_json::to_value(
            super::super::lifecycle::bridge::metadata::Settings::from(&p),
        )
        .unwrap();
        let parsed = Profile::parse(
            &json!({"model":"sample","context":4096,"settings":canonical}).to_string(),
        )
        .unwrap();
        assert_eq!(parsed.load, p.load);
        assert_eq!(parsed.prediction, p.prediction);
        assert!(calibrate(params.clone()).is_err());
        params.settings["llm.load.contextLength"] = json!(512);
        assert!(proposal(&params, "sample".into()).is_err());
    }

    fn profiles() -> Vec<Profile> {
        let reply = super::super::lifecycle::bridge::metadata::presets().unwrap();
        assert_eq!(reply.presets.len(), 3);
        assert!(
            serde_json::to_vec(&reply).unwrap().len() + 128
                < modelrelay_plugin_sdk::framing::COMPACT_MAX_FRAME
        );
        reply
            .presets
            .iter()
            .flat_map(|preset| preset.profiles.iter())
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
    fn starter_profiles_pass_structural_validation() {
        let profiles = profiles();
        assert_eq!(profiles.len(), 5);
        for p in profiles {
            assert_eq!(validate_structural(&p), Ok(()));
        }
    }

    #[test]
    fn structural_validation_is_model_agnostic_and_enforces_invariants() {
        let arbitrary = Profile::parse(
            &json!({
                "model": "vendor/arbitrary-70b-gguf",
                "context": 98304,
                "max_parallel": 2,
                "unified_kv_cache": true,
                "settings": {
                    "load": {"fields": [
                        {"key": "llm.load.contextLength", "value": 98304},
                        {"key": "llm.load.numParallelSessions", "value": 2},
                        {"key": "llm.load.useUnifiedKvCache", "value": true},
                        {"key": "llm.load.numCpuExpertLayersRatio", "value": 0.45},
                        {"key": "llm.load.llama.cpuThreadPoolSize", "value": 12},
                        {"key": "llm.load.llama.tryMmap", "value": false},
                        {"key": "llm.load.llama.keepModelInMemory", "value": false},
                        {"key": "llm.load.speculativeDecoding.draftMtp", "value": true},
                        {"key": "llm.load.speculativeDecoding.draftDspark", "value": false},
                        {"key": "llm.load.llama.kCacheQuantizationType", "value": "q8_0"},
                        {"key": "llm.load.llama.vCacheQuantizationType", "value": "q8_0"}
                    ]},
                    "prediction": {"fields": [{"key": "llm.prediction.temperature", "value": 0.7}]}
                }
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(validate_structural(&arbitrary), Ok(()));

        // Mismatched tryMmap=false + keepModelInMemory=true is rejected fail-closed.
        let mut mismatched = arbitrary.clone();
        mismatched
            .load
            .insert("llm.load.llama.keepModelInMemory".into(), json!(true));
        assert!(validate_structural(&mismatched).is_err());

        // Enabling draftDspark is rejected fail-closed.
        let mut bad_dspark = arbitrary.clone();
        bad_dspark.load.insert(
            "llm.load.speculativeDecoding.draftDspark".into(),
            json!(true),
        );
        assert!(validate_structural(&bad_dspark).is_err());

        // Forbidden server-control flag in argumentsOverride is rejected fail-closed.
        let mut bad_override = arbitrary.clone();
        bad_override.load.insert(
            "llm.load.llama.argumentsOverride".into(),
            json!({
                "disabledParameters": [],
                "enabled": true,
                "excludeAllConfig": false,
                "overrideParameters": [{"key": "--host", "value": "0.0.0.0"}]
            }),
        );
        assert!(validate_structural(&bad_override).is_err());

        // Out-of-range expert ratio is rejected fail-closed.
        let mut bad_ratio = arbitrary.clone();
        bad_ratio
            .load
            .insert("llm.load.numCpuExpertLayersRatio".into(), json!(1.5));
        assert!(validate_structural(&bad_ratio).is_err());

        // Out-of-range context length is rejected fail-closed.
        let mut bad_ctx = arbitrary;
        bad_ctx
            .load
            .insert("llm.load.contextLength".into(), json!(128));
        assert!(validate_structural(&bad_ctx).is_err());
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
