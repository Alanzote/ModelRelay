//! Shared typed contracts and observer runner for `backend` plugins (`kind: "backend"`).
use crate::{
    framing::{self, COMPACT_MAX_FRAME},
    manifest::{HelloParams, HelloReply},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::{io, net::SocketAddr};

#[derive(Serialize)]
pub struct ValidateParams<'a> {
    pub model: &'a str,
    pub context: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_parallel: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unified_kv_cache: Option<bool>,
    pub settings: &'a RawValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateReply {
    pub valid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndpointParams {
    pub endpoint: SocketAddr,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectReply {
    pub state: String,
    pub endpoint: SocketAddr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Residency {
    Empty,
    Resident,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationReply {
    pub endpoint: SocketAddr,
    pub state: Residency,
    pub load_fields: usize,
    pub prediction_fields: usize,
    pub matches: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliedReply {
    pub applied: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorBeginParams {
    pub endpoint: SocketAddr,
    pub exclusive_use: bool,
    pub identifier_unload_race: bool,
    pub experimental_idle: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_remote_backend: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoverModelsParams {
    pub endpoint: SocketAddr,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_remote_backend: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveredModel {
    pub key: String,
    pub display_name: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoverModelsReply {
    pub models: Vec<DiscoveredModel>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterProfileSpec {
    pub id: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub switch_grace_ms: u64,
    pub settings: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterRouteSpec {
    pub id: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_limit: Option<u32>,
    pub output_cap: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterRoleSpec {
    pub id: String,
    pub route: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub profiles: Vec<StarterProfileSpec>,
    pub routes: Vec<StarterRouteSpec>,
    pub roles: Vec<StarterRoleSpec>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterPresetsReply {
    pub presets: Vec<StarterPreset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualifyBeginParams {
    pub endpoint: SocketAddr,
    pub max_requests: u64,
    pub remaining_ms: u64,
    pub exclusive_use: bool,
    pub identifier_unload_race: bool,
    pub experimental_idle: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeginReply {
    pub endpoint: SocketAddr,
    pub run: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResidentSpec {
    pub instance: String,
    pub profile: String,
    pub model: String,
    pub context: u32,
    pub settings: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotReply {
    pub epoch: u64,
    pub resident: Option<ResidentSpec>,
    pub idle: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadParams {
    pub epoch: u64,
    pub resident: ResidentSpec,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnloadParams {
    pub epoch: u64,
    pub instance: String,
}

fn default_min_idle_checks() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitIdleParams {
    pub epoch: u64,
    pub instance: String,
    pub timeout_ms: u64,
    #[serde(default = "default_min_idle_checks")]
    pub min_idle_checks: u32,
    #[serde(default)]
    pub dwell_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitIdleReply {
    pub epoch: u64,
    pub resident: Option<ResidentSpec>,
    pub idle: bool,
    pub settled_ms: u64,
    pub polls: u32,
}

/// Typed base trait for read-only backend observation plugins (`observation` capability).
pub trait ObserverPlugin {
    fn id(&self) -> &'static str;
    fn validate(&mut self, raw_params: &str) -> bool;
    fn inspect(&mut self, params: EndpointParams) -> Option<ObservationReply>;
}

/// Run a read-only `ObserverPlugin` over the standard ModelRelay length-prefixed JSON stdio transport.
/// Each process permits at most one `inspect` after `validate` and rejects all mutation methods.
pub fn serve_observer<P: ObserverPlugin>(plugin: &mut P) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut previous = 0;
    let mut validated = 0usize;
    loop {
        let req = framing::read_request(&mut input, previous, COMPACT_MAX_FRAME)?;
        let id = req.id;
        let is_hello = previous == 0;
        previous = id;
        match req.method.as_str() {
            "hello" if is_hello => match serde_json::from_str::<HelloParams>(req.params.get()) {
                Ok(HelloParams { min: 1, max: 1 }) => {
                    framing::write_result(
                        &mut output,
                        id,
                        HelloReply {
                            plugin: plugin.id().to_owned(),
                            version: 1,
                            capabilities: vec![
                                "validate".to_owned(),
                                "inspect".to_owned(),
                                "observation".to_owned(),
                            ],
                        },
                    )?;
                }
                _ => {
                    framing::write_rejected(&mut output, id, None)?;
                    return Ok(());
                }
            },
            "validate" if !is_hello && validated < 2048 && plugin.validate(req.params.get()) => {
                validated += 1;
                framing::write_result(&mut output, id, ValidateReply { valid: true })?;
            }
            "inspect" if validated > 0 => {
                match serde_json::from_str::<EndpointParams>(req.params.get())
                    .ok()
                    .and_then(|p| plugin.inspect(p))
                {
                    Some(reply) => framing::write_result(&mut output, id, reply)?,
                    None => framing::write_rejected(&mut output, id, None)?,
                }
                return Ok(());
            }
            _ => {
                framing::write_rejected(&mut output, id, None)?;
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wait_idle_contracts_roundtrip_and_reject_unknown_fields() {
        let p: WaitIdleParams =
            serde_json::from_str(r#"{"epoch":1,"instance":"mr-1","timeout_ms":15000}"#).unwrap();
        assert_eq!(p.min_idle_checks, 1);
        assert_eq!(p.dwell_ms, 0);
        let raw = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<WaitIdleParams>(&raw).unwrap(), p);

        assert!(
            serde_json::from_str::<WaitIdleParams>(
                r#"{"epoch":1,"instance":"mr-1","timeout_ms":15000,"extra":true}"#
            )
            .is_err()
        );

        let r = WaitIdleReply {
            epoch: 1,
            resident: Some(ResidentSpec {
                instance: "mr-1".into(),
                profile: "developer".into(),
                model: "m".into(),
                context: 131072,
                settings: json!({"lanes": 1}),
            }),
            idle: true,
            settled_ms: 42,
            polls: 2,
        };
        let encoded = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<WaitIdleReply>(&encoded).unwrap(), r);
        assert!(
            serde_json::from_str::<WaitIdleReply>(
                r#"{"epoch":1,"resident":null,"idle":true,"settled_ms":1,"polls":1,"extra":1}"#
            )
            .is_err()
        );
    }
}
