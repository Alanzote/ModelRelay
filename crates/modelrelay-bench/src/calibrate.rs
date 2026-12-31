//! Capture one backend's effective profile without generating inference traffic.
use crate::{BenchMode, EngineMode, PreflightReport, check_preflight, store};
use modelrelay_core::plugin_host::{PluginClient, list_pinned_plugins};
use modelrelay_ops::{
    config_mgr::{self, ConfigPlan, ModelDoc, ProfileDoc},
    fs_safe::{check_directory_chain, valid_id},
};
use modelrelay_plugin_sdk::backend::{
    CAP_PROFILE_CALIBRATION, CalibrateProfileParams, CalibrateProfileReply,
};
use serde::Serialize;
use serde_json::{Value, value::to_raw_value};
use std::{
    fs::File,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub struct CalibrationOptions {
    pub model: String,
    pub profile_id: String,
    pub model_id: Option<String>,
    pub backend: Option<String>,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub settings: Value,
    pub run: bool,
    pub apply: bool,
}

#[derive(Serialize)]
pub struct Calibration {
    pub preflight: PreflightReport,
    pub backend: String,
    pub model_id: String,
    pub profile_id: String,
    pub model_action: &'static str,
    pub profile_action: &'static str,
    pub proposed: CalibrateProfileParams,
    #[serde(flatten)]
    pub reply: Option<CalibrateProfileReply>,
    pub artifact: Option<PathBuf>,
    #[serde(skip)]
    pub plan: Option<ConfigPlan>,
    pub applied: Option<config_mgr::ConfigApplyResult>,
}

// Settings are opaque and may include private data. Persist only measurement metadata.
#[derive(Serialize)]
struct Measurement<'a> {
    schema: u32,
    backend: &'a str,
    profile_id: &'a str,
    context: u32,
    max_parallel: u32,
    unified_kv_cache: bool,
    load_ms: u64,
}

pub fn calibrate_profile(root: &Path, opts: CalibrationOptions) -> Result<Calibration, String> {
    let preflight = check_preflight(BenchMode::Verify, EngineMode::BackendLifecycle, false);
    if opts.apply && !opts.run {
        return Err("--apply requires --run".into());
    }
    let plugins = root.join("plugins");
    let loaded = config_mgr::load_operator_config(root)?.ok_or("missing operator config")?;
    let mut relay = loaded.relay;
    let pins = loaded.pins;
    config_mgr::validate_operator_config(&plugins, &relay, &pins, false)?;
    let backend = &relay.backends[0];
    if opts.backend.as_ref().is_some_and(|id| id != &backend.id) {
        return Err("unknown configured backend id".into());
    }
    let pinned = list_pinned_plugins(&plugins)
        .map_err(|e| format!("cannot inspect pinned plugins: {e:?}"))?;
    if !pinned.iter().any(|p| {
        p.id == backend.plugin
            && p.kind == "backend"
            && p.executable_sha256 == backend.sha256
            && p.capabilities.iter().any(|c| c == CAP_PROFILE_CALIBRATION)
    }) {
        return Err(format!(
            "backend {} requires pinned {CAP_PROFILE_CALIBRATION} capability",
            backend.id
        ));
    }
    let existing = relay.profiles.iter().find(|p| p.id == opts.profile_id);
    let model_id = opts
        .model_id
        .unwrap_or_else(|| existing.map_or_else(|| opts.profile_id.clone(), |p| p.model.clone()));
    if !valid_id(&opts.profile_id)
        || !valid_id(&model_id)
        || opts.model.trim().is_empty()
        || opts.context == 0
        || !(1..=4).contains(&opts.max_parallel)
        || (opts.max_parallel > 1 && !opts.unified_kv_cache)
    {
        return Err(
            "invalid calibration id, model or capacity (multiple slots require --unified-kv)"
                .into(),
        );
    }
    let model = relay.models.iter_mut().find(|m| m.id == model_id);
    let mut result = Calibration {
        preflight,
        backend: backend.id.clone(),
        model_id,
        profile_id: opts.profile_id,
        model_action: if model.is_some() { "update" } else { "add" },
        profile_action: if existing.is_some() { "update" } else { "add" },
        proposed: CalibrateProfileParams {
            endpoint: backend.endpoint,
            model: opts.model,
            context: opts.context,
            max_parallel: opts.max_parallel,
            unified_kv_cache: opts.unified_kv_cache,
            settings: opts.settings,
            allow_remote_backend: pins.allow_remote_backend,
        },
        reply: None,
        artifact: None,
        plan: None,
        applied: None,
    };
    if !opts.run {
        return Ok(result);
    }
    if !result.preflight.ok || config_mgr::is_relay_running()? {
        return Err("calibration requires a stopped relay".into());
    }
    check_directory_chain(&store::benchmarks_root(root))?;
    let mut client =
        PluginClient::start_backend_query(&plugins, &backend.plugin, &[CAP_PROFILE_CALIBRATION])
            .map_err(|e| format!("cannot start pinned calibration backend: {e:?}"))?;
    let reply: CalibrateProfileReply = client
        .call_typed_with_timeout(
            "calibrate_profile",
            &result.proposed,
            Duration::from_secs(660),
        )
        .map_err(|(e, d)| d.unwrap_or_else(|| format!("calibration failed: {e:?}")))?;
    drop(client);
    if reply.resolved_model_key.trim().is_empty()
        || reply.context != opts.context
        || reply.max_parallel != opts.max_parallel
        || reply.unified_kv_cache != opts.unified_kv_cache
        || !reply.canonical_settings.is_object()
    {
        return Err("invalid calibration reply or effective capacity mismatch".into());
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let dir = store::prepare_run_dir(
        root,
        None,
        &format!("calibrate-{ts}-{}", std::process::id()),
    )?;
    let path = dir.join("calibration.json");
    serde_json::to_writer_pretty(
        File::create_new(&path).map_err(|e| e.to_string())?,
        &Measurement {
            schema: crate::BENCH_SCHEMA,
            backend: &result.backend,
            profile_id: &result.profile_id,
            context: reply.context,
            max_parallel: reply.max_parallel,
            unified_kv_cache: reply.unified_kv_cache,
            load_ms: reply.load_ms,
        },
    )
    .map_err(|e| e.to_string())?;
    result.artifact = Some(path);
    if opts.apply {
        if let Some(model) = model {
            if model.key != reply.resolved_model_key
                && relay
                    .profiles
                    .iter()
                    .any(|p| p.model == model.id && p.id != result.profile_id)
            {
                return Err("cannot change a shared model key; choose a new --model-id".into());
            }
            model.key.clone_from(&reply.resolved_model_key);
        } else {
            relay.models.push(ModelDoc {
                id: result.model_id.clone(),
                key: reply.resolved_model_key.clone(),
            });
        }
        let profile = ProfileDoc {
            id: result.profile_id.clone(),
            model: result.model_id.clone(),
            backend: result.backend.clone(),
            context: reply.context,
            max_parallel: reply.max_parallel,
            unified_kv_cache: reply.unified_kv_cache,
            switch_grace_ms: existing.map_or(0, |p| p.switch_grace_ms),
            settings: to_raw_value(&reply.canonical_settings).map_err(|e| e.to_string())?,
        };
        if let Some(old) = relay.profiles.iter_mut().find(|p| p.id == profile.id) {
            *old = profile;
        } else {
            relay.profiles.push(profile);
        }
        let plan = config_mgr::plan_config_change_with_policies(
            root,
            &plugins,
            &relay,
            pins.allow_remote_backend,
            pins.cancel_mode,
            pins.desktop,
            pins.update,
            true,
        )?;
        if plan.previous_relay.as_ref() != Some(&loaded.relay_doc)
            || plan.previous_pins.as_ref() != Some(&loaded.pins_doc)
        {
            return Err("operator config changed during calibration".into());
        }
        result.plan = Some(plan);
    }
    result.reply = Some(reply);
    Ok(result)
}
