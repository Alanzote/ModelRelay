//! Thin CLI wrapper for two-layer per-project settings (`modelrelay-ops::project_settings`).
use modelrelay_mcp::store::BatchGuard;
use modelrelay_ops::project_settings::{
    self as ops, ProjectSettings, ProjectSettingsPlan, SettingsScope, WorkspaceRule,
};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

type Result<T> = std::result::Result<T, String>;

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum ScopeArg {
    Repo,
    Local,
}

impl From<ScopeArg> for SettingsScope {
    fn from(value: ScopeArg) -> Self {
        match value {
            ScopeArg::Repo => Self::Repo,
            ScopeArg::Local => Self::Local,
        }
    }
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum KindArg {
    Generated,
    Research,
}

impl KindArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Generated => "generated",
            Self::Research => "research",
        }
    }
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Inspect repository (.modelrelay/project.json), local override, and effective merged settings
    Status {
        /// Existing project root
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Add a protected path or directory to project settings
    AddProtected {
        /// Repo-relative path or directory to protect (e.g. original)
        path: String,
        /// Existing project root
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Target layer: repo (.modelrelay/project.json) or local (this machine only)
        #[arg(long, value_enum, default_value = "repo")]
        scope: ScopeArg,
        /// Preview diff without writing
        #[arg(long)]
        plan_only: bool,
    },
    /// Remove a protected path from project settings
    RemoveProtected {
        /// Repo-relative path or directory to remove
        path: String,
        /// Existing project root
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Target layer: repo or local
        #[arg(long, value_enum, default_value = "repo")]
        scope: ScopeArg,
        /// Preview diff without writing
        #[arg(long)]
        plan_only: bool,
    },
    /// Add or update a per-role default workspace rule
    AddWorkspace {
        /// Repo-relative directory path (e.g. build-windows, .tools/cmake-deps/sdl3-build, _rea)
        path: String,
        /// Workspace kind
        #[arg(long, value_enum, default_value = "generated")]
        kind: KindArg,
        /// Comma-separated allowed operations (create,modify,delete)
        #[arg(long, default_value = "create,modify,delete")]
        ops: String,
        /// Comma-separated roles (developer, research, or * for all)
        #[arg(long, default_value = "developer")]
        roles: String,
        /// Existing project root
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Target layer: repo or local
        #[arg(long, value_enum, default_value = "repo")]
        scope: ScopeArg,
        /// Preview diff without writing
        #[arg(long)]
        plan_only: bool,
    },
    /// Remove a default workspace rule
    RemoveWorkspace {
        /// Repo-relative directory path to remove
        path: String,
        /// Optional kind filter (generated or research); omits removes any matching path
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
        /// Existing project root
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Target layer: repo or local
        #[arg(long, value_enum, default_value = "repo")]
        scope: ScopeArg,
        /// Preview diff without writing
        #[arg(long)]
        plan_only: bool,
    },
    /// Replace a layer's full JSON settings document from a file
    Set {
        /// JSON file containing a ProjectSettings document
        #[arg(long)]
        file: PathBuf,
        /// Existing project root
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Target layer: repo or local
        #[arg(long, value_enum, default_value = "repo")]
        scope: ScopeArg,
        /// Preview diff without writing
        #[arg(long)]
        plan_only: bool,
    },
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

fn print_batch_guard(guard: &BatchGuard) {
    match guard {
        BatchGuard::None => println!("Batch guard       no active batch"),
        BatchGuard::Closed { batch, state } => {
            println!("Batch guard       no active batch (last: {batch} {state})");
        }
        BatchGuard::Active { batch, state } => {
            println!(
                "Batch guard       WARNING: active batch {batch} ({state}) — writes blocked until closed via mr_close"
            );
        }
        BatchGuard::CorruptOrUnverified { reason } => {
            println!(
                "Batch guard       WARNING: unverified batch store ({reason}) — writes blocked"
            );
        }
    }
}

fn format_workspace(w: &WorkspaceRule) -> String {
    let roles = if w.roles.is_empty() {
        "all".to_owned()
    } else {
        w.roles.join(",")
    };
    format!(
        "{} [{} | ops: {} | roles: {}]",
        w.path,
        w.kind,
        w.ops.join(","),
        roles
    )
}

fn print_plan(plan: &ProjectSettingsPlan) {
    println!("Target scope      {}", plan.scope.as_str());
    println!("Target file       {}", plan.target_display);
    print_batch_guard(&plan.batch_guard);
    if let Some(ref cur) = plan.current_sha256 {
        println!("Current SHA-256   {cur}");
    } else {
        println!("Current SHA-256   (file does not exist yet)");
    }
    println!("Proposed SHA-256  {}", plan.proposed_sha256);
    println!("Proposal hash     {}", plan.proposal_hash);
    if !plan.changed {
        println!("No changes.");
    } else {
        for p in &plan.diff.added_protected {
            println!("  + protected     {p}");
        }
        for p in &plan.diff.removed_protected {
            println!("  - protected     {p}");
        }
        for w in &plan.diff.added_workspaces {
            println!("  + workspace     {}", format_workspace(w));
        }
        for w in &plan.diff.changed_workspaces {
            println!("  ~ workspace     {}", format_workspace(w));
        }
        for w in &plan.diff.removed_workspaces {
            println!("  - workspace     {}", format_workspace(w));
        }
        if plan.diff.other_sections_changed {
            println!("  ~ other         workflow/checks/extensions fields changed");
        }
    }
    for w in &plan.warnings {
        println!("Note: {w}");
    }
}

fn run_plan_or_apply(
    project: PathBuf,
    scope: SettingsScope,
    proposed: ProjectSettings,
    plan_only: bool,
) -> Result<()> {
    let plan = ops::plan(&project, None, scope, proposed.clone())?;
    print_plan(&plan);
    if plan_only || !plan.changed {
        return Ok(());
    }
    if plan.batch_guard.blocks_writes() {
        return Err("project settings writes are blocked while a batch is active".to_owned());
    }
    confirm_apply("Type APPLY to approve these project settings changes.")?;
    let applied = ops::apply(&project, None, scope, proposed, &plan.proposal_hash)?;
    println!("Applied {} ({})", applied.target_display, applied.sha256);
    if let Some(ref bak) = applied.backup_path {
        println!("Backup saved in {}", bak.display());
    }
    Ok(())
}

fn parse_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::Status { project, json } => {
            let loaded = ops::load(&project, None)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&loaded).map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            println!("Project           {}", loaded.project.display());
            println!(
                "Repo settings     {} ({})",
                loaded.repo_file.display(),
                if loaded.repo_present {
                    "present"
                } else {
                    "not created"
                }
            );
            if let Some(ref lfile) = loaded.local_file {
                println!(
                    "Local overrides   {} ({})",
                    lfile.display(),
                    if loaded.local_present {
                        "present"
                    } else {
                        "none"
                    }
                );
            }
            print_batch_guard(&loaded.batch_guard);
            println!(
                "Effective protected ({}):",
                loaded.effective.scope.protected.len()
            );
            for p in &loaded.effective.scope.protected {
                println!("  - {p}");
            }
            println!(
                "Effective workspaces ({}):",
                loaded.effective.scope.workspaces.len()
            );
            for w in &loaded.effective.scope.workspaces {
                println!("  - {}", format_workspace(w));
            }
            if !loaded.detected_ignored_dirs.is_empty() {
                println!(
                    "Detected ignored dirs: {}",
                    loaded.detected_ignored_dirs.join(", ")
                );
            }
            Ok(())
        }
        Action::AddProtected {
            path,
            project,
            scope,
            plan_only,
        } => {
            let scope: SettingsScope = scope.into();
            let loaded = ops::load(&project, None)?;
            let mut next = match scope {
                SettingsScope::Repo => loaded.repo,
                SettingsScope::Local => loaded.local,
            };
            next.scope.protected.push(path);
            run_plan_or_apply(project, scope, next, plan_only)
        }
        Action::RemoveProtected {
            path,
            project,
            scope,
            plan_only,
        } => {
            let scope: SettingsScope = scope.into();
            let loaded = ops::load(&project, None)?;
            let target = modelrelay_mcp::normalize_rel_path(path.trim());
            let mut next = match scope {
                SettingsScope::Repo => loaded.repo,
                SettingsScope::Local => loaded.local,
            };
            next.scope.protected.retain(|p| p != &target);
            run_plan_or_apply(project, scope, next, plan_only)
        }
        Action::AddWorkspace {
            path,
            kind,
            ops: ops_csv,
            roles: roles_csv,
            project,
            scope,
            plan_only,
        } => {
            let scope: SettingsScope = scope.into();
            let loaded = ops::load(&project, None)?;
            let mut next = match scope {
                SettingsScope::Repo => loaded.repo,
                SettingsScope::Local => loaded.local,
            };
            let norm_path = modelrelay_mcp::normalize_rel_path(path.trim());
            let kind_str = kind.as_str().to_owned();
            next.scope
                .workspaces
                .retain(|w| !(w.path == norm_path && w.kind == kind_str));
            next.scope.workspaces.push(WorkspaceRule {
                path: norm_path,
                kind: kind_str,
                ops: parse_csv(&ops_csv),
                roles: parse_csv(&roles_csv),
            });
            run_plan_or_apply(project, scope, next, plan_only)
        }
        Action::RemoveWorkspace {
            path,
            kind,
            project,
            scope,
            plan_only,
        } => {
            let scope: SettingsScope = scope.into();
            let loaded = ops::load(&project, None)?;
            let target = modelrelay_mcp::normalize_rel_path(path.trim());
            let mut next = match scope {
                SettingsScope::Repo => loaded.repo,
                SettingsScope::Local => loaded.local,
            };
            next.scope
                .workspaces
                .retain(|w| !(w.path == target && kind.is_none_or(|k| w.kind == k.as_str())));
            run_plan_or_apply(project, scope, next, plan_only)
        }
        Action::Set {
            file,
            project,
            scope,
            plan_only,
        } => {
            let bytes =
                fs::read(&file).map_err(|e| format!("cannot read '{}': {e}", file.display()))?;
            let next: ProjectSettings = serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid project settings JSON: {e}"))?;
            run_plan_or_apply(project, scope.into(), next, plan_only)
        }
    }
}
