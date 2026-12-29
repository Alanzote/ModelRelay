//! Thin CLI wrapper for consent-gated GitHub Release updates (`modelrelay-ops::update`).
use modelrelay_core::UpdateChannel;
use modelrelay_ops::update::{
    self as ops, ApplyHelperArgs, RollbackPlan, UpdateAvailability, UpdateCheckResult,
    UpdateOptions, UpdatePlan, UpdateStatus,
};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelArg {
    Stable,
    Prerelease,
}

impl From<ChannelArg> for UpdateChannel {
    fn from(c: ChannelArg) -> Self {
        match c {
            ChannelArg::Stable => Self::Stable,
            ChannelArg::Prerelease => Self::Prerelease,
        }
    }
}

#[derive(clap::Args, Clone, Debug)]
pub struct ApplyHelperCliArgs {
    #[arg(long)]
    pub tx: u64,
    #[arg(long)]
    pub wait_pid: u32,
    #[arg(long)]
    pub install_dir: PathBuf,
    #[arg(long, default_value_t = 1236, value_parser = crate::cli::parse_port)]
    pub port: u16,
    #[arg(long)]
    pub relaunch_tray: bool,
    #[arg(long)]
    pub relaunch_relay: bool,
    #[arg(long)]
    pub rollback: bool,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Inspect installed version, update policy, receipt state, and rollback availability (offline)
    Status {
        /// Target ModelRelay installation directory (defaults to executable directory)
        #[arg(long)]
        install_dir: Option<PathBuf>,
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Check GitHub Releases for a signed newer release without downloading archives
    Check {
        /// Override release channel from config/pins.json
        #[arg(long, value_enum)]
        channel: Option<ChannelArg>,
        /// Target ModelRelay installation directory (defaults to executable directory)
        #[arg(long)]
        install_dir: Option<PathBuf>,
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Preview the full update transaction (component diffs, pin reconciliation, and safety guards)
    Plan {
        /// Override release channel from config/pins.json
        #[arg(long, value_enum)]
        channel: Option<ChannelArg>,
        /// Allow installing an older signed release (anti-rollback override)
        #[arg(long)]
        allow_downgrade: bool,
        /// Override refusal when tracked binaries or plugins drifted locally
        #[arg(long)]
        force_drift: bool,
        /// Target ModelRelay installation directory (defaults to executable directory)
        #[arg(long)]
        install_dir: Option<PathBuf>,
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Download, verify, and apply a signed release update (requires typing APPLY unless --yes)
    Apply {
        /// Override release channel from config/pins.json
        #[arg(long, value_enum)]
        channel: Option<ChannelArg>,
        /// Allow installing an older signed release (anti-rollback override)
        #[arg(long)]
        allow_downgrade: bool,
        /// Override refusal when tracked binaries or plugins drifted locally
        #[arg(long)]
        force_drift: bool,
        /// Confirm non-interactively without typing APPLY
        #[arg(long)]
        yes: bool,
        /// Target ModelRelay installation directory (defaults to executable directory)
        #[arg(long)]
        install_dir: Option<PathBuf>,
    },
    /// Roll back the latest reversible update from update-state/backups/
    Rollback {
        /// Confirm non-interactively without typing APPLY
        #[arg(long)]
        yes: bool,
        /// Target ModelRelay installation directory (defaults to executable directory)
        #[arg(long)]
        install_dir: Option<PathBuf>,
    },
}

fn resolve_install_dir(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir);
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate executable: {e}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot determine installation directory".to_owned())
}

fn confirm_apply(prompt: &str) -> Result<()> {
    println!("{prompt}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    let trimmed = answer.trim_end_matches(['\r', '\n']);
    if trimmed.strip_prefix('\u{feff}').unwrap_or(trimmed) != "APPLY" {
        return Err("confirmation declined".to_owned());
    }
    Ok(())
}

fn availability_label(a: UpdateAvailability) -> &'static str {
    match a {
        UpdateAvailability::UpToDate => "up to date",
        UpdateAvailability::UpdateAvailable => "update available",
        UpdateAvailability::DevBuildSameVersion => "local dev build (same base version)",
        UpdateAvailability::DowngradeBlocked => "downgrade blocked (anti-rollback)",
        UpdateAvailability::Incompatible => "incompatible release",
    }
}

fn print_status(st: &UpdateStatus) {
    println!(
        "ModelRelay       v{} ({})",
        st.current_build_version, st.target_triple
    );
    println!("  Channel        {}", st.policy.channel.as_str());
    println!(
        "  Auto-check     {}",
        if st.policy.auto_check {
            format!("enabled (every {}h)", st.policy.check_interval_hours)
        } else {
            "disabled (manual check only)".to_owned()
        }
    );
    println!(
        "  Receipt        {}",
        if st.managed_receipt {
            format!(
                "managed (tx #{}, v{}, {} tracked plugin(s))",
                st.transaction,
                st.receipt_version.as_deref().unwrap_or("?"),
                st.tracked_plugins.len()
            )
        } else {
            "unadopted (will adopt on first consented update)".to_owned()
        }
    );
    println!(
        "  Rollback       {}",
        st.rollback_target_version
            .as_deref()
            .map(|v| format!("available -> {v}"))
            .unwrap_or_else(|| "none".to_owned())
    );
    println!("  Trusted keys   {}", st.trusted_keys_configured);
    if let Some(ref lock) = st.pending_lock {
        println!(
            "  PENDING LOCK   tx #{} (target {}){}",
            lock.transaction,
            lock.target_version,
            lock.error
                .as_deref()
                .map(|e| format!(" — {e}"))
                .unwrap_or_default()
        );
    }
    if let Some(ref ver) = st.last_verified_version {
        println!("  Last checked   v{ver}");
    }
    if let Some(ref err) = st.last_error {
        println!("  Last error     {err}");
    }
}

fn print_check(c: &UpdateCheckResult) {
    println!(
        "Update check     {} ({})",
        availability_label(c.availability),
        c.channel.as_str()
    );
    println!("  Current        v{}", c.current_build_version);
    println!(
        "  Available      v{} ({}){}",
        c.available_version,
        c.tag,
        if c.from_etag_cache {
            " [cached ETag]"
        } else {
            ""
        }
    );
    println!("  Signed by      {}", c.signing_key_id);
    println!("  Release URL    {}", c.release_url);
    if !c.plugin_diffs.is_empty() {
        println!("  Plugins:");
        for p in &c.plugin_diffs {
            let cur = p.current_version.as_deref().unwrap_or("new");
            let tag = if p.changed { "updated" } else { "unchanged" };
            println!(
                "    - {} ({}): v{cur} -> v{} [{tag}]",
                p.id, p.kind, p.target_version
            );
        }
    }
    if !c.release_notes.trim().is_empty() {
        println!("  Release notes:");
        for line in c.release_notes.lines().take(20) {
            println!("    {line}");
        }
    }
    if let Some(ref d) = c.compatibility_detail {
        println!("  Note           {d}");
    }
}

fn print_plan(p: &UpdatePlan) {
    print_check(&p.check);
    println!("  Transaction    #{}", p.transaction);
    println!(
        "  Archive        {} ({} bytes, sha256 {}…)",
        p.archive_name,
        p.archive_size,
        &p.archive_sha256[..12.min(p.archive_sha256.len())]
    );
    println!("  Core files     {}", p.core_files.join(", "));
    if !p.pin_reconciliation.is_empty() {
        println!("  Pin updates:");
        for line in &p.pin_reconciliation {
            println!("    - {line}");
        }
    }
    if p.relay_running {
        println!(
            "  Relay          running (idle: {}, port: {})",
            p.relay_idle,
            p.relay_port
                .map(|n| n.to_string())
                .unwrap_or_else(|| "?".to_owned())
        );
    }
    for w in &p.warnings {
        println!("  WARNING        {w}");
    }
    for b in &p.blockers {
        println!("  BLOCKER        {b}");
    }
    println!(
        "  Ready          {}",
        if p.can_apply { "yes" } else { "blocked" }
    );
}

fn print_rollback_plan(p: &RollbackPlan) {
    println!("Update rollback  tx #{}", p.transaction);
    println!("  Current        v{}", p.current_version);
    println!("  Restore to     v{}", p.target_version);
    println!("  Files          {}", p.file_count);
    for b in &p.blockers {
        println!("  BLOCKER        {b}");
    }
    println!(
        "  Ready          {}",
        if p.can_rollback { "yes" } else { "blocked" }
    );
}

pub fn doctor_summary(install_dir: &Path) -> String {
    match ops::status(install_dir) {
        Ok(st) => {
            if let Some(lock) = st.pending_lock {
                format!(
                    "PENDING LOCK (tx #{}, target {})",
                    lock.transaction, lock.target_version
                )
            } else {
                let mode = if st.policy.auto_check {
                    format!(
                        "{}, auto-check {}h",
                        st.policy.channel.as_str(),
                        st.policy.check_interval_hours
                    )
                } else {
                    format!("{}, manual check", st.policy.channel.as_str())
                };
                let rb = st
                    .rollback_target_version
                    .as_deref()
                    .map(|v| format!(" (rollback -> {v})"))
                    .unwrap_or_default();
                format!("v{} ({mode}){rb}", st.current_build_version)
            }
        }
        Err(e) => format!("error ({e})"),
    }
}

pub fn run(action: Action) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start async runtime: {e}"))?;

    match action {
        Action::Status { install_dir, json } => {
            let dir = resolve_install_dir(install_dir)?;
            let _ = ops::run_deferred_cleanup(&dir);
            let st = ops::status(&dir)?;
            let advisories = ops::check_downstream_advisories(&dir);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&st).map_err(|e| e.to_string())?
                );
            } else {
                print_status(&st);
                if !advisories.is_empty() {
                    if !advisories.outdated_providers.is_empty() {
                        println!(
                            "  Advisory       provider update available for: {} (run 'modelrelay provider update <id>')",
                            advisories.outdated_providers.join(", ")
                        );
                    }
                    if !advisories.outdated_projects.is_empty() {
                        println!(
                            "  Advisory       {} managed project(s) have outdated skills (run 'modelrelay skills update <project>')",
                            advisories.outdated_projects.len()
                        );
                    }
                }
            }
            Ok(())
        }
        Action::Check {
            channel,
            install_dir,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let _ = ops::run_deferred_cleanup(&dir);
            let opts = UpdateOptions {
                channel: channel.map(Into::into),
                ..Default::default()
            };
            let res = ops::check(&dir, opts)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?
                );
            } else {
                print_check(&res);
            }
            Ok(())
        }
        Action::Plan {
            channel,
            allow_downgrade,
            force_drift,
            install_dir,
            json,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let _ = ops::run_deferred_cleanup(&dir);
            let opts = UpdateOptions {
                channel: channel.map(Into::into),
                allow_downgrade,
                force_drift,
            };
            let prepared = rt.block_on(ops::plan(&dir, opts))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&prepared.plan).map_err(|e| e.to_string())?
                );
            } else {
                print_plan(&prepared.plan);
            }
            Ok(())
        }
        Action::Apply {
            channel,
            allow_downgrade,
            force_drift,
            yes,
            install_dir,
        } => {
            let dir = resolve_install_dir(install_dir)?;
            let _ = ops::run_deferred_cleanup(&dir);
            let opts = UpdateOptions {
                channel: channel.map(Into::into),
                allow_downgrade,
                force_drift,
            };
            let prepared = rt.block_on(ops::plan(&dir, opts))?;
            print_plan(&prepared.plan);
            if !prepared.plan.can_apply {
                return Err(prepared.plan.blockers.join("; "));
            }
            if !yes {
                confirm_apply(&format!(
                    "\nType APPLY to download and install ModelRelay v{}:",
                    prepared.plan.check.available_version
                ))?;
            }
            let handoff =
                rt.block_on(ops::stage_and_handoff_apply(&dir, prepared, false, |p| {
                    eprintln!("[update] {}", p.message);
                }))?;
            println!(
                "Update tx #{} (v{}) staged and handed off to helper PID {}. Run 'modelrelay update status' in a few seconds to verify.",
                handoff.transaction, handoff.target_version, handoff.helper_pid
            );
            Ok(())
        }
        Action::Rollback { yes, install_dir } => {
            let dir = resolve_install_dir(install_dir)?;
            let _ = ops::run_deferred_cleanup(&dir);
            let plan = rt.block_on(ops::plan_rollback(&dir))?;
            print_rollback_plan(&plan);
            if !plan.can_rollback {
                return Err(plan.blockers.join("; "));
            }
            if !yes {
                confirm_apply(&format!(
                    "\nType APPLY to restore ModelRelay v{} from tx #{} backup:",
                    plan.target_version, plan.transaction
                ))?;
            }
            let handoff = rt.block_on(ops::stage_and_handoff_rollback(&dir, false, |p| {
                eprintln!("[rollback] {}", p.message);
            }))?;
            println!(
                "Rollback tx #{} (-> v{}) handed off to helper PID {}. Run 'modelrelay update status' in a few seconds to verify.",
                handoff.transaction, handoff.target_version, handoff.helper_pid
            );
            Ok(())
        }
    }
}

pub fn run_apply_helper(args: ApplyHelperCliArgs) -> Result<()> {
    ops::swap::execute_apply_helper(&ApplyHelperArgs {
        tx_id: args.tx,
        wait_pid: args.wait_pid,
        install_dir: args.install_dir,
        relaunch_tray: args.relaunch_tray,
        relaunch_relay: args.relaunch_relay,
        relay_port: args.port,
        rollback: args.rollback,
    })
}
