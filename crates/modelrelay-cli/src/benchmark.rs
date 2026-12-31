//! CLI handlers for `modelrelay benchmark ...` (zero GUI dependencies).
use clap::{Subcommand, ValueEnum};
use modelrelay_bench::{
    BenchMode, BenchSpec, CancelToken, EngineMode, PromoteOptions, RankGoal, WorkloadSuite,
    agentic::{
        AgenticDriver, AgenticRunOptions, CleanupPolicy, StageOptions, finalize_agentic_run,
        load_suite_manifest, run_configured_suite, stage_agentic_run,
    },
    apply_promote_plan, build_plan, build_promote_plan, check_preflight, compare_runs,
    discover_environment, execute_plan, format_compare_table, list_runs, load_baselines,
    load_summary,
    matrix::{MatrixOptions, build_matrix_plan, run_matrix},
    parse_axis_arg, remove_baseline, resolve_run_summary_path, set_baseline,
    spill::{CandidateStatus, classify_and_rank},
    store::render_summary_csv,
};
use modelrelay_ops::config_mgr::load_operator_config;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum EngineArg {
    Backend,
    Raw,
}

impl From<EngineArg> for EngineMode {
    fn from(v: EngineArg) -> Self {
        match v {
            EngineArg::Backend => Self::BackendLifecycle,
            EngineArg::Raw => Self::RawEngine,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum SuiteArg {
    Single,
    Quick,
    Full,
    Trace,
}

impl From<SuiteArg> for WorkloadSuite {
    fn from(v: SuiteArg) -> Self {
        match v {
            SuiteArg::Single => Self::Single,
            SuiteArg::Quick => Self::Quick,
            SuiteArg::Full => Self::Full,
            SuiteArg::Trace => Self::MultiTurnTrace,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum GoalArg {
    Balanced,
    WallThroughput,
    Decode,
    Prefill,
    LoadTime,
}

impl From<GoalArg> for RankGoal {
    fn from(v: GoalArg) -> Self {
        match v {
            GoalArg::Balanced => Self::Balanced,
            GoalArg::WallThroughput => Self::WallThroughput,
            GoalArg::Decode => Self::Decode,
            GoalArg::Prefill => Self::Prefill,
            GoalArg::LoadTime => Self::LoadTime,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum DriverArg {
    #[value(alias = "t3-guided")]
    Guided,
    #[value(alias = "opencode-cli")]
    Cli,
}

impl From<DriverArg> for AgenticDriver {
    fn from(v: DriverArg) -> Self {
        match v {
            DriverArg::Guided => Self::Guided,
            DriverArg::Cli => Self::HeadlessCli,
        }
    }
}

#[derive(Subcommand)]
pub enum BaselineAction {
    /// Bind a named baseline to a benchmark run ID or summary path
    Set {
        name: String,
        run_ref: String,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// List saved named baselines
    List {
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Remove a named baseline
    Remove {
        name: String,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
pub struct SweepArgs {
    #[arg(long, value_enum, default_value = "backend")]
    pub engine: EngineArg,
    #[arg(long)]
    pub backend: Option<String>,
    #[arg(long)]
    pub profile: Option<String>,
    #[arg(long = "runtime")]
    pub runtimes: Vec<String>,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long)]
    pub runtime_dir: Option<String>,
    #[arg(long)]
    pub model_path: Option<String>,
    #[arg(long = "context", value_delimiter = ',')]
    pub contexts: Vec<u32>,
    #[arg(long = "slots", value_delimiter = ',')]
    pub slots: Vec<u32>,
    /// Parameter sweep axis formatted as KEY=V1,V2,...
    #[arg(long = "set")]
    pub axes: Vec<String>,
    #[arg(long, value_enum, default_value = "quick")]
    pub suite: SuiteArg,
    #[arg(long, default_value_t = 1)]
    pub rounds: u32,
    #[arg(long, default_value_t = 256)]
    pub output_tokens: u32,
    /// Optional JSON benchmark specification file
    #[arg(long)]
    pub spec: Option<PathBuf>,
    #[arg(long, default_value_t = 0)]
    pub gpu_index: u32,
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[arg(long)]
    pub install_dir: Option<PathBuf>,
    #[arg(long)]
    pub run: bool,
    #[arg(long)]
    pub json: bool,
}

#[derive(clap::Args)]
pub struct CalibrateArgs {
    #[arg(long)]
    model: String,
    #[arg(long)]
    profile_id: String,
    #[arg(long)]
    context: u32,
    #[arg(long, default_value_t = 1)]
    slots: u32,
    #[arg(long)]
    unified_kv: bool,
    #[arg(long, value_name = "KEY=VAL")]
    set: Vec<String>,
    #[arg(long)]
    backend: Option<String>,
    #[arg(long)]
    model_id: Option<String>,
    #[arg(long)]
    install_dir: Option<PathBuf>,
    #[arg(long)]
    run: bool,
    #[arg(long, requires = "run")]
    apply: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
pub enum Action {
    /// Preview or capture effective settings with one isolated backend load.
    Calibrate(CalibrateArgs),
    /// Discover host/GPU metadata, backend plugin capabilities, runtimes, and local models
    Discover {
        #[arg(long)]
        backend: Option<String>,
        #[arg(long)]
        runtime_dir: Option<String>,
        #[arg(long)]
        model_path: Option<String>,
        #[arg(long, default_value_t = 0)]
        gpu_index: u32,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Benchmark configured profiles in config/relay.json via the pinned backend plugin
    Verify {
        #[arg(long = "profile")]
        profiles: Vec<String>,
        #[arg(long, value_enum, default_value = "quick")]
        suite: SuiteArg,
        #[arg(long, default_value_t = 1)]
        rounds: u32,
        #[arg(long, default_value_t = 256)]
        output_tokens: u32,
        #[arg(long, default_value_t = 0)]
        gpu_index: u32,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        /// Execute live benchmark (default previews plan only)
        #[arg(long)]
        run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Compare cold and warm prompt prefill across engine runtimes (raw-engine capability)
    Prefill {
        #[arg(long = "runtime")]
        runtimes: Vec<String>,
        #[arg(long)]
        backend: Option<String>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        runtime_dir: Option<String>,
        #[arg(long)]
        model_path: Option<String>,
        #[arg(long, value_delimiter = ',')]
        sizes: Vec<u32>,
        #[arg(long, default_value_t = 1)]
        rounds: u32,
        #[arg(long, default_value_t = 0)]
        gpu_index: u32,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Sweep contexts, parallel slots, and backend settings across backend-lifecycle or raw engine
    Sweep(Box<SweepArgs>),
    /// Measure unload/load transition latency between configured profiles
    Switch {
        #[arg(long, value_delimiter = ',')]
        profiles: Vec<String>,
        #[arg(long, default_value_t = 1)]
        rounds: u32,
        #[arg(long, default_value_t = 0)]
        gpu_index: u32,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Create a disposable workspace and begin diagnostics
    Stage(StageArgs),
    /// Seal diagnostics, verify an existing workspace and apply retention
    Finalize(FinalizeArgs),
    /// Compare preset and suite combinations sequentially
    Matrix(MatrixArgs),
    /// Run a declarative end-to-end agentic benchmark suite (e.g. benchmarks/taskboard)
    Agentic(AgenticArgs),
    /// Summarize a saved benchmark run directory or summary.json offline
    Report {
        run_ref: String,
        #[arg(long, value_enum, default_value = "balanced")]
        goal: GoalArg,
        #[arg(long)]
        csv: Option<PathBuf>,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Compare two benchmark runs or named baselines and optionally fail on regression
    Compare {
        baseline: String,
        candidate: String,
        #[arg(long)]
        fail_on_regression: Option<f64>,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// List saved benchmark runs under <install_dir>/benchmarks/
    List {
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Manage named benchmark baselines
    Baseline {
        #[command(subcommand)]
        action: BaselineAction,
    },
    /// Promote a winning benchmark candidate into config/relay.json transactionally
    Promote {
        run_ref: String,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        candidate: Option<String>,
        #[arg(long, value_enum, default_value = "balanced")]
        goal: GoalArg,
        #[arg(long)]
        input_limit: Option<u32>,
        #[arg(long)]
        output_cap: Option<u32>,
        #[arg(long)]
        allow_spill_risk: bool,
        #[arg(long)]
        install_dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

// One bounded-memory unified hunk, trimming the common prefix and suffix.
#[derive(clap::Args)]
pub struct StageArgs {
    #[arg(long)]
    suite: PathBuf,
    #[arg(long)]
    preset: Option<String>,
    #[arg(long)]
    merge_mcp: Option<PathBuf>,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    install_dir: Option<PathBuf>,
    #[arg(long, hide = true)]
    skip_relay_check: bool,
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct FinalizeArgs {
    run_ref: PathBuf,
    #[command(flatten)]
    cleanup: CleanupArgs,
    #[arg(long)]
    install_dir: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct MatrixArgs {
    #[arg(long, value_delimiter = ',')]
    presets: Vec<String>,
    #[arg(long, value_delimiter = ',', required = true)]
    suites: Vec<PathBuf>,
    #[arg(long, value_enum, default_value = "guided")]
    driver: DriverArg,
    #[command(flatten)]
    cleanup: CleanupArgs,
    #[arg(long)]
    merge_mcp: Option<PathBuf>,
    #[arg(long)]
    opencode_bin: Option<String>,
    #[arg(long, default_value_t = 3600)]
    timeout_s: u64,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    install_dir: Option<PathBuf>,
    #[arg(long)]
    run: bool,
    #[arg(long, hide = true)]
    skip_relay_check: bool,
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct AgenticArgs {
    #[arg(long)]
    suite: PathBuf,
    #[arg(long)]
    preset: Option<String>,
    #[arg(long, value_enum, default_value = "guided")]
    driver: DriverArg,
    #[command(flatten)]
    cleanup: CleanupArgs,
    #[arg(long)]
    merge_mcp: Option<PathBuf>,
    #[arg(long)]
    opencode_bin: Option<String>,
    #[arg(long, default_value_t = 3600)]
    timeout_s: u64,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    install_dir: Option<PathBuf>,
    #[arg(long)]
    run: bool,
    #[arg(long, hide = true)]
    skip_relay_check: bool,
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct CleanupArgs {
    #[arg(long, conflicts_with = "clean_always")]
    keep_workspace: bool,
    #[arg(long)]
    clean_always: bool,
}
impl CleanupArgs {
    fn policy(&self) -> CleanupPolicy {
        if self.keep_workspace {
            CleanupPolicy::KeepAlways
        } else if self.clean_always {
            CleanupPolicy::CleanAlways
        } else {
            CleanupPolicy::KeepOnFail
        }
    }
}

fn cancellable(rt: &tokio::runtime::Runtime) -> CancelToken {
    let cancel = CancelToken::new();
    let signal = cancel.clone();
    rt.spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.cancel()
        }
    });
    cancel
}

fn print_config_diff(name: &str, old: &str, new: &str) {
    let a: Vec<_> = old.lines().collect();
    let b: Vec<_> = new.lines().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let start = prefix.saturating_sub(3);
    let end = suffix.saturating_sub(3);
    eprintln!(
        "--- a/config/{name}\n+++ b/config/{name}\n@@ -{},{} +{},{} @@",
        start + 1,
        a.len() - start - end,
        start + 1,
        b.len() - start - end
    );
    for line in &a[start..prefix] {
        eprintln!(" {line}");
    }
    for line in &a[prefix..a.len() - suffix] {
        eprintln!("-{line}");
    }
    for line in &b[prefix..b.len() - suffix] {
        eprintln!("+{line}");
    }
    for line in &a[a.len() - suffix..a.len() - end] {
        eprintln!(" {line}");
    }
}

fn resolve_install_dir(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(dir) = explicit {
        return std::path::absolute(dir).map_err(|e| e.to_string());
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate executable: {e}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot resolve install directory".to_owned())
}

fn rt() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to build async runtime: {e}"))
}

fn run_calibrate(args: CalibrateArgs) -> Result<(), String> {
    let CalibrateArgs {
        model,
        profile_id,
        context,
        slots,
        unified_kv,
        set,
        backend,
        model_id,
        install_dir,
        run,
        apply,
        json,
    } = args;
    use modelrelay_bench::{CalibrationOptions, calibrate_profile, spec::parse_scalar_value};
    use modelrelay_ops::config_mgr::{apply_config_plan, is_relay_running};
    let root = resolve_install_dir(install_dir)?;
    let mut settings = serde_json::Map::new();
    for pair in set {
        let (key, raw) = pair.split_once('=').ok_or("expected --set KEY=VAL")?;
        if key.trim().is_empty()
            || raw.trim().is_empty()
            || settings
                .insert(key.trim().to_owned(), parse_scalar_value(raw.trim()))
                .is_some()
        {
            return Err("empty or duplicate --set option".into());
        }
    }
    let mut result = calibrate_profile(
        &root,
        CalibrationOptions {
            model,
            profile_id,
            context,
            max_parallel: slots,
            unified_kv_cache: unified_kv,
            settings: settings.into(),
            backend,
            model_id,
            run,
            apply,
        },
    )?;
    if let Some(plan) = &result.plan
        && !plan.is_noop
    {
        for (name, old, new) in [
            ("relay.json", &plan.previous_relay, &plan.proposed_relay),
            ("pins.json", &plan.previous_pins, &plan.proposed_pins),
        ] {
            print_config_diff(
                name,
                &old.as_ref().ok_or("missing previous config")?.text,
                &new.text,
            );
        }
        eprint!("Type APPLY to update config/relay.json and config/pins.json: ");
        io::stderr().flush().map_err(|e| e.to_string())?;
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if answer.trim() != "APPLY" {
            return Err("cancelled (did not receive APPLY)".into());
        }
        result.applied = Some(apply_config_plan(&root, plan, is_relay_running()?)?);
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Backend {} | {} model {} | {} profile {}",
            result.backend,
            result.model_action,
            result.model_id,
            result.profile_action,
            result.profile_id
        );
        for check in &result.preflight.checks {
            println!("{}", check.detail);
        }
        if let Some(reply) = result.reply {
            println!(
                "Loaded {} in {} ms | settings {}",
                reply.resolved_model_key, reply.load_ms, reply.canonical_settings
            );
            if let Some(applied) = result.applied {
                println!("Applied. Backup {}", applied.backup_dir.display());
            } else if apply {
                println!("Configuration unchanged.");
            }
        } else {
            println!(
                "Preview {} | context {} | slots {} | unified KV {} | settings {}. Pass --run to calibrate.",
                result.proposed.model, context, slots, unified_kv, result.proposed.settings
            );
        }
    }
    Ok(())
}

pub fn run(action: Action) -> Result<(), String> {
    match action {
        Action::Calibrate(args) => run_calibrate(args),
        Action::Discover {
            backend,
            runtime_dir,
            model_path,
            gpu_index,
            install_dir,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let disc = discover_environment(
                &dir,
                backend.as_deref(),
                runtime_dir.as_deref(),
                model_path.as_deref(),
                gpu_index,
            )?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&disc).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Host: {} ({}) | CPU cores: {} | GPU: {} (driver: {}, VRAM: {})",
                    disc.host.os,
                    disc.host.arch,
                    disc.host
                        .cpu_logical_cores
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "?".into()),
                    disc.host.gpu_name.as_deref().unwrap_or("none/non-NVML"),
                    disc.host.gpu_driver.as_deref().unwrap_or("-"),
                    disc.host
                        .gpu_vram_total_bytes
                        .map(|b| format!("{:.0} MiB", b as f64 / (1024.0 * 1024.0)))
                        .unwrap_or_else(|| "-".into()),
                );
                println!(
                    "Configured profiles: {}",
                    disc.configured_profiles.join(", ")
                );
                for b in &disc.backends {
                    let heading = match b.display_name.as_deref() {
                        Some(name) if name != b.id => format!("{name} (`{}`)", b.id),
                        _ => format!("`{}`", b.id),
                    };
                    println!(
                        "Backend {heading} v{} | raw_engine={}",
                        b.version, b.supports_raw_engine
                    );
                    if let Some(ref desc) = b.description {
                        println!("  {desc}");
                    }
                    let friendly_caps: Vec<String> =
                        modelrelay_plugin_sdk::manifest::sort_capabilities_for_display(
                            &b.capabilities,
                        )
                        .into_iter()
                        .map(|c| {
                            modelrelay_plugin_sdk::manifest::describe_capability(c)
                                .label
                                .into_owned()
                        })
                        .collect();
                    println!("  Capabilities: {}", friendly_caps.join(", "));
                    if let Some(raw) = &b.raw_engine {
                        println!(
                            "  Runtimes ({}): {}",
                            raw.runtimes.len(),
                            raw.runtimes
                                .iter()
                                .map(|r| r.id.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        println!(
                            "  Local models ({}): {}",
                            raw.models.len(),
                            raw.models
                                .iter()
                                .map(|m| m.id.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                }
            }
            Ok(())
        }
        Action::Verify {
            profiles,
            suite,
            rounds,
            output_tokens,
            gpu_index,
            out,
            install_dir,
            run,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let spec = BenchSpec {
                mode: BenchMode::Verify,
                engine: EngineMode::BackendLifecycle,
                profiles,
                suite: suite.into(),
                rounds,
                output_tokens,
                gpu_index,
                ..BenchSpec::default()
            };
            run_engine_workflow(&dir, spec, out.as_deref(), run, json)
        }
        Action::Prefill {
            runtimes,
            backend,
            profile,
            model,
            runtime_dir,
            model_path,
            sizes,
            rounds,
            gpu_index,
            out,
            install_dir,
            run,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let mut spec = BenchSpec {
                mode: BenchMode::Prefill,
                engine: EngineMode::RawEngine,
                backend_id: backend,
                profiles: profile.into_iter().collect(),
                runtimes,
                model,
                runtime_dir,
                model_path,
                suite: WorkloadSuite::PrefillSizes,
                rounds,
                gpu_index,
                ..BenchSpec::default()
            };
            if !sizes.is_empty() {
                spec.prefill_sizes = sizes;
            }
            run_engine_workflow(&dir, spec, out.as_deref(), run, json)
        }
        Action::Sweep(args) => {
            let SweepArgs {
                engine,
                backend,
                profile,
                runtimes,
                model,
                runtime_dir,
                model_path,
                contexts,
                slots,
                axes,
                suite,
                rounds,
                output_tokens,
                spec: spec_file,
                gpu_index,
                out,
                install_dir,
                run,
                json,
            } = *args;
            let dir = resolve_install_dir(install_dir)?;
            let mut spec = if let Some(sf) = spec_file {
                let raw = fs::read_to_string(&sf)
                    .map_err(|e| format!("failed to read spec {}: {e}", sf.display()))?;
                serde_json::from_str::<BenchSpec>(&raw)
                    .map_err(|e| format!("invalid benchmark spec JSON: {e}"))?
            } else {
                BenchSpec {
                    mode: BenchMode::Sweep,
                    engine: engine.into(),
                    backend_id: backend,
                    profiles: profile.into_iter().collect(),
                    runtimes,
                    model,
                    runtime_dir,
                    model_path,
                    contexts,
                    slots,
                    axes: axes
                        .iter()
                        .map(|a| parse_axis_arg(a))
                        .collect::<Result<Vec<_>, _>>()?,
                    suite: suite.into(),
                    rounds,
                    output_tokens,
                    gpu_index,
                    ..BenchSpec::default()
                }
            };
            if spec.mode == BenchMode::Verify && spec.axes.is_empty() && spec.contexts.is_empty() {
                spec.mode = BenchMode::Sweep;
            }
            run_engine_workflow(&dir, spec, out.as_deref(), run, json)
        }
        Action::Switch {
            profiles,
            rounds,
            gpu_index,
            out,
            install_dir,
            run,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let spec = BenchSpec {
                mode: BenchMode::Switch,
                engine: EngineMode::BackendLifecycle,
                profiles,
                rounds,
                gpu_index,
                ..BenchSpec::default()
            };
            run_engine_workflow(&dir, spec, out.as_deref(), run, json)
        }
        Action::Stage(StageArgs {
            suite,
            preset,
            merge_mcp,
            out,
            install_dir,
            skip_relay_check,
            json,
        }) => {
            let dir = resolve_install_dir(install_dir)?;
            let stage = rt()?.block_on(stage_agentic_run(
                &dir,
                &StageOptions {
                    suite_path: suite,
                    preset,
                    merge_mcp,
                    explicit_out: out,
                    skip_relay_check,
                },
            ))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&stage).map_err(|e| e.to_string())?
                )
            } else {
                println!(
                    "Staged {} in {}\nWorkspace {}",
                    stage.run_id,
                    stage.run_dir.display(),
                    stage.workspace_dir.display()
                )
            }
            Ok(())
        }
        Action::Finalize(FinalizeArgs {
            run_ref,
            cleanup,
            install_dir,
            json,
        }) => {
            let dir = resolve_install_dir(install_dir)?;
            let (run_dir, summary) = rt()?.block_on(finalize_agentic_run(
                &dir,
                run_ref,
                cleanup.policy(),
                vec![],
                false,
            ))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"run_dir":run_dir,"summary":summary})
                    )
                    .map_err(|e| e.to_string())?
                )
            } else {
                print_summary_text(&run_dir, &summary)
            }
            Ok(())
        }
        Action::Matrix(MatrixArgs {
            presets,
            suites,
            driver,
            cleanup,
            merge_mcp,
            opencode_bin,
            timeout_s,
            out,
            install_dir,
            run,
            skip_relay_check,
            json,
        }) => {
            let dir = resolve_install_dir(install_dir)?;
            let opts = MatrixOptions {
                presets,
                suites,
                merge_mcp,
                cleanup: cleanup.policy(),
                agent: AgenticRunOptions {
                    driver: driver.into(),
                    explicit_out: out,
                    opencode_bin,
                    timeout_s,
                    skip_relay_check,
                    ..Default::default()
                },
            };
            let summary = if run {
                let runtime = rt()?;
                runtime.block_on(run_matrix(&dir, &opts, cancellable(&runtime), |p| {
                    if p.stage == "awaiting_guided_batch" {
                        eprintln!(
                            "Workspace {} | prompt in ../rendered-prompt.md",
                            p.workspace_dir.display()
                        )
                    }
                }))?
            } else {
                build_matrix_plan(&dir, &opts)?
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                )
            } else {
                if !run {
                    println!("Matrix preview (pass --run to execute)")
                }
                print!("{}", modelrelay_bench::matrix::render_matrix_csv(&summary));
                if let Some(root) = summary.run_dir {
                    println!("Results {}", root.display())
                }
            }
            Ok(())
        }
        Action::Agentic(AgenticArgs {
            suite,
            driver,
            cleanup,
            preset,
            merge_mcp,
            opencode_bin,
            timeout_s,
            out,
            install_dir,
            run,
            skip_relay_check,
            json,
        }) => {
            let dir = resolve_install_dir(install_dir)?;
            let (_, manifest) = load_suite_manifest(&suite)?;
            if !run {
                let preflight =
                    check_preflight(BenchMode::Agentic, EngineMode::BackendLifecycle, true);
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "preview": true,
                            "suite": manifest,
                            "driver": AgenticDriver::from(driver),
                            "preflight": preflight,
                        }))
                        .map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "Agentic benchmark preview (pass --run to execute)\n  Suite: {} ({})\n  Driver: {:?}\n  Checks: {}\n  Preflight ok: {}",
                        manifest.name,
                        manifest.id,
                        AgenticDriver::from(driver),
                        manifest.checks.len(),
                        preflight.ok
                    );
                }
                return Ok(());
            }
            let opts = AgenticRunOptions {
                suite_path: suite.clone(),
                driver: driver.into(),
                keep_workspace: cleanup.keep_workspace,
                explicit_out: out.clone(),
                opencode_bin,
                timeout_s,
                skip_relay_check,
            };
            let runtime = rt()?;
            let cancel = cancellable(&runtime);
            let finish = Arc::new(AtomicBool::new(false));
            let (run_dir, summary) = runtime.block_on(run_configured_suite(
                &dir,
                &opts,
                &StageOptions { suite_path: suite, preset, merge_mcp, explicit_out: out, skip_relay_check },
                cleanup.policy(),
                cancel,
                finish,
                |prog| {
                    if !json {
                        eprintln!(
                            "[{}] stage={} workspace={}",
                            prog.run_id,
                            prog.stage,
                            prog.workspace_dir.display()
                        );
                        if prog.stage == "awaiting_guided_batch" {
                            eprintln!("Use the staged rendered-prompt.md beside the workspace for the guided session.");
                        }
                    }
                },
            ))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "run_dir": run_dir,
                        "summary": summary,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else {
                print_summary_text(&run_dir, &summary);
            }
            Ok(())
        }
        Action::Report {
            run_ref,
            goal,
            csv,
            install_dir,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let path = resolve_run_summary_path(&dir, &run_ref)?;
            let mut summary = load_summary(&path)?;
            classify_and_rank(
                &mut summary.candidates,
                &modelrelay_bench::SpillPolicy::default(),
                goal.into(),
            );
            if let Some(csv_path) = csv {
                let text = render_summary_csv(&summary);
                fs::write(&csv_path, text)
                    .map_err(|e| format!("failed to write CSV {}: {e}", csv_path.display()))?;
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
                );
            } else {
                print_summary_text(path.parent().unwrap_or(&path), &summary);
            }
            Ok(())
        }
        Action::Compare {
            baseline,
            candidate,
            fail_on_regression,
            install_dir,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let base_path = resolve_run_summary_path(&dir, &baseline)?;
            let cand_path = resolve_run_summary_path(&dir, &candidate)?;
            let base = load_summary(&base_path)?;
            let cand = load_summary(&cand_path)?;
            let report = compare_runs(&base, &cand, fail_on_regression);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                );
            } else {
                print!("{}", format_compare_table(&report));
            }
            if !report.passed {
                return Err(format!(
                    "regression threshold exceeded ({} regression(s))",
                    report.regressions.len()
                ));
            }
            Ok(())
        }
        Action::List { install_dir, json } => {
            let dir = resolve_install_dir(install_dir)?;
            let runs = list_runs(&dir)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&runs).map_err(|e| e.to_string())?
                );
            } else if runs.is_empty() {
                println!("No saved benchmark runs found.");
            } else {
                for r in runs {
                    let tags = if r.baseline_names.is_empty() {
                        String::new()
                    } else {
                        format!(" [baselines: {}]", r.baseline_names.join(", "))
                    };
                    println!(
                        "{} | {:?} ({:?}) | candidates={} | completed={}{}",
                        r.run_id, r.mode, r.engine, r.candidate_count, r.completed, tags
                    );
                }
            }
            Ok(())
        }
        Action::Baseline { action } => match action {
            BaselineAction::Set {
                name,
                run_ref,
                install_dir,
                json,
            } => {
                let dir = resolve_install_dir(install_dir)?;
                let path = set_baseline(&dir, &name, &run_ref)?;
                if json {
                    println!(
                        "{}",
                        serde_json::json!({"ok": true, "name": name, "path": path})
                    );
                } else {
                    println!("Saved baseline `{name}` in {}", path.display());
                }
                Ok(())
            }
            BaselineAction::List { install_dir, json } => {
                let dir = resolve_install_dir(install_dir)?;
                let doc = load_baselines(&dir)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?
                    );
                } else if doc.baselines.is_empty() {
                    println!("No named baselines saved.");
                } else {
                    for (k, v) in doc.baselines {
                        println!("{k} -> {v}");
                    }
                }
                Ok(())
            }
            BaselineAction::Remove {
                name,
                install_dir,
                json,
            } => {
                let dir = resolve_install_dir(install_dir)?;
                let removed = remove_baseline(&dir, &name)?;
                if json {
                    println!(
                        "{}",
                        serde_json::json!({"ok": true, "removed": removed, "name": name})
                    );
                } else if removed {
                    println!("Removed baseline `{name}`.");
                } else {
                    println!("Baseline `{name}` not found.");
                }
                Ok(())
            }
        },
        Action::Promote {
            run_ref,
            profile,
            candidate,
            goal,
            input_limit,
            output_cap,
            allow_spill_risk,
            install_dir,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let summary_path = resolve_run_summary_path(&dir, &run_ref)?;
            let summary = load_summary(&summary_path)?;
            let opts = PromoteOptions {
                target_profile: profile,
                candidate_id: candidate,
                goal: goal.into(),
                route_input_limit: input_limit,
                route_output_cap: output_cap,
                allow_spill_risk,
            };
            let plan = build_promote_plan(&dir, &summary, &opts)?;
            if plan.config_plan.is_noop {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({"applied": false, "noop": true, "candidate": plan.candidate.label})
                    );
                } else {
                    println!(
                        "No config changes needed (`{}` already matches).",
                        plan.target_profile
                    );
                }
                return Ok(());
            }

            if !json {
                println!(
                    "Promote preview: candidate `{}` -> profile `{}`",
                    plan.candidate.label, plan.target_profile
                );
                for line in &plan.diff_summary {
                    println!("  * {line}");
                }
                println!(
                    "  relay.json sha256 -> {}",
                    plan.config_plan.proposed_relay.sha256
                );
                for adv in &plan.advisories {
                    println!("  Advisory ({}): {}", adv.provider_id, adv.message);
                }
                print!("Type APPLY to update config/relay.json and config/pins.json: ");
                let _ = io::stdout().flush();
            }

            let mut confirmation = String::new();
            io::stdin()
                .read_line(&mut confirmation)
                .map_err(|e| format!("failed reading confirmation: {e}"))?;
            if confirmation.trim() != "APPLY" {
                return Err("cancelled (did not receive APPLY)".into());
            }

            let applied = apply_promote_plan(&dir, &plan)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "applied": true,
                        "backup_dir": applied.backup_dir,
                        "relay_sha256": applied.relay_sha256,
                        "pins_sha256": applied.pins_sha256,
                        "advisories": plan.advisories,
                    }))
                    .map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Promoted `{}` into `{}`. Backup: {}",
                    plan.candidate.label,
                    plan.target_profile,
                    applied.backup_dir.display()
                );
                for adv in &plan.advisories {
                    println!("Next step ({}): {}", adv.provider_id, adv.message);
                }
            }
            Ok(())
        }
    }
}

fn run_engine_workflow(
    install_dir: &Path,
    spec: BenchSpec,
    out: Option<&Path>,
    execute: bool,
    json: bool,
) -> Result<(), String> {
    let loaded = load_operator_config(install_dir)?;
    let discovered_runtimes = if spec.engine == EngineMode::RawEngine && spec.runtimes.is_empty() {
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

    let plan = build_plan(&spec, loaded.as_ref(), &discovered_runtimes)?;
    let preflight = check_preflight(
        spec.mode,
        spec.engine,
        spec.skip_preflight_process_check.unwrap_or(false),
    );

    if !execute {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "preview": true,
                    "plan": plan,
                    "preflight": preflight,
                }))
                .map_err(|e| e.to_string())?
            );
        } else {
            println!(
                "Benchmark preview (pass --run to execute)\n  Mode: {:?} | Engine: {:?} | Suite: {:?} | Rounds: {}\n  Candidates: {} | Estimated trials: {} | Plan SHA-256: {}",
                plan.mode,
                plan.engine,
                plan.suite,
                plan.rounds,
                plan.candidates.len(),
                plan.estimated_trials,
                &plan.plan_sha256[..16]
            );
            for c in &plan.candidates {
                println!(
                    "  - {} ({}): model={} ctx={} p={}{}",
                    c.id,
                    c.label,
                    c.model,
                    c.context,
                    c.max_parallel,
                    c.runtime_id
                        .as_deref()
                        .map(|r| format!(" rt={r}"))
                        .unwrap_or_default()
                );
            }
            println!("  Preflight ok: {}", preflight.ok);
            for chk in &preflight.checks {
                println!(
                    "    [{}] {}: {}",
                    if chk.ok { "OK" } else { "FAIL" },
                    chk.name,
                    chk.detail
                );
            }
        }
        return Ok(());
    }

    let cancel = CancelToken::new();
    let (run_dir, summary) = rt()?.block_on(execute_plan(
        install_dir,
        &spec,
        &plan,
        loaded.as_ref(),
        out,
        RankGoal::Balanced,
        cancel,
        |prog| {
            if !json {
                eprintln!(
                    "[{}/{}] {} | {} | trials {}/{}{}",
                    prog.candidate_index,
                    prog.candidate_total,
                    prog.candidate_label,
                    prog.stage,
                    prog.completed_trials,
                    prog.estimated_trials,
                    prog.vram_used_mib
                        .map(|v| format!(" | VRAM {v:.0} MiB"))
                        .unwrap_or_default()
                );
            }
        },
    ))?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "run_dir": run_dir,
                "summary": summary,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        print_summary_text(&run_dir, &summary);
    }
    Ok(())
}

fn print_summary_text(run_dir: &Path, summary: &modelrelay_bench::RunSummary) {
    println!(
        "Run {} ({:?} / {:?}) | duration {:.1}s | completed={} | dir: {}",
        summary.run_id,
        summary.mode,
        summary.engine,
        summary.duration_s,
        summary.completed,
        run_dir.display()
    );
    if !summary.candidates.is_empty() {
        println!(
            "{:<6} {:<28} {:<10} {:>7} {:>9} {:>9} {:>9} {:>9} {:>6}",
            "ID",
            "Label",
            "Status",
            "Load(s)",
            "Prefill",
            "Decode",
            "Wall(o/s)",
            "FreeVRAM",
            "Score"
        );
        for c in &summary.candidates {
            let st = match c.status {
                CandidateStatus::Pass => "PASS",
                CandidateStatus::SpillRisk => "SPILL_RISK",
                CandidateStatus::Failed => "FAILED",
            };
            let f = |v: Option<f64>| v.map(|n| format!("{n:.1}")).unwrap_or_else(|| "-".into());
            println!(
                "{:<6} {:<28} {:<10} {:>7} {:>9} {:>9} {:>9} {:>9} {:>6}",
                c.id,
                c.label,
                st,
                f(c.load_ms.map(|m| m as f64 / 1000.0)),
                f(c.median_prefill_tps),
                f(c.median_decode_tps),
                f(c.median_output_per_wall_s),
                f(c.hardware.min_free_vram_mib),
                f(c.rank_score),
            );
        }
    }
    if let Some(ag) = &summary.agentic {
        println!(
            "Agentic `{}` ({:?}): {} | duration {:.1}s | commits +{} | clean={} | batch={:?}",
            ag.suite_id,
            ag.driver,
            if ag.passed { "PASS" } else { "FAIL" },
            ag.duration_s,
            ag.commits_added,
            ag.git_clean,
            ag.batch_state
        );
        for fail in &ag.failures {
            println!("  - FAIL: {fail}");
        }
    }
}
