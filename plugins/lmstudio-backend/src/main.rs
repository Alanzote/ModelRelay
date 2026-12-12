//! Read-only adapter. Each process permits one observation after validation.
mod native;
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::SocketAddr,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: u64,
    method: String,
    params: Box<RawValue>,
}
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    endpoint: SocketAddr,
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

struct Profile {
    model: String,
    load: Values,
    prediction: Values,
}
impl Profile {
    fn parse(params: &str) -> Option<Self> {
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

fn inspect(params: &str, profiles: &[Profile]) -> Option<Value> {
    let Inspect { endpoint } = serde_json::from_str(params).ok()?;
    let observed = native::inspect(endpoint).ok()?;
    let mut matches = Vec::new();
    let state = if let Some(model) = observed.model {
        if observed.load.is_empty() || observed.prediction.is_empty() {
            return None;
        }
        for (index, p) in profiles.iter().enumerate() {
            if p.model == model && p.load == observed.load && p.prediction == observed.prediction {
                matches.push(index);
            }
        }
        "resident"
    } else {
        "empty"
    };
    Some(
        json!({"state":state,"endpoint":endpoint,"matches":matches,"load_fields":observed.load.len(),"prediction_fields":observed.prediction.len()}),
    )
}

fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut previous = 0;
    let mut profiles = Vec::new();
    loop {
        let mut header = [0u8; 4];
        input.read_exact(&mut header)?;
        let n = u32::from_be_bytes(header) as usize;
        if !(1..=65536).contains(&n) {
            return Ok(());
        }
        let mut bytes = vec![0; n];
        input.read_exact(&mut bytes)?;
        serde_json::from_slice::<native::UniqueMembers>(&bytes)?;
        let Request { id, method, params } = serde_json::from_slice(&bytes)?;
        if id <= previous {
            return Ok(());
        }
        let result = match method.as_str() {
            "hello"
                if previous == 0
                    && serde_json::from_str::<Value>(params.get())? == json!({"min":1,"max":1}) =>
            {
                Some(
                    json!({"plugin":"lmstudio","version":1,"capabilities":["validate","inspect","observation"]}),
                )
            }
            "validate" if previous != 0 && profiles.len() < 2048 => Profile::parse(params.get())
                .map(|p| {
                    profiles.push(p);
                    json!({"valid":true})
                }),
            "inspect" if !profiles.is_empty() => inspect(params.get(), &profiles),
            _ => None,
        };
        previous = id;
        let terminal = result.is_none() || method == "inspect";
        let reply = match result {
            Some(value) => json!({"id":id,"result":value}),
            None => json!({"id":id,"error":"rejected"}),
        };
        let body = serde_json::to_vec(&reply)?;
        if body.len() > 65536 {
            return Ok(());
        }
        output.write_all(&(body.len() as u32).to_be_bytes())?;
        output.write_all(&body)?;
        output.flush()?;
        if terminal {
            return Ok(());
        }
    }
}
fn main() {
    if serve().is_err() {
        std::process::exit(1)
    }
}
