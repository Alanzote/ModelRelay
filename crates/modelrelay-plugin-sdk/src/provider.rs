//! Shared typed contracts and base runner for `provider` plugins (`kind: "provider"`).
use crate::{
    EmptyParams,
    framing::{self, DEFAULT_MAX_FRAME},
    manifest::{HelloParams, HelloReply},
    settings::SettingsSchemaReply,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigMode {
    Install,
    Update,
    Uninstall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigTarget {
    Provider,
    Mcp,
    All,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillsLayoutReply {
    pub skills_dir: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigLocationReply {
    pub env_root: Option<String>,
    pub fallback_home_rel: Option<String>,
    pub rel_path: String,
}

/// Public route alias and resolved token budgets. No backend identifiers or settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRouteSpec {
    pub id: String,
    pub context: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_limit: Option<u32>,
    pub output_cap: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderFragmentParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<Vec<ProviderRouteSpec>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyConfigParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<Vec<ProviderRouteSpec>>,
    pub current_json: Option<String>,
    pub mode: ConfigMode,
    pub target: ConfigTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modelrelay_exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_role: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyConfigReply {
    pub desired_json: String,
    pub managed_keys: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpDeliveryParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modelrelay_exe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_role: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum McpDeliveryMode {
    ManagedFile {
        location: ConfigLocationReply,
    },
    GuidedManual {
        title: String,
        steps: Vec<String>,
        command_args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snippet_json: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cli_command: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verify_hint: Option<String>,
    },
}

/// Empty input asks for the workspace filename. Only explicit project documents
/// may be supplied. Providers never read files or resolve user configuration here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfigParams {
    pub current_json: Option<String>,
    pub merge_mcp_json: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfigReply {
    pub file_name: String,
    pub desired_json: Option<String>,
}

/// Typed base trait for `provider` plugins. Implement these methods and pass to [`serve_provider`].
pub trait ProviderPlugin {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> &'static [&'static str];
    fn skills_layout(&self) -> Result<SkillsLayoutReply, &'static str>;
    fn config_location(&self) -> Result<ConfigLocationReply, &'static str>;
    fn provider_fragment(&self, params: ProviderFragmentParams) -> Result<Value, &'static str>;
    fn apply_config(&self, params: ApplyConfigParams) -> Result<ApplyConfigReply, &'static str>;

    fn project_config(
        &self,
        _params: ProjectConfigParams,
    ) -> Result<ProjectConfigReply, &'static str> {
        Err("project_config not supported")
    }

    fn mcp_delivery(&self, _params: McpDeliveryParams) -> Result<McpDeliveryMode, &'static str> {
        Ok(McpDeliveryMode::ManagedFile {
            location: self.config_location()?,
        })
    }

    fn settings_schema(&self) -> Result<SettingsSchemaReply, &'static str> {
        Err("settings_schema not supported")
    }
}

/// Run a `ProviderPlugin` over the standard ModelRelay length-prefixed JSON stdio transport.
pub fn serve_provider<P: ProviderPlugin>(plugin: &P) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut previous = 0;
    loop {
        let req = match framing::read_request(&mut input, previous, DEFAULT_MAX_FRAME) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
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
                            capabilities: plugin
                                .capabilities()
                                .iter()
                                .map(|&s| s.to_owned())
                                .collect(),
                        },
                    )?;
                }
                _ => {
                    framing::write_rejected(&mut output, id, Some("unsupported protocol"))?;
                    return Ok(());
                }
            },
            "skills_layout" if !is_hello => {
                match serde_json::from_str::<EmptyParams>(req.params.get())
                    .map_err(|_| "invalid skills_layout parameters")
                    .and_then(|_| plugin.skills_layout())
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "config_location" if !is_hello => {
                match serde_json::from_str::<EmptyParams>(req.params.get())
                    .map_err(|_| "invalid config_location parameters")
                    .and_then(|_| plugin.config_location())
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "provider_fragment" if !is_hello => {
                match serde_json::from_str::<ProviderFragmentParams>(req.params.get())
                    .map_err(|_| "invalid provider_fragment parameters")
                    .and_then(|p| plugin.provider_fragment(p))
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "project_config" if !is_hello && plugin.capabilities().contains(&"project_config") => {
                match serde_json::from_str::<ProjectConfigParams>(req.params.get())
                    .map_err(|_| "invalid project_config parameters")
                    .and_then(|p| plugin.project_config(p))
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "apply_config" if !is_hello => {
                match serde_json::from_str::<ApplyConfigParams>(req.params.get())
                    .map_err(|_| "invalid apply_config parameters")
                    .and_then(|p| plugin.apply_config(p))
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "mcp_delivery" if !is_hello && plugin.capabilities().contains(&"mcp_config") => {
                match serde_json::from_str::<McpDeliveryParams>(req.params.get())
                    .map_err(|_| "invalid mcp_delivery parameters")
                    .and_then(|p| plugin.mcp_delivery(p))
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "settings_schema"
                if !is_hello && plugin.capabilities().contains(&"settings_schema") =>
            {
                match serde_json::from_str::<EmptyParams>(req.params.get())
                    .map_err(|_| "invalid settings_schema parameters")
                    .and_then(|_| plugin.settings_schema())
                {
                    Ok(reply) => framing::write_result(&mut output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            _ => {
                framing::write_rejected(&mut output, id, Some("unsupported method"))?;
                return Ok(());
            }
        }
    }
}
