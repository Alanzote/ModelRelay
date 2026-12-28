//! Typed `schema: 1` benchmark specification, matrix planner, and vendor-neutral setting overrides.
use modelrelay_ops::{config_mgr::LoadedOperatorConfig, fs_safe::digest};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub const BENCH_SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BenchMode {
    #[default]
    Verify,
    Prefill,
    Sweep,
    Switch,
    Agentic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineMode {
    #[default]
    BackendLifecycle,
    RawEngine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadSuite {
    Single,
    #[default]
    Quick,
    Full,
    MultiTurnTrace,
    PrefillSizes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RankGoal {
    #[default]
    Balanced,
    WallThroughput,
    Decode,
    Prefill,
    LoadTime,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpillPolicy {
    #[serde(default = "default_min_free_vram_mib")]
    pub min_free_vram_mib: f64,
    #[serde(default = "default_min_free_vram_pct")]
    pub min_free_vram_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pcie_rx_warn_kb_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decode_cliff_ratio: Option<f64>,
}

fn default_min_free_vram_mib() -> f64 {
    1024.0
}

fn default_min_free_vram_pct() -> f64 {
    5.0
}

impl Default for SpillPolicy {
    fn default() -> Self {
        Self {
            min_free_vram_mib: default_min_free_vram_mib(),
            min_free_vram_pct: default_min_free_vram_pct(),
            pcie_rx_warn_kb_s: Some(1_500_000),
            decode_cliff_ratio: Some(0.45),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SweepAxis {
    pub key: String,
    pub values: Vec<Value>,
}

fn default_one_u32() -> u32 {
    1
}

fn default_output_tokens() -> u32 {
    256
}

fn default_prefill_sizes() -> Vec<u32> {
    vec![4096, 16384, 32768]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchSpec {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub mode: BenchMode,
    #[serde(default)]
    pub engine: EngineMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtimes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contexts: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<SweepAxis>,
    #[serde(default)]
    pub suite: WorkloadSuite,
    #[serde(default = "default_prefill_sizes")]
    pub prefill_sizes: Vec<u32>,
    #[serde(default = "default_one_u32")]
    pub rounds: u32,
    #[serde(default = "default_output_tokens")]
    pub output_tokens: u32,
    #[serde(default)]
    pub gpu_index: u32,
    #[serde(default)]
    pub spill_policy: SpillPolicy,
    #[serde(default)]
    pub allow_remote_backend: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_preflight_process_check: Option<bool>,
}

fn default_schema() -> u32 {
    BENCH_SCHEMA
}

impl Default for BenchSpec {
    fn default() -> Self {
        Self {
            schema: BENCH_SCHEMA,
            mode: BenchMode::Verify,
            engine: EngineMode::BackendLifecycle,
            backend_id: None,
            profiles: Vec::new(),
            runtimes: Vec::new(),
            model: None,
            runtime_dir: None,
            model_path: None,
            contexts: Vec::new(),
            slots: Vec::new(),
            axes: Vec::new(),
            suite: WorkloadSuite::Quick,
            prefill_sizes: default_prefill_sizes(),
            rounds: 1,
            output_tokens: default_output_tokens(),
            gpu_index: 0,
            spill_policy: SpillPolicy::default(),
            allow_remote_backend: false,
            skip_preflight_process_check: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlannedCandidate {
    pub id: String,
    pub label: String,
    pub base_profile: Option<String>,
    pub backend_id: String,
    pub runtime_id: Option<String>,
    pub model: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub settings: Value,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BenchPlan {
    pub schema: u32,
    pub plan_sha256: String,
    pub mode: BenchMode,
    pub engine: EngineMode,
    pub suite: WorkloadSuite,
    pub rounds: u32,
    pub output_tokens: u32,
    pub prefill_sizes: Vec<u32>,
    pub spill_policy: SpillPolicy,
    pub candidates: Vec<PlannedCandidate>,
    pub estimated_trials: usize,
}

/// Parse a CLI `--set key=v1,v2,v3` specification into a typed `SweepAxis`.
pub fn parse_axis_arg(raw: &str) -> Result<SweepAxis, String> {
    let (key, vals_raw) = raw
        .split_once('=')
        .ok_or_else(|| format!("expected KEY=V1,V2,... in `{raw}`"))?;
    let key = key.trim();
    if key.is_empty() {
        return Err("sweep axis key cannot be empty".into());
    }
    let mut values = Vec::new();
    for item in vals_raw.split(',') {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        values.push(parse_scalar_value(trimmed));
    }
    if values.is_empty() {
        return Err(format!("sweep axis `{key}` requires at least one value"));
    }
    Ok(SweepAxis {
        key: key.to_owned(),
        values,
    })
}

pub fn parse_scalar_value(raw: &str) -> Value {
    if raw.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if raw.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    if let Ok(i) = raw.parse::<i64>() {
        return Value::from(i);
    }
    if let Ok(f) = raw.parse::<f64>()
        && f.is_finite()
    {
        return Value::from(f);
    }
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

/// Apply a key/value override onto an arbitrary backend settings JSON document without hardcoding
/// vendor schemas: supports `{ load: { fields: [{key, value}] }, prediction: { fields: [...] } }`
/// structures as well as flat key-value objects.
pub fn apply_setting_override(settings: &mut Value, key: &str, value: &Value) {
    if let Some(obj) = settings.as_object_mut() {
        // Check structured `{load: {fields: [...]}, prediction: {fields: [...]}}` layout first.
        let target_section = if key.contains(".prediction.") {
            "prediction"
        } else {
            "load"
        };
        if let Some(fields) = obj
            .get_mut(target_section)
            .and_then(Value::as_object_mut)
            .and_then(|sec| sec.get_mut("fields"))
            .and_then(Value::as_array_mut)
        {
            if let Some(existing) = fields
                .iter_mut()
                .find(|entry| entry.get("key").and_then(Value::as_str) == Some(key))
            {
                if let Some(map) = existing.as_object_mut() {
                    map.insert("value".into(), value.clone());
                }
            } else {
                let mut item = Map::new();
                item.insert("key".into(), Value::String(key.to_owned()));
                item.insert("value".into(), value.clone());
                fields.push(Value::Object(item));
            }
            return;
        }
        // Fallback: flat object settings.
        obj.insert(key.to_owned(), value.clone());
    }
}

/// Synchronize profile capacity fields (`context`, `max_parallel`, `unified_kv_cache`) into any
/// mirrored backend settings keys already present in the settings JSON.
pub fn sync_capacity_into_settings(
    settings: &mut Value,
    context: u32,
    max_parallel: u32,
    unified_kv_cache: bool,
) {
    let is_structured = settings
        .get("load")
        .and_then(|l| l.get("fields"))
        .and_then(Value::as_array)
        .is_some();
    if is_structured {
        apply_setting_override(settings, "llm.load.contextLength", &Value::from(context));
        apply_setting_override(
            settings,
            "llm.load.numParallelSessions",
            &Value::from(max_parallel),
        );
        if max_parallel > 1 || unified_kv_cache {
            apply_setting_override(
                settings,
                "llm.load.useUnifiedKvCache",
                &Value::Bool(unified_kv_cache),
            );
        }
    } else if let Some(obj) = settings.as_object_mut() {
        if obj.contains_key("maxParallelPredictions") || max_parallel > 1 {
            obj.insert("maxParallelPredictions".into(), Value::from(max_parallel));
        }
        if obj.contains_key("useUnifiedKvCache") || max_parallel > 1 || unified_kv_cache {
            obj.insert("useUnifiedKvCache".into(), Value::Bool(unified_kv_cache));
        }
    }
}

fn expand_axes(axes: &[SweepAxis]) -> Vec<BTreeMap<String, Value>> {
    let mut combos = vec![BTreeMap::new()];
    for axis in axes {
        let mut next = Vec::with_capacity(combos.len().saturating_mul(axis.values.len()));
        for existing in &combos {
            for v in &axis.values {
                let mut c = existing.clone();
                c.insert(axis.key.clone(), v.clone());
                next.push(c);
            }
        }
        combos = next;
    }
    combos
}

fn short_val(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.replace(['/', '\\', ' ', ':'], "_"),
        other => {
            let s = other.to_string();
            s.chars().take(16).collect()
        }
    }
}

/// Build a deterministic `BenchPlan` from a `BenchSpec` and optional loaded operator config.
pub fn build_plan(
    spec: &BenchSpec,
    loaded: Option<&LoadedOperatorConfig>,
    discovered_runtimes: &[String],
) -> Result<BenchPlan, String> {
    if spec.schema != BENCH_SCHEMA {
        return Err(format!("unsupported benchmark spec schema {}", spec.schema));
    }
    if spec.rounds == 0 || spec.rounds > 20 {
        return Err("rounds must be between 1 and 20".into());
    }
    if spec.output_tokens == 0 || spec.output_tokens > 32_768 {
        return Err("output_tokens must be between 1 and 32768".into());
    }

    let mut candidates = Vec::new();
    let default_backend = spec
        .backend_id
        .clone()
        .or_else(|| {
            loaded
                .and_then(|c| c.relay.backends.first())
                .map(|b| b.id.clone())
        })
        .ok_or_else(|| "no backend configured or specified (--backend)".to_owned())?;

    let selected_profiles: Vec<_> = if let Some(cfg) = loaded {
        if spec.profiles.is_empty() {
            if matches!(spec.mode, BenchMode::Verify | BenchMode::Switch) {
                cfg.relay.profiles.iter().collect()
            } else {
                cfg.relay.profiles.iter().take(1).collect()
            }
        } else {
            let mut list = Vec::new();
            for name in &spec.profiles {
                let prof = cfg
                    .relay
                    .profiles
                    .iter()
                    .find(|p| p.id == *name)
                    .ok_or_else(|| format!("profile `{name}` not found in config/relay.json"))?;
                list.push(prof);
            }
            list
        }
    } else {
        Vec::new()
    };

    if matches!(spec.mode, BenchMode::Switch) && selected_profiles.len() < 2 {
        return Err("switch benchmark requires at least 2 profiles".into());
    }

    let runtimes: Vec<Option<String>> = match spec.engine {
        EngineMode::BackendLifecycle => vec![None],
        EngineMode::RawEngine => {
            if !spec.runtimes.is_empty() {
                spec.runtimes.iter().cloned().map(Some).collect()
            } else if !discovered_runtimes.is_empty() {
                if matches!(spec.mode, BenchMode::Prefill) {
                    discovered_runtimes.iter().cloned().map(Some).collect()
                } else {
                    vec![Some(discovered_runtimes[0].clone())]
                }
            } else {
                return Err(
                    "raw-engine mode requires at least one discovered or --runtime engine".into(),
                );
            }
        }
    };

    let axis_combos = expand_axes(&spec.axes);
    let mut seq = 0usize;

    if selected_profiles.is_empty() {
        // Standalone raw-engine sweep without config/relay.json.
        let model = spec
            .model
            .clone()
            .or_else(|| spec.model_path.clone())
            .ok_or_else(|| "model is required when no operator profile is selected".to_owned())?;
        let contexts = if spec.contexts.is_empty() {
            vec![65_536]
        } else {
            spec.contexts.clone()
        };
        let slots_list = if spec.slots.is_empty() {
            vec![1]
        } else {
            spec.slots.clone()
        };
        for rt in &runtimes {
            for &ctx in &contexts {
                for &slots in &slots_list {
                    let unified = slots > 1;
                    for overrides in &axis_combos {
                        seq += 1;
                        let mut settings = Value::Object(Map::new());
                        sync_capacity_into_settings(&mut settings, ctx, slots, unified);
                        for (k, v) in overrides {
                            apply_setting_override(&mut settings, k, v);
                        }
                        let label =
                            format_candidate_label(None, rt.as_deref(), ctx, slots, overrides);
                        candidates.push(PlannedCandidate {
                            id: format!("c{seq:03}"),
                            label,
                            base_profile: None,
                            backend_id: default_backend.clone(),
                            runtime_id: rt.clone(),
                            model: model.clone(),
                            context: ctx,
                            max_parallel: slots,
                            unified_kv_cache: unified,
                            settings,
                            overrides: overrides.clone(),
                        });
                    }
                }
            }
        }
    } else {
        for prof in selected_profiles {
            let model_key = if let Some(explicit) = &spec.model {
                explicit.clone()
            } else if let Some(cfg) = loaded {
                cfg.relay
                    .models
                    .iter()
                    .find(|m| m.id == prof.model)
                    .map(|m| m.key.clone())
                    .unwrap_or_else(|| prof.model.clone())
            } else {
                prof.model.clone()
            };
            let base_settings: Value = serde_json::from_str(prof.settings.get())
                .map_err(|_| format!("invalid settings JSON in profile `{}`", prof.id))?;
            let contexts = if spec.contexts.is_empty() {
                vec![prof.context]
            } else {
                spec.contexts.clone()
            };
            let slots_list = if spec.slots.is_empty() {
                vec![prof.max_parallel]
            } else {
                spec.slots.clone()
            };
            for rt in &runtimes {
                for &ctx in &contexts {
                    for &slots in &slots_list {
                        let unified = if slots > 1 {
                            true
                        } else {
                            prof.unified_kv_cache
                        };
                        for overrides in &axis_combos {
                            seq += 1;
                            let mut settings = base_settings.clone();
                            sync_capacity_into_settings(&mut settings, ctx, slots, unified);
                            for (k, v) in overrides {
                                apply_setting_override(&mut settings, k, v);
                            }
                            let label = format_candidate_label(
                                Some(&prof.id),
                                rt.as_deref(),
                                ctx,
                                slots,
                                overrides,
                            );
                            candidates.push(PlannedCandidate {
                                id: format!("c{seq:03}"),
                                label,
                                base_profile: Some(prof.id.clone()),
                                backend_id: prof.backend.clone(),
                                runtime_id: rt.clone(),
                                model: model_key.clone(),
                                context: ctx,
                                max_parallel: slots,
                                unified_kv_cache: unified,
                                settings,
                                overrides: overrides.clone(),
                            });
                        }
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return Err("benchmark plan produced zero candidates".into());
    }
    if candidates.len() > 128 {
        return Err(format!(
            "benchmark plan has {} candidates (maximum 128 per run)",
            candidates.len()
        ));
    }

    let cases_per_candidate = match spec.mode {
        BenchMode::Prefill => spec.prefill_sizes.len() * 2,
        BenchMode::Switch => 1,
        BenchMode::Agentic => 1,
        BenchMode::Verify | BenchMode::Sweep => match spec.suite {
            WorkloadSuite::Single => 2,
            WorkloadSuite::Quick => 3,
            WorkloadSuite::Full => 10,
            WorkloadSuite::MultiTurnTrace => 3,
            WorkloadSuite::PrefillSizes => spec.prefill_sizes.len() * 2,
        },
    };
    let estimated_trials = candidates.len() * cases_per_candidate * (spec.rounds as usize);

    let mut plan = BenchPlan {
        schema: BENCH_SCHEMA,
        plan_sha256: String::new(),
        mode: spec.mode,
        engine: spec.engine,
        suite: spec.suite,
        rounds: spec.rounds,
        output_tokens: spec.output_tokens,
        prefill_sizes: spec.prefill_sizes.clone(),
        spill_policy: spec.spill_policy.clone(),
        candidates,
        estimated_trials,
    };
    let canonical = serde_json::to_vec(&plan).map_err(|e| e.to_string())?;
    plan.plan_sha256 = digest(&canonical)?;
    Ok(plan)
}

fn format_candidate_label(
    profile: Option<&str>,
    runtime: Option<&str>,
    context: u32,
    slots: u32,
    overrides: &BTreeMap<String, Value>,
) -> String {
    let mut parts = Vec::new();
    if let Some(p) = profile {
        parts.push(p.to_owned());
    }
    if let Some(rt) = runtime {
        parts.push(rt.to_owned());
    }
    if context.is_multiple_of(1024) {
        parts.push(format!("{}k", context / 1024));
    } else {
        parts.push(format!("ctx{context}"));
    }
    parts.push(format!("p{slots}"));
    for (k, v) in overrides {
        let short_k = k.rsplit('.').next().unwrap_or(k);
        parts.push(format!("{short_k}={}", short_val(v)));
    }
    parts.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn axis_parsing_and_setting_overrides_work_on_structured_and_flat_settings() {
        let axis = parse_axis_arg("llm.load.llama.tryMmap=true,false").unwrap();
        assert_eq!(axis.key, "llm.load.llama.tryMmap");
        assert_eq!(axis.values, vec![json!(true), json!(false)]);

        let mut structured = json!({
            "load": {"fields": [{"key": "llm.load.contextLength", "value": 65536}]},
            "prediction": {"fields": [{"key": "llm.prediction.temperature", "value": 0.0}]}
        });
        apply_setting_override(&mut structured, "llm.load.llama.tryMmap", &json!(false));
        sync_capacity_into_settings(&mut structured, 131_072, 2, true);
        let load_fields = structured["load"]["fields"].as_array().unwrap();
        assert!(
            load_fields
                .iter()
                .any(|f| f["key"] == "llm.load.contextLength" && f["value"] == 131_072)
        );
        assert!(
            load_fields
                .iter()
                .any(|f| f["key"] == "llm.load.numParallelSessions" && f["value"] == 2)
        );
        assert!(
            load_fields
                .iter()
                .any(|f| f["key"] == "llm.load.llama.tryMmap" && f["value"] == false)
        );

        let mut flat = json!({"lanes": 2});
        apply_setting_override(&mut flat, "mtp", &json!(true));
        sync_capacity_into_settings(&mut flat, 65_536, 2, true);
        assert_eq!(flat["mtp"], json!(true));
        assert_eq!(flat["maxParallelPredictions"], json!(2));
        assert_eq!(flat["useUnifiedKvCache"], json!(true));
    }

    #[test]
    fn planner_expands_cartesian_matrix_deterministically() {
        let spec = BenchSpec {
            mode: BenchMode::Sweep,
            engine: EngineMode::RawEngine,
            backend_id: Some("mock-bench".into()),
            runtimes: vec!["rt-a".into()],
            model: Some("mock/model".into()),
            contexts: vec![65_536, 131_072],
            slots: vec![1, 2],
            axes: vec![parse_axis_arg("mtp=false,true").unwrap()],
            suite: WorkloadSuite::Quick,
            rounds: 1,
            ..BenchSpec::default()
        };
        let p1 = build_plan(&spec, None, &[]).unwrap();
        let p2 = build_plan(&spec, None, &[]).unwrap();
        assert_eq!(p1.candidates.len(), 8);
        assert_eq!(p1.plan_sha256, p2.plan_sha256);
        assert_eq!(p1.estimated_trials, 24);
    }
}
