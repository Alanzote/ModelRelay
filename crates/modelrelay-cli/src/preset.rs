use modelrelay_core::control;
use modelrelay_ops::{OpsResult, config_mgr as config, provider};
use serde::Serialize;
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    action: Action,
    #[arg(long, global = true)]
    install_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    json: bool,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Show available presets and the verified active selection when running
    List,
    /// Switch an idle relay in memory until reset or restart
    Use { id: String },
    /// Restore the pinned default on an idle relay
    Reset,
    /// Persist a default after stopping the relay and reviewing the plan
    SetDefault {
        id: String,
        #[arg(long)]
        sync_provider: bool,
    },
}

#[derive(Serialize)]
struct Report {
    active_preset: Option<String>,
    default_preset: Option<String>,
    available_presets: Vec<String>,
    running: bool,
    advisory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    applied: Option<config::ConfigApplyResult>,
}

fn persist(dir: &Path, id: &str, sync: bool) -> OpsResult<config::ConfigApplyResult> {
    let plan = config::plan_set_default_preset(dir, id)?;
    let provider_plan = sync
        .then(|| provider::plan_provider_sync(dir, &plan))
        .transpose()?;
    let proposed: config::RelayConfigDoc =
        serde_json::from_str(&plan.proposed_relay.text).map_err(|e| e.to_string())?;
    eprintln!(
        "Set default to {id} in {} and update config pins",
        dir.display()
    );
    for r in proposed.routes {
        eprintln!(
            "  {} -> {}  input {:?}  output {}",
            r.id, r.profile, r.input_limit, r.output_cap
        );
    }
    if let Some(p) = &provider_plan
        && let provider::IntegrationDelivery::ManagedFile {
            config_path,
            current_sha256,
            proposed_sha256,
            ..
        } = &p.preview.delivery
    {
        eprintln!(
            "Update managed provider {} at {} ({current_sha256:?} -> {proposed_sha256:?})",
            p.preview.plugin,
            config_path.display()
        );
    }
    eprintln!("Type APPLY to confirm.");
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if answer
        .trim_end_matches(['\r', '\n'])
        .trim_start_matches('\u{feff}')
        != "APPLY"
    {
        return Err("confirmation declined".into());
    }
    let result = config::apply_config_plan(dir, &plan, config::is_relay_running()?)?;
    if let Some(p) = provider_plan {
        let update = config::is_relay_running().and_then(|running| {
            if running {
                return Err("relay started during provider sync".into());
            }
            provider::commit(p).map(|_| ())
        });
        if let Err(e) = update {
            config::rollback_config(dir, config::is_relay_running()?)
                .map_err(|rollback| format!("{e}. Configuration rollback failed ({rollback})"))?;
            return Err(format!("{e}. Configuration rolled back."));
        }
    }
    Ok(result)
}

pub fn run(args: Args) -> OpsResult<()> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let home = exe.parent().ok_or("missing installation directory")?;
    let dir = args.install_dir.as_deref().unwrap_or(home);
    let runs = control::runs().map_err(|e| format!("cannot inspect runs ({e:?})"))?;
    let mut report = if let [run] = runs.as_slice() {
        if matches!(args.action, Action::SetDefault { .. }) {
            return Err("stop the relay first".into());
        }
        let rt = crate::runtime().map_err(|e| format!("{e:?}"))?;
        let status = rt
            .block_on(control::request(run, false))
            .map_err(|e| format!("unverified relay ({e:?})"))?;
        if status.mode == "operator" && dir.canonicalize().ok() != home.canonicalize().ok() {
            return Err("run the CLI from the selected installation".into());
        }
        let s = match &args.action {
            Action::List => status,
            Action::Use { id } => rt
                .block_on(control::set_preset(run, Some(id)))
                .map_err(|e| format!("switch rejected ({e:?})"))?,
            Action::Reset => rt
                .block_on(control::set_preset(run, None))
                .map_err(|e| format!("reset rejected ({e:?})"))?,
            Action::SetDefault { .. } => unreachable!(),
        };
        Report {
            active_preset: s.active_preset,
            default_preset: s.default_preset,
            available_presets: s.available_presets,
            running: true,
            advisory: None,
            applied: None,
        }
    } else if runs.is_empty() {
        let applied = match args.action {
            Action::List => None,
            Action::SetDefault { id, sync_provider } => Some(persist(dir, &id, sync_provider)?),
            _ => return Err("no running relay".into()),
        };
        let loaded = config::load_operator_config(dir)?.ok_or("missing operator configuration")?;
        config::validate_operator_config(&dir.join("plugins"), &loaded.relay, &loaded.pins, false)?;
        let relay = loaded.relay;
        Report {
            active_preset: None,
            default_preset: relay.default_preset,
            available_presets: relay.presets.into_iter().map(|p| p.id).collect(),
            running: false,
            advisory: None,
            applied,
        }
    } else {
        return Err("ambiguous active runs".into());
    };
    report.advisory = provider::check_provider_limit_advisory(dir, report.active_preset.as_deref());
    if args.json {
        println!(
            "{}",
            serde_json::to_string(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Active    {}",
            if report.running {
                report
                    .active_preset
                    .as_deref()
                    .unwrap_or("top-level routes")
            } else {
                "stopped"
            }
        );
        println!(
            "Default   {}",
            report
                .default_preset
                .as_deref()
                .unwrap_or("top-level routes")
        );
        println!("Available {}", report.available_presets.join(", "));
        if let Some(a) = report.advisory {
            eprintln!("{a}");
        }
        if let Some(result) = report.applied {
            println!("Backup    {}", result.backup_dir.display());
        }
    }
    Ok(())
}
