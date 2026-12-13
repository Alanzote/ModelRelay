//! Read-only adapter. Each process permits one observation after validation.
mod native {
    #[cfg(test)]
    mod lifecycle;
    pub(crate) mod observation;
    #[cfg(test)]
    mod peer;
    pub(crate) mod wire;
}
mod framing;
mod profile;
use framing::Request;
use profile::Profile;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io, net::SocketAddr};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    endpoint: SocketAddr,
}

fn inspect(params: &str, profiles: &[Profile]) -> Option<Value> {
    let Inspect { endpoint } = serde_json::from_str(params).ok()?;
    let observed = native::observation::inspect(endpoint).ok()?;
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
        let Request { id, method, params } = framing::read(&mut input, previous)?;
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
        framing::reply(&mut output, id, result)?;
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
