//! Non-blocking bounded background worker for `modelrelay-ui`.
//!
//! Runs all named-pipe IPC, lifecycle mutations, plugin queries (`settings_schema`,
//! `discover_models`, `starter_presets`), transactional `modelrelay-ops` commands,
//! offline diagnostics/log reads, and one-time hostname resolution off the UI thread.
use crate::state::{
    BenchmarkPreviewState, BenchmarkPromotePreviewState, DetectedDesktopConfig, LifecycleOp,
    ProjectsBadge, RelaySnapshot, WorkerCommand, WorkerEvent,
};
use modelrelay_bench::{
    CancelToken, EngineMode, agentic::run_agentic_suite, apply_promote_plan, build_plan,
    build_promote_plan, check_preflight, compare_runs, discover_environment, execute_plan,
    list_runs, load_summary, resolve_run_summary_path, set_baseline,
};
use modelrelay_core::{
    Error, Result,
    control::{self, Diagnostics as DiagOp},
    executable_hash, live,
    plugin_host::PluginClient,
};
use modelrelay_ops::{
    autostart, config_mgr, diagnostics_report, doctor, logs, plugins, project_settings, provider,
    skills, update,
};
use modelrelay_plugin_sdk::{
    EmptyParams,
    backend::{
        DiscoverModelsParams, DiscoverModelsReply, DiscoveredModel, StarterPreset,
        StarterPresetsReply,
    },
    settings::{DesktopAutoConfigSpec, SettingsSchemaReply},
};
use std::{
    fs,
    net::{SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
};

const QUEUE_CAPACITY: usize = 64;

#[derive(Default)]
struct BenchControl {
    cancel: Mutex<Option<CancelToken>>,
    finish_now: Mutex<Option<Arc<AtomicBool>>>,
}

impl BenchControl {
    fn reset(&self) -> (CancelToken, Arc<AtomicBool>) {
        let cancel = CancelToken::new();
        let finish = Arc::new(AtomicBool::new(false));
        *self.cancel.lock().unwrap() = Some(cancel.clone());
        *self.finish_now.lock().unwrap() = Some(finish.clone());
        (cancel, finish)
    }
    fn cancel_active(&self) {
        if let Some(tok) = self.cancel.lock().unwrap().as_ref() {
            tok.cancel();
        }
    }
    fn finish_active(&self) {
        if let Some(flag) = self.finish_now.lock().unwrap().as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

pub struct WorkerHandle {
    tx: Option<SyncSender<WorkerCommand>>,
    rx: Receiver<WorkerEvent>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn spawn(install_dir: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<WorkerCommand>(QUEUE_CAPACITY);
        let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();
        let bench_ctl = Arc::new(BenchControl::default());

        let handle = thread::Builder::new()
            .name("modelrelay-ui-worker".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let mut verified_run = None;
                while let Ok(cmd) = cmd_rx.recv() {
                    if let Some(event) = rt.block_on(handle_command(
                        &install_dir,
                        cmd,
                        &ev_tx,
                        &wake,
                        &bench_ctl,
                        verified_run.as_deref(),
                    )) {
                        if let WorkerEvent::Snapshot { snapshot, .. } = &event {
                            verified_run = match snapshot {
                                RelaySnapshot::Running(s) => Some(s.run_id.clone()),
                                _ => None,
                            };
                            let advisory = match snapshot {
                                RelaySnapshot::Running(s) if !s.available_presets.is_empty() => {
                                    provider::check_provider_limit_advisory(
                                        &install_dir,
                                        s.active_preset.as_deref(),
                                    )
                                }
                                _ => None,
                            };
                            let _ = ev_tx.send(WorkerEvent::PresetAdvisory(advisory));
                        }
                        let _ = ev_tx.send(event);
                        wake();
                    }
                }
            })
            .map_err(|_| Error::Launch)?;

        Ok(Self {
            tx: Some(cmd_tx),
            rx: ev_rx,
            thread: Some(handle),
        })
    }

    pub fn send(&self, cmd: WorkerCommand) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.try_send(cmd).is_ok())
    }

    pub fn events(&self) -> &Receiver<WorkerEvent> {
        &self.rx
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn is_configured(install_dir: &Path) -> bool {
    install_dir.join("config").join("relay.json").is_file()
        && install_dir.join("config").join("pins.json").is_file()
}

fn require_empty_runs() -> Result<()> {
    if control::runs()?.is_empty() {
        Ok(())
    } else {
        Err(Error::Busy)
    }
}

async fn inspect_snapshot(install_dir: &Path) -> RelaySnapshot {
    let ids = match control::runs() {
        Ok(ids) => ids,
        Err(e) => return RelaySnapshot::Unknown(e),
    };
    match ids.as_slice() {
        [] => {
            if !is_configured(install_dir) {
                return RelaySnapshot::Unconfigured;
            }
            match live::interruption_pending() {
                Ok(true) => RelaySnapshot::RecoveryRequired,
                Ok(false) => RelaySnapshot::Stopped,
                Err(e) => RelaySnapshot::Unknown(e),
            }
        }
        [id] => match control::request(id, false).await {
            Ok(s) => {
                let same = control::runs().is_ok_and(|now| now == ids);
                if s.mode == "operator" && same {
                    RelaySnapshot::Running(Box::new(s))
                } else {
                    RelaySnapshot::Unknown(Error::Unverified)
                }
            }
            Err(e) => RelaySnapshot::Unknown(e),
        },
        _ => RelaySnapshot::Unknown(Error::Busy),
    }
}

async fn handle_command(
    install_dir: &Path,
    cmd: WorkerCommand,
    ev_tx: &Sender<WorkerEvent>,
    wake: &Arc<dyn Fn() + Send + Sync>,
    bench_ctl: &Arc<BenchControl>,
    verified_run: Option<&str>,
) -> Option<WorkerEvent> {
    let plugins_dir = install_dir.join("plugins");
    match cmd {
        WorkerCommand::CancelBenchmark => {
            bench_ctl.cancel_active();
            None
        }
        WorkerCommand::FinishGuidedAgentic => {
            bench_ctl.finish_active();
            None
        }
        WorkerCommand::StartBenchmark { spec, goal } => {
            let (cancel, _) = bench_ctl.reset();
            let dir = install_dir.to_path_buf();
            let tx = ev_tx.clone();
            let wake_bg = wake.clone();
            let _ = thread::Builder::new()
                .name("modelrelay-ui-bench".into())
                .spawn(move || {
                    let res = (|| -> std::result::Result<(PathBuf, modelrelay_bench::RunSummary), String> {
                        let loaded = config_mgr::load_operator_config(&dir)?;
                        let rts = if spec.engine == EngineMode::RawEngine && spec.runtimes.is_empty() {
                            discover_environment(&dir, spec.backend_id.as_deref(), spec.runtime_dir.as_deref(), spec.model_path.as_deref(), spec.gpu_index)
                                .ok()
                                .and_then(|d| d.backends.into_iter().find_map(|b| b.raw_engine.map(|r| r.runtimes)))
                                .unwrap_or_default()
                                .into_iter()
                                .map(|r| r.id)
                                .collect()
                        } else {
                            Vec::new()
                        };
                        let plan = build_plan(&spec, loaded.as_ref(), &rts)?;
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|e| format!("runtime init failed: {e}"))?;
                        rt.block_on(execute_plan(
                            &dir,
                            &spec,
                            &plan,
                            loaded.as_ref(),
                            None,
                            goal,
                            cancel,
                            |prog| {
                                let _ = tx.send(WorkerEvent::BenchmarkProgress(prog));
                                wake_bg();
                            },
                        ))
                    })();
                    let _ = tx.send(WorkerEvent::BenchmarkFinished(res));
                    wake_bg();
                });
            None
        }
        WorkerCommand::StartAgenticBenchmark { options } => {
            let (cancel, finish_now) = bench_ctl.reset();
            let dir = install_dir.to_path_buf();
            let tx = ev_tx.clone();
            let wake_bg = wake.clone();
            let _ = thread::Builder::new()
                .name("modelrelay-ui-agentic-bench".into())
                .spawn(move || {
                    let res = (|| -> std::result::Result<(PathBuf, modelrelay_bench::RunSummary), String> {
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|e| format!("runtime init failed: {e}"))?;
                        rt.block_on(run_agentic_suite(
                            &dir,
                            &options,
                            cancel,
                            finish_now,
                            |prog| {
                                let _ = tx.send(WorkerEvent::AgenticProgressUpdate(prog));
                                wake_bg();
                            },
                        ))
                    })();
                    let _ = tx.send(WorkerEvent::AgenticFinished(res));
                    wake_bg();
                });
            None
        }
        WorkerCommand::ApplyUpdate { channel } => {
            let dir = install_dir.to_path_buf();
            let tx = ev_tx.clone();
            let wake_bg = wake.clone();
            let _ = thread::Builder::new()
                .name("modelrelay-update-apply".into())
                .spawn(move || {
                    let res = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(rt) => rt.block_on(async {
                            let opts = update::UpdateOptions {
                                channel,
                                ..Default::default()
                            };
                            let prepared = update::plan(&dir, opts).await?;
                            update::stage_and_handoff_apply(&dir, prepared, true, |prog| {
                                let _ = tx.send(WorkerEvent::UpdateProgress(prog));
                                wake_bg();
                            })
                            .await
                        }),
                        Err(e) => Err(format!("failed starting update runtime: {e}")),
                    };
                    let _ = tx.send(WorkerEvent::UpdateHandoffReady(res));
                    wake_bg();
                });
            None
        }
        WorkerCommand::ApplyUpdateRollback => {
            let dir = install_dir.to_path_buf();
            let tx = ev_tx.clone();
            let wake_bg = wake.clone();
            let _ = thread::Builder::new()
                .name("modelrelay-update-rollback".into())
                .spawn(move || {
                    let res = match tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(rt) => rt.block_on(async {
                            update::stage_and_handoff_rollback(&dir, true, |prog| {
                                let _ = tx.send(WorkerEvent::UpdateProgress(prog));
                                wake_bg();
                            })
                            .await
                        }),
                        Err(e) => Err(format!("failed starting rollback runtime: {e}")),
                    };
                    let _ = tx.send(WorkerEvent::UpdateHandoffReady(res));
                    wake_bg();
                });
            None
        }
        other => Some(handle_sync_command(install_dir, &plugins_dir, other, verified_run).await),
    }
}

async fn handle_sync_command(
    install_dir: &Path,
    plugins_dir: &Path,
    cmd: WorkerCommand,
    verified_run: Option<&str>,
) -> WorkerEvent {
    let plugins_dir = plugins_dir.to_path_buf();
    match cmd {
        WorkerCommand::Inspect => {
            let snapshot = inspect_snapshot(install_dir).await;
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Refresh),
                notice: None,
                error: None,
            }
        }
        WorkerCommand::Start { port } => {
            let res = async {
                require_empty_runs()?;
                live::run_guarded(port, false, require_empty_runs).await
            }
            .await;
            let detail = live::take_last_startup_detail();
            let snapshot = inspect_snapshot(install_dir).await;
            let error = match res {
                Ok(()) => None,
                Err(e) => Some(format_op_error("Start", e, detail.as_deref())),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Start),
                notice: error.is_none().then(|| "Relay started.".into()),
                error,
            }
        }
        WorkerCommand::StartAfterDelay { port, delay_secs } => {
            if delay_secs > 0 {
                tokio::time::sleep(std::time::Duration::from_secs(u64::from(delay_secs))).await;
            }
            let res = async {
                require_empty_runs()?;
                live::run_guarded(port, false, require_empty_runs).await
            }
            .await;
            let detail = live::take_last_startup_detail();
            let snapshot = inspect_snapshot(install_dir).await;
            let error = match res {
                Ok(()) => None,
                Err(e) => Some(format_op_error("Login start", e, detail.as_deref())),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Start),
                notice: error.is_none().then(|| "Relay started at login.".into()),
                error,
            }
        }
        WorkerCommand::Stop { run_id } => {
            let res = stop_verified(&run_id, false).await;
            let snapshot = inspect_snapshot(install_dir).await;
            let (notice, error) = match res {
                Ok(_) => (Some("Relay stopped.".into()), None),
                Err(Error::DesktopClose) => (
                    None,
                    Some("Relay stopped, but owned desktop or listener shutdown was skipped or unverified.".into()),
                ),
                Err(e) => (None, Some(format_op_error("Stop", e, None))),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Stop),
                notice,
                error,
            }
        }
        WorkerCommand::Restart {
            run_id,
            fallback_port,
        } => {
            let res = async {
                let port = stop_verified(&run_id, true).await?.unwrap_or(fallback_port);
                require_empty_runs()?;
                live::run_guarded(port, false, require_empty_runs).await
            }
            .await;
            let detail = live::take_last_startup_detail();
            let snapshot = inspect_snapshot(install_dir).await;
            let error = match res {
                Ok(()) => None,
                Err(Error::DesktopClose) => Some(
                    "Relay stopped during restart, but owned desktop shutdown was unverified."
                        .into(),
                ),
                Err(e) => Some(format_op_error("Restart", e, detail.as_deref())),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Restart),
                notice: error.is_none().then(|| "Relay restarted.".into()),
                error,
            }
        }
        WorkerCommand::SetPreset(id) => {
            let result = match inspect_snapshot(install_dir).await {
                RelaySnapshot::Running(s) if verified_run == Some(s.run_id.as_str()) => {
                    control::set_preset(&s.run_id, id.as_deref()).await
                }
                _ => Err(Error::Unverified),
            };
            WorkerEvent::Snapshot {
                snapshot: inspect_snapshot(install_dir).await,
                finished_op: Some(LifecycleOp::SetPreset),
                notice: None,
                error: result
                    .err()
                    .map(|e| format_op_error("Preset switch", e, None)),
            }
        }
        WorkerCommand::Diagnostics { run_id, op } => {
            let res = diagnostics_verified(&run_id, op).await;
            let snapshot = inspect_snapshot(install_dir).await;
            let error = res.err().map(|e| format_op_error("Diagnostics", e, None));
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Diagnostics(op)),
                notice: error.is_none().then(|| "Diagnostics updated.".into()),
                error,
            }
        }
        WorkerCommand::RefreshProjectsBadge => {
            WorkerEvent::ProjectsBadge(scan_projects_badge(install_dir))
        }
        WorkerCommand::LoadOverviewExtras => {
            let mut mon = modelrelay_bench::monitor::open_platform_monitor(0);
            let host = mon.host_info();
            let sample = mon.sample();
            let recent_logs = logs::inspect_logs(
                install_dir,
                &logs::LogQuery {
                    tail: 5,
                    min_level: None,
                    component: None,
                    run_id: None,
                    file: None,
                },
            )
            .map(|r| r.entries)
            .unwrap_or_default();
            let mut integration_statuses = Vec::new();
            if let Ok(scanned) = plugins::scan_plugins(&plugins_dir) {
                for p in scanned.into_iter().filter(|p| {
                    p.status == plugins::PluginPinStatus::PinnedAndVerified
                        && p.kind.as_deref() != Some("backend")
                        && p.capabilities
                            .iter()
                            .any(|c| c == "provider" || c == "mcp_config")
                }) {
                    let is_guided_only = !p.capabilities.iter().any(|c| c == "provider");
                    let status_text = if is_guided_only {
                        "Guided MCP".to_owned()
                    } else {
                        let opts = provider::Options {
                            plugin: p.id.clone(),
                            target: provider::Target::All,
                            config: None,
                            relay_url: "http://127.0.0.1:1236/v1".into(),
                            mcp_role: None,
                            plugins_dir: Some(plugins_dir.clone()),
                            installation_dir: Some(install_dir.to_path_buf()),
                            modelrelay_exe: None,
                        };
                        match provider::prepare(provider::Action::Status, &opts) {
                            Ok(prep) => match prep.preview.delivery {
                                provider::IntegrationDelivery::ManagedFile { owned, .. } => {
                                    if owned {
                                        "Managed".to_owned()
                                    } else {
                                        "Not installed".to_owned()
                                    }
                                }
                                provider::IntegrationDelivery::GuidedManual(_) => {
                                    "Guided MCP".to_owned()
                                }
                            },
                            Err(_) => "Not checked".to_owned(),
                        }
                    };
                    integration_statuses.push((
                        p.id.clone(),
                        p.display_title().to_owned(),
                        status_text,
                    ));
                }
            }
            WorkerEvent::OverviewExtrasLoaded {
                host,
                sample,
                recent_logs,
                integration_statuses,
            }
        }
        WorkerCommand::RunDoctor {
            port,
            relay_running,
        } => {
            let core_res = if relay_running {
                live::verify_preset_offline().map_err(|e| format_doctor_error(e, port))
            } else {
                live::run(port, true)
                    .await
                    .map_err(|e| format_doctor_error(e, port))
            };
            let report = doctor::run_doctor_report(install_dir, port, relay_running, core_res);
            let ok = report.overall_ok;
            let message = report.headline.clone();
            WorkerEvent::DoctorFinished {
                ok,
                message,
                report,
            }
        }
        WorkerCommand::LoadProjects => {
            WorkerEvent::ProjectsLoaded(skills::list_managed_projects(install_dir))
        }
        WorkerCommand::PrepareSkills {
            action,
            mut options,
            for_confirm,
        } => {
            options.plugins_dir = Some(plugins_dir);
            options.installation_dir = Some(install_dir.to_path_buf());
            let result = skills::prepare(action, &options).map(|p| p.preview);
            WorkerEvent::SkillsPrepared {
                action,
                options,
                for_confirm,
                result,
            }
        }
        WorkerCommand::CommitSkills {
            action,
            mut options,
        } => {
            options.plugins_dir = Some(plugins_dir);
            options.installation_dir = Some(install_dir.to_path_buf());
            let result = skills::prepare(action, &options)
                .and_then(skills::commit)
                .map(|r| {
                    format!(
                        "Skills transaction #{} committed (version: {}, binding: {}).",
                        r.transaction,
                        r.installed_version.as_deref().unwrap_or("removed"),
                        r.installed_binding.as_deref().unwrap_or("none")
                    )
                });
            WorkerEvent::SkillsCommitted(result)
        }
        WorkerCommand::ForgetProject { state_dir, project } => {
            let result = skills::forget_project(install_dir, &state_dir)
                .map(|()| format!("Removed '{}' from the projects list.", project.display()));
            WorkerEvent::ProjectForgotten(result)
        }
        WorkerCommand::LoadProjectSettings {
            project,
            preferred_scope,
        } => WorkerEvent::ProjectSettingsLoaded {
            preferred_scope,
            result: project_settings::load(&project, Some(install_dir)),
        },
        WorkerCommand::PlanProjectSettings {
            project,
            scope,
            proposed,
        } => WorkerEvent::ProjectSettingsPlanned(project_settings::plan(
            &project,
            Some(install_dir),
            scope,
            proposed,
        )),
        WorkerCommand::ApplyProjectSettings {
            project,
            scope,
            proposed,
            proposal_hash,
        } => {
            let result = project_settings::apply(
                &project,
                Some(install_dir),
                scope,
                proposed,
                &proposal_hash,
            )
            .map(|applied| format!("Saved project settings to {}.", applied.target_display));
            WorkerEvent::ProjectSettingsApplied {
                project,
                scope,
                result,
            }
        }
        WorkerCommand::LoadSettingsData => {
            let config = config_mgr::load_operator_config(install_dir);
            let can_rollback = config_mgr::can_rollback(install_dir);
            let scanned = plugins::scan_plugins(&plugins_dir);
            WorkerEvent::SettingsDataLoaded {
                config,
                can_rollback,
                plugins: scanned,
            }
        }
        WorkerCommand::LoadBackendSchema { plugin_id } => {
            let result = query_backend_schema(&plugins_dir, &plugin_id);
            WorkerEvent::BackendSchemaLoaded { plugin_id, result }
        }
        WorkerCommand::ResolveHostname {
            hostname,
            default_port,
        } => {
            let result = resolve_hostname_once(&hostname, default_port);
            WorkerEvent::HostnameResolved(result)
        }
        WorkerCommand::HashExecutable { path, target } => {
            let result = executable_hash(&path)
                .map_err(|e| format!("failed to compute SHA-256 for {}: {e:?}", path.display()));
            WorkerEvent::ExecutableHashed {
                target,
                path,
                result,
            }
        }
        WorkerCommand::AutoDetectDesktop {
            preset,
            endpoint,
            for_setup,
        } => {
            let result = auto_detect_desktop(&preset, endpoint);
            WorkerEvent::DesktopAutoDetected { for_setup, result }
        }
        WorkerCommand::PlanConfig {
            relay,
            allow_remote_backend,
            cancel_mode,
            desktop,
            update,
            for_setup,
        } => {
            let result = config_mgr::plan_config_change_with_policies(
                install_dir,
                &plugins_dir,
                &relay,
                allow_remote_backend,
                cancel_mode,
                desktop,
                update,
                true,
            );
            WorkerEvent::ConfigPlanned { for_setup, result }
        }
        WorkerCommand::ApplyConfig {
            plan,
            stop_run_id,
            start_after_port,
            for_setup,
            setup_provider,
            setup_autostart,
        } => {
            let result = async {
                if let Some(ref run_id) = stop_run_id {
                    stop_verified(run_id, false)
                        .await
                        .map_err(|e| format!("failed to stop relay before apply ({e:?})"))?;
                }
                let running = config_mgr::is_relay_running()?;
                let applied = config_mgr::apply_config_plan(install_dir, &plan, running)?;
                if let Some(mut prov_opts) = setup_provider {
                    prov_opts.plugins_dir = Some(plugins_dir.clone());
                    prov_opts.installation_dir = Some(install_dir.to_path_buf());
                    let exe = install_dir.join(modelrelay_core::CLI_BINARY);
                    if exe.is_file() {
                        prov_opts.modelrelay_exe = Some(exe);
                    }
                    let prep = provider::prepare(provider::Action::Install, &prov_opts)
                        .or_else(|_| provider::prepare(provider::Action::Update, &prov_opts))?;
                    if !prep.is_noop() {
                        let _ = provider::commit(prep)?;
                    }
                }
                let mut msg = format!(
                    "Configuration applied (relay SHA-256 {}…, backup {}).",
                    &applied.relay_sha256[..12],
                    applied.backup_dir.display()
                );
                if let Some(mut auto_opts) = setup_autostart {
                    auto_opts.installation_dir = Some(install_dir.to_path_buf());
                    match autostart::prepare(autostart::Action::Install, &auto_opts)
                        .and_then(autostart::commit)
                    {
                        Ok(_) => msg.push_str(" Login companion enabled."),
                        Err(e) => msg.push_str(&format!(
                            " Login companion was not installed ({e}); manage in Settings → App & Updates."
                        )),
                    }
                }
                if let Some(port) = start_after_port {
                    require_empty_runs()
                        .map_err(|e| format!("applied config, but restart blocked ({e:?})"))?;
                    live::run_guarded(port, false, require_empty_runs)
                        .await
                        .map_err(|e| format!("applied config, but relay restart failed ({e:?})"))?;
                    msg.push_str(" Relay restarted.");
                }
                Ok(msg)
            }
            .await;
            WorkerEvent::ConfigApplied { for_setup, result }
        }
        WorkerCommand::RollbackConfig => {
            let result = config_mgr::is_relay_running()
                .and_then(|running| config_mgr::rollback_config(install_dir, running))
                .map(|r| {
                    format!(
                        "Rolled back operator config (relay: {}).",
                        r.restored_relay_sha256
                            .as_deref()
                            .map(|h| &h[..12.min(h.len())])
                            .unwrap_or("removed")
                    )
                });
            WorkerEvent::ConfigRolledBack(result)
        }
        WorkerCommand::PrepareIntegration {
            action,
            mut options,
            for_confirm,
            for_setup,
        } => {
            options.plugins_dir = Some(plugins_dir);
            options.installation_dir = Some(install_dir.to_path_buf());
            let exe = install_dir.join(modelrelay_core::CLI_BINARY);
            if exe.is_file() {
                options.modelrelay_exe = Some(exe);
            }
            let result = provider::prepare(action, &options).map(|p| p.preview);
            WorkerEvent::IntegrationPrepared {
                action,
                options,
                for_confirm,
                for_setup,
                result,
            }
        }
        WorkerCommand::CommitIntegration {
            action,
            mut options,
        } => {
            options.plugins_dir = Some(plugins_dir);
            options.installation_dir = Some(install_dir.to_path_buf());
            let exe = install_dir.join(modelrelay_core::CLI_BINARY);
            if exe.is_file() {
                options.modelrelay_exe = Some(exe);
            }
            let result = provider::prepare(action, &options)
                .and_then(provider::commit)
                .map(|r| {
                    format!(
                        "Integration transaction #{} committed to {}.",
                        r.transaction,
                        r.config_path.display()
                    )
                });
            WorkerEvent::IntegrationCommitted(result)
        }
        WorkerCommand::PinPlugin { plugin_id, pin } => {
            let result = if pin {
                plugins::pin_plugin(&plugins_dir, &plugin_id).map(|e| {
                    format!(
                        "Pinned plugin '{plugin_id}' ({}, exe {}…).",
                        e.kind,
                        &e.executable_sha256[..12.min(e.executable_sha256.len())]
                    )
                })
            } else {
                plugins::unpin_plugin(&plugins_dir, &plugin_id).map(|removed| {
                    if removed {
                        format!("Unpinned plugin '{plugin_id}'.")
                    } else {
                        format!("Plugin '{plugin_id}' was not pinned.")
                    }
                })
            };
            let scanned = plugins::scan_plugins(&plugins_dir);
            WorkerEvent::PluginPinUpdated {
                result,
                plugins: scanned,
            }
        }
        WorkerCommand::LoadAutostartStatus => {
            let opts = autostart::Options {
                installation_dir: Some(install_dir.to_path_buf()),
                ..autostart::Options::default()
            };
            let res = autostart::prepare(autostart::Action::Status, &opts).map(|p| p.preview);
            WorkerEvent::AutostartStatusLoaded(res)
        }
        WorkerCommand::PrepareAutostart {
            action,
            mut options,
            for_confirm,
        } => {
            options.installation_dir = Some(install_dir.to_path_buf());
            let result = autostart::prepare(action, &options).map(|p| p.preview);
            WorkerEvent::AutostartPrepared {
                action,
                options,
                for_confirm,
                result,
            }
        }
        WorkerCommand::CommitAutostart {
            action,
            mut options,
        } => {
            options.installation_dir = Some(install_dir.to_path_buf());
            let result = autostart::prepare(action, &options)
                .and_then(autostart::commit)
                .map(|r| {
                    format!(
                        "Login companion transaction #{} committed ({:?} on {}).",
                        r.transaction, r.status, r.target
                    )
                });
            let status_opts = autostart::Options {
                installation_dir: Some(install_dir.to_path_buf()),
                ..autostart::Options::default()
            };
            let status =
                autostart::prepare(autostart::Action::Status, &status_opts).map(|p| p.preview);
            WorkerEvent::AutostartCommitted { result, status }
        }
        WorkerCommand::LoadDiagnosticsReport { path } => {
            let target = path.or_else(|| find_latest_diagnostics_file(install_dir));
            let result = match &target {
                Some(p) => diagnostics_report::analyze_file(p).map(Some),
                None => Ok(None),
            };
            WorkerEvent::DiagnosticsReportLoaded {
                path: target,
                result,
            }
        }
        WorkerCommand::LoadLogs { query } => {
            WorkerEvent::LogsLoaded(logs::inspect_logs(install_dir, &query))
        }
        WorkerCommand::DiscoverModels {
            plugin_id,
            endpoint,
            allow_remote_backend,
            for_setup,
        } => {
            let result =
                query_discover_models(&plugins_dir, &plugin_id, endpoint, allow_remote_backend);
            let unreachable = match &result {
                Ok(_) => false,
                Err(msg) => {
                    let lower = msg.to_ascii_lowercase();
                    lower.contains("connection failed")
                        || std::net::TcpStream::connect_timeout(
                            &endpoint,
                            std::time::Duration::from_millis(400),
                        )
                        .is_err()
                }
            };
            WorkerEvent::ModelsDiscovered {
                for_setup,
                result,
                unreachable,
            }
        }
        WorkerCommand::LaunchBackendAndDiscover {
            plugin_id,
            endpoint,
            desktop,
            for_setup,
        } => {
            if !endpoint.ip().is_loopback() {
                return WorkerEvent::ModelsDiscovered {
                    for_setup,
                    result: Err(
                        "Local backend launch is only available for loopback endpoints.".into(),
                    ),
                    unreachable: true,
                };
            }
            let desktop_json = match serde_json::to_string(&desktop) {
                Ok(j) => j,
                Err(e) => {
                    return WorkerEvent::ModelsDiscovered {
                        for_setup,
                        result: Err(format!("Invalid local backend policy: {e}")),
                        unreachable: true,
                    };
                }
            };
            if let Err(err) =
                live::ensure_desktop_ready_for_discovery(&desktop_json, endpoint.port()).await
            {
                let detail = match err {
                    Error::Integrity => {
                        "Local backend executable failed Authenticode/SHA-256 verification. Re-run Auto-Detect first."
                            .to_owned()
                    }
                    Error::Timeout => format!(
                        "Launched local backend app, but it did not start listening on {endpoint} within 20s. Open it manually and click Discover again."
                    ),
                    Error::Config | Error::Path | Error::File => {
                        "Invalid or missing local backend executable path. Verify the path and try again."
                            .to_owned()
                    }
                    other => format!(
                        "Could not start local backend app ({other:?}). Start it manually and click Discover again."
                    ),
                };
                return WorkerEvent::ModelsDiscovered {
                    for_setup,
                    result: Err(detail),
                    unreachable: true,
                };
            }
            let result = query_discover_models(&plugins_dir, &plugin_id, endpoint, false);
            let unreachable = result.is_err()
                && std::net::TcpStream::connect_timeout(
                    &endpoint,
                    std::time::Duration::from_millis(400),
                )
                .is_err();
            WorkerEvent::ModelsDiscovered {
                for_setup,
                result,
                unreachable,
            }
        }
        WorkerCommand::LoadStarterPresets { plugin_id } => {
            let result = query_starter_presets(&plugins_dir, &plugin_id);
            WorkerEvent::StarterPresetsLoaded(result)
        }
        WorkerCommand::LoadBenchmarksData => WorkerEvent::BenchmarksDataLoaded {
            discovery: discover_environment(install_dir, None, None, None, 0),
            runs: list_runs(install_dir),
        },
        WorkerCommand::PreviewBenchmark { spec } => {
            let result = (|| -> std::result::Result<BenchmarkPreviewState, String> {
                let loaded = config_mgr::load_operator_config(install_dir)?;
                let rts = if spec.engine == EngineMode::RawEngine && spec.runtimes.is_empty() {
                    discover_environment(
                        install_dir,
                        spec.backend_id.as_deref(),
                        spec.runtime_dir.as_deref(),
                        spec.model_path.as_deref(),
                        spec.gpu_index,
                    )
                    .ok()
                    .and_then(|d| {
                        d.backends
                            .into_iter()
                            .find_map(|b| b.raw_engine.map(|r| r.runtimes))
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| r.id)
                    .collect()
                } else {
                    Vec::new()
                };
                let plan = build_plan(&spec, loaded.as_ref(), &rts)?;
                let preflight = check_preflight(
                    spec.mode,
                    spec.engine,
                    spec.skip_preflight_process_check.unwrap_or(false),
                );
                Ok(BenchmarkPreviewState {
                    spec,
                    plan,
                    preflight,
                })
            })();
            WorkerEvent::BenchmarkPlanned(result)
        }
        WorkerCommand::LoadBenchmarkSummary { path } => {
            WorkerEvent::BenchmarkSummaryLoaded(load_summary(&path))
        }
        WorkerCommand::CompareBenchmarks {
            baseline,
            candidate,
            tolerance_pct,
        } => {
            let result = (|| {
                let bp = resolve_run_summary_path(install_dir, &baseline)?;
                let cp = resolve_run_summary_path(install_dir, &candidate)?;
                let b = load_summary(&bp)?;
                let c = load_summary(&cp)?;
                Ok(compare_runs(&b, &c, tolerance_pct))
            })();
            WorkerEvent::BenchmarkCompared(result)
        }
        WorkerCommand::SetBenchmarkBaseline { name, run_ref } => {
            let result = set_baseline(install_dir, &name, &run_ref)
                .map(|_| format!("Tagged `{run_ref}` as baseline `{name}`."));
            WorkerEvent::BenchmarkBaselineUpdated(result)
        }
        WorkerCommand::PlanBenchmarkPromote { run_ref, options } => {
            let result = (|| {
                let p = resolve_run_summary_path(install_dir, &run_ref)?;
                let sum = load_summary(&p)?;
                let plan = build_promote_plan(install_dir, &sum, &options)?;
                Ok(BenchmarkPromotePreviewState {
                    run_id: sum.run_id,
                    candidate_label: plan.candidate.label,
                    target_profile: plan.target_profile,
                    diff_summary: plan.diff_summary,
                    previous_relay_json: plan.config_plan.previous_relay.map(|d| d.text),
                    proposed_relay_json: Some(plan.config_plan.proposed_relay.text),
                    advisories: plan.advisories,
                    is_noop: plan.config_plan.is_noop,
                    options,
                })
            })();
            WorkerEvent::BenchmarkPromotePlanned(result)
        }
        WorkerCommand::ApplyBenchmarkPromote { run_ref, options } => {
            let result = (|| {
                let p = resolve_run_summary_path(install_dir, &run_ref)?;
                let sum = load_summary(&p)?;
                let plan = build_promote_plan(install_dir, &sum, &options)?;
                let applied = apply_promote_plan(install_dir, &plan)?;
                Ok(format!(
                    "Promoted `{}` into `{}`. Backup: {}",
                    plan.candidate.label,
                    plan.target_profile,
                    applied.backup_dir.display()
                ))
            })();
            WorkerEvent::BenchmarkPromoteApplied(result)
        }
        WorkerCommand::LoadUpdateStatus => {
            let status = update::status(install_dir);
            let advisories = update::check_downstream_advisories(install_dir);
            WorkerEvent::UpdateStatusLoaded { status, advisories }
        }
        WorkerCommand::CheckForUpdates { channel } => {
            let opts = update::UpdateOptions {
                channel,
                ..Default::default()
            };
            WorkerEvent::UpdateCheckFinished(update::check(install_dir, opts))
        }
        WorkerCommand::PlanUpdate { channel } => {
            let opts = update::UpdateOptions {
                channel,
                ..Default::default()
            };
            let res = update::plan(install_dir, opts).await.map(|p| p.plan);
            WorkerEvent::UpdatePlanReady(res)
        }
        WorkerCommand::PlanUpdateRollback => {
            WorkerEvent::UpdateRollbackPlanReady(update::plan_rollback(install_dir).await)
        }
        WorkerCommand::ApplyUpdate { .. }
        | WorkerCommand::ApplyUpdateRollback
        | WorkerCommand::StartBenchmark { .. }
        | WorkerCommand::CancelBenchmark
        | WorkerCommand::StartAgenticBenchmark { .. }
        | WorkerCommand::FinishGuidedAgentic => unreachable!(),
    }
}

fn query_backend_schema(
    plugins_dir: &Path,
    plugin_id: &str,
) -> std::result::Result<SettingsSchemaReply, String> {
    let mut client =
        PluginClient::start_backend_query(plugins_dir, plugin_id, &["settings_schema"])
            .map_err(|e| format!("backend plugin does not expose settings_schema ({e:?})"))?;
    client
        .call_typed("settings_schema", EmptyParams {})
        .map_err(|(e, d)| format!("settings_schema failed ({e:?}): {}", d.unwrap_or_default()))
}

fn query_discover_models(
    plugins_dir: &Path,
    plugin_id: &str,
    endpoint: SocketAddr,
    allow_remote_backend: bool,
) -> std::result::Result<Vec<DiscoveredModel>, String> {
    let mut client =
        PluginClient::start_backend_query(plugins_dir, plugin_id, &["discover_models"])
            .map_err(|e| format!("backend plugin does not expose discover_models ({e:?})"))?;
    let reply: DiscoverModelsReply = client
        .call_typed(
            "discover_models",
            DiscoverModelsParams {
                endpoint,
                allow_remote_backend,
            },
        )
        .map_err(|(e, d)| format!("discover_models failed ({e:?}): {}", d.unwrap_or_default()))?;
    Ok(reply.models)
}

fn query_starter_presets(
    plugins_dir: &Path,
    plugin_id: &str,
) -> std::result::Result<Vec<StarterPreset>, String> {
    let mut client =
        PluginClient::start_backend_query(plugins_dir, plugin_id, &["starter_presets"])
            .map_err(|e| format!("backend plugin does not expose starter_presets ({e:?})"))?;
    let reply: StarterPresetsReply = client
        .call_typed("starter_presets", EmptyParams {})
        .map_err(|(e, d)| format!("starter_presets failed ({e:?}): {}", d.unwrap_or_default()))?;
    Ok(reply.presets)
}

fn resolve_hostname_once(
    hostname: &str,
    default_port: u16,
) -> std::result::Result<SocketAddr, String> {
    let trimmed = hostname.trim();
    if trimmed.is_empty() {
        return Err("enter a hostname or host:port to resolve".into());
    }
    let query = if trimmed.contains(':') && !trimmed.starts_with('[') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}:{default_port}")
    };
    let mut addrs = query
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for '{trimmed}': {e}"))?;
    let chosen = addrs
        .find(|a| !a.ip().is_unspecified())
        .ok_or_else(|| format!("no usable IP address resolved for '{trimmed}'"))?;
    Ok(chosen)
}

fn find_latest_diagnostics_file(install_dir: &Path) -> Option<PathBuf> {
    let runs_dir = install_dir.join("runs");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    fn walk(dir: &Path, depth: usize, best: &mut Option<(std::time::SystemTime, PathBuf)>) {
        if depth > 4 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(&path, depth + 1, best);
            } else if meta.is_file()
                && path.extension().and_then(|e| e.to_str()) == Some("jsonl")
                && let Ok(modified) = meta.modified()
                && best.as_ref().is_none_or(|(t, _)| modified > *t)
            {
                *best = Some((modified, path));
            }
        }
    }
    if runs_dir.is_dir() {
        walk(&runs_dir, 0, &mut best);
    }
    best.map(|(_, p)| p)
}

async fn stop_verified(run_id: &str, for_restart: bool) -> Result<Option<u16>> {
    let ids = control::runs()?;
    if ids.as_slice() != [run_id] {
        return Err(Error::Unverified);
    }
    let s = control::request(run_id, false).await?;
    if s.mode != "operator" || s.run_id != run_id || s.draining || (for_restart && s.blocked) {
        return Err(Error::Unverified);
    }
    let port = s.listener.port();
    control::request(run_id, true).await?;
    Ok(Some(port))
}

async fn diagnostics_verified(run_id: &str, op: DiagOp) -> Result<()> {
    let ids = control::runs()?;
    if ids.as_slice() != [run_id] {
        return Err(Error::Unverified);
    }
    let s = control::request(run_id, false).await?;
    if s.mode != "operator" || s.run_id != run_id || s.draining || s.diagnostics.is_empty() {
        return Err(Error::Unverified);
    }
    control::diagnostics(run_id, op).await?;
    Ok(())
}

fn scan_projects_badge(install_dir: &Path) -> ProjectsBadge {
    use modelrelay_ops::skills::{AVAILABLE_VERSION, SkillDriftState};
    let Ok(projects) = skills::list_managed_projects(install_dir) else {
        return ProjectsBadge::default();
    };
    let mut badge = ProjectsBadge {
        total: projects.len(),
        ..ProjectsBadge::default()
    };
    for p in projects {
        if p.batch_guard.blocks_writes() {
            badge.active_batches += 1;
        }
        match p.drift_state {
            SkillDriftState::Drift
            | SkillDriftState::MissingFiles
            | SkillDriftState::PendingLock
            | SkillDriftState::ProjectMissing
            | SkillDriftState::CorruptReceipt => {
                badge.drift_or_error += 1;
            }
            SkillDriftState::UpToDate => {
                if p.installed_version.as_deref() != Some(AVAILABLE_VERSION) {
                    badge.updates += 1;
                }
            }
            SkillDriftState::Uninstalled => {}
        }
    }
    badge
}

fn expand_allowed_candidate(template: &str) -> Option<PathBuf> {
    let trimmed = template.trim();
    let validate_rel = |rel: &Path| -> bool {
        !rel.is_absolute()
            && !rel.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
    };
    let check_regular = |full: PathBuf| -> Option<PathBuf> {
        let meta = fs::symlink_metadata(&full).ok()?;
        (meta.file_type().is_file() && !meta.file_type().is_symlink()).then_some(full)
    };

    #[cfg(windows)]
    {
        let prefixes = [
            ("%LOCALAPPDATA%\\", "LOCALAPPDATA"),
            ("%USERPROFILE%\\", "USERPROFILE"),
            ("%ProgramFiles%\\", "ProgramFiles"),
            ("%ProgramFiles(x86)%\\", "ProgramFiles(x86)"),
        ];
        for (prefix, var) in prefixes {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let base = PathBuf::from(std::env::var_os(var)?);
                let rel = Path::new(rest);
                if !validate_rel(rel) {
                    return None;
                }
                return check_regular(base.join(rel));
            }
        }
    }

    #[cfg(not(windows))]
    {
        for prefix in ["$HOME/", "~/"] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let base = PathBuf::from(std::env::var_os("HOME")?);
                let rel = Path::new(rest);
                if !validate_rel(rel) {
                    return None;
                }
                return check_regular(base.join(rel));
            }
        }
        for abs_root in ["/Applications/", "/usr/local/bin/", "/opt/"] {
            if let Some(rest) = trimmed.strip_prefix(abs_root) {
                let rel = Path::new(rest);
                if !validate_rel(rel) {
                    return None;
                }
                return check_regular(Path::new(abs_root).join(rel));
            }
        }
    }

    None
}

fn auto_detect_desktop(
    preset: &DesktopAutoConfigSpec,
    endpoint: Option<SocketAddr>,
) -> std::result::Result<DetectedDesktopConfig, String> {
    let image = preset
        .image_candidates
        .iter()
        .find_map(|c| expand_allowed_candidate(c))
        .ok_or_else(|| {
            "Could not find the backend app in its default install folder. Use Browse… to pick the executable."
                .to_owned()
        })?;
    let sha256 = executable_hash(&image)
        .map_err(|e| format!("Could not hash {}: {e:?}", image.display()))?;

    let probe_image = preset
        .probe_candidates
        .iter()
        .find_map(|c| expand_allowed_candidate(c));
    let probe_sha256 = match &probe_image {
        Some(p) => {
            Some(executable_hash(p).map_err(|e| format!("Could not hash {}: {e:?}", p.display()))?)
        }
        None => None,
    };
    let authenticode_supported = modelrelay_core::supports_authenticode()
        && modelrelay_core::verify_authenticode(&image).is_ok()
        && probe_image
            .as_ref()
            .is_none_or(|p| modelrelay_core::verify_authenticode(p).is_ok());

    let host = endpoint
        .map(|e| e.ip().to_string())
        .unwrap_or_else(|| "127.0.0.1".to_owned());
    let port = endpoint.map(|e| e.port().to_string()).unwrap_or_default();
    let subst = |args: &[String]| -> String {
        args.iter()
            .map(|a| a.replace("{host}", &host).replace("{port}", &port))
            .collect::<Vec<_>>()
            .join(" ")
    };

    let (service_status, service_start, service_stop) = match &preset.service {
        Some(svc) => (
            subst(&svc.status_args),
            subst(&svc.start_args),
            subst(&svc.stop_args),
        ),
        None => (String::new(), String::new(), String::new()),
    };

    Ok(DetectedDesktopConfig {
        image,
        sha256,
        authenticode_supported,
        launch_args: preset.launch_args.join(" "),
        window_class: preset.window_class.clone().unwrap_or_default(),
        probe_image,
        probe_sha256,
        probe_args: preset.probe_args.join(" "),
        service_status,
        service_start,
        service_stop,
    })
}

fn format_op_error(label: &str, err: Error, detail: Option<&str>) -> String {
    match detail.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("{label} failed ({err:?}): {d}"),
        None => format!("{label} failed ({err:?}). Check modelrelay logs or run Doctor."),
    }
}

fn format_doctor_error(err: Error, port: u16) -> String {
    match err {
        Error::Endpoint => format!(
            "Doctor failed: port {port} is already in use or matches the backend port. Stop any other proxy on port {port} or pick a different listener port."
        ),
        Error::Blocked => {
            "Doctor failed: an active, interrupted, or unverified run exists under runs/. Stop any running relay or check Diagnostics -> Operator Logs."
                .to_owned()
        }
        Error::Integrity | Error::Disabled | Error::Unsupported => {
            "Doctor failed: a configuration file, plugin, or pinned executable hash did not match. Review Settings -> Plugins & Pins and Settings -> Backend & Desktop."
                .to_owned()
        }
        Error::Config => {
            "Doctor failed: invalid configuration in config/relay.json or config/pins.json. Review Settings and re-apply."
                .to_owned()
        }
        Error::File | Error::Path => {
            "Doctor failed: a required config file, plugin, or pinned desktop executable is missing or unsafe. Review Settings -> Backend & Desktop."
                .to_owned()
        }
        other => format_op_error("Doctor", other, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_allowed_candidate_rejects_traversal_and_unknown_prefixes() {
        assert!(expand_allowed_candidate(r"C:\Windows\System32\cmd.exe").is_none());
        assert!(expand_allowed_candidate(r"%LOCALAPPDATA%\..\Windows\System32\cmd.exe").is_none());
        assert!(expand_allowed_candidate(r"%TEMP%\foo.exe").is_none());
    }
}
