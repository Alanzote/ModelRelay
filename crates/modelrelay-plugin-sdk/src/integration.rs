//! Composable multi-capability integration plugin runner (`kind: "platform"`, `"provider"`,
//! or `"skill_binding"`). A single executable implements any subset of capability-gated RPCs
//! without duplicating stdio framing or `hello` negotiation.
use crate::{
    EmptyParams,
    framing::{self, DEFAULT_MAX_FRAME},
    manifest::{HelloParams, HelloReply},
    provider::{
        ApplyConfigParams, ApplyConfigReply, ConfigLocationReply, McpDeliveryMode,
        McpDeliveryParams, ProviderFragmentParams, SkillsLayoutReply,
    },
    settings::SettingsSchemaReply,
    skill_binding::{BindingParams, SkillBindingPayload},
};
use serde_json::Value;
use std::io;

/// Composable trait for non-backend integration plugins.
/// Each method is dispatched only when its corresponding capability is present in `capabilities()`.
pub trait IntegrationPlugin {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> &'static [&'static str];

    fn skills_layout(&self) -> Result<SkillsLayoutReply, &'static str> {
        Err("skills_layout not supported")
    }

    fn config_location(&self) -> Result<ConfigLocationReply, &'static str> {
        Err("config_location not supported")
    }

    fn provider_fragment(&self, _params: ProviderFragmentParams) -> Result<Value, &'static str> {
        Err("provider_fragment not supported")
    }

    fn apply_config(&self, _params: ApplyConfigParams) -> Result<ApplyConfigReply, &'static str> {
        Err("apply_config not supported")
    }

    fn mcp_delivery(&self, _params: McpDeliveryParams) -> Result<McpDeliveryMode, &'static str> {
        Err("mcp_delivery not supported")
    }

    fn binding(&self, _skills_dir: Option<&str>) -> Result<SkillBindingPayload, &'static str> {
        Err("binding not supported")
    }

    fn settings_schema(&self) -> Result<SettingsSchemaReply, &'static str> {
        Err("settings_schema not supported")
    }
}

fn has_cap<P: IntegrationPlugin>(plugin: &P, cap: &str) -> bool {
    plugin.capabilities().contains(&cap)
}

/// Run an `IntegrationPlugin` over the standard ModelRelay length-prefixed JSON stdio transport.
pub fn serve_integration<P: IntegrationPlugin>(plugin: &P) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    serve_integration_io(plugin, &mut input, &mut output)
}

/// Testable IO entrypoint for [`serve_integration`].
pub fn serve_integration_io<P: IntegrationPlugin>(
    plugin: &P,
    input: &mut impl io::Read,
    output: &mut impl io::Write,
) -> io::Result<()> {
    let mut previous = 0;
    loop {
        let req = match framing::read_request(input, previous, DEFAULT_MAX_FRAME) {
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
                        output,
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
                    framing::write_rejected(output, id, Some("unsupported protocol"))?;
                    return Ok(());
                }
            },
            "skills_layout" if !is_hello && has_cap(plugin, "skills_layout") => {
                match serde_json::from_str::<EmptyParams>(req.params.get())
                    .map_err(|_| "invalid skills_layout parameters")
                    .and_then(|_| plugin.skills_layout())
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "config_location"
                if !is_hello && (has_cap(plugin, "provider") || has_cap(plugin, "mcp_config")) =>
            {
                match serde_json::from_str::<EmptyParams>(req.params.get())
                    .map_err(|_| "invalid config_location parameters")
                    .and_then(|_| plugin.config_location())
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "provider_fragment" if !is_hello && has_cap(plugin, "provider") => {
                match serde_json::from_str::<ProviderFragmentParams>(req.params.get())
                    .map_err(|_| "invalid provider_fragment parameters")
                    .and_then(|p| plugin.provider_fragment(p))
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "apply_config"
                if !is_hello && (has_cap(plugin, "provider") || has_cap(plugin, "mcp_config")) =>
            {
                match serde_json::from_str::<ApplyConfigParams>(req.params.get())
                    .map_err(|_| "invalid apply_config parameters")
                    .and_then(|p| plugin.apply_config(p))
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "mcp_delivery" if !is_hello && has_cap(plugin, "mcp_config") => {
                match serde_json::from_str::<McpDeliveryParams>(req.params.get())
                    .map_err(|_| "invalid mcp_delivery parameters")
                    .and_then(|p| plugin.mcp_delivery(p))
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "binding" if !is_hello && has_cap(plugin, "skill_binding") => {
                match serde_json::from_str::<BindingParams>(req.params.get())
                    .map_err(|_| "invalid binding parameters")
                    .and_then(|p| plugin.binding(p.skills_dir.as_deref()))
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            "settings_schema" if !is_hello && has_cap(plugin, "settings_schema") => {
                match serde_json::from_str::<EmptyParams>(req.params.get())
                    .map_err(|_| "invalid settings_schema parameters")
                    .and_then(|_| plugin.settings_schema())
                {
                    Ok(reply) => framing::write_result(output, id, reply)?,
                    Err(detail) => {
                        framing::write_rejected(output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            _ => {
                framing::write_rejected(output, id, Some("unsupported method"))?;
                return Ok(());
            }
        }
    }
}
