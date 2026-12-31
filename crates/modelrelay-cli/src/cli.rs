use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "modelrelay",
    version = modelrelay_core::version::BUILD_VERSION,
    bin_name = "modelrelay",
    about = "ModelRelay - local Windows proxy",
    after_long_help = r"Examples:
  modelrelay doctor
  modelrelay tray
  modelrelay start
  modelrelay status
  modelrelay watch
  modelrelay stop

Use the same executable for status and stop.
With multiple runs, use modelrelay stop --run ID.
Ctrl+C closes watch or stops foreground simulation and qualification.
Use modelrelay help COMMAND for details."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

pub(crate) fn parse_port(value: &str) -> Result<u16, &'static str> {
    if value.bytes().all(|b| b.is_ascii_digit())
        && let Ok(port) = value.parse()
    {
        return Ok(port);
    }
    Err("expected a decimal port from 0 to 65535")
}

#[derive(clap::ValueEnum, Clone, Copy)]
pub enum Level {
    Standard,
    Detailed,
}

#[derive(clap::ValueEnum, Clone, Copy)]
pub enum LogLevelArg {
    Debug,
    Info,
    Warn,
    Error,
}

impl From<LogLevelArg> for modelrelay_core::logging::LogLevel {
    fn from(value: LogLevelArg) -> Self {
        match value {
            LogLevelArg::Debug => Self::Debug,
            LogLevelArg::Info => Self::Info,
            LogLevelArg::Warn => Self::Warn,
            LogLevelArg::Error => Self::Error,
        }
    }
}

#[derive(Subcommand)]
pub enum DiagnosticAction {
    /// Begin local capture. Detailed adds hardware sampling during active work.
    Start {
        #[arg(value_enum, default_value = "standard")]
        level: Level,
    },
    /// Read capture status and local output location
    Status,
    /// End capture without stopping the relay
    Stop,
    /// Request local export and check status for completion
    Export,
    /// Summarize an exported or sealed diagnostics JSONL file offline
    Report {
        /// Path to a diagnostics JSONL file (e.g. session-0.export.jsonl)
        file: PathBuf,
    },
}

#[derive(clap::ValueEnum, Clone, Copy)]
pub enum McpRole {
    Architect,
    Coordinator,
    Developer,
}

impl From<McpRole> for modelrelay_mcp::mcp::RoleScope {
    fn from(role: McpRole) -> Self {
        match role {
            McpRole::Architect => Self::Architect,
            McpRole::Coordinator => Self::Coordinator,
            McpRole::Developer => Self::Developer,
        }
    }
}

#[derive(Subcommand)]
pub enum Command {
    /// Inspect structured operator JSONL logs under logs/ (read-only)
    Logs {
        /// Number of most recent matching entries to show (max 2000)
        #[arg(long, default_value_t = 50)]
        tail: usize,
        /// Minimum log severity level to include
        #[arg(long, value_enum)]
        level: Option<LogLevelArg>,
        /// Filter by component name (e.g. operator, scheduler, control, panic)
        #[arg(long)]
        component: Option<String>,
        /// Filter by operator run ID
        #[arg(long, value_name = "ID")]
        run: Option<String>,
        /// Explicit JSONL log file path (defaults to newest logs/operator-*.jsonl)
        #[arg(long)]
        file: Option<PathBuf>,
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Manage opt-in local performance diagnostics on a running relay or report a saved capture
    Diagnostics {
        #[command(subcommand)]
        action: DiagnosticAction,
        #[arg(long, global = true, value_name = "ID")]
        run: Option<String>,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Hardware-agnostic engine, profile, runtime, and agentic benchmarks
    #[command(
        alias = "bench",
        after_long_help = r"Examples:
  modelrelay benchmark discover
  modelrelay benchmark verify
  modelrelay benchmark sweep --engine raw --context 131072,196608 --slots 2 --run
  modelrelay benchmark prefill --run
  modelrelay benchmark switch --profiles architect,developer --run
  modelrelay benchmark agentic --suite benchmarks/taskboard --driver t3-guided --run
  modelrelay benchmark compare baseline-a run-b --fail-on-regression 5
  modelrelay benchmark promote run-b --profile developer

Live benchmark commands preview the plan by default; pass --run to execute.
Promote previews config diffs and requires typing APPLY to confirm."
    )]
    Benchmark {
        #[command(subcommand)]
        action: Box<crate::benchmark::Action>,
    },
    /// Run the typed MCP JSON-RPC 2.0 stdio server (`mr_status`, `mr_plan`, `mr_activate_wave`, `mr_submit`, `mr_settle`, `mr_review`, `mr_close`)
    Mcp {
        /// Optional role filter restricting exposed and permitted MCP tools
        #[arg(long, value_enum)]
        role: Option<McpRole>,
        /// Loopback relay status URL (fails closed to capacity 1 if unreachable)
        #[arg(long)]
        relay_url: Option<String>,
    },
    /// List, switch or persist pinned route presets
    Preset(crate::preset::Args),
    /// Manage external provider and MCP configuration files via pinned integration plugins
    #[command(alias = "integration")]
    Provider {
        #[command(subcommand)]
        action: crate::provider::Action,
    },
    /// Inspect installed plugins and approve or revoke plugin pins without executing binaries
    #[command(
        alias = "plugin",
        after_long_help = r"Examples:
  modelrelay plugins
  modelrelay plugins list --json
  modelrelay plugins approve lmstudio
  modelrelay plugins revoke lmstudio

Listing and previews are strictly inert (no plugin binary is ever executed).
Approve and revoke require typing APPLY to update plugins/pins.json."
    )]
    Plugins(crate::plugins::CommandArgs),
    /// Manage optional per-user login companion startup (reversible, no admin elevation)
    #[command(
        alias = "startup",
        after_long_help = r"Examples:
  modelrelay autostart status
  modelrelay autostart plan
  modelrelay autostart install
  modelrelay autostart update --start-relay --delay 5
  modelrelay autostart rollback
  modelrelay autostart uninstall

By default, login startup opens only the sleeping tray companion (zero windows, zero VRAM, no automatic model load).
Review the preview and type APPLY to confirm changes."
    )]
    Autostart {
        #[command(subcommand)]
        action: crate::autostart::Action,
    },
    /// Check, plan, apply, or roll back signed GitHub Release updates (consent-gated)
    #[command(after_long_help = r"Examples:
  modelrelay update status
  modelrelay update check
  modelrelay update plan
  modelrelay update apply
  modelrelay update rollback

Update checks are manual by default (zero background network calls unless opted in).
Review the plan/diff and type APPLY to download and install verified updates.")]
    Update {
        #[command(subcommand)]
        action: crate::update::Action,
    },
    /// Open the Windows notification icon without starting a relay
    #[command(
        after_help = "Click the M icon to inspect or control the relay. Start, Stop and Restart act immediately. Start requires an idle, empty backend and exclusive use throughout the run. Stop drains requests and may unload the owned model. Restart reuses the current port. Quit tray leaves the relay running."
    )]
    Tray {
        /// Listener port for future starts (0 chooses an available port)
        #[arg(long, default_value = "1236", value_parser = parse_port)]
        port: u16,
    },
    /// Manage project-local role skills using pinned provider and skill binding plugins
    #[command(after_long_help = r"Examples:
  modelrelay skills plan C:\Projects\Example --binding t3-code
  modelrelay skills install C:\Projects\Example --binding t3-code
  modelrelay skills status C:\Projects\Example

Omit PROJECT to use the current directory. Only apply changes between batches.
Review the preview and type APPLY to confirm. Keep this installation for rollback.")]
    Skills {
        #[command(subcommand)]
        action: crate::skills::Action,
    },
    /// Manage extensible per-project settings (.modelrelay/project.json and local overrides)
    #[command(after_long_help = r"Examples:
  modelrelay project status C:\Projects\Example
  modelrelay project add-protected assets --project C:\Projects\Example
  modelrelay project add-workspace build --kind generated --roles developer --project C:\Projects\Example

Use --scope repo (default, portable .modelrelay/project.json) or --scope local (this machine only).
Only apply changes between batches. Review the preview and type APPLY to confirm.")]
    Project {
        #[command(subcommand)]
        action: crate::project::Action,
    },
    /// Review the startup plan and verify preset, history and loopback bind offline
    #[command(after_help = "Example: modelrelay doctor --port 1236")]
    Doctor {
        /// Use 0 for an ephemeral port
        #[arg(long, default_value = "1236", value_parser = parse_port)]
        port: u16,
    },
    /// Start the background relay or simulate with DIRECTORY
    #[command(after_long_help = r"Examples:
  modelrelay start
  modelrelay start .\simulation --port 8080

Without DIRECTORY, start runs immediately. Review the startup plan offline with modelrelay doctor.
Start with an idle, empty backend and maintain exclusive access for the entire run.
If configured, Start may launch the reviewed desktop on demand and stop the owned desktop or listener on Stop or Restart after configured idle checks. Service mode leaves the runtime open. Optional desktop.launch_args flags may start it in the background without a window. Attached desktops receive no flags and stay open.
The relay may load and unload models. Once ready it runs in the background.
Use modelrelay status and modelrelay stop --run ID. Ctrl+C stops foreground simulation.")]
    Start {
        /// Simulation configuration directory
        directory: Option<PathBuf>,
        /// Loopback port (default 1236 for background, 0 for simulation)
        #[arg(long, value_parser = parse_port)]
        port: Option<u16>,
    },
    /// Run a foreground simulation on an ephemeral loopback port
    #[command(after_help = r"Example: modelrelay simulate .\simulation
Press Ctrl+C to stop simulation.")]
    Simulate { directory: PathBuf },
    /// Show listener, backend, last verified profile and admission state
    #[command(
        after_help = "Examples:\n  modelrelay status --json\n  modelrelay status --run ID\n\nResidency may have changed. Use modelrelay stop --run ID to stop a specific run."
    )]
    Status {
        /// Show only this run
        #[arg(long, value_name = "ID")]
        run: Option<String>,
        /// Print machine-readable status
        #[arg(long)]
        json: bool,
    },
    /// Show status changes once per second
    #[command(
        after_help = "Example: modelrelay watch --run ID\nCtrl+C closes this monitor and leaves the background relay running."
    )]
    Watch {
        /// Monitor only this run
        #[arg(long, value_name = "ID")]
        run: Option<String>,
    },
    /// Drain and stop a run, unloading verified operator models
    #[command(
        after_help = "Examples:\n  modelrelay status\n  modelrelay stop --run ID\n\nOperator runs verify and unload only their owned resident. Qualification leaves residents intact. External services stay running. A pinned desktop launched by this run may close after idle checks. Exit 3 means desktop shutdown was skipped or unverified."
    )]
    Stop {
        /// Required when multiple runs exist
        #[arg(long, value_name = "ID")]
        run: Option<String>,
    },
    /// List installed plugin IDs without executing plugins
    #[command(after_help = r"Example: modelrelay discover .\simulation")]
    Discover { directory: PathBuf },
    /// Validate the pinned plugin and inspect for verified empty state
    #[command(after_help = r"Example: modelrelay check .\simulation")]
    Check { directory: PathBuf },
    /// Sample a read-only backend without authorizing changes
    #[command(after_help = r"Example: modelrelay observe .\review")]
    Observe { directory: PathBuf },
    /// Run a bounded, supervised qualification with an approved plan
    #[command(after_help = r"Example:
  modelrelay qualify .\review RELAY_SHA256 8 600 --exclusive-use --accept-identifier-unload-race --accept-experimental-idle

Press Ctrl+C to stop qualification. Residents are left intact.")]
    Qualify {
        /// Fresh directory containing the reviewed configuration and plugin
        directory: PathBuf,
        /// Expected SHA-256 of relay.json
        relay_sha256: String,
        /// Request limit (1-32)
        #[arg(value_parser = clap::value_parser!(u64).range(1..=32))]
        max_requests: u64,
        /// Duration limit (1-1800 seconds)
        #[arg(value_parser = clap::value_parser!(u64).range(1..=1800))]
        seconds: u64,
        /// Confirm exclusive backend use
        #[arg(long, required = true)]
        exclusive_use: bool,
        /// Accept the risk of identifier-only unload
        #[arg(long, required = true)]
        accept_identifier_unload_race: bool,
        /// Accept experimental idle detection
        #[arg(long, required = true)]
        accept_experimental_idle: bool,
    },
    #[command(name = "__operator", hide = true)]
    Operator { parent: String },
    #[command(name = "__apply-update", hide = true)]
    ApplyUpdate(crate::update::ApplyHelperCliArgs),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_require_explicit_start_and_detailed_opt_in() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(
                ["modelrelay", "diagnostics"]
                    .into_iter()
                    .chain(args.iter().copied()),
            )
        };
        assert!(parse(&[]).is_err());
        assert!(parse(&["start", "verbose"]).is_err());
        assert!(matches!(
            parse(&["start"]).unwrap().command,
            Some(Command::Diagnostics {
                action: DiagnosticAction::Start {
                    level: Level::Standard
                },
                ..
            })
        ));
        assert!(
            matches!(parse(&["start","detailed","--json","--run","mock"]).unwrap().command,
            Some(Command::Diagnostics{action: DiagnosticAction::Start { level:Level::Detailed }, run:Some(id),json:true}) if id=="mock")
        );
        for action in ["status", "stop", "export"] {
            assert!(matches!(
                parse(&[action]).unwrap().command,
                Some(Command::Diagnostics { .. })
            ));
            assert!(parse(&[action, "detailed"]).is_err());
        }
        assert!(matches!(
            parse(&["report", "session.jsonl", "--json"])
                .unwrap()
                .command,
            Some(Command::Diagnostics {
                action: DiagnosticAction::Report { .. },
                json: true,
                ..
            })
        ));
    }

    #[test]
    fn autostart_and_startup_alias_parse_and_bound_delay() {
        let ok = Cli::try_parse_from([
            "modelrelay",
            "startup",
            "install",
            "--start-relay",
            "--port",
            "1238",
            "--delay",
            "15",
        ])
        .unwrap();
        assert!(matches!(
            ok.command,
            Some(Command::Autostart {
                action: crate::autostart::Action::Install(ref s)
            }) if s.start_relay && s.port == Some(1238) && s.delay == 15
        ));

        let st = Cli::try_parse_from(["modelrelay", "autostart", "status", "--json"]).unwrap();
        assert!(matches!(
            st.command,
            Some(Command::Autostart {
                action: crate::autostart::Action::Status { json: true }
            })
        ));

        assert!(
            Cli::try_parse_from(["modelrelay", "autostart", "install", "--delay", "301"]).is_err()
        );
    }

    #[test]
    fn plugins_cli_supports_default_list_approve_and_revoke_aliases() {
        let default_list = Cli::try_parse_from(["modelrelay", "plugins", "--json"]).unwrap();
        assert!(matches!(
            default_list.command,
            Some(Command::Plugins(ref args)) if args.action.is_none() && args.json
        ));

        let approve = Cli::try_parse_from([
            "modelrelay",
            "plugin",
            "pin",
            "sample-backend",
            "--plugins-dir",
            "C:\\Plugins",
        ])
        .unwrap();
        assert!(matches!(
            approve.command,
            Some(Command::Plugins(ref args))
                if matches!(args.action, Some(crate::plugins::Action::Approve { ref plugin }) if plugin == "sample-backend")
                    && args.plugins_dir.as_deref() == Some(std::path::Path::new("C:\\Plugins"))
        ));

        let revoke =
            Cli::try_parse_from(["modelrelay", "plugins", "unpin", "sample-backend"]).unwrap();
        assert!(matches!(
            revoke.command,
            Some(Command::Plugins(ref args))
                if matches!(args.action, Some(crate::plugins::Action::Revoke { ref plugin }) if plugin == "sample-backend")
        ));
    }

    #[test]
    fn update_cli_parses_subcommands_and_hidden_helper() {
        let st = Cli::try_parse_from(["modelrelay", "update", "status", "--json"]).unwrap();
        assert!(matches!(
            st.command,
            Some(Command::Update {
                action: crate::update::Action::Status { json: true, .. }
            })
        ));

        let plan = Cli::try_parse_from([
            "modelrelay",
            "update",
            "plan",
            "--channel",
            "prerelease",
            "--allow-downgrade",
            "--force-drift",
        ])
        .unwrap();
        assert!(matches!(
            plan.command,
            Some(Command::Update {
                action: crate::update::Action::Plan {
                    channel: Some(crate::update::ChannelArg::Prerelease),
                    allow_downgrade: true,
                    force_drift: true,
                    ..
                }
            })
        ));

        let helper = Cli::try_parse_from([
            "modelrelay",
            "__apply-update",
            "--tx",
            "3",
            "--wait-pid",
            "1234",
            "--install-dir",
            "C:\\ModelRelay",
            "--relaunch-tray",
        ])
        .unwrap();
        assert!(matches!(
            helper.command,
            Some(Command::ApplyUpdate(ref a)) if a.tx == 3 && a.wait_pid == 1234 && a.relaunch_tray && !a.rollback
        ));
    }
}
