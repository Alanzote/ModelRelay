use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Validation {
    model: String,
    context: u32,
    settings: Settings,
    #[serde(default = "single_slot")]
    max_parallel: u32,
    #[serde(default)]
    unified_kv_cache: bool,
}
fn single_slot() -> u32 {
    1
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    load: Fields,
    prediction: Fields,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    fields: Vec<Field>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    key: String,
    value: Value,
}

type Values = BTreeMap<String, Value>;
impl Fields {
    fn checked(self) -> Option<Values> {
        let mut map = Values::new();
        for field in self.fields {
            if field.key.trim().is_empty() || map.insert(field.key, field.value).is_some() {
                return None;
            }
        }
        (!map.is_empty()).then_some(map)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Profile {
    pub model: String,
    pub load: Values,
    pub prediction: Values,
}
impl Profile {
    pub fn parse(params: &str) -> Option<Self> {
        let v: Validation = serde_json::from_str(params).ok()?;
        let profile = Self::from_settings(v.model, v.context, v.settings)?;
        let parallel = profile.load.get("llm.load.numParallelSessions");
        let unified = profile
            .load
            .get("llm.load.useUnifiedKvCache")
            .map_or(Some(false), Value::as_bool)?;
        if !(1..=4).contains(&v.max_parallel)
            || parallel.map_or(Some(1), Value::as_u64) != Some(v.max_parallel.into())
            || (v.max_parallel > 1 && !v.unified_kv_cache)
            || (v.unified_kv_cache && !unified)
        {
            return None;
        }
        Some(profile)
    }

    pub(crate) fn from_settings(model: String, context: u32, settings: Settings) -> Option<Self> {
        let mut load = settings.load.checked()?;
        // The SDK's maxParallelPredictions option is serialized on the
        // native wire as numParallelSessions. Never transmit conflicting keys.
        if let Some(slots) = load.remove("llm.load.maxParallelPredictions")
            && load
                .insert("llm.load.numParallelSessions".into(), slots.clone())
                .is_some_and(|other| other != slots)
        {
            return None;
        }
        let prediction = settings.prediction.checked()?;
        if model.trim().is_empty()
            || context == 0
            || load.get("llm.load.contextLength")?.as_u64() != Some(context.into())
        {
            return None;
        }
        Some(Self {
            model,
            load,
            prediction,
        })
    }
}

#[test]
fn parallel_option_maps_to_one_native_setting() {
    use serde_json::json;
    let mut validation = json!({
        "model":"fixture","context":8192,"max_parallel":2,"unified_kv_cache":true,
        "settings":{
            "load":{"fields":[
                {"key":"llm.load.contextLength","value":8192},
                {"key":"llm.load.useUnifiedKvCache","value":true},
                {"key":"llm.load.maxParallelPredictions","value":2}
            ]},
            "prediction":{"fields":[{"key":"prediction.fixture","value":1}]}
        }
    });
    let profile = Profile::parse(&validation.to_string()).unwrap();
    assert_eq!(profile.load["llm.load.numParallelSessions"], 2);
    assert!(!profile.load.contains_key("llm.load.maxParallelPredictions"));
    validation["settings"]["load"]["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key":"llm.load.numParallelSessions","value":1}));
    assert!(Profile::parse(&validation.to_string()).is_none());
}
