//! Installed SDK 2.1.0 manual llama profile subset. No I/O or inferred CPU defaults.
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

// Protocol field names, not a general SDK implementation. Everything else is rejected.
const DIRECT: &[(&str, &str)] = &[
    ("gpuStrictVramCap", "load.gpuStrictVramCap"),
    ("maxParallelPredictions", "llm.load.numParallelSessions"),
    ("useUnifiedKvCache", "llm.load.useUnifiedKvCache"),
    ("offloadKVCacheToGpu", "llm.load.offloadKVCacheToGpu"),
    ("contextLength", "llm.load.contextLength"),
    ("promptTemplate", "llm.load.promptTemplate"),
    ("evalBatchSize", "llm.load.llama.evalBatchSize"),
    ("physicalBatchSize", "llm.load.llama.physicalBatchSize"),
    ("flashAttention", "llm.load.llama.flashAttention"),
    ("contextCheckpoints", "llm.load.llama.contextCheckpoints"),
    (
        "reasoningBudgetMessage",
        "llm.load.llama.reasoningBudgetMessage",
    ),
    (
        "speculativeDraftMtp",
        "llm.load.speculativeDecoding.draftMtp",
    ),
    (
        "speculativeDraftSimple",
        "llm.load.speculativeDecoding.draftSimple",
    ),
    (
        "speculativeDraftModel",
        "llm.load.speculativeDecoding.draftModel",
    ),
    (
        "speculativeDraftMaxTokens",
        "llm.load.speculativeDecoding.draftMaxTokens",
    ),
    (
        "speculativeDraftMinTokens",
        "llm.load.speculativeDecoding.draftMinTokens",
    ),
    (
        "speculativeDraftMinContinueProbability",
        "llm.load.speculativeDecoding.draftMinContinueProbability",
    ),
    ("keepModelInMemory", "llm.load.llama.keepModelInMemory"),
    ("useFp16ForKVCache", "llm.load.llama.useFp16ForKVCache"),
    ("tryMmap", "llm.load.llama.tryMmap"),
    ("tryDirectIO", "llm.load.llama.tryDirectIO"),
    ("lazyMode", "llm.load.lazyMode"),
    (
        "llamaCppArgumentsOverride",
        "llm.load.llama.argumentsOverride",
    ),
    ("numExperts", "llm.load.numExperts"),
];
const CHECKED: &[(&str, &str)] = &[
    ("ropeFrequencyBase", "llm.load.llama.ropeFrequencyBase"),
    ("ropeFrequencyScale", "llm.load.llama.ropeFrequencyScale"),
    ("seed", "llm.load.seed"),
    (
        "llamaKCacheQuantizationType",
        "llm.load.llama.kCacheQuantizationType",
    ),
    (
        "llamaVCacheQuantizationType",
        "llm.load.llama.vCacheQuantizationType",
    ),
];
fn object(v: &Value, keys: &[&str]) -> Result<(), Invalid> {
    let o = v.as_object().ok_or(Invalid)?;
    if o.len() != keys.len() || !keys.iter().all(|k| o.contains_key(*k)) {
        return Err(Invalid);
    }
    Ok(())
}
fn integer(v: &Value, min: u64) -> bool {
    v.as_u64()
        .is_some_and(|n| (min..=9_007_199_254_740_991).contains(&n))
}
fn ratio(v: &Value) -> bool {
    v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n))
}

/// Deliberately requires the complete 31-field manual profile shape. Other SDK configurations
/// (automatic placement, MLX, enabled speculation, extra GPU options) remain unsupported.
pub fn convert(bytes: &[u8]) -> Result<Value, Invalid> {
    if bytes.len() > crate::MAX_MESSAGE_BYTES {
        return Err(Invalid);
    }
    let crate::UniqueValue(p) = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    let mut keys: Vec<_> = DIRECT.iter().chain(CHECKED).map(|(k, _)| *k).collect();
    keys.extend(["autoFit", "gpu"]);
    object(&p, &keys)?;
    if p["autoFit"] != false {
        return Err(Invalid);
    }
    for k in [
        "gpuStrictVramCap",
        "useUnifiedKvCache",
        "offloadKVCacheToGpu",
        "flashAttention",
        "keepModelInMemory",
        "useFp16ForKVCache",
        "tryMmap",
        "tryDirectIO",
    ] {
        if !p[k].is_boolean() {
            return Err(Invalid);
        }
    }
    for k in [
        "maxParallelPredictions",
        "contextLength",
        "evalBatchSize",
        "physicalBatchSize",
        "numExperts",
    ] {
        if !integer(&p[k], 1) {
            return Err(Invalid);
        }
    }
    for k in [
        "contextCheckpoints",
        "speculativeDraftMaxTokens",
        "speculativeDraftMinTokens",
    ] {
        if !integer(&p[k], 0) {
            return Err(Invalid);
        }
    }
    if p["speculativeDraftMinTokens"].as_u64() > p["speculativeDraftMaxTokens"].as_u64()
        || !ratio(&p["speculativeDraftMinContinueProbability"])
        || !p["reasoningBudgetMessage"].is_string()
        || p["speculativeDraftMtp"] != false
        || p["speculativeDraftSimple"] != false
        || p["speculativeDraftModel"] != ""
        || !matches!(p["lazyMode"].as_str(), Some("auto" | "on" | "off"))
    {
        return Err(Invalid);
    }
    object(
        &p["gpu"],
        &[
            "splitStrategy",
            "disabledGpus",
            "ratio",
            "numCpuExpertLayersRatio",
        ],
    )?;
    if p["gpu"]["splitStrategy"] != "evenly"
        || p["gpu"]["disabledGpus"] != json!([])
        || !ratio(&p["gpu"]["ratio"])
        || !ratio(&p["gpu"]["numCpuExpertLayersRatio"])
    {
        return Err(Invalid);
    }
    object(&p["promptTemplate"], &["type", "jinjaPromptTemplate"])?;
    object(&p["promptTemplate"]["jinjaPromptTemplate"], &["template"])?;
    if p["promptTemplate"]["type"] != "jinja"
        || !p["promptTemplate"]["jinjaPromptTemplate"]["template"].is_string()
    {
        return Err(Invalid);
    }
    let args = &p["llamaCppArgumentsOverride"];
    object(
        args,
        &[
            "enabled",
            "disabledParameters",
            "overrideParameters",
            "excludeAllConfig",
        ],
    )?;
    if !args["enabled"].is_boolean()
        || !args["excludeAllConfig"].is_boolean()
        || !args["disabledParameters"]
            .as_array()
            .is_some_and(|a| a.iter().all(Value::is_string))
    {
        return Err(Invalid);
    }
    for arg in args["overrideParameters"].as_array().ok_or(Invalid)? {
        object(arg, &["key", "value"])?;
        if !arg["key"].is_string() || !arg["value"].is_string() {
            return Err(Invalid);
        }
    }
    let mut fields = BTreeMap::new();
    for &(public, native) in DIRECT {
        fields.insert(native.to_owned(), p[public].clone());
    }
    for &(public, native) in CHECKED {
        let v = &p[public];
        let quant = public.ends_with("QuantizationType");
        let valid = if quant {
            matches!(
                v.as_str(),
                Some("f32" | "f16" | "q8_0" | "q4_0" | "q4_1" | "iq4_nl" | "q5_0" | "q5_1")
            )
        } else if public == "seed" {
            v.as_i64()
                .is_some_and(|n| n.unsigned_abs() <= 9_007_199_254_740_991)
        } else {
            v.is_number()
        };
        if v != false && !valid {
            return Err(Invalid);
        }
        fields.insert(native.to_owned(), json!({"checked": v != false, "value": if v == false { if quant {json!("f16")} else {json!(0)} } else {v.clone()}}));
    }
    for engine in ["llama", "mlx", "yuzu", "vllm"] {
        fields.insert(format!("llm.load.{engine}.autoFit"), json!(false));
    }
    fields.insert(
        "llm.load.llama.acceleration.offloadRatio".into(),
        p["gpu"]["ratio"].clone(),
    );
    fields.insert(
        "llm.load.numCpuExpertLayersRatio".into(),
        p["gpu"]["numCpuExpertLayersRatio"].clone(),
    );
    fields.insert(
        "load.gpuSplitConfig".into(),
        json!({"strategy":"evenly", "disabledGpus":[], "priority":[], "customRatio":[]}),
    );
    for mode in [
        "draftDflashSidecar",
        "draftDsparkSidecar",
        "draftMtpSidecar",
    ] {
        fields.insert(format!("llm.load.speculativeDecoding.{mode}"), json!(false));
    }
    Ok(
        json!({"fields":fields.into_iter().map(|(key,value)| json!({"key":key,"value":value})).collect::<Vec<_>>()}),
    )
}

/// Validated intended load configuration; only the qualified public manual converter creates it.
pub struct ValidatedProfile {
    native: Value,
}
/// Explicit adapter-local requirement from the eight-thread qualification manifest.
/// This is not a backend default or a public SDK load-profile field.
#[derive(Clone, Copy, Debug)]
pub enum LoadSupplement {
    EightCpuThreads,
}
impl ValidatedProfile {
    /// Validate every public profile field first, then bind the explicitly selected supplement
    /// into both the load draft and the complete exact verification identity.
    pub fn with_supplement(bytes: &[u8], supplement: LoadSupplement) -> Result<Self, Invalid> {
        let mut profile = Self::from_profile(bytes)?;
        match supplement {
            LoadSupplement::EightCpuThreads => {
                profile.native["fields"]
                    .as_array_mut()
                    .ok_or(Invalid)?
                    .push(json!({"key":"llm.load.llama.cpuThreadPoolSize","value":8}));
            }
        }
        Ok(profile)
    }
    pub fn from_profile(bytes: &[u8]) -> Result<Self, Invalid> {
        Ok(Self {
            native: convert(bytes)?,
        })
    }
    pub fn native(&self) -> &Value {
        &self.native
    }
}

pub fn native_map(v: &Value) -> Result<BTreeMap<String, Value>, Invalid> {
    object(v, &["fields"])?;
    let mut out = BTreeMap::new();
    for f in v["fields"].as_array().ok_or(Invalid)? {
        object(f, &["key", "value"])?;
        let key = f["key"].as_str().filter(|k| !k.is_empty()).ok_or(Invalid)?;
        if out.insert(key.to_owned(), f["value"].clone()).is_some() {
            return Err(Invalid);
        }
    }
    Ok(out)
}

/// Full canonical JSON identity, not a cryptographic digest. Unordered keys; exact values.
/// Keeping the full string avoids introducing a hashing dependency or collision assumption.
pub fn fingerprint(v: &Value) -> Result<String, Invalid> {
    serde_json::to_string(&native_map(v)?).map_err(|_| Invalid)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Comparison {
    pub missing: Vec<String>,
    pub different: Vec<String>,
    /// Retained and explicitly unclassified; ownership never accepts these silently.
    pub additional_backend_unclassified: BTreeMap<String, Value>,
}
impl Comparison {
    pub fn exact(&self) -> bool {
        self.missing.is_empty()
            && self.different.is_empty()
            && self.additional_backend_unclassified.is_empty()
    }
}
pub fn compare(expected: &Value, actual: &Value) -> Result<Comparison, Invalid> {
    let e = native_map(expected)?;
    let a = native_map(actual)?;
    Ok(Comparison {
        missing: e.keys().filter(|k| !a.contains_key(*k)).cloned().collect(),
        different: e
            .iter()
            .filter(|(k, v)| a.get(*k).is_some_and(|x| x != *v))
            .map(|(k, _)| k.clone())
            .collect(),
        additional_backend_unclassified: a
            .into_iter()
            .filter(|(k, _)| !e.contains_key(k))
            .collect(),
    })
}
