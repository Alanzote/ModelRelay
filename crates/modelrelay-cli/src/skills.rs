//! Thin CLI wrapper for project-local skill management (`modelrelay-ops::skills`).
use modelrelay_mcp::store::BatchGuard;
use modelrelay_ops::skills as ops;
use std::{
    io::{self, Write},
    path::PathBuf,
};

type Result<T> = std::result::Result<T, String>;

#[derive(clap::Args)]
pub struct Project {
    /// Existing project root
    #[arg(default_value = ".")]
    project: PathBuf,
    /// Enabled skill binding plugin ID (recorded in receipt; e.g. t3-code)
    #[arg(long)]
    binding: Option<String>,
    /// Enabled provider plugin ID supplying skill target layout (defaults to sole enabled provider)
    #[arg(long)]
    provider: Option<String>,
    /// Override plugin directory (defaults to `<modelrelay-dir>/plugins`)
    #[arg(long)]
    plugins_dir: Option<PathBuf>,
}

impl Project {
    fn to_ops(&self) -> ops::Options {
        ops::Options {
            project: self.project.clone(),
            binding: self.binding.clone(),
            provider: self.provider.clone(),
            plugins_dir: self.plugins_dir.clone(),
            installation_dir: None,
        }
    }
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview installation or upgrade without writing
    Plan(Project),
    /// Compare installed skills to the receipt and available release
    Status(Project),
    /// Install into an empty set of role paths
    Install(Project),
    /// Upgrade an unchanged owned installation to the selected binding and release
    Update(Project),
    /// Remove unchanged owned skills
    Uninstall(Project),
    /// Undo the latest approved change
    Rollback(Project),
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

fn print_installed(version: Option<&str>, binding: Option<&str>, manifest: Option<&str>) {
    match (version, binding, manifest) {
        (Some(v), Some(b), Some(m)) => println!("Installed {v} ({b})  {m}"),
        _ => println!("No managed skills installed."),
    }
}

fn print_batch_guard(guard: &BatchGuard) {
    match guard {
        BatchGuard::None => (),
        BatchGuard::Closed { batch, state } => {
            println!("Batch guard       no active batch (last: {batch} {state})");
        }
        BatchGuard::Active { batch, state } => {
            println!(
                "Batch guard       WARNING: active batch {batch} ({state}) — skill writes blocked until closed via mr_close"
            );
        }
        BatchGuard::CorruptOrUnverified { reason } => {
            println!(
                "Batch guard       WARNING: unverified or corrupt agent-v3 store ({reason}) — skill writes blocked"
            );
        }
    }
}

pub fn run(action: Action) -> Result<()> {
    let (ops_action, arg) = match &action {
        Action::Plan(p) => (ops::Action::Plan, p),
        Action::Status(p) => (ops::Action::Status, p),
        Action::Install(p) => (ops::Action::Install, p),
        Action::Update(p) => (ops::Action::Update, p),
        Action::Uninstall(p) => (ops::Action::Uninstall, p),
        Action::Rollback(p) => (ops::Action::Rollback, p),
    };

    let prepared = ops::prepare(ops_action, &arg.to_ops())?;
    let preview = &prepared.preview;
    println!("Skills directory  {}", preview.skills_dir_path.display());
    if let (Some(binding), Some(manifest)) = (
        preview.available_binding.as_deref(),
        preview.available_manifest.as_deref(),
    ) {
        println!(
            "Available release {} ({})  {}",
            preview.available_version, binding, manifest
        );
    }
    print_batch_guard(&preview.batch_guard);

    for row in &preview.targets {
        println!(
            "  {}/SKILL.md  |  {}  |  {}",
            row.role, row.status, row.change
        );
        if row.current_sha256 != row.recorded_sha256 {
            println!(
                "    Recorded  {}",
                row.recorded_sha256.as_deref().unwrap_or("missing")
            );
        }
        if let Some(ref cur) = row.current_sha256 {
            println!("    Current   {cur}");
        }
        if row.current_sha256 != row.proposed_sha256
            && let Some(ref next) = row.proposed_sha256
        {
            println!("    Proposed  {next}");
        }
    }
    print_installed(
        preview.installed_version.as_deref(),
        preview.installed_binding.as_deref(),
        preview.installed_manifest.as_deref(),
    );

    if matches!(ops_action, ops::Action::Plan | ops::Action::Status) {
        match (
            preview.installed_manifest.as_deref(),
            preview.available_manifest.as_deref(),
        ) {
            (Some(inst), Some(avail)) if inst == avail => {
                println!("All three skills match the current release.")
            }
            (Some(_), Some(_)) => {
                println!("Use modelrelay skills update --binding <NAME> to upgrade this project.")
            }
            (Some(_), None) => println!("Managed skills match the recorded receipt."),
            (None, _) => {
                println!("Use modelrelay skills install --binding <NAME> to add these skills.")
            }
        }
        return Ok(());
    }

    if prepared.is_noop() {
        println!("No-op. No changes required.");
        return Ok(());
    }

    confirm_apply(
        "Type APPLY to approve these changes and confirm exclusive access to an idle project with no active batch.",
    )?;
    let committed = ops::commit(prepared)?;
    println!(
        "Applied transaction {}. Receipt saved in {}",
        committed.transaction,
        committed.state_dir.display()
    );
    print_installed(
        committed.installed_version.as_deref(),
        committed.installed_binding.as_deref(),
        committed.installed_manifest.as_deref(),
    );
    if committed.has_installed_skills {
        println!(
            "Before new work, reload the installed Architect skill in an idle project. Start a fresh conversation if the catalog is stale."
        );
    }
    Ok(())
}
