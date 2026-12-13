use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Validation {
    model: String,
    context: u32,
    settings: Settings,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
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

#[derive(PartialEq)]
pub(crate) struct Profile {
    pub model: String,
    pub load: Values,
    pub prediction: Values,
}
impl Profile {
    pub fn parse(params: &str) -> Option<Self> {
        let v: Validation = serde_json::from_str(params).ok()?;
        let load = v.settings.load.checked()?;
        let prediction = v.settings.prediction.checked()?;
        if v.model.trim().is_empty()
            || v.context == 0
            || load.get("llm.load.contextLength")?.as_u64() != Some(v.context.into())
        {
            return None;
        }
        Some(Self {
            model: v.model,
            load,
            prediction,
        })
    }
}
