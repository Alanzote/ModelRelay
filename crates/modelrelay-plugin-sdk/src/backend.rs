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

/// Optional backend plugin capability for discovering and launching isolated raw
/// engine benchmark processes (outside the managed desktop server).
pub const CAP_RAW_ENGINE_BENCHMARK: &str = "raw_engine_benchmark";

/// Optional single-load capture of the backend's effective profile settings.
pub const CAP_PROFILE_CALIBRATION: &str = "profile_calibration";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalibrateProfileParams {
    pub endpoint: SocketAddr,
    pub model: String,
    pub context: u32,
    #[serde(default = "default_min_idle_checks")]
    pub max_parallel: u32,
    #[serde(default)]
    pub unified_kv_cache: bool,
    pub settings: Value,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_remote_backend: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalibrateProfileReply {
    pub resolved_model_key: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub canonical_settings: Value,
    pub load_ms: u64,
}

fn default_raw_engine_timeout_ms() -> u64 {
    600_000
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineDiscoverParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineRuntimeInfo {
    pub id: String,
    pub version: String,
    pub variant: String,
    pub build: String,
    pub exe_sha256: String,
    #[serde(default)]
    pub exact_token_eval: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineModelInfo {
    pub id: String,
    pub display_name: String,
    pub primary_path: String,
    pub shard_count: u32,
    pub total_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmproj_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_sha256_prefix: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineDiscoverReply {
    pub runtimes: Vec<RawEngineRuntimeInfo>,
    pub models: Vec<RawEngineModelInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sweepable_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineStartParams {
    pub runtime_id: String,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    pub context: u32,
    #[serde(default = "default_min_idle_checks")]
    pub max_parallel: u32,
    #[serde(default)]
    pub unified_kv_cache: bool,
    pub settings: Value,
    #[serde(default = "default_raw_engine_timeout_ms")]
    pub timeout_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineStartReply {
    pub session_id: String,
    pub endpoint: SocketAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub load_ms: u64,
    #[serde(default)]
    pub exact_token_eval: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_modules: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved_flags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawEngineStopParams {
    pub session_id: String,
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
    fn calibration_contracts_roundtrip() {
        let p: CalibrateProfileParams = serde_json::from_value(json!({
            "endpoint":"127.0.0.1:1234","model":"sample","context":8192,"settings":{}
        }))
        .unwrap();
        assert_eq!(p.max_parallel, 1);
        assert!(!p.unified_kv_cache && !p.allow_remote_backend);
        let mut wire = serde_json::to_value(&p).unwrap();
        assert!(wire.get("allow_remote_backend").is_none());
        assert_eq!(
            serde_json::from_value::<CalibrateProfileParams>(wire.clone()).unwrap(),
            p
        );
        wire["extra"] = json!(1);
        assert!(serde_json::from_value::<CalibrateProfileParams>(wire).is_err());
        let r = CalibrateProfileReply {
            resolved_model_key: p.model,
            context: p.context,
            max_parallel: 1,
            unified_kv_cache: false,
            canonical_settings: json!({"option":true}),
            load_ms: 17,
        };
        let mut wire = serde_json::to_value(&r).unwrap();
        assert_eq!(
            serde_json::from_value::<CalibrateProfileReply>(wire.clone()).unwrap(),
            r
        );
        wire["extra"] = json!(true);
        assert!(serde_json::from_value::<CalibrateProfileReply>(wire).is_err());
    }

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

    #[test]
    fn raw_engine_benchmark_contracts_roundtrip_and_reject_unknown_fields() {
        let discover: RawEngineDiscoverParams = serde_json::from_str("{}").unwrap();
        assert_eq!(discover, RawEngineDiscoverParams::default());
        assert!(serde_json::from_str::<RawEngineDiscoverParams>(r#"{"bad":1}"#).is_err());

        let reply = RawEngineDiscoverReply {
            runtimes: vec![RawEngineRuntimeInfo {
                id: "llama.cpp-2.90.0-cuda11".into(),
                version: "2.90.0".into(),
                variant: "cuda11".into(),
                build: "commit abc123".into(),
                exe_sha256: "a".repeat(64),
                exact_token_eval: true,
            }],
            models: vec![RawEngineModelInfo {
                id: "sample/model".into(),
                display_name: "Sample Model".into(),
                primary_path: r"C:\Models\sample.gguf".into(),
                shard_count: 1,
                total_bytes: 1024,
                mmproj_path: None,
                model_sha256_prefix: Some("deadbeef".into()),
            }],
            sweepable_keys: vec!["llm.load.contextLength".into()],
        };
        let encoded = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            serde_json::from_str::<RawEngineDiscoverReply>(&encoded).unwrap(),
            reply
        );

        let start: RawEngineStartParams = serde_json::from_str(
            r#"{"runtime_id":"rt","model_id":"m","context":131072,"settings":{}}"#,
        )
        .unwrap();
        assert_eq!(start.max_parallel, 1);
        assert!(!start.unified_kv_cache);
        assert_eq!(start.timeout_ms, 600_000);
        assert!(
            serde_json::from_str::<RawEngineStartParams>(
                r#"{"runtime_id":"rt","model_id":"m","context":131072,"settings":{},"extra":1}"#
            )
            .is_err()
        );

        let started = RawEngineStartReply {
            session_id: "sess-1".into(),
            endpoint: "127.0.0.1:41234".parse().unwrap(),
            api_key: Some("ephemeral".into()),
            load_ms: 8500,
            exact_token_eval: true,
            verified_modules: vec!["ggml-cuda.dll".into()],
            resolved_flags: vec!["--ctx-size".into(), "131072".into()],
        };
        let s_enc = serde_json::to_string(&started).unwrap();
        assert_eq!(
            serde_json::from_str::<RawEngineStartReply>(&s_enc).unwrap(),
            started
        );

        let stop = RawEngineStopParams {
            session_id: "sess-1".into(),
        };
        assert_eq!(
            serde_json::from_str::<RawEngineStopParams>(&serde_json::to_string(&stop).unwrap())
                .unwrap(),
            stop
        );
    }
}
