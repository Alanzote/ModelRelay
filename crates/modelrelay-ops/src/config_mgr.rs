//! Transactional operator configuration manager (`config/relay.json` + `config/pins.json`)
//! with backend `validate` RPC verification, timestamped backups, and drift-checked 1-step rollback.
use crate::{
    OpsResult,
    fs_safe::{
        Document, MAX_DOC_BYTES, atomic_replace, check_directory_chain, digest, is_hex64,
        read_regular_text, valid_id, verify_doc,
    },
};
use modelrelay_core::{
    CancelMode, DesktopVerifyMode, MAX_UPDATE_CHECK_INTERVAL_HOURS,
    MIN_UPDATE_CHECK_INTERVAL_HOURS, UpdatePolicy,
    plugin_host::{PluginClient, load_pins},
};
use modelrelay_plugin_sdk::{
    backend::{ValidateParams, ValidateReply},
    manifest::PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::BTreeSet,
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn default_one() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelayConfigDoc {
    pub schema: u32,
    pub backends: Vec<BackendDoc>,
    pub models: Vec<ModelDoc>,
    pub profiles: Vec<ProfileDoc>,
    pub routes: Vec<RouteDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<RoutePresetDoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
    pub roles: Vec<RoleDoc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackendDoc {
    pub id: String,
    pub plugin: String,
    pub sha256: String,
    pub endpoint: SocketAddr,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDoc {
    pub id: String,
    pub key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDoc {
    pub id: String,
    pub model: String,
    pub backend: String,
    pub context: u32,
    #[serde(default = "default_one")]
    pub max_parallel: u32,
    #[serde(default)]
    pub unified_kv_cache: bool,
    #[serde(default)]
    pub switch_grace_ms: u64,
    pub settings: Box<RawValue>,
}

pub use modelrelay_core::{Route as RouteDoc, RoutePreset as RoutePresetDoc};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleDoc {
    pub id: String,
    pub route: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServicePolicyDoc {
    pub status_args: Vec<String>,
    pub start_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_args: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosePolicyDoc {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServicePolicyDoc>,
    pub probe_image: PathBuf,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub probe_sha256: String,
    pub probe_args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopPolicyDoc {
    pub image: PathBuf,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    #[serde(default, skip_serializing_if = "DesktopVerifyMode::is_default")]
    pub verify: DesktopVerifyMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close: Option<ClosePolicyDoc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigPinsDoc {
    pub relay_sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_remote_backend: bool,
    #[serde(default, skip_serializing_if = "CancelMode::is_default")]
    pub cancel_mode: CancelMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<DesktopPolicyDoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdatePolicy>,
}

#[derive(Clone, Debug)]
pub struct LoadedOperatorConfig {
    pub relay: RelayConfigDoc,
    pub pins: ConfigPinsDoc,
    pub relay_doc: Document,
    pub pins_doc: Document,
}

#[derive(Clone, Debug)]
pub struct ConfigPlan {
    pub previous_relay: Option<Document>,
    pub previous_pins: Option<Document>,
    pub proposed_relay: Document,
    pub proposed_pins: Document,
    pub is_noop: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConfigApplyResult {
    pub backup_dir: PathBuf,
    pub relay_sha256: String,
    pub pins_sha256: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConfigRollbackResult {
    pub restored_relay_sha256: Option<String>,
    pub restored_pins_sha256: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupManifest {
    schema: u32,
    timestamp_ms: u128,
    previous_relay_sha256: Option<String>,
    previous_pins_sha256: Option<String>,
    applied_relay_sha256: String,
    applied_pins_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RollbackReceipt {
    schema: u32,
    backup_dir: PathBuf,
    previous_relay: Option<Document>,
    previous_pins: Option<Document>,
    current_relay_sha256: String,
    current_pins_sha256: String,
    reversible: bool,
}

pub fn is_relay_running() -> OpsResult<bool> {
    modelrelay_core::control::runs()
        .map(|runs| !runs.is_empty())
        .map_err(|e| format!("unable to inspect active runs ({e:?})"))
}

pub fn load_operator_config(install_dir: &Path) -> OpsResult<Option<LoadedOperatorConfig>> {
    let config_dir = install_dir.join("config");
    if !check_directory_chain(&config_dir)? {
        return Ok(None);
    }
    let relay_doc = read_regular_text(&config_dir.join("relay.json"), MAX_DOC_BYTES)?;
    let pins_doc = read_regular_text(&config_dir.join("pins.json"), 65_536)?;
    match (relay_doc, pins_doc) {
        (None, None) => Ok(None),
        (Some(relay_doc), Some(pins_doc)) => {
            let relay: RelayConfigDoc = serde_json::from_str(&relay_doc.text)
                .map_err(|e| format!("invalid config/relay.json: {e}"))?;
            let pins: ConfigPinsDoc = serde_json::from_str(&pins_doc.text)
                .map_err(|e| format!("invalid config/pins.json: {e}"))?;
            if pins.relay_sha256 != relay_doc.sha256 {
                return Err(
                    "config/pins.json relay_sha256 does not match config/relay.json".to_owned(),
                );
            }
            Ok(Some(LoadedOperatorConfig {
                relay,
                pins,
                relay_doc,
                pins_doc,
            }))
        }
        _ => Err(
            "incomplete operator config: both config/relay.json and config/pins.json are required"
                .to_owned(),
        ),
    }
}

pub fn can_rollback(install_dir: &Path) -> bool {
    let receipt_path = install_dir.join("config-backups").join("rollback.json");
    let Ok(Some(doc)) = read_regular_text(&receipt_path, MAX_DOC_BYTES) else {
        return false;
    };
    serde_json::from_str::<RollbackReceipt>(&doc.text).is_ok_and(|r| r.reversible)
}

pub fn validate_operator_config(
    plugins_dir: &Path,
    relay: &RelayConfigDoc,
    pins: &ConfigPinsDoc,
    run_backend_validate: bool,
) -> OpsResult<()> {
    if relay.schema != 1 {
        return Err("unsupported relay.json schema (expected 1)".to_owned());
    }
    if relay.backends.len() != 1 {
        return Err("relay.json must define exactly one backend".to_owned());
    }
    if pins.allow_remote_backend && pins.desktop.is_some() {
        return Err(
            "local desktop policy cannot be enabled when allow_remote_backend is true".to_owned(),
        );
    }
    if let Some(ref update) = pins.update
        && !update.is_valid()
    {
        return Err(format!(
            "update.check_interval_hours must be between {MIN_UPDATE_CHECK_INTERVAL_HOURS} and {MAX_UPDATE_CHECK_INTERVAL_HOURS}"
        ));
    }
    if let Some(ref desktop) = pins.desktop {
        if desktop.image.as_os_str().is_empty() || !desktop.image.is_absolute() {
            return Err("desktop.image must be an absolute local executable path".to_owned());
        }
        match desktop.verify {
            DesktopVerifyMode::Sha256 => {
                if !is_hex64(&desktop.sha256) {
                    return Err(
                        "desktop.sha256 must be a valid 64-char hex digest when verify is sha256"
                            .to_owned(),
                    );
                }
                if let Some(ref close) = desktop.close
                    && !is_hex64(&close.probe_sha256)
                {
                    return Err(
                        "desktop.close.probe_sha256 must be a valid 64-char hex digest when verify is sha256"
                            .to_owned(),
                    );
                }
            }
            DesktopVerifyMode::Authenticode => {
                if !desktop.sha256.is_empty() && !is_hex64(&desktop.sha256) {
                    return Err(
                        "desktop.sha256 must be empty or a valid 64-char hex digest".to_owned()
                    );
                }
                if let Some(ref close) = desktop.close
                    && !close.probe_sha256.is_empty()
                    && !is_hex64(&close.probe_sha256)
                {
                    return Err(
                        "desktop.close.probe_sha256 must be empty or a valid 64-char hex digest"
                            .to_owned(),
                    );
                }
            }
        }
    }
    let backend = &relay.backends[0];
    if !valid_id(&backend.id) || !valid_id(&backend.plugin) || !is_hex64(&backend.sha256) {
        return Err("invalid backend id, plugin, or sha256".to_owned());
    }
    if backend.endpoint.port() == 0 {
        return Err("backend endpoint port must be non-zero".to_owned());
    }
    if pins.allow_remote_backend {
        if backend.endpoint.ip().is_unspecified() {
            return Err("backend endpoint cannot be an unspecified address".to_owned());
        }
    } else if !backend.endpoint.ip().is_loopback() {
        return Err(
            "non-loopback backend endpoint requires allow_remote_backend: true in config/pins.json"
                .to_owned(),
        );
    }

    // Verify plugin pin match when plugins/pins.json is present.
    let plugin_pins =
        load_pins(plugins_dir).map_err(|e| format!("cannot load plugins/pins.json ({e:?})"))?;
    let pin = plugin_pins.plugins.get(&backend.plugin).ok_or_else(|| {
        format!(
            "backend plugin '{}' is not pinned in plugins/pins.json",
            backend.plugin
        )
    })?;
    if pin.kind != "backend" {
        return Err(format!(
            "plugin '{}' is not a backend plugin",
            backend.plugin
        ));
    }
    if pin.executable_sha256 != backend.sha256 {
        return Err(format!(
            "backend sha256 does not match pinned executable hash for '{}'",
            backend.plugin
        ));
    }
    if pins.cancel_mode == CancelMode::Abort {
        let manifest_path = plugins_dir.join(&backend.plugin).join("plugin.json");
        let manifest_doc = read_regular_text(&manifest_path, 16_384)?.ok_or_else(|| {
            format!(
                "missing plugin.json for backend '{}' when validating cancel_mode",
                backend.plugin
            )
        })?;
        let manifest: PluginManifest = serde_json::from_str(&manifest_doc.text)
            .map_err(|e| format!("invalid plugin.json for backend '{}': {e}", backend.plugin))?;
        if !manifest.capabilities.iter().any(|c| c == "http_cancel") {
            return Err(format!(
                "cancel_mode 'abort' requires backend plugin '{}' to advertise capability 'http_cancel'",
                backend.plugin
            ));
        }
    }

    if relay.models.is_empty()
        || relay.profiles.is_empty()
        || relay.routes.is_empty()
        || relay.roles.is_empty()
    {
        return Err("models, profiles, routes, and roles must all be non-empty".to_owned());
    }

    let mut model_ids = BTreeSet::new();
    for m in &relay.models {
        if !valid_id(&m.id) || m.key.trim().is_empty() || m.key.len() > 256 {
            return Err(format!("invalid model entry '{}'", m.id));
        }
        if !model_ids.insert(m.id.as_str()) {
            return Err(format!("duplicate model id '{}'", m.id));
        }
    }

    let mut profile_contexts = std::collections::BTreeMap::new();
    for p in &relay.profiles {
        if !valid_id(&p.id)
            || !model_ids.contains(p.model.as_str())
            || p.backend != backend.id
            || p.context == 0
            || !(1..=4).contains(&p.max_parallel)
            || (p.max_parallel > 1 && !p.unified_kv_cache)
            || p.switch_grace_ms > 15_000
        {
            return Err(format!("invalid profile '{}'", p.id));
        }
        if profile_contexts.insert(p.id.as_str(), p.context).is_some() {
            return Err(format!("duplicate profile id '{}'", p.id));
        }
    }

    let mut ids = BTreeSet::new();
    for preset in &relay.presets {
        if !valid_id(&preset.id) || !ids.insert(&preset.id) {
            return Err("invalid or duplicate route preset".into());
        }
    }
    if let Some(id) = &relay.default_preset
        && !relay
            .presets
            .iter()
            .any(|p| &p.id == id && p.routes == relay.routes)
    {
        return Err("default preset missing or inconsistent with routes".into());
    }
    for table in std::iter::once(&relay.routes).chain(relay.presets.iter().map(|p| &p.routes)) {
        let mut route_ids = BTreeSet::new();
        for r in table {
            let Some(&context) = profile_contexts.get(r.profile.as_str()) else {
                return Err(format!(
                    "route '{}' references unknown profile '{}'",
                    r.id, r.profile
                ));
            };
            if !valid_id(&r.id) || r.output_cap == 0 || r.output_cap > context {
                return Err(format!("invalid route '{}'", r.id));
            }
            if let Some(input) = r.input_limit
                && (input == 0 || input > context)
            {
                return Err(format!(
                    "route '{}' input_limit ({input}) must be within 1..={context}",
                    r.id
                ));
            }
            if !route_ids.insert(r.id.as_str()) {
                return Err(format!("duplicate route id '{}'", r.id));
            }
        }

        let mut role_ids = BTreeSet::new();
        for role in &relay.roles {
            if !valid_id(&role.id) || !route_ids.contains(role.route.as_str()) {
                return Err(format!("invalid role '{}'", role.id));
            }
            if !role_ids.insert(role.id.as_str()) {
                return Err(format!("duplicate role id '{}'", role.id));
            }
        }
    }
    if run_backend_validate {
        let mut client =
            PluginClient::start_backend_query(plugins_dir, &backend.plugin, &["validate"])
                .map_err(|e| {
                    format!(
                        "cannot start backend '{}' for validation ({e:?})",
                        backend.plugin
                    )
                })?;
        for profile in &relay.profiles {
            let model = relay
                .models
                .iter()
                .find(|m| m.id == profile.model)
                .ok_or_else(|| format!("missing model '{}'", profile.model))?;
            let reply: ValidateReply = client
                .call_typed(
                    "validate",
                    ValidateParams {
                        model: &model.key,
                        context: profile.context,
                        max_parallel: (profile.max_parallel != 1).then_some(profile.max_parallel),
                        unified_kv_cache: profile.unified_kv_cache.then_some(true),
                        settings: &profile.settings,
                    },
                )
                .map_err(|(e, d)| {
                    format!(
                        "backend rejected profile '{}' ({e:?}): {}",
                        profile.id,
                        d.unwrap_or_default()
                    )
                })?;
            if !reply.valid {
                return Err(format!("backend reported profile '{}' invalid", profile.id));
            }
        }
    }

    Ok(())
}

pub fn plan_set_default_preset(install_dir: &Path, preset_id: &str) -> OpsResult<ConfigPlan> {
    if is_relay_running()? {
        return Err("stop the relay before changing the default preset".into());
    }
    let loaded = load_operator_config(install_dir)?.ok_or("missing operator configuration")?;
    let mut relay = loaded.relay;
    let pins = loaded.pins;
    let plugins = install_dir.join("plugins");
    validate_operator_config(&plugins, &relay, &pins, false)?;
    relay.routes = relay
        .presets
        .iter()
        .find(|p| p.id == preset_id)
        .ok_or("unknown route preset")?
        .routes
        .clone();
    relay.default_preset = Some(preset_id.into());
    let plan = plan_config_change_with_policies(
        install_dir,
        &plugins,
        &relay,
        pins.allow_remote_backend,
        pins.cancel_mode,
        pins.desktop,
        pins.update,
        true,
    )?;
    if plan.proposed_relay.text.len() > 262_144 || plan.proposed_pins.text.len() > 4096 {
        return Err("proposed configuration exceeds relay startup limits".into());
    }
    if plan.previous_relay.as_ref() != Some(&loaded.relay_doc)
        || plan.previous_pins.as_ref() != Some(&loaded.pins_doc)
    {
        return Err("configuration changed during planning".into());
    }
    Ok(plan)
}

pub fn plan_config_change(
    install_dir: &Path,
    plugins_dir: &Path,
    draft_relay: &RelayConfigDoc,
    allow_remote_backend: bool,
    desktop: Option<DesktopPolicyDoc>,
    run_backend_validate: bool,
) -> OpsResult<ConfigPlan> {
    plan_config_change_with_cancel(
        install_dir,
        plugins_dir,
        draft_relay,
        allow_remote_backend,
        CancelMode::Drain,
        desktop,
        run_backend_validate,
    )
}

pub fn plan_config_change_with_cancel(
    install_dir: &Path,
    plugins_dir: &Path,
    draft_relay: &RelayConfigDoc,
    allow_remote_backend: bool,
    cancel_mode: CancelMode,
    desktop: Option<DesktopPolicyDoc>,
    run_backend_validate: bool,
) -> OpsResult<ConfigPlan> {
    let existing_update = load_operator_config(install_dir)
        .ok()
        .flatten()
        .and_then(|c| c.pins.update);
    plan_config_change_with_policies(
        install_dir,
        plugins_dir,
        draft_relay,
        allow_remote_backend,
        cancel_mode,
        desktop,
        existing_update,
        run_backend_validate,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn plan_config_change_with_policies(
    install_dir: &Path,
    plugins_dir: &Path,
    draft_relay: &RelayConfigDoc,
    allow_remote_backend: bool,
    cancel_mode: CancelMode,
    desktop: Option<DesktopPolicyDoc>,
    update: Option<UpdatePolicy>,
    run_backend_validate: bool,
) -> OpsResult<ConfigPlan> {
    let mut relay_text = serde_json::to_string_pretty(draft_relay)
        .map_err(|e| format!("serialize relay.json: {e}"))?;
    relay_text.push('\n');
    let relay_sha256 = digest(relay_text.as_bytes())?;
    let update = update.filter(|u| !u.is_default());
    let pins = ConfigPinsDoc {
        relay_sha256: relay_sha256.clone(),
        allow_remote_backend,
        cancel_mode,
        desktop,
        update,
    };
    validate_operator_config(plugins_dir, draft_relay, &pins, run_backend_validate)?;

    let mut pins_text =
        serde_json::to_string_pretty(&pins).map_err(|e| format!("serialize pins.json: {e}"))?;
    pins_text.push('\n');
    let pins_sha256 = digest(pins_text.as_bytes())?;

    let config_dir = install_dir.join("config");
    let (previous_relay, previous_pins) = if check_directory_chain(&config_dir)? {
        (
            read_regular_text(&config_dir.join("relay.json"), MAX_DOC_BYTES)?,
            read_regular_text(&config_dir.join("pins.json"), 65_536)?,
        )
    } else {
        (None, None)
    };
    let proposed_relay = Document {
        sha256: relay_sha256,
        text: relay_text,
    };
    let proposed_pins = Document {
        sha256: pins_sha256,
        text: pins_text,
    };
    let is_noop = previous_relay.as_ref() == Some(&proposed_relay)
        && previous_pins.as_ref() == Some(&proposed_pins);
    Ok(ConfigPlan {
        previous_relay,
        previous_pins,
        proposed_relay,
        proposed_pins,
        is_noop,
    })
}

pub fn apply_config_plan(
    install_dir: &Path,
    plan: &ConfigPlan,
    relay_running: bool,
) -> OpsResult<ConfigApplyResult> {
    if relay_running {
        return Err(
            "relay is running; stop the relay before applying operator configuration changes"
                .to_owned(),
        );
    }
    check_directory_chain(install_dir)?;
    let config_dir = install_dir.join("config");
    let relay_path = config_dir.join("relay.json");
    let pins_path = config_dir.join("pins.json");

    let live_relay = if check_directory_chain(&config_dir)? {
        read_regular_text(&relay_path, MAX_DOC_BYTES)?
    } else {
        None
    };
    let live_pins = if check_directory_chain(&config_dir)? {
        read_regular_text(&pins_path, 65_536)?
    } else {
        None
    };
    if live_relay != plan.previous_relay || live_pins != plan.previous_pins {
        return Err("operator configuration changed on disk during review; plan again".to_owned());
    }

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "system clock error".to_owned())?
        .as_millis();
    let backups_root = install_dir.join("config-backups");
    let backup_dir = backups_root.join(format!("{now_ms}-{}", std::process::id()));
    fs::create_dir_all(&backup_dir).map_err(|e| format!("cannot create backup directory: {e}"))?;
    check_directory_chain(&backup_dir)?;

    if let Some(ref prev) = plan.previous_relay {
        atomic_replace(
            &backup_dir.join("relay.json"),
            prev.text.as_bytes(),
            ".bak-relay",
        )?;
    }
    if let Some(ref prev) = plan.previous_pins {
        atomic_replace(
            &backup_dir.join("pins.json"),
            prev.text.as_bytes(),
            ".bak-pins",
        )?;
    }
    let manifest = BackupManifest {
        schema: 1,
        timestamp_ms: now_ms,
        previous_relay_sha256: plan.previous_relay.as_ref().map(|d| d.sha256.clone()),
        previous_pins_sha256: plan.previous_pins.as_ref().map(|d| d.sha256.clone()),
        applied_relay_sha256: plan.proposed_relay.sha256.clone(),
        applied_pins_sha256: plan.proposed_pins.sha256.clone(),
    };
    let mut manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    manifest_bytes.push(b'\n');
    atomic_replace(
        &backup_dir.join("manifest.json"),
        &manifest_bytes,
        ".bak-manifest",
    )?;

    let write_res = (|| -> OpsResult<()> {
        atomic_replace(
            &relay_path,
            plan.proposed_relay.text.as_bytes(),
            ".relay-stage",
        )?;
        atomic_replace(
            &pins_path,
            plan.proposed_pins.text.as_bytes(),
            ".pins-stage",
        )?;
        if read_regular_text(&relay_path, MAX_DOC_BYTES)?.as_ref() != Some(&plan.proposed_relay)
            || read_regular_text(&pins_path, 65_536)?.as_ref() != Some(&plan.proposed_pins)
        {
            return Err("post-write verification failed for operator config".to_owned());
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        // Best-effort restore of previous state.
        match &plan.previous_relay {
            Some(prev) => {
                let _ = atomic_replace(&relay_path, prev.text.as_bytes(), ".relay-restore");
            }
            None => {
                let _ = fs::remove_file(&relay_path);
            }
        }
        match &plan.previous_pins {
            Some(prev) => {
                let _ = atomic_replace(&pins_path, prev.text.as_bytes(), ".pins-restore");
            }
            None => {
                let _ = fs::remove_file(&pins_path);
            }
        }
        return Err(err);
    }

    let receipt = RollbackReceipt {
        schema: 1,
        backup_dir: backup_dir.clone(),
        previous_relay: plan.previous_relay.clone(),
        previous_pins: plan.previous_pins.clone(),
        current_relay_sha256: plan.proposed_relay.sha256.clone(),
        current_pins_sha256: plan.proposed_pins.sha256.clone(),
        reversible: true,
    };
    let mut receipt_bytes = serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?;
    receipt_bytes.push(b'\n');
    atomic_replace(
        &backups_root.join("rollback.json"),
        &receipt_bytes,
        ".rollback-stage",
    )?;

    Ok(ConfigApplyResult {
        backup_dir,
        relay_sha256: plan.proposed_relay.sha256.clone(),
        pins_sha256: plan.proposed_pins.sha256.clone(),
    })
}

pub fn rollback_config(install_dir: &Path, relay_running: bool) -> OpsResult<ConfigRollbackResult> {
    if relay_running {
        return Err(
            "relay is running; stop the relay before rolling back configuration".to_owned(),
        );
    }
    let backups_root = install_dir.join("config-backups");
    let receipt_path = backups_root.join("rollback.json");
    let doc = read_regular_text(&receipt_path, MAX_DOC_BYTES)?
        .ok_or_else(|| "no previous operator configuration transaction to roll back".to_owned())?;
    let mut receipt: RollbackReceipt = serde_json::from_str(&doc.text)
        .map_err(|e| format!("corrupt config rollback receipt: {e}"))?;
    if receipt.schema != 1 || !receipt.reversible {
        return Err("no reversible operator configuration transaction available".to_owned());
    }
    verify_doc(&receipt.previous_relay)?;
    verify_doc(&receipt.previous_pins)?;

    let config_dir = install_dir.join("config");
    let relay_path = config_dir.join("relay.json");
    let pins_path = config_dir.join("pins.json");
    let live_relay = read_regular_text(&relay_path, MAX_DOC_BYTES)?;
    let live_pins = read_regular_text(&pins_path, 65_536)?;
    if live_relay.as_ref().map(|d| d.sha256.as_str()) != Some(receipt.current_relay_sha256.as_str())
        || live_pins.as_ref().map(|d| d.sha256.as_str())
            != Some(receipt.current_pins_sha256.as_str())
    {
        return Err(
            "config/relay.json or config/pins.json drifted since last apply; refusing rollback"
                .to_owned(),
        );
    }

    match &receipt.previous_relay {
        Some(prev) => atomic_replace(&relay_path, prev.text.as_bytes(), ".relay-rollback")?,
        None => {
            if relay_path.exists() {
                fs::remove_file(&relay_path).map_err(|e| e.to_string())?;
            }
        }
    }
    match &receipt.previous_pins {
        Some(prev) => atomic_replace(&pins_path, prev.text.as_bytes(), ".pins-rollback")?,
        None => {
            if pins_path.exists() {
                fs::remove_file(&pins_path).map_err(|e| e.to_string())?;
            }
        }
    }
    if read_regular_text(&relay_path, MAX_DOC_BYTES)? != receipt.previous_relay
        || read_regular_text(&pins_path, 65_536)? != receipt.previous_pins
    {
        return Err("post-rollback verification failed".to_owned());
    }

    let restored_relay_sha256 = receipt.previous_relay.as_ref().map(|d| d.sha256.clone());
    let restored_pins_sha256 = receipt.previous_pins.as_ref().map(|d| d.sha256.clone());
    receipt.reversible = false;
    let mut receipt_bytes = serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?;
    receipt_bytes.push(b'\n');
    atomic_replace(&receipt_path, &receipt_bytes, ".rollback-stage")?;

    Ok(ConfigRollbackResult {
        restored_relay_sha256,
        restored_pins_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::pin_plugin;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-ops-config-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup_fake_backend(root: &Path) -> (PathBuf, String) {
        let plugins = root.join("plugins");
        let be = plugins.join("fake-be");
        fs::create_dir_all(&be).unwrap();
        fs::write(
            be.join(format!("fake-be{}", std::env::consts::EXE_SUFFIX)),
            b"fake-backend-exe",
        )
        .unwrap();
        fs::write(
            be.join("plugin.json"),
            r#"{"schema":1,"host":1,"kind":"backend","id":"fake-be","version":"0.1.0","executable":"fake-be","min":1,"max":1,"capabilities":["inspect","validate","lifecycle"]}"#,
        )
        .unwrap();
        let pin = pin_plugin(&plugins, "fake-be").unwrap();
        (plugins, pin.executable_sha256)
    }

    fn sample_relay(sha: &str, endpoint: &str, output_cap: u32) -> RelayConfigDoc {
        RelayConfigDoc {
            presets: Vec::new(),
            default_preset: None,
            schema: 1,
            backends: vec![BackendDoc {
                id: "local".into(),
                plugin: "fake-be".into(),
                sha256: sha.into(),
                endpoint: endpoint.parse().unwrap(),
            }],
            models: vec![ModelDoc {
                id: "m1".into(),
                key: "model-key".into(),
            }],
            profiles: vec![ProfileDoc {
                id: "dev".into(),
                model: "m1".into(),
                backend: "local".into(),
                context: 131_072,
                max_parallel: 2,
                unified_kv_cache: true,
                switch_grace_ms: 1500,
                settings: RawValue::from_string("{}".into()).unwrap(),
            }],
            routes: vec![RouteDoc {
                id: "developer".into(),
                profile: "dev".into(),
                input_limit: Some(114_688),
                output_cap,
            }],
            roles: vec![RoleDoc {
                id: "developer".into(),
                route: "developer".into(),
            }],
        }
    }

    #[test]
    fn preset_documents_reject_drift_and_resolve_provider_limits() {
        let root = temp_dir("routes");
        let (plugins, sha) = setup_fake_backend(&root);
        let mut relay = sample_relay(&sha, "127.0.0.1:1234", 100);
        let plan = |r: &RelayConfigDoc| plan_config_change(&root, &plugins, r, false, None, false);
        assert!(!plan(&relay).unwrap().proposed_relay.text.contains("preset"));
        let mut compact = RoutePresetDoc {
            id: "compact".into(),
            description: Some("Example".into()),
            routes: relay.routes.clone(),
        };
        compact.routes[0].input_limit = Some(500);
        compact.routes[0].output_cap = 50;
        relay.presets.push(compact.clone());
        let resolve = |id| crate::provider::provider_routes_for_preset(&relay, id);
        assert!(resolve(Some("missing")).is_err());
        assert_eq!(resolve(None).unwrap()[0].output_cap, 100);
        let r = &resolve(Some("compact")).unwrap()[0];
        assert_eq!(
            (r.context, r.input_limit, r.output_cap),
            (131072, Some(500), 50)
        );
        relay.default_preset = Some("compact".into());
        assert!(plan(&relay).is_err());
        relay.routes = compact.routes.clone();
        assert!(plan(&relay).is_ok());
        relay.default_preset = None;
        relay.presets.push(compact);
        assert!(plan(&relay).is_err());
        relay.presets.pop();
        relay.presets[0].routes[0].input_limit = Some(0);
        assert!(plan(&relay).is_err());
        relay.presets[0].routes.clear();
        assert!(plan(&relay).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn config_plan_apply_backup_drift_refusal_and_rollback() {
        let root = temp_dir("lifecycle");
        let (plugins, sha) = setup_fake_backend(&root);

        // Remote backend rejected unless allow_remote_backend == true.
        let remote = sample_relay(&sha, "192.168.1.50:1234", 16384);
        assert!(plan_config_change(&root, &plugins, &remote, false, None, false).is_err());

        // Remote backend + desktop policy rejected fail-closed.
        let desktop = DesktopPolicyDoc {
            image: PathBuf::from(r"C:\Fake\app.exe"),
            sha256: "a".repeat(64),
            verify: DesktopVerifyMode::Sha256,
            launch_args: vec![],
            close: None,
        };
        assert!(plan_config_change(&root, &plugins, &remote, true, Some(desktop), false).is_err());

        // Remote backend with desktop: None succeeds!
        let plan1 = plan_config_change(&root, &plugins, &remote, true, None, false).unwrap();
        assert!(!plan1.is_noop);

        // Refuses apply while relay is running.
        assert!(apply_config_plan(&root, &plan1, true).is_err());

        // Apply succeeds when stopped, creates backup & rollback receipt.
        let res1 = apply_config_plan(&root, &plan1, false).unwrap();
        assert!(res1.backup_dir.join("manifest.json").is_file());
        assert!(can_rollback(&root));
        let loaded = load_operator_config(&root).unwrap().unwrap();
        assert!(loaded.pins.allow_remote_backend);
        assert_eq!(loaded.relay.routes[0].input_limit, Some(114_688));

        // Second edit updates output_cap and saves previous snapshot.
        let v2 = sample_relay(&sha, "127.0.0.1:1234", 8192);
        let plan2 = plan_config_change(&root, &plugins, &v2, false, None, false).unwrap();
        let res2 = apply_config_plan(&root, &plan2, false).unwrap();
        assert_ne!(res2.relay_sha256, res1.relay_sha256);

        // External drift blocks rollback.
        let relay_path = root.join("config/relay.json");
        let saved_v2 = fs::read(&relay_path).unwrap();
        fs::write(&relay_path, [&saved_v2[..], b" "].concat()).unwrap();
        assert!(rollback_config(&root, false).is_err());

        // Restore exact v2 bytes -> rollback succeeds and restores v1 cleanly!
        fs::write(&relay_path, &saved_v2).unwrap();
        let rb = rollback_config(&root, false).unwrap();
        assert_eq!(
            rb.restored_relay_sha256.as_deref(),
            Some(res1.relay_sha256.as_str())
        );
        assert!(!can_rollback(&root));
        // Second rollback refuses.
        assert!(rollback_config(&root, false).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_mode_abort_requires_http_cancel_capability_and_roundtrips() {
        let root = temp_dir("cancel_mode");
        let (plugins, sha) = setup_fake_backend(&root);
        let local = sample_relay(&sha, "127.0.0.1:1234", 16384);

        // Backend without http_cancel capability rejects CancelMode::Abort fail-closed.
        let err = plan_config_change_with_cancel(
            &root,
            &plugins,
            &local,
            false,
            CancelMode::Abort,
            None,
            false,
        )
        .unwrap_err();
        assert!(err.contains("http_cancel"), "unexpected error: {err}");

        // Adding http_cancel capability and re-pinning permits CancelMode::Abort.
        fs::write(
            plugins.join("fake-be").join("plugin.json"),
            r#"{"schema":1,"host":1,"kind":"backend","id":"fake-be","version":"0.1.0","executable":"fake-be","min":1,"max":1,"capabilities":["inspect","validate","lifecycle","http_cancel"]}"#,
        )
        .unwrap();
        let _ = pin_plugin(&plugins, "fake-be").unwrap();

        let plan = plan_config_change_with_cancel(
            &root,
            &plugins,
            &local,
            false,
            CancelMode::Abort,
            None,
            false,
        )
        .unwrap();
        assert!(
            plan.proposed_pins
                .text
                .contains(r#""cancel_mode": "abort""#)
        );
        let _ = apply_config_plan(&root, &plan, false).unwrap();
        let loaded = load_operator_config(&root).unwrap().unwrap();
        assert_eq!(loaded.pins.cancel_mode, CancelMode::Abort);

        // Switching back to Drain omits cancel_mode (default) cleanly.
        let plan_drain = plan_config_change_with_cancel(
            &root,
            &plugins,
            &local,
            false,
            CancelMode::Drain,
            None,
            false,
        )
        .unwrap();
        assert!(!plan_drain.proposed_pins.text.contains("cancel_mode"));

        let _ = fs::remove_dir_all(&root);
    }
}
