//! Declarative end-to-end agentic benchmark suite runner (`benchmark-suite.json`, `schema: 1`).
//! Preserves native T3 Code and OpenCode behavior: zero private T3 APIs, zero second agent runtime,
//! zero mutations to real user repositories or global `~/.config/opencode/opencode.json`.
use crate::{
    client::CancelToken,
    monitor::probe_host_info,
    preflight::check_preflight,
    spec::{BENCH_SCHEMA, BenchMode, EngineMode, WorkloadSuite},
    store::{RunSummary, new_run_id, prepare_run_dir, write_summary},
};
use modelrelay_core::control::{self, Diagnostics as DiagOp};
use modelrelay_ops::{
    diagnostics_report,
    fs_safe::{check_directory_chain, digest, read_regular_text},
    provider::{
        Action as ProviderAction, Options as ProviderOptions, Target as ProviderTarget,
        commit as commit_provider, prepare as prepare_provider,
    },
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

/// Execute an agentic benchmark suite inside an isolated disposable Git workspace.
pub async fn run_agentic_suite(
    install_dir: &Path,
    opts: &AgenticRunOptions,
    cancel: CancelToken,
    finish_now: Arc<AtomicBool>,
    mut on_progress: impl FnMut(AgenticProgress),
) -> Result<(PathBuf, RunSummary), String> {
    let (suite_dir, manifest) = load_suite_manifest(&opts.suite_path)?;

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
        control::runs().ok().and_then(|v| v.into_iter().next())
    };

    let run_id = new_run_id(BenchMode::Agentic);
    let run_dir = prepare_run_dir(install_dir, opts.explicit_out.as_deref(), &run_id)?;
    let workspace_dir = run_dir.join("workspace");
    let permit_dir = run_dir.join("permits");
    fs::create_dir_all(&workspace_dir)
        .map_err(|e| format!("failed to create workspace dir: {e}"))?;
    fs::create_dir_all(&permit_dir).map_err(|e| format!("failed to create permit dir: {e}"))?;
    check_directory_chain(&workspace_dir)?;

    let template_dir = suite_dir.join(&manifest.template_dir);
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
            provider: Some("opencode".into()),
            plugins_dir: Some(plugins_dir.clone()),
            installation_dir: Some(install_dir.to_path_buf()),
        };
        if let Ok(prep) = prepare_skills(SkillsAction::Install, &s_opts) {
            let _ = commit_skills(prep);
        }
    }

    if manifest.install_local_opencode_mcp && plugins_dir.join("pins.json").is_file() {
        let p_opts = ProviderOptions {
            plugin: "opencode".into(),
            target: ProviderTarget::Mcp,
            config: Some(workspace_dir.join("opencode.json")),
            relay_url: "http://127.0.0.1:1236/v1".into(),
            mcp_role: None,
            plugins_dir: Some(plugins_dir.clone()),
            installation_dir: Some(install_dir.to_path_buf()),
            modelrelay_exe: None,
        };
        if let Ok(prep) = prepare_provider(ProviderAction::Install, &p_opts) {
            let _ = commit_provider(prep);
        }
    }

    run_git(&workspace_dir, &["add", "-A"])?;
    run_git(
        &workspace_dir,
        &["commit", "-m", "Initial agentic benchmark baseline"],
    )?;
    let base_commits = git_commit_count(&workspace_dir)?;

    let prompt_doc = read_regular_text(&suite_dir.join(&manifest.prompt_file), 256 * 1024)?
        .ok_or_else(|| "suite prompt_file not found".to_owned())?;
    let prompt_template = prompt_doc.text;
    let rendered_prompt = prompt_template
        .replace("{{dest}}", &workspace_dir.display().to_string())
        .replace("{{permit_dir}}", &permit_dir.display().to_string())
        .replace("{{version}}", modelrelay_core::version::VERSION);

    if let Some(rid) = &active_run_id {
        let _ = control::diagnostics(rid, DiagOp::Detailed).await;
    }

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
    let created_unix_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut failures = Vec::new();
    let batch_store_file = batch_current_json_path(&workspace_dir);

    match opts.driver {
        AgenticDriver::Guided => {
            let deadline = started + Duration::from_secs(opts.timeout_s.max(10));
            loop {
                if cancel.is_cancelled() || finish_now.load(Ordering::Relaxed) {
                    break;
                }
                let state = read_batch_state(&batch_store_file);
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
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("failed to spawn `{bin}` for agentic run: {e}"))?;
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

    let duration_s = round2(started.elapsed().as_secs_f64());

    // Seal & analyze diagnostics if relay was active.
    let diag_report = if let Some(rid) = &active_run_id {
        let _ = control::diagnostics(rid, DiagOp::Stop).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = control::diagnostics(rid, DiagOp::Export).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        control::diagnostics(rid, DiagOp::Status)
            .await
            .ok()
            .and_then(|s| extract_export_path(&s.diagnostics))
            .and_then(|p| diagnostics_report::analyze_file(&p).ok())
    } else {
        None
    };

    // Run independent verification checks inside the staged disposable workspace.
    // Supports `{{suite_dir}}` and `{{dest}}` placeholders in `args` so suites can
    // invoke hidden oracle verifiers stored outside `template/`.
    let abs_suite_dir = clean_abs_path(&suite_dir);
    let abs_workspace_dir = clean_abs_path(&workspace_dir);
    let mut check_outcomes = Vec::new();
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
        let outcome = match cmd.status() {
            Ok(st) => CheckOutcome {
                name: chk.name.clone(),
                passed: st.success(),
                exit_code: st.code(),
                duration_s: round2(c_start.elapsed().as_secs_f64()),
            },
            Err(_) => CheckOutcome {
                name: chk.name.clone(),
                passed: false,
                exit_code: None,
                duration_s: round2(c_start.elapsed().as_secs_f64()),
            },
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
    let batch_state = read_batch_state(&batch_store_file);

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

    let passed = !cancel.is_cancelled() && failures.is_empty();
    let agentic = AgenticSummary {
        suite_id: manifest.id.clone(),
        suite_name: manifest.name.clone(),
        driver: opts.driver,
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

    let plan_hash = digest(
        serde_json::to_string(&manifest)
            .unwrap_or_default()
            .as_bytes(),
    )?;
    let summary = RunSummary {
        schema: BENCH_SCHEMA,
        run_id: run_id.clone(),
        relay_version: modelrelay_core::version::BUILD_VERSION.to_owned(),
        created_unix_s,
        mode: BenchMode::Agentic,
        engine: EngineMode::BackendLifecycle,
        suite: WorkloadSuite::Single,
        plan_sha256: plan_hash,
        completed: !cancel.is_cancelled(),
        cancelled: cancel.is_cancelled(),
        duration_s,
        host: probe_host_info(0),
        candidates: Vec::new(),
        agentic: Some(agentic),
    };
    write_summary(&run_dir, &summary)?;

    if !opts.keep_workspace {
        let _ = fs::remove_dir_all(&workspace_dir);
        let _ = fs::remove_dir_all(&permit_dir);
    }

    Ok((run_dir, summary))
}

fn copy_dir_safe(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed creating {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("failed reading {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let sp = entry.path();
        let meta = fs::symlink_metadata(&sp).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!("refusing to copy symlink {}", sp.display()));
        }
        let dp = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_safe(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp).map_err(|e| format!("failed copying {}: {e}", sp.display()))?;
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
        .unwrap_or(true)
}

fn batch_current_json_path(workspace_dir: &Path) -> PathBuf {
    let canon = fs::canonicalize(workspace_dir).unwrap_or_else(|_| workspace_dir.to_path_buf());
    let mut norm = canon.to_string_lossy().into_owned();
    if let Some(stripped) = norm.strip_prefix(r"\\?\") {
        norm = stripped.to_owned();
    }
    #[cfg(windows)]
    let norm = norm.to_ascii_lowercase();
    let key = digest(norm.as_bytes()).unwrap_or_default();
    let home = std::env::var_os("MODELRELAY_AGENT_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .or_else(|| std::env::var_os("XDG_DATA_HOME"))
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("ModelRelay")
                .join("batches")
        });
    home.join(key).join("current.json")
}

fn read_batch_state(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.get("state")
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
}

fn extract_export_path(status_line: &str) -> Option<PathBuf> {
    let token = status_line.split_whitespace().last()?;
    let p = PathBuf::from(token);
    p.is_file().then_some(p)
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
