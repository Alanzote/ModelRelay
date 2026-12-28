//! Thin CLI wrapper for inert plugin inspection and pin approval/revocation (`modelrelay-ops::plugins`).
//! Never executes any plugin binary.
use modelrelay_core::plugin_host::default_plugins_dir;
use modelrelay_ops::plugins::{self as ops, DiscoveredPlugin, PluginPinStatus};
use modelrelay_plugin_sdk::manifest::{
    describe_capability, describe_plugin_kind, sort_capabilities_for_display,
};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

#[derive(clap::Args, Clone, Debug)]
pub struct CommandArgs {
    /// Override plugin directory (defaults to `<modelrelay-dir>/plugins`)
    #[arg(long, global = true)]
    pub plugins_dir: Option<PathBuf>,
    /// Print machine-readable JSON (for default `list` inspection)
    #[arg(long)]
    pub json: bool,
    #[command(subcommand)]
    pub action: Option<Action>,
}

#[derive(clap::Subcommand, Clone, Debug)]
pub enum Action {
    /// List installed and pinned plugins without executing any plugin binary
    List {
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Preview and approve (pin) a plugin's manifest and binary SHA-256 in plugins/pins.json
    #[command(alias = "pin")]
    Approve {
        /// Plugin directory ID under plugins/
        plugin: String,
    },
    /// Preview and revoke (unpin) a plugin from plugins/pins.json (leaves files on disk intact)
    #[command(alias = "unpin")]
    Revoke {
        /// Plugin ID to remove from plugins/pins.json
        plugin: String,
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

fn resolve_plugins_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir.to_path_buf());
    }
    match default_plugins_dir(None) {
        Ok(dir) => Ok(dir),
        Err(_) => {
            let exe =
                std::env::current_exe().map_err(|e| format!("cannot locate executable: {e}"))?;
            let home = exe
                .parent()
                .ok_or_else(|| "cannot locate installation directory".to_owned())?;
            Ok(home.join("plugins"))
        }
    }
}

fn status_badge(status: PluginPinStatus) -> &'static str {
    match status {
        PluginPinStatus::PinnedAndVerified => "Approved",
        PluginPinStatus::Unpinned => "Not approved",
        PluginPinStatus::HashMismatch => "Changed",
        PluginPinStatus::Missing => "Missing",
        PluginPinStatus::InvalidManifest => "Invalid",
    }
}

fn format_capabilities_line(capabilities: &[String]) -> String {
    sort_capabilities_for_display(capabilities)
        .into_iter()
        .map(|cap| {
            let info = describe_capability(cap);
            format!("{} ({cap})", info.label)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_plugin_entry(p: &DiscoveredPlugin, show_full_hashes: bool) {
    let kind_label = p
        .kind
        .as_deref()
        .or(p.pinned_kind.as_deref())
        .map(|k| describe_plugin_kind(k).label.into_owned())
        .unwrap_or_else(|| "Unknown".to_owned());
    let title = if p.display_name.as_deref().is_some_and(|n| n != p.id) {
        format!("{} ({})", p.display_title(), p.id)
    } else {
        p.id.clone()
    };
    let ver = p
        .version
        .as_deref()
        .map(|v| format!(" v{v}"))
        .unwrap_or_default();
    println!("{title}{ver}  [{kind_label}]  [{}]", status_badge(p.status));
    if let Some(ref desc) = p.description {
        println!("  {desc}");
    }
    if let Some(ref author) = p.author {
        println!("  Author:       {author}");
    }
    if let Some(ref url) = p.homepage {
        println!("  Homepage:     {url}");
    }
    if !p.capabilities.is_empty() {
        println!(
            "  Capabilities: {}",
            format_capabilities_line(&p.capabilities)
        );
    }
    if let Some(ref exe) = p.executable {
        match p.executable_sha256.as_deref() {
            Some(sha) if show_full_hashes => {
                println!("  Binary:       {exe}");
                println!("  Binary SHA:   {sha}");
            }
            Some(sha) => {
                println!(
                    "  Binary:       {exe} (sha256: {}…)",
                    &sha[..12.min(sha.len())]
                );
            }
            None => {
                println!("  Binary:       {exe}");
            }
        }
    }
    if show_full_hashes && let Some(ref msha) = p.manifest_sha256 {
        println!("  Manifest SHA: {msha}");
    }
    if let Some(ref detail) = p.detail {
        println!("  Detail:       {detail}");
    }
}

pub fn run(args: CommandArgs) -> Result<()> {
    let plugins_dir = resolve_plugins_dir(args.plugins_dir.as_deref())?;
    match args.action {
        None => run_list(&plugins_dir, args.json),
        Some(Action::List { json }) => run_list(&plugins_dir, json || args.json),
        Some(Action::Approve { plugin }) => run_approve(&plugins_dir, &plugin),
        Some(Action::Revoke { plugin }) => run_revoke(&plugins_dir, &plugin),
    }
}

fn run_list(plugins_dir: &Path, json: bool) -> Result<()> {
    let list = ops::scan_plugins(plugins_dir)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let approved = list
        .iter()
        .filter(|p| p.status == PluginPinStatus::PinnedAndVerified)
        .count();
    println!(
        "Plugins directory: {} ({} installed: {} approved)",
        plugins_dir.display(),
        list.len(),
        approved
    );
    if list.is_empty() {
        println!("No plugins found.");
        return Ok(());
    }
    for p in &list {
        println!();
        print_plugin_entry(p, false);
    }
    Ok(())
}

fn run_approve(plugins_dir: &Path, plugin_id: &str) -> Result<()> {
    let list = ops::scan_plugins(plugins_dir)?;
    let found = list
        .into_iter()
        .find(|p| p.id == plugin_id)
        .ok_or_else(|| {
            format!(
                "plugin '{plugin_id}' not found under {}",
                plugins_dir.display()
            )
        })?;

    match found.status {
        PluginPinStatus::PinnedAndVerified => {
            print_plugin_entry(&found, false);
            println!("No change: plugin '{plugin_id}' is already approved with matching digests.");
            return Ok(());
        }
        PluginPinStatus::InvalidManifest => {
            return Err(format!(
                "cannot approve '{plugin_id}': {}",
                found.detail.as_deref().unwrap_or("invalid plugin manifest")
            ));
        }
        PluginPinStatus::Missing => {
            return Err(format!(
                "cannot approve '{plugin_id}': plugin directory is missing on disk"
            ));
        }
        PluginPinStatus::Unpinned | PluginPinStatus::HashMismatch => {}
    }

    let manifest_sha = found
        .manifest_sha256
        .as_deref()
        .ok_or_else(|| "missing manifest SHA-256".to_owned())?;
    let exe_sha = found
        .executable_sha256
        .as_deref()
        .ok_or_else(|| "missing executable SHA-256".to_owned())?;

    let verb = if found.status == PluginPinStatus::HashMismatch {
        "Re-approve"
    } else {
        "Approve"
    };
    println!("{verb} plugin preview (inert — binary was not executed):");
    println!();
    print_plugin_entry(&found, true);
    if found.status == PluginPinStatus::HashMismatch {
        if let Some(ref prev_exe) = found.pinned_executable_sha256 {
            println!("  Pinned SHA:   {prev_exe}");
        }
        if let Some(ref prev_m) = found.pinned_manifest_sha256 {
            println!("  Pinned M-SHA: {prev_m}");
        }
    }
    println!();
    println!(
        "Approved plugins execute as trusted local user-level code. ModelRelay pins the manifest and binary SHA-256 hashes in plugins/pins.json and refuses to launch the plugin if either file changes."
    );
    confirm_apply("Type APPLY to record this approval in plugins/pins.json:")?;

    let entry = ops::pin_plugin_verified(plugins_dir, plugin_id, manifest_sha, exe_sha)?;
    println!(
        "Approved plugin '{}' ({}, exe {}…).",
        plugin_id,
        entry.kind,
        &entry.executable_sha256[..12.min(entry.executable_sha256.len())]
    );
    Ok(())
}

fn run_revoke(plugins_dir: &Path, plugin_id: &str) -> Result<()> {
    let list = ops::scan_plugins(plugins_dir)?;
    let found = list.into_iter().find(|p| p.id == plugin_id);

    match found {
        None => {
            println!("No change: plugin '{plugin_id}' is not pinned.");
            return Ok(());
        }
        Some(ref p) if p.pinned_manifest_sha256.is_none() => {
            println!(
                "No change: plugin '{plugin_id}' is not currently approved in plugins/pins.json."
            );
            return Ok(());
        }
        Some(ref p) => {
            println!("Revoke plugin approval preview:");
            println!();
            print_plugin_entry(p, false);
            if let Some(ref prev_exe) = p.pinned_executable_sha256 {
                println!("  Pinned SHA:   {prev_exe}");
            }
            println!();
            println!(
                "Revoking removes '{plugin_id}' from plugins/pins.json so ModelRelay will no longer launch it. Plugin files on disk are not deleted."
            );
            confirm_apply("Type APPLY to revoke this plugin's approval:")?;
        }
    }

    if ops::unpin_plugin(plugins_dir, plugin_id)? {
        println!("Revoked approval for plugin '{plugin_id}'.");
    } else {
        println!("No change: plugin '{plugin_id}' was not pinned.");
    }
    Ok(())
}
