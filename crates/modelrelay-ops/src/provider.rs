//! Capability-routed transactional provider & MCP integration manager.
//! Supports both `ManagedFile` (transactional merge/receipt/drift/rollback) and `GuidedManual`
//! (read-only pinned command/snippet delivery without touching private app databases), plus
//! authoritative operator `provider_routes` limits and duplicate-MCP advisories.
use crate::{
    OpsResult,
    fs_safe::{
        Document, MAX_DOC_BYTES, check_directory_chain, digest, read_regular_text, safe_rel_path,
        stage_file, strip_verbatim, verify_doc,
    },
};
use modelrelay_core::{
    Error as CoreError,
    plugin_host::{PluginClient, default_plugins_dir, list_pinned_plugins},
};
use modelrelay_plugin_sdk::{
    EmptyParams,
    provider::{
        ApplyConfigParams, ApplyConfigReply, ConfigLocationReply, ConfigMode, ConfigTarget,
        McpDeliveryMode, McpDeliveryParams, ProviderRouteSpec,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Provider,
    Mcp,
    All,
}

impl Target {
    fn to_sdk(self) -> ConfigTarget {
        match self {
            Self::Provider => ConfigTarget::Provider,
            Self::Mcp => ConfigTarget::Mcp,
            Self::All => ConfigTarget::All,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Plan,
    Status,
    Install,
    Update,
    Uninstall,
    Rollback,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub plugin: String,
    pub target: Target,
    pub config: Option<PathBuf>,
    pub relay_url: String,
    pub mcp_role: Option<String>,
    pub plugins_dir: Option<PathBuf>,
    pub installation_dir: Option<PathBuf>,
    pub modelrelay_exe: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DuplicateMcpAdvisory {
    pub platform_plugin: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "delivery", rename_all = "snake_case")]
pub enum IntegrationDelivery {
    ManagedFile {
        config_path: PathBuf,
        owned: bool,
        transaction: u64,
        reversible: bool,
        managed_keys: Vec<String>,
        routes: Vec<ProviderRouteSpec>,
        current_sha256: Option<String>,
        proposed_sha256: Option<String>,
        current_json: Option<String>,
        proposed_json: Option<String>,
        is_noop: bool,
    },
    GuidedManual(McpDeliveryMode),
}

#[derive(Clone, Debug, Serialize)]
pub struct IntegrationPreview {
    pub plugin: String,
    pub kind: String,
    pub effective_target: Target,
    pub delivery: IntegrationDelivery,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicate_mcp_advisory: Option<DuplicateMcpAdvisory>,
}

#[derive(Clone, Debug, Serialize)]
pub struct IntegrationCommitResult {
    pub transaction: u64,
    pub state_dir: PathBuf,
    pub config_path: PathBuf,
}

pub struct PreparedIntegration {
    pub preview: IntegrationPreview,
    action: Action,
    installation_dir: PathBuf,
    state_dir: PathBuf,
    config_path: Option<PathBuf>,
    source_digest: Option<String>,
    old_receipt: Option<Receipt>,
    live: Option<Document>,
    desired: Option<Document>,
    synced: Option<SyncedRoutes>,
}

impl PreparedIntegration {
    pub fn is_noop(&self) -> bool {
        match &self.preview.delivery {
            IntegrationDelivery::ManagedFile { is_noop, .. } => *is_noop,
            IntegrationDelivery::GuidedManual(_) => true,
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct SyncedRoutes {
    routes: Vec<ProviderRouteSpec>,
    relay_url: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Receipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    synced: Option<SyncedRoutes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_synced: Option<SyncedRoutes>,
    plugin: String,
    config: PathBuf,
    transaction: u64,
    current: Option<Document>,
    previous: Option<Document>,
    reversible: bool,
}

fn resolve_exe_and_install(opts: &Options) -> OpsResult<(PathBuf, PathBuf)> {
    let exe = match &opts.modelrelay_exe {
        Some(p) => p
            .canonicalize()
            .map_err(|e| format!("invalid modelrelay_exe: {e}"))?,
        None => {
            let cur = std::env::current_exe()
                .map_err(|e| format!("cannot resolve executable path: {e}"))?;
            let cli = if cur.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                modelrelay_core::platform::is_binary_name(n, modelrelay_core::TRAY_BINARY)
            }) {
                cur.with_file_name(modelrelay_core::CLI_BINARY)
            } else {
                cur
            };
            cli.canonicalize().map_err(|e| {
                format!(
                    "cannot resolve {} beside tray: {e}",
                    modelrelay_core::CLI_BINARY
                )
            })?
        }
    };
    let install = match &opts.installation_dir {
        Some(p) => p
            .canonicalize()
            .map_err(|e| format!("invalid installation dir: {e}"))?,
        None => exe
            .parent()
            .ok_or_else(|| "missing installation directory".to_owned())?
            .to_owned(),
    };
    Ok((exe, install))
}

fn resolve_config_path(opts: &Options, client: &mut PluginClient) -> OpsResult<PathBuf> {
    let raw = if let Some(ref explicit) = opts.config {
        if explicit.is_absolute() {
            explicit.clone()
        } else {
            std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(explicit)
        }
    } else {
        let loc: ConfigLocationReply = client
            .call_typed("config_location", EmptyParams {})
            .map_err(|(e, d)| {
                format!(
                    "plugin config_location failed ({e:?}): {}",
                    d.unwrap_or_default()
                )
            })?;
        if !safe_rel_path(&loc.rel_path) {
            return Err("plugin returned unsafe config relative path".to_owned());
        }
        let base = if let Some(ref env_var) = loc.env_root
            && let Some(val) = std::env::var_os(env_var)
            && !val.is_empty()
        {
            PathBuf::from(val)
        } else {
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .ok_or_else(|| {
                    "cannot resolve user home directory; pass --config PATH".to_owned()
                })?;
            match loc.fallback_home_rel {
                Some(ref sub) if safe_rel_path(sub) => home.join(sub),
                None => home,
                _ => return Err("plugin returned unsafe fallback_home_rel".to_owned()),
            }
        };
        let mut resolved = base;
        for seg in loc.rel_path.split(['/', '\\']) {
            resolved.push(seg);
        }
        resolved
    };
    let parent = raw
        .parent()
        .ok_or_else(|| "config path must have parent directory".to_owned())?;
    let file_name = raw
        .file_name()
        .ok_or_else(|| "config path must have a file name".to_owned())?;
    check_directory_chain(parent)?;
    // Canonicalize the deepest existing ancestor and strip any Windows `\\?\` verbatim prefix
    // so the receipt state key is identical before and after parent directories are created.
    let mut existing = parent;
    let mut missing = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            missing.push(name.to_owned());
        }
        existing = existing
            .parent()
            .ok_or_else(|| "config path has no existing ancestor".to_owned())?;
    }
    let canon = existing.canonicalize().map_err(|e| e.to_string())?;
    let mut normalized = strip_verbatim(&canon);
    for seg in missing.into_iter().rev() {
        normalized.push(seg);
    }
    normalized.push(file_name);
    Ok(normalized)
}

fn state_dir_for(installation: &Path, config_path: &Path) -> OpsResult<PathBuf> {
    check_directory_chain(installation)?;
    let state_root = installation.join("provider-state");
    let key = digest(
        config_path
            .to_str()
            .ok_or_else(|| "invalid config path encoding".to_owned())?
            .to_ascii_lowercase()
            .as_bytes(),
    )?;
    Ok(state_root.join(key))
}

fn load_receipt(state: &Path, plugin: &str, config: &Path) -> OpsResult<Receipt> {
    let path = state.join("receipt.json");
    if check_directory_chain(state)?
        && let Some(doc) = read_regular_text(&path, MAX_DOC_BYTES)?
    {
        let receipt: Receipt =
            serde_json::from_str(&doc.text).map_err(|e| format!("corrupt receipt: {e}"))?;
        if receipt.plugin != plugin || receipt.config != config || receipt.transaction == 0 {
            return Err("stale provider ownership receipt".to_owned());
        }
        verify_doc(&receipt.current)?;
        verify_doc(&receipt.previous)?;
        return Ok(receipt);
    }
    Ok(Receipt {
        synced: None,
        previous_synced: None,
        plugin: plugin.to_owned(),
        config: config.to_owned(),
        transaction: 0,
        current: None,
        previous: None,
        reversible: false,
    })
}

fn write_config(
    target: &Path,
    before: Option<&Document>,
    after: Option<&Document>,
) -> OpsResult<()> {
    if read_regular_text(target, MAX_DOC_BYTES)?.as_ref() != before {
        return Err("target config changed during transaction".to_owned());
    }
    if before == after {
        return Ok(());
    }
    let parent = target
        .parent()
        .ok_or_else(|| "missing config parent".to_owned())?;
    if let Some(doc) = after {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        check_directory_chain(parent)?;
        let temp = parent.join(".modelrelay-provider-stage");
        stage_file(&temp, doc.text.as_bytes())?;
        let replace = (|| -> OpsResult<()> {
            if read_regular_text(&temp, MAX_DOC_BYTES)?.as_ref() != Some(doc)
                || read_regular_text(target, MAX_DOC_BYTES)?.as_ref() != before
            {
                return Err("staged content or destination changed".to_owned());
            }
            fs::rename(&temp, target).map_err(|e| e.to_string())?;
            Ok(())
        })();
        if replace.is_err() {
            let _ = fs::remove_file(temp);
        }
        replace
    } else {
        fs::remove_file(target).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn resolve_target_and_advisory(
    plugins_dir: &Path,
    opts: &Options,
) -> OpsResult<(Target, Vec<&'static str>, Option<DuplicateMcpAdvisory>)> {
    let pinned = list_pinned_plugins(plugins_dir).ok();
    let info = pinned
        .as_ref()
        .and_then(|list| list.iter().find(|p| p.id == opts.plugin));

    if let Some(info) = info
        && info.kind == "backend"
    {
        return Err(format!(
            "plugin '{}' is a backend plugin and cannot be used as a provider or MCP integration",
            opts.plugin
        ));
    }

    let effective_target = match (opts.target, info) {
        (Target::All, Some(info)) => {
            let has_provider = info.capabilities.iter().any(|c| c == "provider");
            let has_mcp = info.capabilities.iter().any(|c| c == "mcp_config");
            match (has_provider, has_mcp) {
                (true, true) => Target::All,
                (false, true) => Target::Mcp,
                (true, false) => Target::Provider,
                (false, false) => Target::All,
            }
        }
        (explicit, _) => explicit,
    };

    let required_caps: Vec<&'static str> = match effective_target {
        Target::Provider => vec!["provider"],
        Target::Mcp => vec!["mcp_config"],
        Target::All => vec!["provider", "mcp_config"],
    };

    let advisory = if let (Some(info), Some(all_pinned)) = (info, pinned.as_ref())
        && info.kind == "provider"
        && effective_target != Target::Provider
    {
        all_pinned
            .iter()
            .find(|p| {
                p.id != opts.plugin
                    && p.kind == "platform"
                    && p.capabilities.iter().any(|c| c == "mcp_config")
            })
            .map(|platform| DuplicateMcpAdvisory {
                platform_plugin: platform.id.clone(),
                message: format!(
                    "Shared platform plugin '{}' also provides MCP configuration. Use --target provider on '{}' to avoid duplicate modelrelay MCP registration.",
                    platform.id, opts.plugin
                ),
            })
    } else {
        None
    };

    Ok((effective_target, required_caps, advisory))
}

pub fn provider_routes_for_preset(
    relay: &crate::config_mgr::RelayConfigDoc,
    preset_id: Option<&str>,
) -> OpsResult<Vec<ProviderRouteSpec>> {
    let routes = match preset_id {
        None => &relay.routes,
        Some(id) => {
            &relay
                .presets
                .iter()
                .find(|p| p.id == id)
                .ok_or("unknown route preset")?
                .routes
        }
    };
    routes
        .iter()
        .map(|r| {
            let context = relay
                .profiles
                .iter()
                .find(|p| p.id == r.profile)
                .ok_or("unknown profile")?
                .context;
            if !(1..=context).contains(&r.output_cap)
                || r.input_limit.is_some_and(|n| !(1..=context).contains(&n))
            {
                return Err("invalid route limits".into());
            }
            Ok(ProviderRouteSpec {
                id: r.id.clone(),
                context,
                input_limit: r.input_limit,
                output_cap: r.output_cap,
            })
        })
        .collect()
}

// Read only local ownership records. Never query a plugin or its global config for an advisory.
fn managed_receipts(dir: &Path) -> OpsResult<Vec<Receipt>> {
    let root = dir.join("provider-state");
    let mut receipts = Vec::new();
    if check_directory_chain(&root)? {
        for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
            let state = entry.map_err(|e| e.to_string())?.path();
            if !check_directory_chain(&state)? {
                continue;
            }
            let Some(doc) = read_regular_text(&state.join("receipt.json"), MAX_DOC_BYTES)? else {
                continue;
            };
            let r: Receipt =
                serde_json::from_str(&doc.text).map_err(|_| "invalid provider receipt")?;
            if r.transaction == 0 || state_dir_for(dir, &r.config)? != state {
                return Err("stale provider receipt".into());
            }
            if r.current.is_some() {
                verify_doc(&r.current)?;
                receipts.push(r);
            }
        }
    }
    Ok(receipts)
}

pub fn check_provider_limit_advisory(
    install_dir: &Path,
    preset_id: Option<&str>,
) -> Option<String> {
    let receipts = match managed_receipts(install_dir) {
        Ok(r) if r.is_empty() => return None,
        Ok(r) => r,
        Err(_) => return Some("Managed provider limits could not be verified.".into()),
    };
    let loaded = crate::config_mgr::load_operator_config(install_dir)
        .ok()
        .flatten()?;
    let routes = provider_routes_for_preset(&loaded.relay, preset_id).ok()?;
    let differs = receipts
        .iter()
        .filter_map(|r| r.synced.as_ref())
        .any(|s| s.routes.len() != routes.len() || routes.iter().any(|r| !s.routes.contains(r)));
    differs.then(|| "Managed provider limits differ from this preset. Stop the relay and use preset set-default with --sync-provider to update them.".into())
}

pub fn plan_provider_sync(
    install_dir: &Path,
    plan: &crate::config_mgr::ConfigPlan,
) -> OpsResult<PreparedIntegration> {
    let mut managed = managed_receipts(install_dir)?
        .into_iter()
        .filter(|r| r.synced.is_some());
    let receipt = managed
        .next()
        .ok_or("no managed provider with recorded limits; run provider update first")?;
    if managed.next().is_some() {
        return Err("multiple managed providers; update each explicitly".into());
    }
    let opts = Options {
        plugin: receipt.plugin.clone(),
        config: Some(receipt.config.clone()),
        target: Target::Provider,
        relay_url: receipt.synced.as_ref().unwrap().relay_url.clone(),
        installation_dir: Some(install_dir.to_owned()),
        plugins_dir: None,
        modelrelay_exe: None,
        mcp_role: None,
    };
    let prepared = prepare_inner(Action::Update, &opts, Some(plan))?;
    if prepared.old_receipt.as_ref() != Some(&receipt)
        || prepared.preview.effective_target != Target::Provider
    {
        return Err("provider ownership changed during planning".into());
    }
    Ok(prepared)
}

/// Prepare a read-only preview or transactional plan for any pinned integration plugin
/// (`provider` or `mcp_config` capability). Never mutates files on disk.
pub fn prepare(action: Action, opts: &Options) -> OpsResult<PreparedIntegration> {
    prepare_inner(action, opts, None)
}

fn prepare_inner(
    action: Action,
    opts: &Options,
    config_plan: Option<&crate::config_mgr::ConfigPlan>,
) -> OpsResult<PreparedIntegration> {
    let (exe_path, installation_dir) = resolve_exe_and_install(opts)?;
    let default_dir_opt = opts.plugins_dir.clone().or_else(|| {
        opts.installation_dir
            .as_ref()
            .map(|dir| dir.join("plugins"))
    });
    let plugins_dir = default_plugins_dir(default_dir_opt.as_deref())
        .map_err(|e| format!("unable to locate plugins directory ({e:?})"))?;

    let (effective_target, required_caps, duplicate_mcp_advisory) =
        resolve_target_and_advisory(&plugins_dir, opts)?;

    let mut client = PluginClient::start_integration(&plugins_dir, &opts.plugin, &required_caps)
        .map_err(|e| format!("integration plugin '{}' blocked ({e:?})", opts.plugin))?;
    let plugin_kind = client.manifest.kind.clone();
    let exe_clean = strip_verbatim(&exe_path).to_string_lossy().into_owned();

    // Query McpDeliveryMode when MCP configuration is in scope.
    if effective_target != Target::Provider
        && client
            .manifest
            .capabilities
            .iter()
            .any(|c| c == "mcp_config")
    {
        let delivery_res: Result<McpDeliveryMode, (CoreError, Option<String>)> = client.call_typed(
            "mcp_delivery",
            McpDeliveryParams {
                relay_url: Some(opts.relay_url.clone()),
                modelrelay_exe: Some(exe_clean.clone()),
                mcp_role: opts.mcp_role.clone(),
            },
        );
        match delivery_res {
            Ok(guided @ McpDeliveryMode::GuidedManual { .. }) => {
                if !matches!(action, Action::Plan | Action::Status) {
                    return Err(format!(
                        "integration '{}' uses guided manual MCP setup and never modifies private application files; run plan or status to view the pinned command and snippet",
                        opts.plugin
                    ));
                }
                return Ok(PreparedIntegration {
                    preview: IntegrationPreview {
                        plugin: opts.plugin.clone(),
                        kind: plugin_kind,
                        effective_target,
                        delivery: IntegrationDelivery::GuidedManual(guided),
                        duplicate_mcp_advisory,
                    },
                    action,
                    installation_dir,
                    state_dir: PathBuf::new(),
                    config_path: None,
                    source_digest: None,
                    old_receipt: None,
                    live: None,
                    desired: None,
                    synced: None,
                });
            }
            Ok(McpDeliveryMode::ManagedFile { .. }) => (),
            Err((CoreError::Rejected, _)) if plugin_kind == "provider" => {
                // Backward compatibility for legacy provider plugins without mcp_delivery RPC.
            }
            Err((e, d)) => {
                return Err(format!(
                    "plugin '{}' mcp_delivery failed ({e:?}): {}",
                    opts.plugin,
                    d.unwrap_or_default()
                ));
            }
        }
    }

    let config_path = resolve_config_path(opts, &mut client)?;
    let state = state_dir_for(&installation_dir, &config_path)?;
    if check_directory_chain(&state)?
        && read_regular_text(&state.join("pending.json"), MAX_DOC_BYTES)?.is_some()
    {
        return Err(format!(
            "active or interrupted provider transaction. Preserve {} for recovery",
            state.display()
        ));
    }
    let old = load_receipt(&state, &opts.plugin, &config_path)?;
    let live = read_regular_text(&config_path, MAX_DOC_BYTES)?;

    let owned = old.transaction > 0 && old.current.is_some();
    if owned && live != old.current {
        return Err(format!(
            "ownership conflict or drift; no silent overwrite (recorded {} vs live {})",
            old.current.as_ref().map_or("missing", |d| &d.sha256),
            live.as_ref().map_or("missing", |d| &d.sha256)
        ));
    }

    if action == Action::Status {
        return Ok(PreparedIntegration {
            preview: IntegrationPreview {
                plugin: opts.plugin.clone(),
                kind: plugin_kind,
                effective_target,
                delivery: IntegrationDelivery::ManagedFile {
                    config_path: config_path.clone(),
                    owned,
                    transaction: old.transaction,
                    reversible: old.reversible,
                    managed_keys: Vec::new(),
                    routes: Vec::new(),
                    current_sha256: live.as_ref().map(|d| d.sha256.clone()),
                    proposed_sha256: None,
                    current_json: live.as_ref().map(|d| d.text.clone()),
                    proposed_json: None,
                    is_noop: true,
                },
                duplicate_mcp_advisory,
            },
            action,
            installation_dir,
            state_dir: state,
            config_path: Some(config_path),
            source_digest: None,
            old_receipt: Some(old),
            live,
            desired: None,
            synced: None,
        });
    }

    let mut source_digest = None;
    let mut resolved_routes = Vec::new();
    let (desired, managed_keys): (Option<Document>, Vec<String>) = match action {
        Action::Rollback => {
            if !old.reversible {
                return Err("no transaction to roll back".to_owned());
            }
            (old.previous.clone(), vec!["rollback".to_owned()])
        }
        Action::Update if !owned => {
            return Err("missing owned installation; use install".to_owned());
        }
        Action::Uninstall if !owned => {
            return Err("missing owned installation; nothing to uninstall".to_owned());
        }
        Action::Install if owned => return Err("already owned; use update".to_owned()),
        _ => {
            let mode = match action {
                Action::Plan => {
                    if owned {
                        ConfigMode::Update
                    } else {
                        ConfigMode::Install
                    }
                }
                Action::Install => ConfigMode::Install,
                Action::Update => ConfigMode::Update,
                Action::Uninstall => ConfigMode::Uninstall,
                _ => unreachable!(),
            };
            let routes = if mode != ConfigMode::Uninstall && effective_target != Target::Mcp {
                if !client
                    .manifest
                    .capabilities
                    .iter()
                    .any(|c| c == "provider_routes")
                {
                    return Err(
                        "provider plugin lacks provider_routes support; update the pinned plugin"
                            .to_owned(),
                    );
                }
                let (digest, routes) = modelrelay_core::live::provider_routes(&installation_dir)
                    .map_err(|e| {
                        format!(
                            "Cannot verify operator config/relay.json and installation pins ({e:?})"
                        )
                    })?;
                let (digest, routes) = if let Some(plan) = config_plan {
                    let relay = serde_json::from_str(&plan.proposed_relay.text)
                        .map_err(|_| "invalid proposed configuration")?;
                    let plugin_hash =
                        modelrelay_core::executable_hash(&plugins_dir.join("pins.json"))
                            .map_err(|_| "invalid plugin pins")?;
                    let expected = crate::fs_safe::digest(
                        format!("{}:{plugin_hash}", plan.proposed_pins.sha256).as_bytes(),
                    )?;
                    (expected, provider_routes_for_preset(&relay, None)?)
                } else {
                    (digest, routes)
                };
                source_digest = Some(digest);
                resolved_routes = routes.clone();
                Some(routes)
            } else {
                None
            };
            let reply: ApplyConfigReply = client
                .call_typed(
                    "apply_config",
                    ApplyConfigParams {
                        routes,
                        current_json: live.as_ref().map(|d| d.text.clone()),
                        mode,
                        target: effective_target.to_sdk(),
                        relay_url: Some(opts.relay_url.clone()),
                        modelrelay_exe: Some(exe_clean),
                        mcp_role: opts.mcp_role.clone(),
                    },
                )
                .map_err(|(e, d)| {
                    format!(
                        "provider plugin rejected {mode:?} ({e:?}): {}",
                        d.unwrap_or_else(|| "conflict or invalid input".to_owned())
                    )
                })?;
            let doc = Document {
                sha256: digest(reply.desired_json.as_bytes())?,
                text: reply.desired_json,
            };
            (Some(doc), reply.managed_keys)
        }
    };

    let synced = match action {
        Action::Rollback => old.previous_synced.clone(),
        _ if effective_target == Target::Mcp => old.synced.clone(),
        Action::Uninstall => None,
        _ => Some(SyncedRoutes {
            routes: resolved_routes.clone(),
            relay_url: opts.relay_url.clone(),
        }),
    };
    let is_noop = desired == live && synced == old.synced;
    Ok(PreparedIntegration {
        preview: IntegrationPreview {
            plugin: opts.plugin.clone(),
            kind: plugin_kind,
            effective_target,
            delivery: IntegrationDelivery::ManagedFile {
                config_path: config_path.clone(),
                owned,
                transaction: old.transaction,
                reversible: old.reversible,
                managed_keys,
                routes: resolved_routes,
                current_sha256: live.as_ref().map(|d| d.sha256.clone()),
                proposed_sha256: desired.as_ref().map(|d| d.sha256.clone()),
                current_json: live.as_ref().map(|d| d.text.clone()),
                proposed_json: desired.as_ref().map(|d| d.text.clone()),
                is_noop,
            },
            duplicate_mcp_advisory,
        },
        action,
        installation_dir,
        state_dir: state,
        config_path: Some(config_path),
        source_digest,
        old_receipt: Some(old),
        live,
        desired,
        synced,
    })
}

/// Commit a previously prepared transactional integration change after explicit user consent.
/// Re-verifies operator preset digest (`source_digest`), live file, and receipt before mutating.
pub fn commit(prepared: PreparedIntegration) -> OpsResult<IntegrationCommitResult> {
    if matches!(prepared.action, Action::Plan | Action::Status) {
        return Err("cannot commit a read-only plan or status operation".to_owned());
    }
    let config_path = prepared
        .config_path
        .ok_or_else(|| "guided manual integration cannot be committed".to_owned())?;
    let old = prepared
        .old_receipt
        .ok_or_else(|| "missing prepared receipt".to_owned())?;

    if let Some(ref expected) = prepared.source_digest {
        let (actual, routes) = modelrelay_core::live::provider_routes(&prepared.installation_dir)
            .map_err(|e| {
            format!("Cannot verify operator config/relay.json and installation pins ({e:?})")
        })?;
        if &actual != expected || prepared.synced.as_ref().is_none_or(|s| s.routes != routes) {
            return Err("operator preset changed during confirmation; plan again".to_owned());
        }
    }
    if read_regular_text(&config_path, MAX_DOC_BYTES)? != prepared.live
        || load_receipt(&prepared.state_dir, &prepared.preview.plugin, &config_path)? != old
    {
        return Err("config or receipt changed after confirmation".to_owned());
    }

    let new = Receipt {
        synced: prepared.synced,
        previous_synced: old.synced,
        plugin: prepared.preview.plugin.clone(),
        config: config_path.clone(),
        transaction: old
            .transaction
            .checked_add(1)
            .ok_or_else(|| "transaction overflow".to_owned())?,
        current: prepared.desired.clone(),
        previous: prepared.live.clone(),
        reversible: prepared.action != Action::Rollback,
    };
    let pending = prepared.state_dir.join("pending.json");
    let bytes = serde_json::to_vec(&new).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_DOC_BYTES {
        return Err("receipt too large".to_owned());
    }
    fs::create_dir_all(&prepared.state_dir).map_err(|e| e.to_string())?;
    check_directory_chain(&prepared.state_dir)?;
    stage_file(&pending, &bytes)?;
    let apply_res = (|| -> OpsResult<()> {
        write_config(
            &config_path,
            prepared.live.as_ref(),
            prepared.desired.as_ref(),
        )?;
        if read_regular_text(&config_path, MAX_DOC_BYTES)? != prepared.desired {
            return Err("post-write verification failed".to_owned());
        }
        fs::rename(&pending, prepared.state_dir.join("receipt.json")).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(err) = apply_res {
        let _ = write_config(
            &config_path,
            prepared.desired.as_ref(),
            prepared.live.as_ref(),
        );
        let _ = fs::remove_file(&pending);
        return Err(err);
    }

    Ok(IntegrationCommitResult {
        transaction: new.transaction,
        state_dir: prepared.state_dir,
        config_path,
    })
}
