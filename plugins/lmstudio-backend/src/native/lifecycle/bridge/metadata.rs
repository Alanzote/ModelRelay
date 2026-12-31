use crate::native::{lifecycle::detail, wire};
use modelrelay_plugin_sdk::{
    EmptyParams,
    backend::{
        DiscoverModelsParams, DiscoverModelsReply, DiscoveredModel, StarterPreset,
        StarterPresetsReply, StarterProfileSpec, StarterRoleSpec, StarterRouteSpec,
    },
    settings::{
        DesktopAutoConfigSpec, DesktopServicePreset, FieldKind, SettingField, SettingsSchemaReply,
        SettingsSection,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{net::SocketAddr, time::Instant};

pub(in crate::native) fn allowed(endpoint: SocketAddr, remote: bool) -> bool {
    endpoint.port() != 0
        && !endpoint.ip().is_unspecified()
        && (remote || endpoint.ip().is_loopback())
}

pub(super) fn query(method: &str, raw: &str) -> Result<Value, Option<String>> {
    match method {
        "discover_models" => {
            serde_json::to_value(discover(serde_json::from_str(raw).map_err(|_| None)?)?)
        }
        "settings_schema" => {
            serde_json::from_str::<EmptyParams>(raw).map_err(|_| None)?;
            serde_json::to_value(schema())
        }
        "starter_presets" => {
            serde_json::from_str::<EmptyParams>(raw).map_err(|_| None)?;
            serde_json::to_value(presets().map_err(|_| detail("invalid starter configuration"))?)
        }
        _ => return Err(None),
    }
    .map_err(|_| None)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Download {
    model_key: String,
    #[serde(rename = "type")]
    kind: String,
    device_identifier: Value,
    display_name: Option<String>,
    size_bytes: Option<u64>,
}

fn discover(params: DiscoverModelsParams) -> Result<DiscoverModelsReply, Option<String>> {
    if !allowed(params.endpoint, params.allow_remote_backend) {
        return Err(detail("invalid catalog endpoint"));
    }
    let until = Instant::now() + wire::TIMEOUT;
    let mut catalog = wire::connect_namespace(params.endpoint, "system")
        .map_err(|_| detail("catalog connection failed"))?;
    *catalog.deadline() = until;
    let result = catalog
        .rpc("listDownloadedModels", None)
        .map_err(|_| detail("catalog query failed"))?;
    parse_catalog(result)
}

pub(in crate::native) fn parse_catalog(
    result: Value,
) -> Result<DiscoverModelsReply, Option<String>> {
    let invalid = || detail("invalid catalog response");
    let items: Vec<Download> = serde_json::from_value(result).map_err(|_| invalid())?;
    let mut models = Vec::new();
    for item in items {
        if item.model_key.trim().is_empty()
            || item.kind.trim().is_empty()
            || !(item.device_identifier.is_null() || item.device_identifier.is_string())
        {
            return Err(invalid());
        }
        if item.kind == "llm" && item.device_identifier.is_null() {
            models.push(DiscoveredModel {
                display_name: item
                    .display_name
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| item.model_key.clone()),
                key: item.model_key,
                kind: item.kind,
                size_bytes: item.size_bytes,
            });
        }
    }
    Ok(DiscoverModelsReply { models })
}

fn schema() -> SettingsSchemaReply {
    let integer = |max| FieldKind::Integer {
        min: Some(1),
        max,
        step: Some(1),
        unit: None,
    };
    let float = |max| FieldKind::Float {
        min: Some(0.),
        max,
        step: None,
        unit: None,
    };
    let field = |key: &str, label: &str, help: &str, kind, advanced, binds_to| SettingField {
        key: key.into(),
        label: label.into(),
        help: Some(help.into()),
        advanced,
        required: true,
        kind,
        default_value: None,
        binds_to,
    };
    SettingsSchemaReply {
        default_endpoint: Some(SocketAddr::from(([127, 0, 0, 1], 1234))),
        supports_local_desktop: true,
        desktop_preset: Some(DesktopAutoConfigSpec {
            image_candidates: if cfg!(target_os = "windows") {
                vec![
                    r"%LOCALAPPDATA%\Programs\LM Studio\LM Studio.exe".into(),
                    r"%ProgramFiles%\LM Studio\LM Studio.exe".into(),
                ]
            } else if cfg!(target_os = "macos") {
                vec!["/Applications/LM Studio.app/Contents/MacOS/LM Studio".into()]
            } else {
                vec![
                    "$HOME/.local/bin/lm-studio".into(),
                    "/opt/lm-studio/lm-studio".into(),
                ]
            },
            launch_args: vec!["--run-as-service".into()],
            window_class: cfg!(target_os = "windows").then(|| "Chrome_WidgetWin_1".into()),
            probe_candidates: if cfg!(target_os = "windows") {
                vec![r"%USERPROFILE%\.lmstudio\bin\lms.exe".into()]
            } else {
                vec!["$HOME/.lmstudio/bin/lms".into()]
            },
            probe_args: vec!["ps".into(), "--json".into()],
            service: Some(DesktopServicePreset {
                status_args: vec!["daemon".into(), "status".into(), "--json".into()],
                start_args: vec![
                    "server".into(),
                    "start".into(),
                    "--bind".into(),
                    "{host}".into(),
                    "--port".into(),
                    "{port}".into(),
                ],
                stop_args: vec!["server".into(), "stop".into()],
            }),
        }),
        sections: vec![
            SettingsSection {
                id: "load".into(),
                title: "Model loading".into(),
                description: Some(
                    "Hardware and engine load settings validated structurally and verified live."
                        .into(),
                ),
                fields: vec![
                    field(
                        "llm.load.contextLength",
                        "Context length",
                        "Tokens available for input and output.",
                        integer(Some(2_097_152)),
                        false,
                        Some(modelrelay_plugin_sdk::settings::ProfileFieldBinding::Context),
                    ),
                    field(
                        "llm.load.numParallelSessions",
                        "Parallel sessions",
                        "Match the profile concurrency limit.",
                        integer(Some(4)),
                        false,
                        Some(modelrelay_plugin_sdk::settings::ProfileFieldBinding::MaxParallel),
                    ),
                    field(
                        "llm.load.useUnifiedKvCache",
                        "Unified KV cache",
                        "Required for concurrent sessions.",
                        FieldKind::Boolean,
                        false,
                        Some(modelrelay_plugin_sdk::settings::ProfileFieldBinding::UnifiedKvCache),
                    ),
                    field(
                        "llm.load.numCpuExpertLayersRatio",
                        "CPU expert fraction",
                        "Fraction of expert layers assigned to the CPU.",
                        float(Some(1.)),
                        true,
                        None,
                    ),
                    field(
                        "llm.load.llama.cpuThreadPoolSize",
                        "CPU threads",
                        "Number of CPU threads allocated to the inference engine.",
                        integer(Some(256)),
                        true,
                        None,
                    ),
                    field(
                        "llm.load.llama.tryMmap",
                        "Use mmap",
                        "Memory-map model weights on load (disable with keepModelInMemory for load-mode none).",
                        FieldKind::Boolean,
                        true,
                        None,
                    ),
                    field(
                        "llm.load.llama.keepModelInMemory",
                        "Keep model in memory (mlock)",
                        "Lock mapped weights in RAM (requires tryMmap=true).",
                        FieldKind::Boolean,
                        true,
                        None,
                    ),
                    field(
                        "llm.load.speculativeDecoding.draftMtp",
                        "MTP speculative decoding",
                        "Enable native multi-token prediction when supported by the model.",
                        FieldKind::Boolean,
                        true,
                        None,
                    ),
                ],
            },
            SettingsSection {
                id: "prediction".into(),
                title: "Prediction".into(),
                description: None,
                fields: vec![
                    field(
                        "llm.prediction.temperature",
                        "Temperature",
                        "Higher values increase sampling randomness.",
                        float(None),
                        false,
                        None,
                    ),
                    field(
                        "llm.prediction.topPSampling",
                        "Top P",
                        "Cumulative probability cutoff when enabled.",
                        float(Some(1.)),
                        false,
                        None,
                    ),
                    field(
                        "llm.prediction.topKSampling",
                        "Top K",
                        "Number of candidate tokens retained.",
                        integer(None),
                        true,
                        None,
                    ),
                ],
            },
        ],
    }
}

#[derive(Serialize, Deserialize)]
struct Fields {
    fields: Vec<Field>,
}
#[derive(Serialize, Deserialize)]
struct Field {
    key: String,
    value: Value,
}
#[derive(Serialize, Deserialize)]
pub(in crate::native) struct Settings {
    load: Fields,
    prediction: Fields,
}
#[derive(Serialize, Deserialize)]
struct Checked<T> {
    checked: bool,
    value: T,
}
impl From<&crate::Profile> for Settings {
    fn from(profile: &crate::Profile) -> Self {
        fn fields(values: &std::collections::BTreeMap<String, Value>) -> Fields {
            Fields {
                fields: values
                    .iter()
                    .map(|(key, value)| Field {
                        key: key.clone(),
                        value: value.clone(),
                    })
                    .collect(),
            }
        }
        Self {
            load: fields(&profile.load),
            prediction: fields(&profile.prediction),
        }
    }
}

fn checked(value: impl Serialize) -> serde_json::Result<Value> {
    serde_json::to_value(Checked {
        checked: true,
        value,
    })
}

fn minimal_profile(
    id: &str,
    context: u32,
    max_parallel: u32,
    unified_kv_cache: bool,
    switch_grace_ms: u64,
) -> serde_json::Result<StarterProfileSpec> {
    let load = Fields {
        fields: vec![
            Field {
                key: "llm.load.contextLength".into(),
                value: context.into(),
            },
            Field {
                key: "llm.load.numParallelSessions".into(),
                value: max_parallel.into(),
            },
            Field {
                key: "llm.load.useUnifiedKvCache".into(),
                value: unified_kv_cache.into(),
            },
            Field {
                key: "llm.load.llama.flashAttention".into(),
                value: true.into(),
            },
            Field {
                key: "llm.load.llama.kCacheQuantizationType".into(),
                value: checked("q8_0")?,
            },
            Field {
                key: "llm.load.llama.vCacheQuantizationType".into(),
                value: checked("q8_0")?,
            },
            Field {
                key: "llm.load.llama.tryMmap".into(),
                value: true.into(),
            },
            Field {
                key: "llm.load.llama.keepModelInMemory".into(),
                value: false.into(),
            },
            Field {
                key: "llm.load.llama.cpuThreadPoolSize".into(),
                value: 8.into(),
            },
        ],
    };
    let prediction = Fields {
        fields: vec![
            Field {
                key: "llm.prediction.temperature".into(),
                value: 1.into(),
            },
            Field {
                key: "llm.prediction.llama.cpuThreads".into(),
                value: 12.into(),
            },
        ],
    };
    Ok(StarterProfileSpec {
        id: id.into(),
        context,
        max_parallel,
        unified_kv_cache,
        switch_grace_ms,
        settings: serde_json::to_value(Settings { load, prediction })?,
    })
}

pub(in crate::native) fn presets() -> serde_json::Result<StarterPresetsReply> {
    let roles = || {
        [
            ("architect", "architect"),
            ("coordinator", "developer"),
            ("developer", "developer"),
        ]
        .into_iter()
        .map(|(id, route)| StarterRoleSpec {
            id: id.into(),
            route: route.into(),
        })
        .collect()
    };
    Ok(StarterPresetsReply {
        presets: vec![
            StarterPreset {
                id: "standard-single".into(),
                name: "Standard Single-Profile (32K, 1 slot)".into(),
                description: "Conservative model-agnostic baseline for 8–16 GB VRAM. Shares one 32K single-slot profile across Architect and Developer with zero profile switches and lets LM Studio pick GPU offload defaults.".into(),
                profiles: vec![minimal_profile("default", 32768, 1, false, 0)?],
                routes: vec![
                    StarterRouteSpec {
                        id: "architect".into(),
                        profile: "default".into(),
                        input_limit: None,
                        output_cap: 8192,
                    },
                    StarterRouteSpec {
                        id: "developer".into(),
                        profile: "default".into(),
                        input_limit: None,
                        output_cap: 8192,
                    },
                ],
                roles: roles(),
            },
            StarterPreset {
                id: "balanced-dual".into(),
                name: "Balanced Dual-Profile (128K + 64K/2)".into(),
                description: "Model-agnostic dual profile for 16–24 GB VRAM. Long-context single-slot Architect (128K) paired with 2-slot unified-KV Developer/Coordinator (64K/2).".into(),
                profiles: vec![
                    minimal_profile("architect", 131072, 1, false, 2000)?,
                    minimal_profile("developer", 65536, 2, true, 1500)?,
                ],
                routes: vec![
                    StarterRouteSpec {
                        id: "architect".into(),
                        profile: "architect".into(),
                        input_limit: None,
                        output_cap: 16384,
                    },
                    StarterRouteSpec {
                        id: "developer".into(),
                        profile: "developer".into(),
                        input_limit: Some(57344),
                        output_cap: 8192,
                    },
                ],
                roles: roles(),
            },
            StarterPreset {
                id: "high-vram-dual".into(),
                name: "High-VRAM Dual-Profile (512K + 192K/2)".into(),
                description: "High-capacity dual profile for 24+ GB VRAM. 512K Architect paired with 192K 2-slot unified-KV Developer/Coordinator. Tune GPU offload or MTP afterward with Benchmarks.".into(),
                profiles: vec![
                    minimal_profile("architect", 524288, 1, true, 2000)?,
                    minimal_profile("developer", 196608, 2, true, 1500)?,
                ],
                routes: vec![
                    StarterRouteSpec {
                        id: "architect".into(),
                        profile: "architect".into(),
                        input_limit: None,
                        output_cap: 32768,
                    },
                    StarterRouteSpec {
                        id: "developer".into(),
                        profile: "developer".into(),
                        input_limit: Some(180224),
                        output_cap: 16384,
                    },
                ],
                roles: roles(),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::TcpListener;

    #[test]
    fn starter_presets_cover_three_hardware_tiers_and_pass_validation() {
        let reply = presets().unwrap();
        assert_eq!(reply.presets.len(), 3);
        for preset in &reply.presets {
            assert!(!preset.profiles.is_empty());
            for spec in &preset.profiles {
                let raw = serde_json::json!({
                    "model": "sample/local-model",
                    "context": spec.context,
                    "max_parallel": spec.max_parallel,
                    "unified_kv_cache": spec.unified_kv_cache,
                    "settings": spec.settings,
                });
                let parsed = crate::Profile::parse(&raw.to_string()).expect("profile parse");
                assert!(!parsed.load.is_empty() && !parsed.prediction.is_empty());
                assert!(parsed.load.contains_key("llm.load.contextLength"));
            }
        }
    }

    #[test]
    fn schema_has_typed_sections() {
        let reply: SettingsSchemaReply =
            serde_json::from_value(query("settings_schema", "{}").unwrap()).unwrap();
        assert_eq!(reply.sections.len(), 2);
        let mut bindings = Vec::new();
        for section in reply.sections {
            assert!(!section.fields.is_empty());
            for field in section.fields {
                assert!(field.key.starts_with(&format!("llm.{}.", section.id)));
                assert!(!field.label.is_empty() && field.help.is_some());
                if let Some(binding) = field.binds_to {
                    bindings.push((field.key, binding));
                }
            }
        }
        assert_eq!(
            bindings,
            vec![
                (
                    "llm.load.contextLength".to_owned(),
                    modelrelay_plugin_sdk::settings::ProfileFieldBinding::Context,
                ),
                (
                    "llm.load.numParallelSessions".to_owned(),
                    modelrelay_plugin_sdk::settings::ProfileFieldBinding::MaxParallel,
                ),
                (
                    "llm.load.useUnifiedKvCache".to_owned(),
                    modelrelay_plugin_sdk::settings::ProfileFieldBinding::UnifiedKvCache,
                ),
            ]
        );
    }

    #[test]
    fn catalog_only_lists_local_llms() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = listener.local_addr().unwrap();
        let peer = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(wire::TIMEOUT)).unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            ws.read().unwrap();
            ws.send(json!({"success":true}).to_string().into()).unwrap();
            let request: Value =
                serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(
                request,
                json!({"type":"rpcCall","callId":0,"endpoint":"listDownloadedModels"})
            );
            ws.send(json!({"type":"rpcResult","callId":0,"result":[
                {"modelKey":"one","type":"llm","deviceIdentifier":null,"displayName":"One","sizeBytes":123},
                {"modelKey":"two","type":"llm","deviceIdentifier":null},
                {"modelKey":"remote","type":"llm","deviceIdentifier":"elsewhere"},
                {"modelKey":"embed","type":"embedding","deviceIdentifier":null}
            ]}).to_string().into()).unwrap();
        });
        let result = query("discover_models", &json!({"endpoint":endpoint}).to_string());
        peer.join().unwrap();
        assert_eq!(
            result.unwrap(),
            json!({"models":[{"key":"one","kind":"llm","display_name":"One","size_bytes":123},{"key":"two","kind":"llm","display_name":"two"}]})
        );
    }

    #[test]
    fn discovery_fails_closed() {
        assert_eq!(
            query("discover_models", r#"{"endpoint":"192.0.2.1:1234"}"#),
            Err(detail("invalid catalog endpoint"))
        );
        assert_eq!(
            parse_catalog(json!([{"modelKey":"private","type":"llm"}])),
            Err(detail("invalid catalog response"))
        );
        assert!(allowed("192.0.2.1:1234".parse().unwrap(), true));
        assert!(!allowed("[::]:1234".parse().unwrap(), true));
        assert!(!allowed("127.0.0.1:0".parse().unwrap(), false));
    }
}
