//! Shared cross-platform plugin protocol contracts, length-prefixed JSON stdio transport,
//! and typed plugin base traits (`ProviderPlugin`, `SkillBindingPlugin`, `IntegrationPlugin`,
//! `ObserverPlugin`).
//!
//! Both `modelrelay-core` / `modelrelay-ops` / `modelrelay-cli` and out-of-process plugins
//! import these exact types so wire envelopes, handshakes, and method payloads stay
//! compile-time synchronized.
pub mod backend;
pub mod framing;
pub mod integration;
pub mod manifest;
pub mod provider;
pub mod settings;
pub mod skill_binding;

use serde::{Deserialize, Serialize};

/// Empty `{}` JSON object parameter for zero-argument RPC methods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmptyParams {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        backend::{
            DiscoverModelsParams, DiscoverModelsReply, DiscoveredModel, OperatorBeginParams,
            StarterPreset, StarterPresetsReply, StarterProfileSpec, StarterRoleSpec,
            StarterRouteSpec,
        },
        framing::{DEFAULT_MAX_FRAME, IncomingReply, OutgoingRequest},
        integration::{IntegrationPlugin, serve_integration_io},
        manifest::HelloParams,
        provider::{ConfigLocationReply, McpDeliveryMode, McpDeliveryParams},
        settings::{
            EnumOption, FieldKind, SettingField, SettingValue, SettingsSchemaReply, SettingsSection,
        },
        skill_binding::{BindingParams, SkillBindingPayload},
    };
    use std::io::{Cursor, Read};

    fn frame_request<P: Serialize>(id: u64, method: &str, params: P) -> Vec<u8> {
        let body = serde_json::to_vec(&OutgoingRequest { id, method, params }).unwrap();
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(&body);
        out
    }

    fn read_replies(mut bytes: &[u8]) -> Vec<IncomingReply> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            let mut hdr = [0u8; 4];
            bytes.read_exact(&mut hdr).unwrap();
            let len = u32::from_be_bytes(hdr) as usize;
            assert!(len > 0 && len <= DEFAULT_MAX_FRAME);
            let (body, rest) = bytes.split_at(len);
            bytes = rest;
            out.push(serde_json::from_slice(body).unwrap());
        }
        out
    }

    #[test]
    fn operator_begin_omits_false_remote_flag_for_wire_compat() {
        let local = OperatorBeginParams {
            endpoint: "127.0.0.1:1234".parse().unwrap(),
            exclusive_use: true,
            identifier_unload_race: true,
            experimental_idle: true,
            allow_remote_backend: false,
        };
        let encoded = serde_json::to_string(&local).unwrap();
        assert!(!encoded.contains("allow_remote_backend"));
        let decoded: OperatorBeginParams = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, local);

        let remote = OperatorBeginParams {
            allow_remote_backend: true,
            ..local
        };
        let encoded_remote = serde_json::to_string(&remote).unwrap();
        assert!(encoded_remote.contains("\"allow_remote_backend\":true"));
        let decoded_remote: OperatorBeginParams = serde_json::from_str(&encoded_remote).unwrap();
        assert_eq!(decoded_remote, remote);
    }

    #[test]
    fn binding_params_accept_empty_and_skills_dir() {
        let empty: BindingParams = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.skills_dir, None);
        let with_dir: BindingParams =
            serde_json::from_str(r#"{"skills_dir":".agents/skills"}"#).unwrap();
        assert_eq!(with_dir.skills_dir.as_deref(), Some(".agents/skills"));
    }

    #[test]
    fn settings_schema_and_backend_discovery_round_trip() {
        let schema = SettingsSchemaReply {
            default_endpoint: Some("127.0.0.1:8080".parse().unwrap()),
            supports_local_desktop: true,
            desktop_preset: None,
            sections: vec![SettingsSection {
                id: "load".into(),
                title: "Load settings".into(),
                description: Some("Backend profile options".into()),
                fields: vec![
                    SettingField {
                        key: "target".into(),
                        label: "Target".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Enum {
                            options: vec![EnumOption {
                                value: "provider".into(),
                                label: "Provider only".into(),
                            }],
                        },
                        default_value: Some(SettingValue::String("provider".into())),
                        binds_to: None,
                    },
                    SettingField {
                        key: "context".into(),
                        label: "Context".into(),
                        help: Some("Token budget".into()),
                        advanced: true,
                        required: false,
                        kind: FieldKind::Integer {
                            min: Some(4096),
                            max: Some(524288),
                            step: Some(4096),
                            unit: Some("tokens".into()),
                        },
                        default_value: Some(SettingValue::Int(131072)),
                        binds_to: Some(settings::ProfileFieldBinding::Context),
                    },
                ],
            }],
        };
        let json = serde_json::to_string(&schema).unwrap();
        assert!(json.contains("\"binds_to\":\"context\""));
        let back: SettingsSchemaReply = serde_json::from_str(&json).unwrap();
        assert_eq!(back, schema);

        let discover_req = DiscoverModelsParams {
            endpoint: "127.0.0.1:1234".parse().unwrap(),
            allow_remote_backend: false,
        };
        let discover_json = serde_json::to_string(&discover_req).unwrap();
        assert!(!discover_json.contains("allow_remote_backend"));
        let reply = DiscoverModelsReply {
            models: vec![DiscoveredModel {
                key: "qwen/sample".into(),
                display_name: "Sample".into(),
                kind: "llm".into(),
                size_bytes: Some(1024),
            }],
        };
        assert_eq!(
            serde_json::from_str::<DiscoverModelsReply>(&serde_json::to_string(&reply).unwrap())
                .unwrap(),
            reply
        );

        let presets = StarterPresetsReply {
            presets: vec![StarterPreset {
                id: "dual".into(),
                name: "Dual".into(),
                description: "Two profiles".into(),
                profiles: vec![StarterProfileSpec {
                    id: "developer".into(),
                    context: 131_072,
                    max_parallel: 2,
                    unified_kv_cache: true,
                    switch_grace_ms: 1500,
                    settings: serde_json::Value::Object(Default::default()),
                }],
                routes: vec![StarterRouteSpec {
                    id: "developer".into(),
                    profile: "developer".into(),
                    input_limit: Some(114_688),
                    output_cap: 16_384,
                }],
                roles: vec![StarterRoleSpec {
                    id: "developer".into(),
                    route: "developer".into(),
                }],
            }],
        };
        assert_eq!(
            serde_json::from_str::<StarterPresetsReply>(&serde_json::to_string(&presets).unwrap())
                .unwrap(),
            presets
        );
    }

    #[test]
    fn mcp_delivery_modes_serialize_with_mode_tag() {
        let managed = McpDeliveryMode::ManagedFile {
            location: ConfigLocationReply {
                env_root: Some("XDG_CONFIG_HOME".into()),
                fallback_home_rel: Some(".config".into()),
                rel_path: "example/config.json".into(),
            },
        };
        let m_json = serde_json::to_string(&managed).unwrap();
        assert!(m_json.contains("\"mode\":\"managed_file\""));
        assert_eq!(
            serde_json::from_str::<McpDeliveryMode>(&m_json).unwrap(),
            managed
        );

        let guided = McpDeliveryMode::GuidedManual {
            title: "Shared MCP".into(),
            steps: vec!["Open Settings".into()],
            command_args: vec!["modelrelay.exe".into(), "mcp".into()],
            snippet_json: Some("{}".into()),
            cli_command: None,
            verify_hint: Some("Call mr_status".into()),
        };
        let g_json = serde_json::to_string(&guided).unwrap();
        assert!(g_json.contains("\"mode\":\"guided_manual\""));
        assert_eq!(
            serde_json::from_str::<McpDeliveryMode>(&g_json).unwrap(),
            guided
        );
    }

    struct PlatformFixture;
    impl IntegrationPlugin for PlatformFixture {
        fn id(&self) -> &'static str {
            "sample-platform"
        }
        fn capabilities(&self) -> &'static [&'static str] {
            &["skill_binding", "mcp_config"]
        }
        fn mcp_delivery(&self, params: McpDeliveryParams) -> Result<McpDeliveryMode, &'static str> {
            Ok(McpDeliveryMode::GuidedManual {
                title: "Fixture MCP".into(),
                steps: vec!["Register command".into()],
                command_args: vec![
                    params
                        .modelrelay_exe
                        .unwrap_or_else(|| "modelrelay.exe".into()),
                    "mcp".into(),
                ],
                snippet_json: None,
                cli_command: None,
                verify_hint: None,
            })
        }
        fn binding(&self, skills_dir: Option<&str>) -> Result<SkillBindingPayload, &'static str> {
            let dir = skills_dir.unwrap_or("{{skills_dir}}");
            Ok(SkillBindingPayload {
                id: "sample-platform".into(),
                worker_md: format!("Load {dir}/modelrelay-ROLE/SKILL.md"),
                dispatcher_md: "Dispatch".into(),
            })
        }
    }

    #[test]
    fn serve_integration_enforces_capabilities_and_dispatches_multi_cap_methods() {
        let mut reqs = Vec::new();
        reqs.extend_from_slice(&frame_request(1, "hello", HelloParams::V1));
        reqs.extend_from_slice(&frame_request(
            2,
            "binding",
            BindingParams {
                skills_dir: Some(".agents/skills".into()),
            },
        ));
        reqs.extend_from_slice(&frame_request(
            3,
            "mcp_delivery",
            McpDeliveryParams {
                relay_url: None,
                modelrelay_exe: Some(r"C:\MR\modelrelay.exe".into()),
                mcp_role: None,
            },
        ));
        // Unadvertised capability must fail closed!
        reqs.extend_from_slice(&frame_request(4, "skills_layout", EmptyParams {}));

        let mut out = Vec::new();
        serve_integration_io(&PlatformFixture, &mut Cursor::new(reqs), &mut out).unwrap();
        let replies = read_replies(&out);
        assert_eq!(replies.len(), 4);
        assert!(replies[0].result.is_some());
        let binding: SkillBindingPayload =
            serde_json::from_str(replies[1].result.as_ref().unwrap().get()).unwrap();
        assert_eq!(
            binding.worker_md,
            "Load .agents/skills/modelrelay-ROLE/SKILL.md"
        );
        let delivery: McpDeliveryMode =
            serde_json::from_str(replies[2].result.as_ref().unwrap().get()).unwrap();
        assert!(matches!(delivery, McpDeliveryMode::GuidedManual { .. }));
        assert_eq!(replies[3].error.as_deref(), Some("rejected"));
    }
}
