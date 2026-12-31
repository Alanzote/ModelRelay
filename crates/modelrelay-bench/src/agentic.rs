//! Declarative end-to-end agentic benchmark suite runner (`benchmark-suite.json`, `schema: 1`).
//! Preserves native T3 Code and OpenCode behavior: zero private T3 APIs, zero second agent runtime,
//! zero mutations to real user repositories or global `~/.config/opencode/opencode.json`.
use crate::{
    client::CancelToken,
    monitor::probe_host_info,
    preflight::check_preflight,
    spec::{BENCH_SCHEMA, BenchMode, EngineMode, WorkloadSuite},
    store::{RunSummary, new_run_id, write_summary},
};
use modelrelay_core::control::{self, Diagnostics as DiagOp};
use modelrelay_ops::{
    config_mgr::load_operator_config,
    diagnostics_report,
    fs_safe::{
        MAX_DOC_BYTES, check_directory_chain, digest, open_project_identity, open_regular_file,
        read_regular_text, stage_file, valid_id,
    },
    provider::provider_routes_for_preset,
    skills::{
        Action as SkillsAction, Options as SkillsOptions, commit as commit_skills,
        prepare as prepare_skills,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgenticDriver {
    #[default]
    #[serde(alias = "t3_guided")]
    Guided,
    #[serde(alias = "opencode_cli")]
    HeadlessCli,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuiteCheck {
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

fn default_true() -> bool {
    true
}

fn default_one_u32() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuiteAssertions {
    #[serde(default = "default_true")]
    pub require_clean_git: bool,
    #[serde(default = "default_true")]
    pub require_batch_accepted: bool,
    #[serde(default = "default_true")]
    pub require_zero_permits: bool,
    #[serde(default = "default_true")]
    pub require_zero_worktrees: bool,
    #[serde(default = "default_one_u32")]
    pub min_commits_added: u32,
}

impl Default for SuiteAssertions {
    fn default() -> Self {
        Self {
            require_clean_git: true,
            require_batch_accepted: true,
            require_zero_permits: true,
            require_zero_worktrees: true,
            min_commits_added: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgenticSuiteManifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub template_dir: String,
    pub prompt_file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_binding: Option<String>,
    #[serde(default)]
    pub install_local_opencode_mcp: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    #[serde(default)]
    pub checks: Vec<SuiteCheck>,
    #[serde(default)]
    pub assertions: SuiteAssertions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckOutcome {
    pub name: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub duration_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgenticSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub suite_id: String,
    pub suite_name: String,
    pub driver: AgenticDriver,
    pub passed: bool,
    pub duration_s: f64,
    pub commits_added: u32,
    pub git_clean: bool,
    pub zero_permits: bool,
    pub zero_worktrees: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_state: Option<String>,
    pub checks: Vec<CheckOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics_requests: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics_completed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reloads: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_switches: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_peak_mib: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgenticProgress {
    pub run_id: String,
    pub stage: String,
    pub workspace_dir: PathBuf,
    pub permit_dir: PathBuf,
    pub rendered_prompt: String,
    pub batch_state: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AgenticRunOptions {
    pub suite_path: PathBuf,
    pub driver: AgenticDriver,
    pub keep_workspace: bool,
    pub explicit_out: Option<PathBuf>,
    pub opencode_bin: Option<String>,
    pub timeout_s: u64,
    /// Test-only escape hatch when running offline without a live ModelRelay daemon.
    pub skip_relay_check: bool,
}

impl Default for AgenticRunOptions {
    fn default() -> Self {
        Self {
            suite_path: PathBuf::new(),
            driver: AgenticDriver::Guided,
            keep_workspace: false,
            explicit_out: None,
            opencode_bin: None,
            timeout_s: 3600,
            skip_relay_check: false,
        }
    }
}

/// Load and validate a `benchmark-suite.json` manifest (accepts either the JSON file or its folder).
pub fn load_suite_manifest(path: &Path) -> Result<(PathBuf, AgenticSuiteManifest), String> {
    let manifest_path = if path.is_dir() {
        path.join("benchmark-suite.json")
    } else {
        path.to_path_buf()
    };
    let doc = read_regular_text(&manifest_path, 512 * 1024)?
        .ok_or_else(|| format!("suite manifest not found: {}", manifest_path.display()))?;
    let manifest: AgenticSuiteManifest = serde_json::from_str(&doc.text)
        .map_err(|e| format!("invalid benchmark-suite.json: {e}"))?;
    if manifest.schema != BENCH_SCHEMA {
        return Err(format!("unsupported suite schema {}", manifest.schema));
    }
    if manifest.id.trim().is_empty()
        || manifest.template_dir.trim().is_empty()
        || manifest.prompt_file.trim().is_empty()
    {
        return Err("suite manifest requires non-empty id, template_dir, and prompt_file".into());
    }
    for rel in [&manifest.template_dir, &manifest.prompt_file] {
        if Path::new(rel).components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }) {
            return Err("suite inputs must remain inside the suite directory".into());
        }
    }
    if manifest.batch_id.as_deref().is_some_and(|id| !valid_id(id)) {
        return Err("invalid suite batch ID".into());
    }
    let suite_dir = manifest_path
        .parent()
        .ok_or_else(|| "invalid suite manifest path".to_owned())?
        .to_path_buf();
    let tmpl = suite_dir.join(&manifest.template_dir);
    if !tmpl.is_dir() {
        return Err(format!("suite template_dir not found: {}", tmpl.display()));
    }
    let prompt = suite_dir.join(&manifest.prompt_file);
    if !prompt.is_file() {
        return Err(format!("suite prompt_file not found: {}", prompt.display()));
    }
    Ok((suite_dir, manifest))
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupPolicy {
    #[default]
    KeepOnFail,
    KeepAlways,
    CleanAlways,
}

#[derive(Default, Clone, Debug)]
pub struct StageOptions {
    pub suite_path: PathBuf,
    pub preset: Option<String>,
    pub merge_mcp: Option<PathBuf>,
    pub explicit_out: Option<PathBuf>,
    pub skip_relay_check: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StagedAgenticRun {
    pub run_id: String,
    pub run_dir: PathBuf,
    pub suite_path: PathBuf,
    pub suite_dir: PathBuf,
    pub suite_id: String,
    pub preset: Option<String>,
    pub workspace_dir: PathBuf,
    pub permit_dir: PathBuf,
    pub base_commits: u32,
    pub started_unix_s: u64,
    pub active_run_id: Option<String>,
    pub driver: AgenticDriver,
    manifest_sha256: String,
    diagnostics_path: Option<PathBuf>,
    workspace_id: [u32; 3],
    permit_id: [u32; 3],
    #[serde(skip)]
    rendered_prompt: String,
    #[serde(skip)]
    batch_id: Option<String>,
}

pub(crate) fn fresh_dir(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let parent = path.parent().ok_or("invalid output directory")?;
    check_directory_chain(parent)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    check_directory_chain(parent)?;
    fs::create_dir(&path).map_err(|e| format!("expected new output directory: {e}"))?;
    Ok(path)
}

pub(crate) fn unique_id() -> String {
    format!(
        "{}-{}",
        new_run_id(BenchMode::Agentic),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos()
    )
}

pub async fn stage_agentic_run(
    install_dir: &Path,
    opts: &StageOptions,
) -> Result<StagedAgenticRun, String> {
    stage(install_dir, opts, AgenticDriver::Guided).await
}

pub(crate) async fn verified_status(install: &Path, id: &str) -> Result<control::Status, String> {
    let status = control::request(id, false)
        .await
        .map_err(|_| "cannot verify relay")?;
    if status.mode == "operator" {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if install.canonicalize().map_err(|e| e.to_string())?
            != exe
                .parent()
                .ok_or("missing installation")?
                .canonicalize()
                .map_err(|e| e.to_string())?
        {
            return Err("use the CLI from the active installation".into());
        }
    }
    Ok(status)
}

async fn stage(
    install_dir: &Path,
    opts: &StageOptions,
    driver: AgenticDriver,
) -> Result<StagedAgenticRun, String> {
    let suite_path = std::path::absolute(&opts.suite_path).map_err(|e| e.to_string())?;
    let (suite_dir, manifest) = load_suite_manifest(&suite_path)?;

    check_directory_chain(&suite_dir)?;
    check_directory_chain(
        suite_dir
            .join(&manifest.prompt_file)
            .parent()
            .ok_or("invalid prompt path")?,
    )?;
    let mut preset = opts.preset.clone();
    let mut relay_url = "http://127.0.0.1:1236/v1".to_owned();
    let active_run_id = if opts.skip_relay_check {
        None
    } else {
        let pf = check_preflight(BenchMode::Agentic, EngineMode::BackendLifecycle, true);
        if !pf.ok {
            let msg = pf
                .checks
                .into_iter()
                .filter(|c| !c.ok)
                .map(|c| c.detail)
                .collect::<Vec<_>>()
                .join(" | ");
            return Err(format!("Agentic preflight failed: {msg}"));
        }
        let ids = control::runs().map_err(|_| "cannot identify relay")?;
        let [id] = ids.as_slice() else {
            return Err("expected exactly one active relay".into());
        };
        let status = verified_status(install_dir, id).await?;
        if preset.is_some() && preset != status.active_preset {
            return Err("requested preset is not active; select it before staging".into());
        }
        if !status.listener.ip().is_loopback() {
            return Err("expected a loopback listener".into());
        }
        relay_url = format!("http://{}/v1", status.listener);
        preset = status.active_preset;
        Some(id.clone())
    };

    let run_id = unique_id();
    let output = opts
        .explicit_out
        .clone()
        .unwrap_or_else(|| install_dir.join("benchmarks").join(&run_id));
    let template_dir = suite_dir.join(&manifest.template_dir);
    check_directory_chain(&template_dir)?;
    if std::path::absolute(&output)
        .map_err(|e| e.to_string())?
        .starts_with(&template_dir)
    {
        return Err("output inside template".into());
    }
    let run_dir = fresh_dir(&output)?;
    let workspace_dir = run_dir.join("workspace");
    let permit_dir = run_dir.join("permits");
    fs::create_dir_all(&workspace_dir)
        .map_err(|e| format!("failed to create workspace dir: {e}"))?;
    fs::create_dir_all(&permit_dir).map_err(|e| format!("failed to create permit dir: {e}"))?;
    check_directory_chain(&workspace_dir)?;

    copy_dir_safe(&template_dir, &workspace_dir)?;

    run_git(&workspace_dir, &["init", "-b", "main"])?;
    run_git(&workspace_dir, &["config", "user.name", "ModelRelay Bench"])?;
    run_git(&workspace_dir, &["config", "user.email", "bench@local"])?;

    let plugins_dir = install_dir.join("plugins");
    if let Some(binding) = &manifest.skill_binding
        && plugins_dir.join("pins.json").is_file()
    {
        let s_opts = SkillsOptions {
            project: workspace_dir.clone(),
            binding: Some(binding.clone()),
            provider: None,
            plugins_dir: Some(plugins_dir.clone()),
            installation_dir: Some(run_dir.clone()),
        };
        commit_skills(prepare_skills(SkillsAction::Install, &s_opts)?)?;
    }
    configure_workspace(
        install_dir,
        &workspace_dir,
        preset.as_deref(),
        manifest.install_local_opencode_mcp,
        opts.merge_mcp.as_deref(),
        relay_url,
    )?;

    run_git(&workspace_dir, &["add", "-A"])?;
    run_git(
        &workspace_dir,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "Initial agentic benchmark baseline",
        ],
    )?;
    let base_commits = git_commit_count(&workspace_dir)?;

    let prompt_doc = read_regular_text(&suite_dir.join(&manifest.prompt_file), 256 * 1024)?
        .ok_or_else(|| "suite prompt_file not found".to_owned())?;
    let prompt_template = prompt_doc.text;
    let rendered_prompt = prompt_template
        .replace("{{dest}}", &workspace_dir.display().to_string())
        .replace("{{permit_dir}}", &permit_dir.display().to_string())
        .replace("{{version}}", modelrelay_core::version::VERSION);

    stage_file(
        &run_dir.join("rendered-prompt.md"),
        rendered_prompt.as_bytes(),
    )?;
    let mut state = StagedAgenticRun {
        workspace_id: open_project_identity(&workspace_dir)?.0,
        permit_id: open_project_identity(&permit_dir)?.0,
        diagnostics_path: None,
        rendered_prompt,
        batch_id: manifest.batch_id.clone(),
        run_id,
        run_dir,
        suite_path,
        suite_dir,
        suite_id: manifest.id.clone(),
        preset,
        workspace_dir,
        permit_dir,
        base_commits,
        started_unix_s: unix_time(),
        active_run_id,
        driver,
        manifest_sha256: manifest_hash(&manifest)?,
    };
    let path = state.run_dir.join("stage-state.json");
    if let Some(id) = &state.active_run_id {
        let status = control::diagnostics(id, DiagOp::Detailed)
            .await
            .map_err(|_| "cannot start detailed diagnostics")?;
        match wait_for_phase(id, status, "recording")
            .await
            .and_then(|s| diagnostics_path(&s.diagnostics).map(Path::to_path_buf))
        {
            Ok(path) => state.diagnostics_path = Some(path),
            Err(e) => {
                let _ = control::diagnostics(id, DiagOp::Stop).await;
                return Err(e);
            }
        }
    }
    let saved = serde_json::to_vec_pretty(&state)
        .map_err(|e| e.to_string())
        .and_then(|bytes| stage_file(&path, &bytes));
    if let Err(e) = saved {
        if let Some(id) = &state.active_run_id {
            let _ = control::diagnostics(id, DiagOp::Stop).await;
        }
        return Err(e);
    }
    Ok(state)
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn manifest_hash(m: &AgenticSuiteManifest) -> Result<String, String> {
    digest(&serde_json::to_vec(m).map_err(|e| e.to_string())?)
}

/// Execute an agentic benchmark suite inside an isolated disposable Git workspace.
pub async fn run_agentic_suite(
    install_dir: &Path,
    opts: &AgenticRunOptions,
    cancel: CancelToken,
    finish_now: Arc<AtomicBool>,
    on_progress: impl FnMut(AgenticProgress),
) -> Result<(PathBuf, RunSummary), String> {
    let stage_opts = StageOptions {
        suite_path: opts.suite_path.clone(),
        explicit_out: opts.explicit_out.clone(),
        skip_relay_check: opts.skip_relay_check,
        ..Default::default()
    };
    let cleanup = if opts.keep_workspace {
        CleanupPolicy::KeepAlways
    } else {
        CleanupPolicy::KeepOnFail
    };
    run_configured_suite(
        install_dir,
        opts,
        &stage_opts,
        cleanup,
        cancel,
        finish_now,
        on_progress,
    )
    .await
}

pub async fn run_configured_suite(
    install_dir: &Path,
    opts: &AgenticRunOptions,
    stage_opts: &StageOptions,
    cleanup: CleanupPolicy,
    cancel: CancelToken,
    finish_now: Arc<AtomicBool>,
    mut on_progress: impl FnMut(AgenticProgress),
) -> Result<(PathBuf, RunSummary), String> {
    let staged = stage(install_dir, stage_opts, opts.driver).await?;
    let StagedAgenticRun {
        run_id,
        workspace_dir,
        permit_dir,
        run_dir,
        ..
    } = staged;
    let rendered_prompt = staged.rendered_prompt;
    on_progress(AgenticProgress {
        run_id: run_id.clone(),
        stage: match opts.driver {
            AgenticDriver::Guided => "awaiting_guided_batch".into(),
            AgenticDriver::HeadlessCli => "running_agent_cli".into(),
        },
        workspace_dir: workspace_dir.clone(),
        permit_dir: permit_dir.clone(),
        rendered_prompt: rendered_prompt.clone(),
        batch_state: None,
    });

    let started = Instant::now();

    let mut failures = Vec::new();

    match opts.driver {
        AgenticDriver::Guided => {
            let deadline = started + Duration::from_secs(opts.timeout_s.max(10));
            loop {
                if cancel.is_cancelled() || finish_now.load(Ordering::Relaxed) {
                    break;
                }
                let state = read_batch_state(&workspace_dir, staged.batch_id.as_deref());
                if let Some(st) = &state {
                    on_progress(AgenticProgress {
                        run_id: run_id.clone(),
                        stage: format!("batch_{st}"),
                        workspace_dir: workspace_dir.clone(),
                        permit_dir: permit_dir.clone(),
                        rendered_prompt: rendered_prompt.clone(),
                        batch_state: Some(st.clone()),
                    });
                    if matches!(st.as_str(), "accepted" | "abandoned" | "blocked") {
                        break;
                    }
                }
                if Instant::now() >= deadline {
                    failures.push("guided agentic run timed out waiting for batch close".into());
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        AgenticDriver::HeadlessCli => {
            let bin = opts.opencode_bin.as_deref().unwrap_or("opencode");
            let mut cmd = Command::new(bin);
            cmd.arg("run")
                .arg(&rendered_prompt)
                .current_dir(&workspace_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let mut child = match cmd.spawn() {
                Ok(child) => child,
                Err(e) => {
                    return finalize_agentic_run(
                        install_dir,
                        &run_dir,
                        cleanup,
                        vec![format!("agent launch failed: {e}")],
                        cancel.is_cancelled(),
                    )
                    .await;
                }
            };
            let deadline = started + Duration::from_secs(opts.timeout_s.max(10));
            loop {
                if cancel.is_cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if !status.success() {
                            failures
                                .push(format!("OpenCode CLI exited with code {:?}", status.code()));
                        }
                        break;
                    }
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            failures.push("OpenCode CLI run timed out".into());
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                    Err(e) => {
                        failures.push(format!("failed polling OpenCode CLI: {e}"));
                        break;
                    }
                }
            }
        }
    }

    finalize_agentic_run(
        install_dir,
        &run_dir,
        cleanup,
        failures,
        cancel.is_cancelled(),
    )
    .await
}

pub async fn finalize_agentic_run(
    install_dir: &Path,
    run_id_or_dir: impl AsRef<Path>,
    cleanup: CleanupPolicy,
    mut failures: Vec<String>,
    cancelled: bool,
) -> Result<(PathBuf, RunSummary), String> {
    let reference = run_id_or_dir.as_ref();
    let dir = if reference.components().count() == 1
        && reference.to_string_lossy().starts_with("agentic-")
    {
        install_dir.join("benchmarks").join(reference)
    } else {
        reference.to_owned()
    };
    let run_dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    check_directory_chain(&run_dir)?;
    let lock =
        open_regular_file(&run_dir.join("stage-state.json"))?.ok_or("missing stage-state.json")?;
    lock.try_lock().map_err(|_| "finalization in progress")?;
    if lock.metadata().map_err(|e| e.to_string())?.len() > MAX_DOC_BYTES {
        return Err("oversized stage state".into());
    }
    let state: StagedAgenticRun = serde_json::from_reader(&lock).map_err(|e| e.to_string())?;
    let workspace_dir = run_dir.join("workspace");
    let permit_dir = run_dir.join("permits");
    if run_dir != state.run_dir
        || workspace_dir != state.workspace_dir
        || permit_dir != state.permit_dir
        || !valid_id(&state.run_id)
        || run_dir.join("summary.json").exists()
    {
        return Err("invalid or already finalized stage".into());
    }
    let created_unix_s = state.started_unix_s;
    let duration_s = unix_time().saturating_sub(created_unix_s) as f64;
    let run_id = state.run_id.clone();
    let base_commits = state.base_commits;
    let diag_report = if let Some(id) = &state.active_run_id {
        match export_diagnostics(install_dir, id, &state).await {
            Ok(report) => Some(report),
            Err(e) => {
                failures.push(e);
                None
            }
        }
    } else {
        None
    };
    let (suite_dir, manifest) = load_suite_manifest(&state.suite_path)?;
    if manifest_hash(&manifest)? != state.manifest_sha256
        || suite_dir != state.suite_dir
        || manifest.id != state.suite_id
    {
        return Err("suite changed since staging".into());
    }
    verify_directories(&state)?;
    // Run independent verification checks inside the staged disposable workspace.
    // Supports `{{suite_dir}}` and `{{dest}}` placeholders in `args` so suites can
    // invoke hidden oracle verifiers stored outside `template/`.
    let abs_suite_dir = clean_abs_path(&suite_dir);
    let abs_workspace_dir = clean_abs_path(&workspace_dir);
    let mut check_outcomes = Vec::new();
    let mut log_names = std::collections::BTreeSet::new();
    for chk in &manifest.checks {
        let c_start = Instant::now();
        let expanded_args = expand_check_args(&chk.args, &abs_suite_dir, &abs_workspace_dir);
        let mut cmd = Command::new(&chk.program);
        cmd.args(&expanded_args)
            .current_dir(&workspace_dir)
            .env("MODELRELAY_BENCH_SUITE_DIR", &abs_suite_dir)
            .env("MODELRELAY_BENCH_WORKSPACE", &abs_workspace_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let safe: String = chk
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .take(100)
            .collect();
        let mut name = safe.clone();
        let mut suffix = 1;
        while !log_names.insert(name.to_ascii_lowercase()) {
            suffix += 1;
            name = format!("{safe}-{suffix}");
        }
        let log = run_dir.join(format!("check-{name}.log"));
        let result = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(log)
            .and_then(|file| cmd.stdout(file.try_clone()?).stderr(file).status());
        let outcome = CheckOutcome {
            name: chk.name.clone(),
            passed: result.as_ref().is_ok_and(|s| s.success()),
            exit_code: result.ok().and_then(|s| s.code()),
            duration_s: round2(c_start.elapsed().as_secs_f64()),
        };
        if !outcome.passed {
            failures.push(format!("check `{}` failed", outcome.name));
        }
        check_outcomes.push(outcome);
    }

    let end_commits = git_commit_count(&workspace_dir).unwrap_or(base_commits);
    let commits_added = end_commits.saturating_sub(base_commits);
    let git_clean = git_is_clean(&workspace_dir).unwrap_or(false);
    let zero_worktrees = git_worktree_count(&workspace_dir).unwrap_or(2) <= 1;
    let zero_permits = dir_is_empty(&permit_dir);
    let batch_state = read_batch_state(&workspace_dir, manifest.batch_id.as_deref());

    if manifest.assertions.require_clean_git && !git_clean {
        failures.push("workspace git tree is not clean".into());
    }
    if commits_added < manifest.assertions.min_commits_added {
        failures.push(format!(
            "expected at least {} new commit(s), found {commits_added}",
            manifest.assertions.min_commits_added
        ));
    }
    if manifest.assertions.require_zero_permits && !zero_permits {
        failures.push("leftover permit files found in permit_dir".into());
    }
    if manifest.assertions.require_zero_worktrees && !zero_worktrees {
        failures.push("leftover linked git worktrees found".into());
    }
    if manifest.assertions.require_batch_accepted && batch_state.as_deref() != Some("accepted") {
        failures.push(format!(
            "expected batch state `accepted`, found {:?}",
            batch_state
        ));
    }

    let passed = !cancelled && failures.is_empty();
    let agentic = AgenticSummary {
        suite_id: manifest.id.clone(),
        suite_name: manifest.name.clone(),
        preset: state.preset.clone(),
        driver: state.driver,
        passed,
        duration_s,
        commits_added,
        git_clean,
        zero_permits,
        zero_worktrees,
        batch_state,
        checks: check_outcomes,
        failures,
        diagnostics_requests: diag_report.as_ref().map(|r| r.requests),
        diagnostics_completed: diag_report.as_ref().map(|r| r.completed),
        transitions: diag_report.as_ref().map(|r| r.lifecycle.transition),
        reloads: diag_report.as_ref().map(|r| r.lifecycle.reload),
        short_switches: diag_report
            .as_ref()
            .map(|r| r.lifecycle.short_residency_switches),
        vram_peak_mib: diag_report
            .as_ref()
            .and_then(|r| r.hardware.as_ref())
            .and_then(|h| h.vram_peak_mib),
    };

    let plan_hash = state.manifest_sha256.clone();
    let summary = RunSummary {
        schema: BENCH_SCHEMA,
        run_id: run_id.clone(),
        relay_version: modelrelay_core::version::BUILD_VERSION.to_owned(),
        created_unix_s,
        mode: BenchMode::Agentic,
        engine: EngineMode::BackendLifecycle,
        suite: WorkloadSuite::Single,
        plan_sha256: plan_hash,
        completed: !cancelled,
        cancelled,
        duration_s,
        host: probe_host_info(0),
        candidates: Vec::new(),
        agentic: Some(agentic),
    };
    write_summary(&run_dir, &summary)?;

    if cleanup == CleanupPolicy::CleanAlways || cleanup == CleanupPolicy::KeepOnFail && passed {
        verify_directories(&state)?;
        for dir in [&workspace_dir, &permit_dir] {
            check_directory_chain(dir)?;
            if let Err(err) = remove_disposable_dir_with_retry(dir) {
                eprintln!(
                    "warning: unable to remove disposable directory {} ({err}); remove it once external handles close",
                    dir.display()
                );
            }
        }
    }
    Ok((run_dir, summary))
}

fn clear_readonly_recursive(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    let mut perms = meta.permissions();
    if perms.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = fs::set_permissions(path, perms);
    }
    if meta.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            clear_readonly_recursive(&entry.path());
        }
    }
}

fn remove_disposable_dir_with_retry(dir: &Path) -> std::io::Result<()> {
    clear_readonly_recursive(dir);
    let backoffs_ms = [0u64, 100, 250, 500, 800];
    let mut last_err = None;
    for delay in backoffs_ms {
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
            clear_readonly_recursive(dir);
        }
        match fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("cleanup failed")))
}

fn configure_workspace(
    install: &Path,
    workspace: &Path,
    preset: Option<&str>,
    mcp: bool,
    merge: Option<&Path>,
    relay_url: String,
) -> Result<(), String> {
    use modelrelay_core::plugin_host::{PluginClient, sole_plugin_with_capability};
    use modelrelay_plugin_sdk::provider::{
        ApplyConfigParams, ApplyConfigReply, ConfigMode, ConfigTarget,
    };
    use modelrelay_plugin_sdk::provider::{ProjectConfigParams, ProjectConfigReply};
    let routes =
        match load_operator_config(&std::path::absolute(install).map_err(|e| e.to_string())?)? {
            Some(cfg) => provider_routes_for_preset(&cfg.relay, preset)?,
            None if preset.is_some() => return Err("preset requires operator configuration".into()),
            None => vec![],
        };
    if preset.is_some() && routes.is_empty() {
        return Err("empty preset routes".into());
    }
    if !mcp && routes.is_empty() && merge.is_none() {
        return Ok(());
    }
    let plugins = install.join("plugins");
    let id = sole_plugin_with_capability(&plugins, "project_config")
        .map_err(|_| "expected one pinned project configuration provider")?;
    let mut caps = vec!["project_config"];
    if mcp {
        caps.push("mcp_config")
    }
    if !routes.is_empty() {
        caps.push("provider_routes")
    }
    let mut client = PluginClient::start_integration(&plugins, &id, &caps)
        .map_err(|_| "cannot verify project provider plugin")?;
    let layout: ProjectConfigReply = client
        .call_typed("project_config", ProjectConfigParams::default())
        .map_err(|_| "cannot determine project configuration layout")?;
    if !modelrelay_ops::fs_safe::safe_rel_path(&layout.file_name)
        || layout.file_name.contains(['/', '\\'])
        || layout.file_name.eq_ignore_ascii_case(".git")
    {
        return Err("unsafe project configuration path".into());
    }
    let path = workspace.join(&layout.file_name);
    let mut current = read_regular_text(&path, MAX_DOC_BYTES)?.map(|d| d.text);
    if let Some(source) = merge {
        let source = std::path::absolute(source).map_err(|e| e.to_string())?;
        check_directory_chain(source.parent().ok_or("invalid merge path")?)?;
        let doc = read_regular_text(&source, MAX_DOC_BYTES)?.ok_or("missing MCP file")?;
        let reply: ProjectConfigReply = client
            .call_typed(
                "project_config",
                ProjectConfigParams {
                    current_json: current,
                    merge_mcp_json: Some(doc.text),
                },
            )
            .map_err(|_| "provider rejected MCP merge")?;
        if reply.file_name != layout.file_name || reply.desired_json.is_none() {
            return Err("invalid project merge response".into());
        }
        current = reply.desired_json;
    }
    if mcp || !routes.is_empty() {
        let target = match (mcp, routes.is_empty()) {
            (true, true) => ConfigTarget::Mcp,
            (true, false) => ConfigTarget::All,
            _ => ConfigTarget::Provider,
        };
        let exe = install.join(format!("modelrelay{}", std::env::consts::EXE_SUFFIX));
        let reply: ApplyConfigReply = client
            .call_typed(
                "apply_config",
                ApplyConfigParams {
                    mode: ConfigMode::Install,
                    target,
                    current_json: current,
                    routes: (!routes.is_empty()).then_some(routes),
                    relay_url: Some(relay_url),
                    modelrelay_exe: Some(clean_abs_path(&exe)),
                    mcp_role: None,
                },
            )
            .map_err(|_| "provider rejected workspace configuration")?;
        current = Some(reply.desired_json);
    }
    if let Some(text) = current {
        let tmp = workspace.join(".bench-config.tmp");
        stage_file(&tmp, text.as_bytes())?;
        fs::rename(tmp, path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn verify_directories(state: &StagedAgenticRun) -> Result<(), String> {
    for (dir, id) in [
        (&state.workspace_dir, state.workspace_id),
        (&state.permit_dir, state.permit_id),
    ] {
        if !check_directory_chain(dir)? || open_project_identity(dir)?.0 != id {
            return Err("staged directory missing or replaced".into());
        }
    }
    Ok(())
}

fn diagnostics_path(line: &str) -> Result<&Path, String> {
    line.match_indices(' ')
        .map(|(i, _)| Path::new(&line[i + 1..]))
        .find(|p| p.is_absolute())
        .ok_or_else(|| "missing diagnostic path".into())
}

async fn wait_for_phase(
    id: &str,
    mut status: control::Status,
    phase: &str,
) -> Result<control::Status, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !status.diagnostics.starts_with(phase) {
        if Instant::now() >= deadline
            || status.diagnostics.starts_with("failed")
            || status.diagnostics.starts_with("export_failed")
        {
            return Err("diagnostics failed or timed out".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        status = control::diagnostics(id, DiagOp::Status)
            .await
            .map_err(|_| "diagnostics unavailable")?;
    }
    Ok(status)
}

async fn export_diagnostics(
    install: &Path,
    id: &str,
    state: &StagedAgenticRun,
) -> Result<diagnostics_report::Report, String> {
    let current = verified_status(install, id).await?;
    let expected = state
        .diagnostics_path
        .as_ref()
        .ok_or("missing staged diagnostic session")?;
    if !current.diagnostics.starts_with("recording detailed ")
        || diagnostics_path(&current.diagnostics)? != expected
    {
        return Err("diagnostic session changed since staging".into());
    }
    let mut status = current;
    for (op, phase) in [(DiagOp::Stop, "stopped"), (DiagOp::Export, "exported")] {
        let next = control::diagnostics(id, op)
            .await
            .map_err(|_| "diagnostics command rejected")?;
        status = wait_for_phase(id, next, phase).await?;
    }
    let src = diagnostics_path(&status.diagnostics)?;
    if src != expected.with_extension("export.jsonl") {
        return Err("unexpected diagnostics export".into());
    }
    let dst = state.run_dir.join("diagnostics.export.jsonl");
    copy_regular(src, &dst)?;
    if status.active_preset != state.preset {
        return Err("active preset changed during benchmark".into());
    }
    diagnostics_report::analyze_file(&dst)
}

fn copy_regular(src: &Path, dst: &Path) -> Result<(), String> {
    let mut input = open_regular_file(src)?.ok_or("missing source file")?;
    let mut out = fs::File::create_new(dst).map_err(|e| e.to_string())?;
    std::io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
    Ok(())
}

fn copy_dir_safe(src: &Path, dst: &Path) -> Result<(), String> {
    check_directory_chain(src)?;
    fs::create_dir_all(dst).map_err(|e| format!("failed creating {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("failed reading {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let sp = entry.path();
        let meta = fs::symlink_metadata(&sp).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!("refusing to copy symlink {}", sp.display()));
        }
        if entry.file_name().eq_ignore_ascii_case(".git") {
            return Err("template contains git metadata".into());
        }
        let dp = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_safe(&sp, &dp)?;
        } else if meta.is_file() {
            copy_regular(&sp, &dp)?;
            fs::set_permissions(&dp, meta.permissions()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("git {:?} failed to launch: {e}", args))?;
    if !out.status.success() {
        return Err(format!(
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn git_commit_count(cwd: &Path) -> Result<u32, String> {
    let out = run_git(cwd, &["rev-list", "--count", "HEAD"])?;
    out.parse::<u32>()
        .map_err(|_| format!("unexpected git rev-list output `{out}`"))
}

fn git_is_clean(cwd: &Path) -> Result<bool, String> {
    let out = run_git(cwd, &["status", "--porcelain"])?;
    Ok(out.trim().is_empty())
}

fn git_worktree_count(cwd: &Path) -> Result<usize, String> {
    let out = run_git(cwd, &["worktree", "list", "--porcelain"])?;
    Ok(out.lines().filter(|l| l.starts_with("worktree ")).count())
}

fn dir_is_empty(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|mut rd| rd.next().is_none())
        .unwrap_or(false)
}

fn read_batch_state(workspace: &Path, id: Option<&str>) -> Option<String> {
    let (root, dir) = modelrelay_mcp::store::store_dir_in(workspace).ok()?;
    if !check_directory_chain(&dir).ok()? || dir.join("pending.json").try_exists().ok()? {
        return None;
    }
    let mut files = vec![dir.join("current.json")];
    if let Some(id) = id {
        if !valid_id(id) {
            return None;
        }
        files.push(dir.join(format!("batch-{id}.json")));
    }
    for path in files {
        let Some(doc) = read_regular_text(&path, 32 * 1024 * 1024).ok()? else {
            continue;
        };
        if let Ok(state) = modelrelay_mcp::store::decode_state(&root, doc.text.as_bytes()) {
            if id.is_some_and(|i| i != state.plan.batch) {
                continue;
            }
            return Some(
                if state.closed {
                    if state.acceptance.is_some() {
                        "accepted"
                    } else {
                        "abandoned"
                    }
                } else if state.blocked {
                    "blocked"
                } else {
                    "active"
                }
                .into(),
            );
        }
        #[derive(Deserialize)]
        struct Legacy {
            state: String,
        }
        return serde_json::from_str::<Legacy>(&doc.text)
            .ok()
            .map(|v| v.state);
    }
    None
}

fn clean_abs_path(path: &Path) -> String {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let norm = canon.to_string_lossy().into_owned();
    norm.strip_prefix(r"\\?\")
        .map(ToOwned::to_owned)
        .unwrap_or(norm)
}

fn expand_check_args(args: &[String], suite_dir: &str, workspace_dir: &str) -> Vec<String> {
    args.iter()
        .map(|arg| {
            arg.replace("{{suite_dir}}", suite_dir)
                .replace("{{dest}}", workspace_dir)
        })
        .collect()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let root = std::env::temp_dir().join(unique_id());
        fs::create_dir_all(root.join("template")).unwrap();
        fs::write(root.join("prompt.md"), "work in {{dest}}").unwrap();
        fs::write(root.join("benchmark-suite.json"),r#"{"schema":1,"id":"sample","name":"Sample","template_dir":"template","prompt_file":"prompt.md","checks":[{"name":"git check","program":"git","args":["status"]}],"assertions":{"require_batch_accepted":false,"min_commits_added":0}}"#).unwrap();
        root
    }

    #[test]
    fn default_retention_depends_on_result() {
        let root = fixture();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            for fail in [false, true] {
                let staged = stage_agentic_run(
                    &root,
                    &StageOptions {
                        suite_path: root.clone(),
                        skip_relay_check: true,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
                if fail {
                    fs::write(staged.workspace_dir.join("dirty"), "change").unwrap();
                }
                let (dir, summary) = finalize_agentic_run(
                    &root,
                    staged.run_id,
                    CleanupPolicy::default(),
                    vec![],
                    false,
                )
                .await
                .unwrap();
                assert_eq!(summary.agentic.unwrap().passed, !fail);
                assert_eq!(staged.workspace_dir.exists(), fail);
                assert_eq!(staged.permit_dir.exists(), fail);
                assert!(dir.join("check-git_check.log").is_file());
            }
        });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn observes_verified_current_and_archived_batches() {
        use modelrelay_mcp::{
            contract::{Approval, Plan, State},
            engine::digest_in,
            store::open_in,
        };
        let root = fixture();
        run_git(&root, &["init", "-b", "main"]).unwrap();
        let store = open_in(&root).unwrap();
        let plan = Plan {
            schema: 1,
            batch: "B1".into(),
            baseline: String::new(),
            tasks: vec![],
            protected: vec![],
        };
        let mut state = State {
            binding: digest_in(&root, &plan).unwrap(),
            plan,
            started: 1,
            cursor: 0,
            records: vec![],
            base: Default::default(),
            blocked: false,
            closed: false,
            partial_acceptance: false,
            acceptance: None,
            head: String::new(),
            head_base: None,
            amendments: vec![],
            prefer_direct: false,
        };
        for (blocked, closed, accepted, label) in [
            (false, false, false, "active"),
            (true, false, false, "blocked"),
            (false, true, false, "abandoned"),
            (false, true, true, "accepted"),
        ] {
            state.blocked = blocked;
            state.closed = closed;
            state.acceptance = accepted.then(|| Approval {
                batch: "B1".into(),
                native_settled: true,
                pending: 0,
                scope_reviewed: true,
                checks_passed: true,
                reason: "done".into(),
            });
            store.save(&state).unwrap();
            assert_eq!(read_batch_state(&root, Some("B1")).as_deref(), Some(label));
            assert_eq!(read_batch_state(&root, Some("B2")), None);
        }
        store.archive(&state).unwrap();
        let dir = store.dir.clone();
        drop(store);
        fs::remove_file(dir.join("current.json")).unwrap();
        assert_eq!(
            read_batch_state(&root, Some("B1")).as_deref(),
            Some("accepted")
        );
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn remove_disposable_dir_clears_readonly_files() {
        let root = fixture();
        let nested = root.join("git_like").join("objects");
        fs::create_dir_all(&nested).unwrap();
        let ro_file = nested.join("pack");
        fs::write(&ro_file, b"readonly").unwrap();
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();
        remove_disposable_dir_with_retry(&root).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn expands_suite_and_workspace_placeholders_in_check_args() {
        let args = vec![
            "-B".to_owned(),
            "{{suite_dir}}/oracle/verify.py".to_owned(),
            "{{dest}}".to_owned(),
        ];
        let expanded = expand_check_args(&args, "/abs/suite", "/tmp/work");
        assert_eq!(
            expanded,
            vec![
                "-B".to_owned(),
                "/abs/suite/oracle/verify.py".to_owned(),
                "/tmp/work".to_owned(),
            ]
        );
    }

    #[test]
    fn loads_all_bundled_suite_manifests_cleanly() {
        let bench_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("benchmarks");
        let cases = [
            (bench_root.join("taskboard"), "taskboard"),
            (bench_root.join("rust-wirelog"), "rust-wirelog"),
            (bench_root.join("re-binary"), "re-binary"),
            (
                bench_root
                    .join("re-binary")
                    .join("benchmark-suite-mcp.json"),
                "re-binary-mcp",
            ),
        ];
        for (path, expected_id) in cases {
            let (dir, manifest) = load_suite_manifest(&path).unwrap();
            assert_eq!(manifest.schema, 1);
            assert_eq!(manifest.id, expected_id);
            assert!(dir.join(&manifest.template_dir).is_dir());
            assert!(dir.join(&manifest.prompt_file).is_file());
        }
    }
}
