//! Benchmark execution engine for `discover`, `verify`, `prefill`, `sweep`, and `switch`
//! across both standard backend-plugin lifecycle mode and capability-gated raw-engine mode.
use crate::{
    client::{BenchHttpClient, CancelToken, RequestMeasurement},
    monitor::{HardwareAgg, SamplerHandle, probe_host_info},
    preflight::check_preflight,
    spec::{
        BENCH_SCHEMA, BenchMode, BenchPlan, BenchSpec, EngineMode, PlannedCandidate, RankGoal,
        WorkloadSuite,
    },
    spill::{CandidateStatus, CandidateSummary, classify_and_rank},
    store::{
        RunSummary, TrialRecord, append_trial, new_run_id, prepare_run_dir, write_plan,
        write_summary,
    },
};
use modelrelay_core::plugin_host::{PluginClient, list_pinned_plugins};
use modelrelay_monitor::HostInfo;
use modelrelay_ops::config_mgr::{LoadedOperatorConfig, load_operator_config};
use modelrelay_plugin_sdk::{
    EmptyParams,
    backend::{
        AppliedReply, BeginReply, CAP_RAW_ENGINE_BENCHMARK, LoadParams, OperatorBeginParams,
        RawEngineDiscoverParams, RawEngineDiscoverReply, RawEngineStartParams, RawEngineStartReply,
        RawEngineStopParams, ResidentSpec, SnapshotReply, UnloadParams, ValidateParams,
        ValidateReply,
    },
    settings::SettingsSchemaReply,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Barrier;

const LOAD_TIMEOUT: Duration = Duration::from_secs(600);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(900);

/// Live progress update emitted to CLI / Tray UI listeners during benchmark execution.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunProgress {
    pub run_id: String,
    pub stage: String,
    pub candidate_index: usize,
    pub candidate_total: usize,
    pub candidate_label: String,
    pub completed_trials: usize,
    pub estimated_trials: usize,
    pub load_pct: Option<u8>,
    pub vram_used_mib: Option<f64>,
    pub vram_total_mib: Option<f64>,
    pub gpu_pct: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackendDiscovery {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub version: String,
    pub capabilities: Vec<String>,
    pub supports_raw_engine: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_schema: Option<SettingsSchemaReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_engine: Option<RawEngineDiscoverReply>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnvironmentDiscovery {
    pub host: HostInfo,
    pub backends: Vec<BackendDiscovery>,
    pub configured_profiles: Vec<String>,
}

/// Discover host/GPU metadata, pinned backend capabilities, schemas, and optional raw-engine assets.
pub fn discover_environment(
    install_dir: &Path,
    backend_filter: Option<&str>,
    runtime_dir: Option<&str>,
    model_path: Option<&str>,
    gpu_index: u32,
) -> Result<EnvironmentDiscovery, String> {
    let host = probe_host_info(gpu_index);
    let plugins_dir = install_dir.join("plugins");
    let pinned = list_pinned_plugins(&plugins_dir)
        .map_err(|e| format!("failed to list pinned plugins: {e:?}"))?;
    let mut backends = Vec::new();
    for info in pinned.into_iter().filter(|p| p.kind == "backend") {
        if let Some(want) = backend_filter
            && info.id != want
        {
            continue;
        }
        let supports_raw = info
            .capabilities
            .iter()
            .any(|c| c == CAP_RAW_ENGINE_BENCHMARK);
        let mut settings_schema = None;
        let mut raw_engine = None;

        if let Ok(mut client) = PluginClient::start_backend_query(&plugins_dir, &info.id, &[]) {
            if client.has_capability("settings_schema")
                && let Ok(schema) =
                    client.call_typed::<_, SettingsSchemaReply>("settings_schema", EmptyParams {})
            {
                settings_schema = Some(schema);
            }
            if supports_raw
                && let Ok(disc) = client.call_typed_with_timeout::<_, RawEngineDiscoverReply>(
                    "raw_engine_discover",
                    RawEngineDiscoverParams {
                        runtime_dir: runtime_dir.map(ToOwned::to_owned),
                        model_path: model_path.map(ToOwned::to_owned),
                    },
                    Duration::from_secs(30),
                )
            {
                raw_engine = Some(disc);
            }
        }
        backends.push(BackendDiscovery {
            id: info.id,
            display_name: info.display_name,
            description: info.description,
            author: info.author,
            homepage: info.homepage,
            version: info.version,
            capabilities: info.capabilities,
            supports_raw_engine: supports_raw,
            settings_schema,
            raw_engine,
        });
    }

    let configured_profiles = load_operator_config(install_dir)
        .ok()
        .flatten()
        .map(|c| c.relay.profiles.into_iter().map(|p| p.id).collect())
        .unwrap_or_default();

    Ok(EnvironmentDiscovery {
        host,
        backends,
        configured_profiles,
    })
}

/// Deterministic 6-turn agentic synthetic trace matching `parallel_compare.py::TRACE`.
/// Tuple: `(extra_tool_tokens, output_tokens, tool_wait_ms)`.
const MULTI_TURN_TRACE: [&[(usize, u32, u64)]; 2] = [
    &[
        (0, 128, 250),
        (128, 384, 1000),
        (832, 2048, 500),
        (3200, 64, 2000),
        (48, 4096, 250),
        (832, 128, 0),
    ],
    &[
        (0, 2048, 500),
        (832, 128, 2000),
        (48, 384, 250),
        (3200, 4096, 1000),
        (128, 128, 250),
        (832, 64, 0),
    ],
];

struct RunCtx<'a> {
    run_id: &'a str,
    run_dir: &'a Path,
    plan: &'a BenchPlan,
    sampler: &'a SamplerHandle,
    cancel: &'a CancelToken,
    completed_trials: &'a mut usize,
    on_progress: &'a mut dyn FnMut(RunProgress),
}

impl<'a> RunCtx<'a> {
    fn emit(&mut self, stage: &str, cand_idx: usize, label: &str, load_pct: Option<u8>) {
        let s = self.sampler.latest();
        let mib = 1024.0 * 1024.0;
        (self.on_progress)(RunProgress {
            run_id: self.run_id.to_owned(),
            stage: stage.to_owned(),
            candidate_index: cand_idx,
            candidate_total: self.plan.candidates.len(),
            candidate_label: label.to_owned(),
            completed_trials: *self.completed_trials,
            estimated_trials: self.plan.estimated_trials,
            load_pct,
            vram_used_mib: s.gpu_memory_used_bytes.map(|b| (b as f64 / mib).round()),
            vram_total_mib: s.gpu_memory_total_bytes.map(|b| (b as f64 / mib).round()),
            gpu_pct: s.gpu_pct,
        });
    }
}

/// Execute an engine/profile benchmark plan (`verify`, `prefill`, `sweep`, or `switch`)
/// and persist content-free `plan.json`, incremental `trials.jsonl`, `summary.json`, and `summary.csv`.
#[allow(clippy::too_many_arguments)]
pub async fn execute_plan(
    install_dir: &Path,
    spec: &BenchSpec,
    plan: &BenchPlan,
    loaded_cfg: Option<&LoadedOperatorConfig>,
    explicit_out: Option<&Path>,
    goal: RankGoal,
    cancel: CancelToken,
    mut on_progress: impl FnMut(RunProgress),
) -> Result<(PathBuf, RunSummary), String> {
    let preflight = check_preflight(
        spec.mode,
        spec.engine,
        spec.skip_preflight_process_check.unwrap_or(false),
    );
    if !preflight.ok {
        let reasons: Vec<String> = preflight
            .checks
            .into_iter()
            .filter(|c| !c.ok)
            .map(|c| c.detail)
            .collect();
        return Err(format!("Preflight failed: {}", reasons.join(" | ")));
    }

    let run_id = new_run_id(spec.mode);
    let run_dir = prepare_run_dir(install_dir, explicit_out, &run_id)?;
    write_plan(&run_dir, plan)?;

    let sampler = SamplerHandle::start(spec.gpu_index, Duration::from_millis(500));
    let started = Instant::now();
    let created_unix_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let mut completed_trials = 0usize;
    let mut ctx = RunCtx {
        run_id: &run_id,
        run_dir: &run_dir,
        plan,
        sampler: &sampler,
        cancel: &cancel,
        completed_trials: &mut completed_trials,
        on_progress: &mut on_progress,
    };

    let mut candidate_summaries = match spec.mode {
        BenchMode::Switch => {
            run_switch_suite(install_dir, spec, plan, loaded_cfg, &mut ctx).await?
        }
        _ => match spec.engine {
            EngineMode::RawEngine => {
                run_raw_engine_suite(install_dir, spec, plan, loaded_cfg, &mut ctx).await?
            }
            EngineMode::BackendLifecycle => {
                run_backend_lifecycle_suite(install_dir, spec, plan, loaded_cfg, &mut ctx).await?
            }
        },
    };

    classify_and_rank(&mut candidate_summaries, &plan.spill_policy, goal);

    let cancelled = cancel.is_cancelled();
    let summary = RunSummary {
        schema: BENCH_SCHEMA,
        run_id: run_id.clone(),
        relay_version: modelrelay_core::version::BUILD_VERSION.to_owned(),
        created_unix_s,
        mode: plan.mode,
        engine: plan.engine,
        suite: plan.suite,
        plan_sha256: plan.plan_sha256.clone(),
        completed: !cancelled,
        cancelled,
        duration_s: round2(started.elapsed().as_secs_f64()),
        host: sampler.host_info().clone(),
        candidates: candidate_summaries,
        agentic: None,
    };
    write_summary(&run_dir, &summary)?;
    Ok((run_dir, summary))
}

fn resolve_backend_plugin_and_endpoint(
    backend_id: &str,
    loaded_cfg: Option<&LoadedOperatorConfig>,
) -> Result<(String, Option<SocketAddr>), String> {
    if let Some(cfg) = loaded_cfg
        && let Some(b) = cfg.relay.backends.iter().find(|b| b.id == backend_id)
    {
        return Ok((b.plugin.clone(), Some(b.endpoint)));
    }
    Ok((backend_id.to_owned(), None))
}

async fn run_raw_engine_suite(
    install_dir: &Path,
    spec: &BenchSpec,
    plan: &BenchPlan,
    loaded_cfg: Option<&LoadedOperatorConfig>,
    ctx: &mut RunCtx<'_>,
) -> Result<Vec<CandidateSummary>, String> {
    let plugins_dir = install_dir.join("plugins");
    let mut results = Vec::with_capacity(plan.candidates.len());

    for (idx, cand) in plan.candidates.iter().enumerate() {
        if ctx.cancel.is_cancelled() {
            break;
        }
        ctx.emit("starting_raw_engine", idx + 1, &cand.label, Some(0));
        let hw_start = ctx.sampler.cursor();

        let plugin_id = resolve_backend_plugin_and_endpoint(&cand.backend_id, loaded_cfg)?.0;
        let mut client = PluginClient::start_backend_query(
            &plugins_dir,
            &plugin_id,
            &[CAP_RAW_ENGINE_BENCHMARK],
        )
        .map_err(|e| {
            format!("failed to start backend plugin `{plugin_id}` for raw engine: {e:?}")
        })?;

        let runtime_id = cand
            .runtime_id
            .clone()
            .ok_or_else(|| "missing runtime_id for raw-engine candidate".to_owned())?;

        let start_params = RawEngineStartParams {
            runtime_id,
            model_id: cand.model.clone(),
            runtime_dir: spec.runtime_dir.clone(),
            model_path: spec.model_path.clone(),
            context: cand.context,
            max_parallel: cand.max_parallel,
            unified_kv_cache: cand.unified_kv_cache,
            settings: cand.settings.clone(),
            timeout_ms: LOAD_TIMEOUT.as_millis() as u64,
        };

        let start_res = client.call_typed_with_progress::<_, RawEngineStartReply, _>(
            "raw_engine_start",
            start_params,
            LOAD_TIMEOUT,
            |pct| {
                let _ = pct;
            },
        );

        let started = match start_res {
            Ok(reply) => reply,
            Err((err, detail)) => {
                let msg = format!(
                    "raw_engine_start failed ({err:?}){}",
                    detail.map(|d| format!(": {d}")).unwrap_or_default()
                );
                let trial = failed_trial(cand, "load", 1, msg);
                let _ = append_trial(ctx.run_dir, &trial);
                *ctx.completed_trials += 1;
                let hw = ctx.sampler.aggregate_since(hw_start);
                results.push(summarize_candidate(cand, None, Vec::new(), &[trial], hw));
                continue;
            }
        };

        ctx.emit("running_trials", idx + 1, &cand.label, Some(100));
        let http = BenchHttpClient::new(started.endpoint, started.api_key.clone());
        let trials = execute_candidate_workloads(
            &http,
            cand,
            plan,
            started.exact_token_eval,
            &cand.model,
            ctx,
            idx + 1,
        )
        .await;

        let _ = client.call_typed_with_timeout::<_, AppliedReply>(
            "raw_engine_stop",
            RawEngineStopParams {
                session_id: started.session_id,
            },
            Duration::from_secs(30),
        );
        drop(client);

        let hw = ctx.sampler.aggregate_since(hw_start);
        results.push(summarize_candidate(
            cand,
            Some(started.load_ms),
            started.verified_modules,
            &trials,
            hw,
        ));
    }

    Ok(results)
}

async fn run_backend_lifecycle_suite(
    install_dir: &Path,
    spec: &BenchSpec,
    plan: &BenchPlan,
    loaded_cfg: Option<&LoadedOperatorConfig>,
    ctx: &mut RunCtx<'_>,
) -> Result<Vec<CandidateSummary>, String> {
    let plugins_dir = install_dir.join("plugins");
    let first_backend = &plan.candidates[0].backend_id;
    let (plugin_id, cfg_endpoint) = resolve_backend_plugin_and_endpoint(first_backend, loaded_cfg)?;
    let endpoint = cfg_endpoint.ok_or_else(|| {
        format!("backend `{first_backend}` endpoint not found in config/relay.json")
    })?;

    let work_dir = ctx.run_dir.join("plugin-work");
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("failed creating plugin work dir: {e}"))?;
    let mut client = PluginClient::start_backend_in_dir(
        &plugins_dir,
        &plugin_id,
        &work_dir,
        &["validate", "lifecycle"],
    )
    .map_err(|e| format!("failed to start backend plugin `{plugin_id}`: {e:?}"))?;

    // Validate all candidates upfront.
    for cand in &plan.candidates {
        let raw_settings = RawValue::from_string(
            serde_json::to_string(&cand.settings).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let params = ValidateParams {
            model: &cand.model,
            context: cand.context,
            max_parallel: Some(cand.max_parallel),
            unified_kv_cache: Some(cand.unified_kv_cache),
            settings: &raw_settings,
        };
        let reply: ValidateReply = client.call_typed("validate", params).map_err(|(e, d)| {
            format!(
                "profile `{}` validation failed ({e:?}): {}",
                cand.label,
                d.unwrap_or_default()
            )
        })?;
        if !reply.valid {
            return Err(format!(
                "profile `{}` rejected by backend plugin",
                cand.label
            ));
        }
    }

    let begin: BeginReply = client
        .call_typed_with_timeout(
            "operator_begin",
            OperatorBeginParams {
                endpoint,
                exclusive_use: true,
                identifier_unload_race: true,
                experimental_idle: true,
                allow_remote_backend: spec.allow_remote_backend,
            },
            Duration::from_secs(20),
        )
        .map_err(|(e, d)| {
            format!(
                "backend operator_begin failed ({e:?}){}",
                d.map(|s| format!(": {s}")).unwrap_or_default()
            )
        })?;

    // Fail closed if any foreign resident is already loaded!
    let snap: SnapshotReply = client
        .call_typed("snapshot", EmptyParams {})
        .map_err(|(e, d)| {
            format!(
                "backend snapshot failed ({e:?}){}",
                d.map(|s| format!(": {s}")).unwrap_or_default()
            )
        })?;
    if snap.resident.is_some() {
        return Err(
            "backend already has a loaded resident — refusing to evict unrelated model".into(),
        );
    }

    let http = BenchHttpClient::new(begin.endpoint, None);
    let mut results = Vec::with_capacity(plan.candidates.len());
    let mut instance_seq = 0u64;

    for (idx, cand) in plan.candidates.iter().enumerate() {
        if ctx.cancel.is_cancelled() {
            break;
        }
        instance_seq += 1;
        let instance = format!("mr-{}-{instance_seq}", begin.run);
        ctx.emit("loading_profile", idx + 1, &cand.label, Some(0));
        let hw_start = ctx.sampler.cursor();

        let load_started = Instant::now();
        let load_res = client.call_typed_with_progress::<_, AppliedReply, _>(
            "qualify_load",
            LoadParams {
                epoch: 1,
                resident: ResidentSpec {
                    instance: instance.clone(),
                    profile: cand.base_profile.clone().unwrap_or_else(|| cand.id.clone()),
                    model: cand.model.clone(),
                    context: cand.context,
                    settings: cand.settings.clone(),
                },
            },
            LOAD_TIMEOUT,
            |_pct| {},
        );
        let load_ms = load_started.elapsed().as_millis() as u64;

        if let Err((err, detail)) = load_res {
            let msg = format!(
                "load failed ({err:?}){}",
                detail.map(|d| format!(": {d}")).unwrap_or_default()
            );
            let trial = failed_trial(cand, "load", 1, msg);
            let _ = append_trial(ctx.run_dir, &trial);
            *ctx.completed_trials += 1;
            let hw = ctx.sampler.aggregate_since(hw_start);
            results.push(summarize_candidate(cand, None, Vec::new(), &[trial], hw));
            continue;
        }

        ctx.emit("running_trials", idx + 1, &cand.label, Some(100));
        let trials =
            execute_candidate_workloads(&http, cand, plan, false, &instance, ctx, idx + 1).await;

        let _ = client.call_typed_with_timeout::<_, AppliedReply>(
            "qualify_unload",
            UnloadParams { epoch: 1, instance },
            Duration::from_secs(45),
        );

        let hw = ctx.sampler.aggregate_since(hw_start);
        results.push(summarize_candidate(
            cand,
            Some(load_ms),
            Vec::new(),
            &trials,
            hw,
        ));
    }

    Ok(results)
}

async fn run_switch_suite(
    install_dir: &Path,
    spec: &BenchSpec,
    plan: &BenchPlan,
    loaded_cfg: Option<&LoadedOperatorConfig>,
    ctx: &mut RunCtx<'_>,
) -> Result<Vec<CandidateSummary>, String> {
    let plugins_dir = install_dir.join("plugins");
    let first_backend = &plan.candidates[0].backend_id;
    let (plugin_id, cfg_endpoint) = resolve_backend_plugin_and_endpoint(first_backend, loaded_cfg)?;
    let endpoint = cfg_endpoint.ok_or_else(|| {
        format!("backend `{first_backend}` endpoint not found in config/relay.json")
    })?;

    let work_dir = ctx.run_dir.join("plugin-work");
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("failed creating plugin work dir: {e}"))?;
    let mut client = PluginClient::start_backend_in_dir(
        &plugins_dir,
        &plugin_id,
        &work_dir,
        &["validate", "lifecycle"],
    )
    .map_err(|e| format!("failed to start backend plugin `{plugin_id}`: {e:?}"))?;

    for cand in &plan.candidates {
        let raw_settings = RawValue::from_string(
            serde_json::to_string(&cand.settings).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let reply: ValidateReply = client
            .call_typed(
                "validate",
                ValidateParams {
                    model: &cand.model,
                    context: cand.context,
                    max_parallel: Some(cand.max_parallel),
                    unified_kv_cache: Some(cand.unified_kv_cache),
                    settings: &raw_settings,
                },
            )
            .map_err(|(e, d)| {
                format!(
                    "switch validation failed ({e:?}): {}",
                    d.unwrap_or_default()
                )
            })?;
        if !reply.valid {
            return Err(format!("profile `{}` rejected", cand.label));
        }
    }

    let begin: BeginReply = client
        .call_typed_with_timeout(
            "operator_begin",
            OperatorBeginParams {
                endpoint,
                exclusive_use: true,
                identifier_unload_race: true,
                experimental_idle: true,
                allow_remote_backend: spec.allow_remote_backend,
            },
            Duration::from_secs(20),
        )
        .map_err(|(e, d)| format!("operator_begin failed ({e:?}): {}", d.unwrap_or_default()))?;

    let snap: SnapshotReply = client
        .call_typed("snapshot", EmptyParams {})
        .map_err(|(e, _)| format!("snapshot failed ({e:?})"))?;
    if snap.resident.is_some() {
        return Err("backend already has a loaded resident — refusing to evict".into());
    }

    let mut trials_by_cand: Vec<Vec<TrialRecord>> = vec![Vec::new(); plan.candidates.len()];
    let mut hw_by_cand: Vec<HardwareAgg> = vec![HardwareAgg::default(); plan.candidates.len()];
    let mut load_by_cand: Vec<Option<u64>> = vec![None; plan.candidates.len()];
    let mut active_instance: Option<String> = None;
    let mut seq = 0u64;

    for round in 1..=plan.rounds {
        for (idx, cand) in plan.candidates.iter().enumerate() {
            if ctx.cancel.is_cancelled() {
                break;
            }
            ctx.emit("switching_profile", idx + 1, &cand.label, Some(0));
            let hw_start = ctx.sampler.cursor();
            let switch_started = Instant::now();

            if let Some(prev) = active_instance.take() {
                let _ = client.call_typed_with_timeout::<_, AppliedReply>(
                    "qualify_unload",
                    UnloadParams {
                        epoch: 1,
                        instance: prev,
                    },
                    Duration::from_secs(45),
                );
            }
            seq += 1;
            let instance = format!("mr-{}-{seq}", begin.run);
            let load_started = Instant::now();
            let load_res = client.call_typed_with_progress::<_, AppliedReply, _>(
                "qualify_load",
                LoadParams {
                    epoch: 1,
                    resident: ResidentSpec {
                        instance: instance.clone(),
                        profile: cand.base_profile.clone().unwrap_or_else(|| cand.id.clone()),
                        model: cand.model.clone(),
                        context: cand.context,
                        settings: cand.settings.clone(),
                    },
                },
                LOAD_TIMEOUT,
                |_pct| {},
            );
            let load_ms = load_started.elapsed().as_millis() as u64;
            let switch_ms = switch_started.elapsed().as_secs_f64() * 1000.0;

            let trial = match load_res {
                Ok(_) => {
                    active_instance = Some(instance);
                    load_by_cand[idx] = Some(load_ms);
                    TrialRecord {
                        candidate_id: cand.id.clone(),
                        candidate_label: cand.label.clone(),
                        case_name: format!("switch_to_{}", cand.label),
                        round,
                        ok: true,
                        error: None,
                        prompt_tokens: None,
                        completion_tokens: None,
                        cache_tokens: None,
                        ttft_ms: None,
                        prefill_tps: None,
                        decode_tps: None,
                        makespan_s: Some(round2(switch_ms / 1000.0)),
                        output_per_wall_s: None,
                        output_overlap_s: None,
                        switch_ms: Some(round2(switch_ms)),
                    }
                }
                Err((err, detail)) => failed_trial(
                    cand,
                    &format!("switch_to_{}", cand.label),
                    round,
                    format!(
                        "switch load failed ({err:?}){}",
                        detail.map(|d| format!(": {d}")).unwrap_or_default()
                    ),
                ),
            };
            let _ = append_trial(ctx.run_dir, &trial);
            *ctx.completed_trials += 1;
            trials_by_cand[idx].push(trial);
            hw_by_cand[idx] = ctx.sampler.aggregate_since(hw_start);
        }
    }

    if let Some(prev) = active_instance.take() {
        let _ = client.call_typed_with_timeout::<_, AppliedReply>(
            "qualify_unload",
            UnloadParams {
                epoch: 1,
                instance: prev,
            },
            Duration::from_secs(45),
        );
    }

    let mut summaries = Vec::with_capacity(plan.candidates.len());
    for (idx, cand) in plan.candidates.iter().enumerate() {
        summaries.push(summarize_candidate(
            cand,
            load_by_cand[idx],
            Vec::new(),
            &trials_by_cand[idx],
            hw_by_cand[idx].clone(),
        ));
    }
    Ok(summaries)
}

async fn execute_candidate_workloads(
    http: &BenchHttpClient,
    cand: &PlannedCandidate,
    plan: &BenchPlan,
    exact_token_eval: bool,
    model_id: &str,
    ctx: &mut RunCtx<'_>,
    cand_index: usize,
) -> Vec<TrialRecord> {
    let mut trials = Vec::new();
    let max_tokens_needed = if matches!(plan.mode, BenchMode::Prefill) {
        plan.prefill_sizes.iter().copied().max().unwrap_or(32_768) as usize + 64
    } else {
        (cand.context as usize).min(128 * 1024)
    };

    let token_banks = if exact_token_eval {
        match (
            http.build_token_bank(0, max_tokens_needed, ctx.cancel)
                .await,
            http.build_token_bank(1, max_tokens_needed.min(48 * 1024), ctx.cancel)
                .await,
        ) {
            (Ok(b0), Ok(b1)) => Some((b0, b1)),
            (Err(e), _) | (_, Err(e)) => {
                let t = failed_trial(cand, "tokenize", 1, e);
                let _ = append_trial(ctx.run_dir, &t);
                *ctx.completed_trials += 1;
                return vec![t];
            }
        }
    } else {
        None
    };

    for round in 1..=plan.rounds {
        if ctx.cancel.is_cancelled() {
            break;
        }
        match plan.mode {
            BenchMode::Prefill => {
                for &sz in &plan.prefill_sizes {
                    if sz + 64 > cand.context {
                        continue;
                    }
                    for (warm_label, warm) in [("cold", false), ("warm", true)] {
                        if ctx.cancel.is_cancelled() {
                            break;
                        }
                        let case = format!("prefill_{sz}_{warm_label}");
                        ctx.emit(&case, cand_index, &cand.label, None);
                        let res = run_single_request(
                            http,
                            token_banks.as_ref().map(|(b0, _)| b0.as_slice()),
                            0,
                            sz as usize,
                            plan.output_tokens.min(64),
                            warm,
                            model_id,
                            ctx.cancel,
                        )
                        .await;
                        let rec = record_from_single(cand, &case, round, res);
                        let _ = append_trial(ctx.run_dir, &rec);
                        *ctx.completed_trials += 1;
                        trials.push(rec);
                    }
                }
            }
            _ => {
                let cases = build_cases(cand.context, plan.suite);
                for (case_mode, sizes_k) in cases {
                    if ctx.cancel.is_cancelled() {
                        break;
                    }
                    let case_name = format!(
                        "{case_mode}_{}",
                        sizes_k
                            .iter()
                            .map(|k| format!("{k}k"))
                            .collect::<Vec<_>>()
                            .join("x")
                    );
                    ctx.emit(&case_name, cand_index, &cand.label, None);
                    let rec = if plan.suite == WorkloadSuite::MultiTurnTrace {
                        run_multi_turn_case(
                            http,
                            token_banks.as_ref(),
                            cand,
                            &case_mode,
                            &case_name,
                            &sizes_k,
                            round,
                            model_id,
                            ctx.cancel,
                        )
                        .await
                    } else if case_mode == "together" && sizes_k.len() == 2 {
                        run_together_case(
                            http,
                            token_banks.as_ref(),
                            cand,
                            &case_name,
                            [sizes_k[0], sizes_k[1]],
                            plan.output_tokens,
                            round,
                            model_id,
                            ctx.cancel,
                        )
                        .await
                    } else {
                        run_serial_case(
                            http,
                            token_banks.as_ref(),
                            cand,
                            &case_name,
                            &sizes_k,
                            plan.output_tokens,
                            round,
                            model_id,
                            ctx.cancel,
                        )
                        .await
                    };
                    let _ = append_trial(ctx.run_dir, &rec);
                    *ctx.completed_trials += 1;
                    trials.push(rec);
                }
            }
        }
    }
    trials
}

fn build_cases(context: u32, suite: WorkloadSuite) -> Vec<(String, Vec<u32>)> {
    let ctx_k = context / 1024;
    match suite {
        WorkloadSuite::Single => {
            let mut out = vec![(
                "single".into(),
                vec![16.min(ctx_k.saturating_sub(2).max(1))],
            )];
            if ctx_k > 66 {
                out.push(("single".into(), vec![64]));
            }
            out
        }
        WorkloadSuite::MultiTurnTrace => {
            let mut out = Vec::new();
            for base_k in [16u32, 32u32] {
                if base_k * 2 + 24 < ctx_k {
                    for mode in ["serial", "alternating", "staggered"] {
                        out.push((mode.into(), vec![base_k, base_k]));
                    }
                }
            }
            if out.is_empty() {
                let small = (ctx_k / 4).max(1);
                out.push(("serial".into(), vec![small, small]));
            }
            out
        }
        WorkloadSuite::Quick | WorkloadSuite::Full | WorkloadSuite::PrefillSizes => {
            let base = 16.min(ctx_k.saturating_sub(2).max(1));
            let mut out = vec![("single".into(), vec![base])];
            let mut pairs = vec![(base, base)];
            if suite == WorkloadSuite::Full {
                pairs.extend([(8, 8), (30, 30), (32, 32), (48, 48), (80, 16)]);
                if ctx_k > 16 {
                    out.push(("single".into(), vec![ctx_k - 8]));
                }
            }
            for (a, b) in pairs {
                if a + b + 2 < ctx_k {
                    out.push(("serial".into(), vec![a, b]));
                    out.push(("together".into(), vec![a, b]));
                }
            }
            out
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_single_request(
    http: &BenchHttpClient,
    token_bank: Option<&[u32]>,
    series: usize,
    prompt_tokens: usize,
    output_tokens: u32,
    cache_prompt: bool,
    model_id: &str,
    cancel: &CancelToken,
) -> Result<RequestMeasurement, String> {
    if let Some(bank) = token_bank {
        let len = prompt_tokens.min(bank.len()).max(1);
        http.measure_exact_completion(
            &bank[..len],
            output_tokens,
            cache_prompt,
            REQUEST_TIMEOUT,
            cancel,
        )
        .await
    } else {
        let text = BenchHttpClient::synthetic_text(series, prompt_tokens);
        http.measure_chat_completion(model_id, &text, output_tokens, REQUEST_TIMEOUT, cancel)
            .await
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_serial_case(
    http: &BenchHttpClient,
    token_banks: Option<&(Vec<u32>, Vec<u32>)>,
    cand: &PlannedCandidate,
    case_name: &str,
    sizes_k: &[u32],
    output_tokens: u32,
    round: u32,
    model_id: &str,
    cancel: &CancelToken,
) -> TrialRecord {
    let mut rows = Vec::with_capacity(sizes_k.len());
    for (slot, &sz_k) in sizes_k.iter().enumerate() {
        let bank = token_banks.map(|(b0, b1)| {
            if slot == 0 {
                b0.as_slice()
            } else {
                b1.as_slice()
            }
        });
        match run_single_request(
            http,
            bank,
            slot,
            (sz_k as usize) * 1024,
            output_tokens,
            false,
            model_id,
            cancel,
        )
        .await
        {
            Ok(m) => rows.push(m),
            Err(e) => return failed_trial(cand, case_name, round, e),
        }
    }
    aggregate_case_rows(cand, case_name, round, &rows, false)
}

#[allow(clippy::too_many_arguments)]
async fn run_together_case(
    http: &BenchHttpClient,
    token_banks: Option<&(Vec<u32>, Vec<u32>)>,
    cand: &PlannedCandidate,
    case_name: &str,
    sizes_k: [u32; 2],
    output_tokens: u32,
    round: u32,
    model_id: &str,
    cancel: &CancelToken,
) -> TrialRecord {
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::with_capacity(2);
    for (slot, sz_k) in sizes_k.into_iter().enumerate() {
        let http = http.clone();
        let barrier = barrier.clone();
        let cancel = cancel.clone();
        let model_id = model_id.to_owned();
        let bank_slice = token_banks.map(|(b0, b1)| {
            let src = if slot == 0 { b0 } else { b1 };
            let len = ((sz_k as usize) * 1024).min(src.len()).max(1);
            src[..len].to_vec()
        });
        handles.push(tokio::spawn(async move {
            barrier.wait().await;
            if let Some(ids) = bank_slice {
                http.measure_exact_completion(&ids, output_tokens, false, REQUEST_TIMEOUT, &cancel)
                    .await
            } else {
                let text = BenchHttpClient::synthetic_text(slot, (sz_k as usize) * 1024);
                http.measure_chat_completion(
                    &model_id,
                    &text,
                    output_tokens,
                    REQUEST_TIMEOUT,
                    &cancel,
                )
                .await
            }
        }));
    }

    let mut rows = Vec::with_capacity(2);
    for h in handles {
        match h.await {
            Ok(Ok(m)) => rows.push(m),
            Ok(Err(e)) => return failed_trial(cand, case_name, round, e),
            Err(e) => return failed_trial(cand, case_name, round, format!("task join error: {e}")),
        }
    }
    aggregate_case_rows(cand, case_name, round, &rows, true)
}

#[allow(clippy::too_many_arguments)]
async fn run_multi_turn_case(
    http: &BenchHttpClient,
    token_banks: Option<&(Vec<u32>, Vec<u32>)>,
    cand: &PlannedCandidate,
    mode: &str,
    case_name: &str,
    sizes_k: &[u32],
    round: u32,
    model_id: &str,
    cancel: &CancelToken,
) -> TrialRecord {
    let start_a = (sizes_k.first().copied().unwrap_or(16) as usize) * 1024;
    let start_b = (sizes_k.get(1).copied().unwrap_or(16) as usize) * 1024;
    let mut rows = Vec::new();

    if mode == "staggered" {
        let mut handles = Vec::with_capacity(2);
        for (client_idx, base_len) in [start_a, start_b].into_iter().enumerate() {
            let http = http.clone();
            let cancel = cancel.clone();
            let model_id = model_id.to_owned();
            let bank = token_banks.map(|(b0, b1)| {
                if client_idx == 0 {
                    b0.clone()
                } else {
                    b1.clone()
                }
            });
            handles.push(tokio::spawn(async move {
                if client_idx == 1 {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                let mut local = Vec::new();
                let mut len = base_len;
                for (turn, &(extra, out_tok, delay_ms)) in
                    MULTI_TURN_TRACE[client_idx].iter().enumerate()
                {
                    len += extra;
                    let m = run_single_request(
                        &http,
                        bank.as_deref(),
                        client_idx,
                        len,
                        out_tok.min(256),
                        turn > 0,
                        &model_id,
                        &cancel,
                    )
                    .await?;
                    local.push(m);
                    len += out_tok as usize;
                    if delay_ms > 0 && !cancel.is_cancelled() {
                        tokio::time::sleep(Duration::from_millis(delay_ms.min(250))).await;
                    }
                }
                Ok::<Vec<RequestMeasurement>, String>(local)
            }));
        }
        for h in handles {
            match h.await {
                Ok(Ok(mut list)) => rows.append(&mut list),
                Ok(Err(e)) => return failed_trial(cand, case_name, round, e),
                Err(e) => return failed_trial(cand, case_name, round, format!("join error: {e}")),
            }
        }
        return aggregate_case_rows(cand, case_name, round, &rows, true);
    }

    // `serial` or `alternating`
    let mut lens = [start_a, start_b];
    if mode == "serial" {
        for client_idx in 0..2 {
            for (turn, &(extra, out_tok, _)) in MULTI_TURN_TRACE[client_idx].iter().enumerate() {
                lens[client_idx] += extra;
                let bank = token_banks.map(|(b0, b1)| {
                    if client_idx == 0 {
                        b0.as_slice()
                    } else {
                        b1.as_slice()
                    }
                });
                match run_single_request(
                    http,
                    bank,
                    client_idx,
                    lens[client_idx],
                    out_tok.min(256),
                    turn > 0,
                    model_id,
                    cancel,
                )
                .await
                {
                    Ok(m) => rows.push(m),
                    Err(e) => return failed_trial(cand, case_name, round, e),
                }
                lens[client_idx] += out_tok as usize;
            }
        }
    } else {
        for (turn, (&step0, &step1)) in MULTI_TURN_TRACE[0]
            .iter()
            .zip(MULTI_TURN_TRACE[1].iter())
            .enumerate()
        {
            for (client_idx, (extra, out_tok, _)) in [(0usize, step0), (1usize, step1)] {
                lens[client_idx] += extra;
                let bank = token_banks.map(|(b0, b1)| {
                    if client_idx == 0 {
                        b0.as_slice()
                    } else {
                        b1.as_slice()
                    }
                });
                match run_single_request(
                    http,
                    bank,
                    client_idx,
                    lens[client_idx],
                    out_tok.min(256),
                    turn > 0,
                    model_id,
                    cancel,
                )
                .await
                {
                    Ok(m) => rows.push(m),
                    Err(e) => return failed_trial(cand, case_name, round, e),
                }
                lens[client_idx] += out_tok as usize;
            }
        }
    }

    aggregate_case_rows(cand, case_name, round, &rows, false)
}

fn record_from_single(
    cand: &PlannedCandidate,
    case_name: &str,
    round: u32,
    res: Result<RequestMeasurement, String>,
) -> TrialRecord {
    match res {
        Ok(m) => {
            let wall_s = (m.wall_ms / 1000.0).max(0.0001);
            TrialRecord {
                candidate_id: cand.id.clone(),
                candidate_label: cand.label.clone(),
                case_name: case_name.to_owned(),
                round,
                ok: true,
                error: None,
                prompt_tokens: Some(m.prompt_tokens),
                completion_tokens: Some(m.completion_tokens),
                cache_tokens: Some(m.cache_tokens),
                ttft_ms: Some(m.ttft_ms),
                prefill_tps: m.prefill_tps,
                decode_tps: m.decode_tps,
                makespan_s: Some(round2(wall_s)),
                output_per_wall_s: Some(round2(m.completion_tokens as f64 / wall_s)),
                output_overlap_s: Some(0.0),
                switch_ms: None,
            }
        }
        Err(e) => failed_trial(cand, case_name, round, e),
    }
}

fn aggregate_case_rows(
    cand: &PlannedCandidate,
    case_name: &str,
    round: u32,
    rows: &[RequestMeasurement],
    concurrent: bool,
) -> TrialRecord {
    let min_start = rows.iter().map(|r| r.start_s).fold(f64::INFINITY, f64::min);
    let max_end = rows
        .iter()
        .map(|r| r.start_s + r.wall_ms / 1000.0)
        .fold(0.0_f64, f64::max);
    let makespan_s = (max_end - min_start).max(0.0001);
    let total_out: u64 = rows.iter().map(|r| r.completion_tokens).sum();
    let total_prompt: u64 = rows.iter().map(|r| r.prompt_tokens).sum();
    let total_cache: u64 = rows.iter().map(|r| r.cache_tokens).sum();

    let overlap = if concurrent && rows.len() >= 2 {
        let min_end = rows
            .iter()
            .map(|r| r.start_s + r.wall_ms / 1000.0)
            .fold(f64::INFINITY, f64::min);
        let max_first = rows.iter().map(|r| r.first_s).fold(0.0_f64, f64::max);
        (min_end - max_first).max(0.0)
    } else {
        0.0
    };

    let mut ttfts: Vec<f64> = rows.iter().map(|r| r.ttft_ms).collect();
    let mut prefills: Vec<f64> = rows.iter().filter_map(|r| r.prefill_tps).collect();
    let mut decodes: Vec<f64> = rows.iter().filter_map(|r| r.decode_tps).collect();

    TrialRecord {
        candidate_id: cand.id.clone(),
        candidate_label: cand.label.clone(),
        case_name: case_name.to_owned(),
        round,
        ok: true,
        error: None,
        prompt_tokens: Some(total_prompt),
        completion_tokens: Some(total_out),
        cache_tokens: Some(total_cache),
        ttft_ms: median_f64(&mut ttfts),
        prefill_tps: median_f64(&mut prefills),
        decode_tps: median_f64(&mut decodes),
        makespan_s: Some(round2(makespan_s)),
        output_per_wall_s: Some(round2(total_out as f64 / makespan_s)),
        output_overlap_s: Some(round2(overlap)),
        switch_ms: None,
    }
}

fn failed_trial(
    cand: &PlannedCandidate,
    case_name: &str,
    round: u32,
    error: String,
) -> TrialRecord {
    TrialRecord {
        candidate_id: cand.id.clone(),
        candidate_label: cand.label.clone(),
        case_name: case_name.to_owned(),
        round,
        ok: false,
        error: Some(error),
        prompt_tokens: None,
        completion_tokens: None,
        cache_tokens: None,
        ttft_ms: None,
        prefill_tps: None,
        decode_tps: None,
        makespan_s: None,
        output_per_wall_s: None,
        output_overlap_s: None,
        switch_ms: None,
    }
}

fn summarize_candidate(
    cand: &PlannedCandidate,
    load_ms: Option<u64>,
    verified_modules: Vec<String>,
    trials: &[TrialRecord],
    hardware: HardwareAgg,
) -> CandidateSummary {
    let completed = trials.iter().filter(|t| t.ok).count();
    let failed = trials.iter().filter(|t| !t.ok).count();
    let mut ttfts: Vec<f64> = trials
        .iter()
        .filter(|t| t.ok)
        .filter_map(|t| t.ttft_ms)
        .collect();
    let mut prefills: Vec<f64> = trials
        .iter()
        .filter(|t| t.ok)
        .filter_map(|t| t.prefill_tps)
        .collect();
    let mut decodes: Vec<f64> = trials
        .iter()
        .filter(|t| t.ok)
        .filter_map(|t| t.decode_tps)
        .collect();
    let mut walls: Vec<f64> = trials
        .iter()
        .filter(|t| t.ok)
        .filter_map(|t| t.output_per_wall_s)
        .collect();
    let mut switches: Vec<f64> = trials
        .iter()
        .filter(|t| t.ok)
        .filter_map(|t| t.switch_ms)
        .collect();

    CandidateSummary {
        id: cand.id.clone(),
        label: cand.label.clone(),
        status: if completed > 0 && failed == 0 {
            CandidateStatus::Pass
        } else {
            CandidateStatus::Failed
        },
        status_reasons: Vec::new(),
        base_profile: cand.base_profile.clone(),
        backend_id: cand.backend_id.clone(),
        runtime_id: cand.runtime_id.clone(),
        model: cand.model.clone(),
        context: cand.context,
        max_parallel: cand.max_parallel,
        unified_kv_cache: cand.unified_kv_cache,
        settings: cand.settings.clone(),
        trials_completed: completed,
        trials_failed: failed,
        load_ms,
        median_ttft_ms: median_f64(&mut ttfts),
        median_prefill_tps: median_f64(&mut prefills),
        median_decode_tps: median_f64(&mut decodes),
        median_output_per_wall_s: median_f64(&mut walls),
        median_switch_ms: median_f64(&mut switches),
        hardware,
        verified_modules,
        rank_score: None,
    }
}

fn median_f64(vals: &mut [f64]) -> Option<f64> {
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let mid = vals.len() / 2;
    let m = if vals.len() % 2 == 1 {
        vals[mid]
    } else {
        (vals[mid - 1] + vals[mid]) / 2.0
    };
    Some(round2(m))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
