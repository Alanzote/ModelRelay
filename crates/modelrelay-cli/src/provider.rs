//! Thin CLI wrapper for capability-routed provider & MCP integration management (`modelrelay-ops`).
use modelrelay_ops::provider as ops;
use modelrelay_plugin_sdk::provider::McpDeliveryMode;
use std::{
    io::{self, Write},
    path::PathBuf,
};

type Result<T> = std::result::Result<T, String>;

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Provider,
    Mcp,
    All,
}

impl From<Target> for ops::Target {
    fn from(value: Target) -> Self {
        match value {
            Target::Provider => Self::Provider,
            Target::Mcp => Self::Mcp,
            Target::All => Self::All,
        }
    }
}

#[derive(clap::Args)]
pub struct Options {
    /// Enabled integration plugin ID from plugins/pins.json
    pub plugin: String,
    /// Configuration scope to manage
    #[arg(long, value_enum, default_value = "all")]
    pub target: Target,
    /// Explicit target configuration file path (defaults to plugin-reported location)
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Loopback relay base URL for provider entries
    #[arg(long, default_value = "http://127.0.0.1:1236/v1")]
    pub relay_url: String,
    /// Optional role scope passed to `modelrelay mcp --role <ROLE>`
    #[arg(long)]
    pub mcp_role: Option<String>,
    /// Override plugin directory (defaults to `<modelrelay-dir>/plugins`)
    #[arg(long)]
    pub plugins_dir: Option<PathBuf>,
}

impl Options {
    fn to_ops(&self) -> ops::Options {
        ops::Options {
            plugin: self.plugin.clone(),
            target: self.target.into(),
            config: self.config.clone(),
            relay_url: self.relay_url.clone(),
            mcp_role: self.mcp_role.clone(),
            plugins_dir: self.plugins_dir.clone(),
            installation_dir: None,
            modelrelay_exe: None,
        }
    }
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview provider/MCP configuration changes without writing
    Plan(Options),
    /// Compare live configuration file against the ownership receipt
    Status(Options),
    /// Install provider/MCP entries without adopting pre-existing ModelRelay keys
    Install(Options),
    /// Update an unchanged owned configuration file
    Update(Options),
    /// Remove ModelRelay entries from an unchanged owned configuration file
    Uninstall(Options),
    /// Undo the latest approved provider configuration transaction
    Rollback(Options),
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

pub fn run(action: Action) -> Result<()> {
    let (ops_action, opts) = match &action {
        Action::Plan(o) => (ops::Action::Plan, o),
        Action::Status(o) => (ops::Action::Status, o),
        Action::Install(o) => (ops::Action::Install, o),
        Action::Update(o) => (ops::Action::Update, o),
        Action::Uninstall(o) => (ops::Action::Uninstall, o),
        Action::Rollback(o) => (ops::Action::Rollback, o),
    };

    let prepared = ops::prepare(ops_action, &opts.to_ops())?;
    let preview = &prepared.preview;
    println!("Provider plugin  {} ({})", preview.plugin, preview.kind);

    if let Some(ref advisory) = preview.duplicate_mcp_advisory {
        println!("  Advisory      {}", advisory.message);
    }

    match &preview.delivery {
        ops::IntegrationDelivery::GuidedManual(McpDeliveryMode::GuidedManual {
            title,
            steps,
            command_args,
            snippet_json,
            cli_command,
            verify_hint,
        }) => {
            println!("Delivery mode    guided_manual (read-only; no files modified)");
            println!("Title            {title}");
            println!("Command          {}", command_args.join(" "));
            if let Some(cli_cmd) = cli_command {
                println!("CLI command      {cli_cmd}");
            }
            for (idx, step) in steps.iter().enumerate() {
                println!("  Step {}         {step}", idx + 1);
            }
            if let Some(snippet) = snippet_json {
                println!("Snippet:\n{snippet}");
            }
            if let Some(hint) = verify_hint {
                println!("Verify           {hint}");
            }
            return Ok(());
        }
        ops::IntegrationDelivery::GuidedManual(McpDeliveryMode::ManagedFile { .. }) => {
            return Err("unexpected delivery payload".to_owned());
        }
        ops::IntegrationDelivery::ManagedFile {
            config_path,
            owned,
            transaction,
            managed_keys,
            routes,
            current_sha256,
            proposed_sha256,
            ..
        } => {
            println!("Config target    {}", config_path.display());
            if ops_action == ops::Action::Status {
                println!(
                    "  State     {}",
                    if *owned { "managed" } else { "unmanaged" }
                );
                println!(
                    "  Current   {}",
                    current_sha256.as_deref().unwrap_or("missing")
                );
                println!("  Tx        {transaction}");
                return Ok(());
            }
            for route in routes {
                println!(
                    "  Route {}  context={} input={} output={}",
                    route.id,
                    route.context,
                    route
                        .input_limit
                        .map_or_else(|| "unset".to_owned(), |n| n.to_string()),
                    route.output_cap
                );
            }
            println!("  Managed keys  {}", managed_keys.join(", "));
            println!(
                "  Current       {}",
                current_sha256.as_deref().unwrap_or("missing")
            );
            println!(
                "  Proposed      {}",
                proposed_sha256.as_deref().unwrap_or("remove")
            );
        }
    }

    if ops_action == ops::Action::Plan {
        return Ok(());
    }
    if prepared.is_noop() {
        println!("No-op. No changes required.");
        return Ok(());
    }

    confirm_apply("Type APPLY to approve these provider configuration changes.")?;
    let committed = ops::commit(prepared)?;
    println!(
        "Applied transaction {}. Receipt saved in {}",
        committed.transaction,
        committed.state_dir.display()
    );
    Ok(())
}
