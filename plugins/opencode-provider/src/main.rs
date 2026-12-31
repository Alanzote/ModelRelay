//! First-party OpenCode `provider` plugin (`opencode-provider`).
//! Owns all OpenCode-specific concerns using typed structs and `modelrelay-plugin-sdk`'s
//! `ProviderPlugin` base trait:
//! 1. `providers.modelrelay` fragment (resolved route limits, reasoning_effort: high, vision input)
//! 2. `mcp.servers.modelrelay` local stdio MCP server registration (`modelrelay.exe mcp`)
//! 3. `.opencode/skills` project-local skill target directory layout
use modelrelay_plugin_sdk::provider::{
    ApplyConfigParams, ApplyConfigReply, ConfigLocationReply, ConfigMode, ConfigTarget,
    ProjectConfigParams, ProjectConfigReply, ProviderFragmentParams, ProviderPlugin,
    ProviderRouteSpec, SkillsLayoutReply, serve_provider,
};
use modelrelay_plugin_sdk::provider::{McpDeliveryMode, McpDeliveryParams};
use modelrelay_plugin_sdk::settings::{
    EnumOption, FieldKind, SettingField, SettingValue, SettingsSchemaReply, SettingsSection,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const DEFAULT_RELAY_URL: &str = "http://127.0.0.1:1236/v1";

#[derive(Serialize)]
struct ProviderSettings {
    #[serde(rename = "baseURL")]
    base_url: String,
}

#[derive(Serialize)]
struct ProviderBody {
    reasoning_effort: &'static str,
}

#[derive(Serialize)]
struct ModelCapabilities {
    tools: bool,
    input: &'static [&'static str],
    output: &'static [&'static str],
}

#[derive(Serialize)]
struct ModelCompatibility {
    #[serde(rename = "reasoningField")]
    reasoning_field: &'static str,
}

#[derive(Serialize)]
struct ModelLimit {
    context: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    input: Option<u32>,
    output: u32,
}

#[derive(Serialize)]
struct ModelEntry {
    name: String,
    capabilities: ModelCapabilities,
    compatibility: ModelCompatibility,
    limit: ModelLimit,
}

#[derive(Serialize)]
struct OpenCodeProviderEntry {
    name: &'static str,
    package: &'static str,
    settings: ProviderSettings,
    body: ProviderBody,
    models: BTreeMap<String, ModelEntry>,
}

#[derive(Serialize)]
struct ProviderFragmentDocument {
    providers: BTreeMap<&'static str, OpenCodeProviderEntry>,
}

#[derive(Serialize)]
struct LocalMcpEntry {
    #[serde(rename = "type")]
    transport: &'static str,
    command: Vec<String>,
}

fn valid_loopback_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 256
        && !trimmed.chars().any(char::is_control)
        && !trimmed.chars().any(char::is_whitespace)
        && (trimmed.starts_with("http://127.0.0.1:") || trimmed.starts_with("http://[::1]:"))
}

fn build_provider_entry(
    relay_url: &str,
    routes: Option<Vec<ProviderRouteSpec>>,
) -> Result<OpenCodeProviderEntry, &'static str> {
    let routes = routes
        .filter(|r| !r.is_empty())
        .ok_or("provider routes required")?;
    let mut models = BTreeMap::new();
    for route in routes {
        if !(1..=80).contains(&route.id.len())
            || !route
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || !(1..=route.context).contains(&route.output_cap)
            || route
                .input_limit
                .is_some_and(|n| !(1..=route.context).contains(&n))
        {
            return Err("invalid provider route");
        }
        let mut label = route.id.clone();
        label[..1].make_ascii_uppercase();
        let model = ModelEntry {
            name: format!("ModelRelay {label}"),
            capabilities: ModelCapabilities {
                tools: true,
                input: &["text", "image"],
                output: &["text"],
            },
            compatibility: ModelCompatibility {
                reasoning_field: "reasoning_content",
            },
            limit: ModelLimit {
                context: route.context,
                input: route.input_limit,
                output: route.output_cap,
            },
        };
        if models.insert(route.id, model).is_some() {
            return Err("duplicate provider route");
        }
    }
    Ok(OpenCodeProviderEntry {
        name: "ModelRelay (Local)",
        package: "@opencode/ai/providers/openai-compatible",
        settings: ProviderSettings {
            base_url: relay_url.to_owned(),
        },
        body: ProviderBody {
            reasoning_effort: "high",
        },
        models,
    })
}

fn relay_origin(url: &str) -> &str {
    let trimmed = url.trim().trim_end_matches('/');
    trimmed.strip_suffix("/v1").unwrap_or(trimmed)
}

fn build_mcp_entry(
    exe: &str,
    role: Option<&str>,
    relay_url: Option<&str>,
) -> Option<LocalMcpEntry> {
    if exe.trim().is_empty() || exe.chars().any(char::is_control) {
        return None;
    }
    let mut command = vec![exe.to_owned(), "mcp".to_owned()];
    if let Some(r) = role {
        if !matches!(r, "architect" | "coordinator" | "developer") {
            return None;
        }
        command.push("--role".to_owned());
        command.push(r.to_owned());
    }
    if let Some(url) = relay_url {
        if !valid_loopback_url(url) {
            return None;
        }
        let origin = relay_origin(url);
        if origin != relay_origin(DEFAULT_RELAY_URL) {
            command.push("--relay-url".to_owned());
            command.push(origin.to_owned());
        }
    }
    Some(LocalMcpEntry {
        transport: "local",
        command,
    })
}

struct OpenCodeProvider;

impl ProviderPlugin for OpenCodeProvider {
    fn id(&self) -> &'static str {
        "opencode"
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &[
            "provider",
            "provider_routes",
            "project_config",
            "mcp_config",
            "skills_layout",
            "settings_schema",
        ]
    }

    fn mcp_delivery(&self, _params: McpDeliveryParams) -> Result<McpDeliveryMode, &'static str> {
        Ok(McpDeliveryMode::ManagedFile {
            location: self.config_location()?,
        })
    }

    fn settings_schema(&self) -> Result<SettingsSchemaReply, &'static str> {
        let choices = |items: &[(&str, &str)]| FieldKind::Enum {
            options: items
                .iter()
                .map(|&(value, label)| EnumOption {
                    value: value.into(),
                    label: label.into(),
                })
                .collect(),
        };
        Ok(SettingsSchemaReply {
            default_endpoint: None,
            supports_local_desktop: false,
            desktop_preset: None,
            sections: vec![SettingsSection {
                id: self.id().into(),
                title: "OpenCode Provider & MCP".into(),
                description: None,
                fields: vec![
                    SettingField {
                        key: "target".into(),
                        label: "Configuration target".into(),
                        help: None,
                        required: true,
                        advanced: false,
                        kind: choices(&[
                            ("provider", "Provider"),
                            ("mcp", "MCP"),
                            ("all", "Provider and MCP"),
                        ]),
                        default_value: Some(SettingValue::String("all".into())),
                        binds_to: None,
                    },
                    SettingField {
                        key: "relay_url".into(),
                        label: "Relay URL".into(),
                        help: None,
                        required: true,
                        advanced: false,
                        kind: FieldKind::Text {
                            max_len: Some(256),
                            placeholder: Some(DEFAULT_RELAY_URL.into()),
                        },
                        default_value: Some(SettingValue::String(DEFAULT_RELAY_URL.into())),
                        binds_to: None,
                    },
                    SettingField {
                        key: "mcp_role".into(),
                        label: "MCP role".into(),
                        help: None,
                        required: false,
                        advanced: true,
                        kind: choices(&[
                            ("", "All roles"),
                            ("architect", "Architect"),
                            ("coordinator", "Coordinator"),
                            ("developer", "Developer"),
                        ]),
                        default_value: Some(SettingValue::String(String::new())),
                        binds_to: None,
                    },
                ],
            }],
        })
    }

    fn skills_layout(&self) -> Result<SkillsLayoutReply, &'static str> {
        Ok(SkillsLayoutReply {
            skills_dir: ".opencode/skills".to_owned(),
        })
    }

    fn config_location(&self) -> Result<ConfigLocationReply, &'static str> {
        Ok(ConfigLocationReply {
            env_root: Some("XDG_CONFIG_HOME".to_owned()),
            fallback_home_rel: Some(".config".to_owned()),
            rel_path: "opencode/opencode.json".to_owned(),
        })
    }

    fn provider_fragment(&self, params: ProviderFragmentParams) -> Result<Value, &'static str> {
        let url = params.relay_url.as_deref().unwrap_or(DEFAULT_RELAY_URL);
        if !valid_loopback_url(url) {
            return Err("relay_url must be a loopback http:// URL");
        }
        let mut providers = BTreeMap::new();
        providers.insert("modelrelay", build_provider_entry(url, params.routes)?);
        serde_json::to_value(ProviderFragmentDocument { providers }).map_err(|_| "serialize")
    }

    fn project_config(
        &self,
        params: ProjectConfigParams,
    ) -> Result<ProjectConfigReply, &'static str> {
        let mut current = params.current_json;
        if let Some(raw) = params.merge_mcp_json {
            let extra: Value = serde_json::from_str(&raw).map_err(|_| "invalid MCP JSON")?;
            let servers = extra
                .pointer("/mcp/servers")
                .and_then(Value::as_object)
                .ok_or("expected mcp.servers object")?;
            let mut root: Value = serde_json::from_str(current.as_deref().unwrap_or("{}"))
                .map_err(|_| "invalid workspace JSON")?;
            let mut node = &mut root;
            for key in ["mcp", "servers"] {
                node = node
                    .as_object_mut()
                    .ok_or("invalid workspace configuration")?
                    .entry(key)
                    .or_insert_with(|| Value::Object(Default::default()));
            }
            let target = node.as_object_mut().ok_or("invalid server map")?;
            for (key, value) in servers {
                if key == "modelrelay"
                    || !value.is_object()
                    || target.insert(key.clone(), value.clone()).is_some()
                {
                    return Err("invalid or conflicting MCP server");
                }
            }
            current = Some(
                serde_json::to_string_pretty(&root)
                    .map_err(|_| "cannot serialize project configuration")?,
            );
        }
        Ok(ProjectConfigReply {
            file_name: "opencode.json".into(),
            desired_json: current,
        })
    }

    fn apply_config(&self, req: ApplyConfigParams) -> Result<ApplyConfigReply, &'static str> {
        let want_provider = matches!(req.target, ConfigTarget::Provider | ConfigTarget::All);
        let want_mcp = matches!(req.target, ConfigTarget::Mcp | ConfigTarget::All);

        let mut root: Map<String, Value> = match req.current_json {
            Some(ref raw) if !raw.trim().is_empty() => {
                let v: Value = serde_json::from_str(raw).map_err(|_| "invalid existing JSON")?;
                match v {
                    Value::Object(map) => map,
                    _ => return Err("existing config must be a JSON object"),
                }
            }
            _ => Map::new(),
        };

        let has_provider = root
            .get("providers")
            .and_then(Value::as_object)
            .is_some_and(|p| p.contains_key("modelrelay"));
        let has_mcp = root.get("mcp").and_then(Value::as_object).is_some_and(|m| {
            m.contains_key("modelrelay")
                || m.get("servers")
                    .and_then(Value::as_object)
                    .is_some_and(|s| s.contains_key("modelrelay"))
        });

        let mut managed_keys = Vec::new();
        match req.mode {
            ConfigMode::Install => {
                if want_provider && has_provider {
                    return Err("providers.modelrelay already exists (no silent adoption)");
                }
                if want_mcp && has_mcp {
                    return Err("mcp server modelrelay already exists (no silent adoption)");
                }
            }
            ConfigMode::Update | ConfigMode::Uninstall => {
                if want_provider && !has_provider {
                    return Err("providers.modelrelay is not present");
                }
                if want_mcp && !has_mcp {
                    return Err("mcp.servers.modelrelay is not present");
                }
            }
        }

        if want_provider {
            managed_keys.push("providers.modelrelay".to_owned());
            if req.mode == ConfigMode::Uninstall {
                if let Some(Value::Object(providers)) = root.get_mut("providers") {
                    providers.remove("modelrelay");
                    if providers.is_empty() {
                        root.remove("providers");
                    }
                }
            } else {
                let url = req.relay_url.as_deref().unwrap_or(DEFAULT_RELAY_URL);
                if !valid_loopback_url(url) {
                    return Err("relay_url must be a loopback http:// URL");
                }
                let entry_val = serde_json::to_value(build_provider_entry(url, req.routes)?)
                    .map_err(|_| "serialize")?;
                let providers = root
                    .entry("providers")
                    .or_insert_with(|| Value::Object(Map::new()));
                let Some(map) = providers.as_object_mut() else {
                    return Err("providers must be a JSON object");
                };
                map.insert("modelrelay".to_owned(), entry_val);
            }
        }

        if want_mcp {
            managed_keys.push("mcp.servers.modelrelay".to_owned());
            if req.mode == ConfigMode::Uninstall {
                if let Some(Value::Object(mcp)) = root.get_mut("mcp") {
                    mcp.remove("modelrelay");
                    if let Some(Value::Object(servers)) = mcp.get_mut("servers") {
                        servers.remove("modelrelay");
                        if servers.is_empty() {
                            mcp.remove("servers");
                        }
                    }
                    if mcp.is_empty() {
                        root.remove("mcp");
                    }
                }
            } else {
                let exe = req
                    .modelrelay_exe
                    .as_deref()
                    .ok_or("modelrelay_exe is required for mcp target")?;
                let entry = build_mcp_entry(exe, req.mcp_role.as_deref(), req.relay_url.as_deref())
                    .ok_or("invalid modelrelay_exe, mcp_role, or relay_url")?;
                let entry_val = serde_json::to_value(entry).map_err(|_| "serialize")?;
                let mcp = root
                    .entry("mcp")
                    .or_insert_with(|| Value::Object(Map::new()));
                let Some(mcp_map) = mcp.as_object_mut() else {
                    return Err("mcp must be a JSON object");
                };
                mcp_map.remove("modelrelay");
                let servers = mcp_map
                    .entry("servers")
                    .or_insert_with(|| Value::Object(Map::new()));
                let Some(servers_map) = servers.as_object_mut() else {
                    return Err("mcp.servers must be a JSON object");
                };
                servers_map.insert("modelrelay".to_owned(), entry_val);
            }
        }

        let desired_json = format!(
            "{}\n",
            serde_json::to_string_pretty(&Value::Object(root)).map_err(|_| "serialize")?
        );
        Ok(ApplyConfigReply {
            desired_json,
            managed_keys,
        })
    }
}

fn main() {
    if serve_provider(&OpenCodeProvider).is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_mcp_uses_provider_location() {
        assert_eq!(
            OpenCodeProvider.mcp_delivery(Default::default()).unwrap(),
            McpDeliveryMode::ManagedFile {
                location: OpenCodeProvider.config_location().unwrap()
            }
        );
    }

    #[test]
    fn settings_describe_provider_and_mcp() {
        let schema = OpenCodeProvider.settings_schema().unwrap();
        let section = &schema.sections[0];
        assert_eq!(section.id, "opencode");
        assert_eq!(section.title, "OpenCode Provider & MCP");
        let [target, url, role] = section.fields.as_slice() else {
            panic!()
        };
        assert_eq!(
            [target.key.as_str(), url.key.as_str(), role.key.as_str()],
            ["target", "relay_url", "mcp_role"]
        );
        assert_eq!(
            target.default_value,
            Some(SettingValue::String("all".into()))
        );
        assert_eq!(
            url.default_value,
            Some(SettingValue::String(DEFAULT_RELAY_URL.into()))
        );
        assert!(
            matches!(&url.kind, FieldKind::Text { placeholder: Some(p), .. } if p == DEFAULT_RELAY_URL)
        );
        assert!(role.advanced && !role.required);
        for (field, expected) in [
            (target, vec!["provider", "mcp", "all"]),
            (role, vec!["", "architect", "coordinator", "developer"]),
        ] {
            let FieldKind::Enum { options } = &field.kind else {
                panic!()
            };
            assert_eq!(
                options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
                expected
            );
        }
    }

    fn routes() -> Vec<ProviderRouteSpec> {
        vec![
            ProviderRouteSpec {
                id: "architect".into(),
                context: 524_288,
                input_limit: None,
                output_cap: 32_768,
            },
            ProviderRouteSpec {
                id: "developer".into(),
                context: 131_072,
                input_limit: Some(114_688),
                output_cap: 16_384,
            },
        ]
    }

    #[test]
    fn rejects_missing_duplicate_and_invalid_routes() {
        let build = |routes| build_provider_entry(DEFAULT_RELAY_URL, routes);
        assert!(build(None).is_err());
        assert!(build(Some(vec![])).is_err());
        let route = routes().remove(0);
        assert!(build(Some(vec![route.clone(), route.clone()])).is_err());
        for bad in [
            ProviderRouteSpec {
                id: "bad/id".into(),
                ..route.clone()
            },
            ProviderRouteSpec {
                input_limit: Some(0),
                ..route.clone()
            },
            ProviderRouteSpec {
                input_limit: Some(route.context + 1),
                ..route.clone()
            },
            ProviderRouteSpec {
                output_cap: 0,
                ..route.clone()
            },
            ProviderRouteSpec {
                output_cap: route.context + 1,
                ..route
            },
        ] {
            assert!(build(Some(vec![bad])).is_err());
        }
    }

    #[test]
    fn surgical_merge_preserves_unrelated_providers_and_mcp_servers() {
        let existing = r#"{
            "permission": { "*": "ask" },
            "providers": {
                "other": { "name": "Other Provider", "settings": { "baseURL": "https://example.invalid" } }
            },
            "mcp": {
                "servers": {
                    "other_mcp": { "type": "local", "command": ["other.exe"] }
                }
            }
        }"#;

        let installed = OpenCodeProvider
            .apply_config(ApplyConfigParams {
                routes: Some(routes()),
                current_json: Some(existing.to_owned()),
                mode: ConfigMode::Install,
                target: ConfigTarget::All,
                relay_url: Some("http://127.0.0.1:1236/v1".to_owned()),
                modelrelay_exe: Some(r"C:\ModelRelay\modelrelay.exe".to_owned()),
                mcp_role: None,
            })
            .unwrap();
        let merged: Value = serde_json::from_str(&installed.desired_json).unwrap();
        assert_eq!(merged["permission"]["*"], "ask");
        assert_eq!(merged["providers"]["other"]["name"], "Other Provider");
        assert_eq!(
            merged["providers"]["modelrelay"]["models"]["architect"]["limit"]["context"],
            524288
        );
        assert_eq!(
            merged["providers"]["modelrelay"]["models"]["developer"]["limit"]["output"],
            16384
        );
        assert_eq!(
            merged["mcp"]["servers"]["other_mcp"]["command"][0],
            "other.exe"
        );
        assert_eq!(
            merged["mcp"]["servers"]["modelrelay"]["command"][0],
            r"C:\ModelRelay\modelrelay.exe"
        );

        // Re-installing over existing entry must refuse (no silent adoption).
        assert!(
            OpenCodeProvider
                .apply_config(ApplyConfigParams {
                    routes: Some(routes()),
                    current_json: Some(installed.desired_json.clone()),
                    mode: ConfigMode::Install,
                    target: ConfigTarget::All,
                    relay_url: None,
                    modelrelay_exe: Some(r"C:\ModelRelay\modelrelay.exe".to_owned()),
                    mcp_role: None,
                })
                .is_err()
        );

        // Uninstalling removes ONLY ModelRelay entries and preserves everything else.
        let removed = OpenCodeProvider
            .apply_config(ApplyConfigParams {
                routes: Some(routes()),
                current_json: Some(installed.desired_json),
                mode: ConfigMode::Uninstall,
                target: ConfigTarget::All,
                relay_url: None,
                modelrelay_exe: None,
                mcp_role: None,
            })
            .unwrap();
        let after: Value = serde_json::from_str(&removed.desired_json).unwrap();
        assert_eq!(after["permission"]["*"], "ask");
        assert_eq!(after["providers"]["other"]["name"], "Other Provider");
        assert!(after["providers"].get("modelrelay").is_none());
        assert!(after["mcp"]["servers"].get("modelrelay").is_none());
    }

    #[test]
    fn provider_update_adds_only_developer_input_to_previous_preset() {
        let mut previous = OpenCodeProvider
            .provider_fragment(ProviderFragmentParams {
                routes: Some(routes()),
                relay_url: None,
            })
            .unwrap();
        previous["compaction"] = serde_json::json!({"buffer": "20%"});
        let expected = previous.clone();
        let path = "/providers/modelrelay/models/developer/limit";
        let limit = previous.pointer_mut(path).unwrap().as_object_mut().unwrap();
        assert_eq!(limit.remove("input"), Some(Value::from(114_688)));
        assert_eq!(
            expected["providers"]["modelrelay"]["models"]["architect"]["limit"],
            serde_json::json!({"context": 524_288, "output": 32_768})
        );

        let updated = OpenCodeProvider
            .apply_config(ApplyConfigParams {
                routes: Some(routes()),
                current_json: Some(previous.to_string()),
                mode: ConfigMode::Update,
                target: ConfigTarget::Provider,
                relay_url: None,
                modelrelay_exe: None,
                mcp_role: None,
            })
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&updated.desired_json).unwrap(),
            expected
        );
    }

    #[test]
    fn non_loopback_relay_url_is_rejected() {
        assert!(
            OpenCodeProvider
                .apply_config(ApplyConfigParams {
                    routes: Some(routes()),
                    current_json: None,
                    mode: ConfigMode::Install,
                    target: ConfigTarget::Provider,
                    relay_url: Some("http://192.168.1.10:1236/v1".to_owned()),
                    modelrelay_exe: None,
                    mcp_role: None,
                })
                .is_err()
        );
    }
}
