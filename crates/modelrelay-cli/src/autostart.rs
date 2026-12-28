//! Thin CLI wrapper for platform-agnostic per-user login companion management (`modelrelay-ops::autostart`).
use modelrelay_ops::autostart::{
    self as ops, AutostartPreview, AutostartStatusKind, OsApprovalState,
};
use std::io::{self, Write};

type Result<T> = std::result::Result<T, String>;

#[derive(clap::Args, Clone, Debug)]
pub struct SpecArgs {
    /// Also start the background relay daemon on sign-in (never auto-loads a model)
    #[arg(long)]
    pub start_relay: bool,
    /// Pin explicit listener port (defaults to config/ui.json or 1236)
    #[arg(long, value_parser = crate::cli::parse_port)]
    pub port: Option<u16>,
    /// Optional start delay in seconds (0-300; requires --start-relay)
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u16).range(0..=300))]
    pub delay: u16,
}

impl SpecArgs {
    fn to_ops(&self) -> ops::Options {
        ops::Options {
            start_relay: self.start_relay,
            port: self.port,
            delay_secs: self.delay,
            installation_dir: None,
            companion_exe: None,
        }
    }
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview login companion changes without modifying OS startup settings
    Plan(SpecArgs),
    /// Inspect live OS login registration, Windows Startup Apps approval, and ownership receipt
    Status {
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Register the per-user login companion (refuses if an external entry already exists)
    Install(SpecArgs),
    /// Update an owned login companion entry to match the requested flags
    Update(SpecArgs),
    /// Remove an owned login companion entry (or clear a stale receipt if removed externally)
    Uninstall,
    /// Undo the latest reversible login companion transaction
    Rollback,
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

fn status_label(status: AutostartStatusKind) -> &'static str {
    match status {
        AutostartStatusKind::NotInstalled => "not installed",
        AutostartStatusKind::Installed => "installed (owned)",
        AutostartStatusKind::RemovedExternally => "removed externally (stale receipt)",
        AutostartStatusKind::ConflictExternal => "conflict (external or modified entry)",
        AutostartStatusKind::UnsupportedPlatform => "unsupported on this OS",
    }
}

fn approval_label(approval: OsApprovalState) -> &'static str {
    match approval {
        OsApprovalState::Enabled => "enabled",
        OsApprovalState::DisabledByOs => "disabled in Windows Startup Apps (Task Manager)",
        OsApprovalState::Unknown => "unknown",
    }
}

fn print_preview(p: &AutostartPreview, show_diff: bool) {
    println!("Login companion  {} ({})", p.target, p.platform);
    println!("  Status         {}", status_label(p.status));
    if p.status == AutostartStatusKind::Installed {
        println!("  OS approval    {}", approval_label(p.approval));
        if let Some(ref spec) = p.current_spec {
            let mode = if spec.start_relay {
                "tray + auto-start relay (no automatic model load)"
            } else {
                "tray only (zero windows, zero VRAM)"
            };
            println!("  Mode           {mode}");
            if let Some(port) = spec.port {
                println!("  Pinned port    {port}");
            }
            if spec.delay_secs > 0 {
                println!("  Start delay    {} s", spec.delay_secs);
            }
        }
        println!(
            "  Executable     {}",
            if p.target_exe_exists {
                "present"
            } else {
                "missing or unsafe"
            }
        );
    }
    if p.transaction > 0 {
        println!(
            "  Transaction    #{} (rollback available: {})",
            p.transaction, p.reversible
        );
    }
    if let Some(ref cur) = p.current_entry {
        println!("  Current entry  {cur}");
        if let Some(ref sha) = p.current_sha256 {
            println!("  Current SHA256 {sha}");
        }
    }
    if show_diff {
        match &p.proposed_entry {
            Some(prop) => {
                println!("  Proposed entry {prop}");
                if let Some(ref sha) = p.proposed_sha256 {
                    println!("  Proposed SHA256 {sha}");
                }
            }
            None => {
                println!("  Proposed entry <remove>");
            }
        }
    }
    if let Some(ref advisory) = p.advisory {
        println!("  Note           {advisory}");
    }
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::Status { json } => {
            let prep = ops::prepare(ops::Action::Status, &ops::Options::default())?;
            if json {
                let formatted = serde_json::to_string_pretty(&prep.preview)
                    .map_err(|e| format!("cannot serialize autostart status: {e}"))?;
                println!("{formatted}");
            } else {
                print_preview(&prep.preview, false);
            }
            Ok(())
        }
        Action::Plan(spec) => {
            let prep = ops::prepare(ops::Action::Plan, &spec.to_ops())?;
            print_preview(&prep.preview, true);
            if prep.is_noop() {
                println!("No changes required.");
            }
            Ok(())
        }
        Action::Install(spec) => {
            let prep = ops::prepare(ops::Action::Install, &spec.to_ops())?;
            print_preview(&prep.preview, true);
            if prep.is_noop() {
                println!("No changes required.");
                return Ok(());
            }
            confirm_apply("Type APPLY to register per-user login companion:")?;
            let res = ops::commit(prep)?;
            println!(
                "Committed login companion transaction #{} on {} (state: {}).",
                res.transaction,
                res.target,
                res.state_dir.display()
            );
            Ok(())
        }
        Action::Update(spec) => {
            let prep = ops::prepare(ops::Action::Update, &spec.to_ops())?;
            print_preview(&prep.preview, true);
            if prep.is_noop() {
                println!("No changes required.");
                return Ok(());
            }
            confirm_apply("Type APPLY to update per-user login companion:")?;
            let res = ops::commit(prep)?;
            println!(
                "Updated login companion transaction #{} on {} (state: {}).",
                res.transaction,
                res.target,
                res.state_dir.display()
            );
            Ok(())
        }
        Action::Uninstall => {
            let prep = ops::prepare(ops::Action::Uninstall, &ops::Options::default())?;
            print_preview(&prep.preview, true);
            let prompt = if prep.preview.status == AutostartStatusKind::RemovedExternally {
                "Type APPLY to clear stale local login companion receipt:"
            } else {
                "Type APPLY to remove per-user login companion:"
            };
            confirm_apply(prompt)?;
            let res = ops::commit(prep)?;
            println!(
                "Removed login companion (transaction #{} on {}).",
                res.transaction, res.target
            );
            Ok(())
        }
        Action::Rollback => {
            let prep = ops::prepare(ops::Action::Rollback, &ops::Options::default())?;
            print_preview(&prep.preview, true);
            confirm_apply("Type APPLY to roll back the latest login companion transaction:")?;
            let res = ops::commit(prep)?;
            println!(
                "Rolled back login companion (transaction #{} on {}, status: {}).",
                res.transaction,
                res.target,
                status_label(res.status)
            );
            Ok(())
        }
    }
}
