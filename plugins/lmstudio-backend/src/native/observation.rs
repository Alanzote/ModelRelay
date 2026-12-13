use super::wire::connect;
use serde_json::Value;
use std::{collections::BTreeMap, net::SocketAddr, time::Instant};
#[derive(Default)]
pub(crate) struct Observation {
    pub model: Option<String>,
    pub load: BTreeMap<String, Value>,
    pub prediction: BTreeMap<String, Value>,
}

pub(crate) fn inspect(endpoint: SocketAddr) -> Result<Observation, ()> {
    let mut client = connect(endpoint)?;
    let deadline = *client.deadline();
    let before = client.resident()?;
    let observation = match &before {
        None => Observation::default(),
        Some(identity) => Observation {
            model: Some(identity.model_key.clone()),
            load: client.config("getLoadConfig", &identity.reference)?,
            prediction: client.config("getBasePredictionConfig", &identity.reference)?,
        },
    };
    if client.resident()? != before || Instant::now() >= deadline {
        return Err(());
    }
    Ok(observation)
}
