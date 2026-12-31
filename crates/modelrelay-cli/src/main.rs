mod autostart;
mod benchmark;
mod cli;
mod plugins;
mod preset;
mod project;
mod provider;
mod skills;
mod update;

use clap::{CommandFactory, Parser};
use cli::{Cli, Command};
use modelrelay_core::{Error, Supervisor, control, discover};
use std::{path::Path, process::ExitCode, time::Duration};

fn runtime() -> Result<tokio::runtime::Runtime, Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Launch)
}
fn format_watch_line(s: &control::Status) -> String {
    let phase = control::format_phase(
        s.phase,
        s.active_profile.as_deref(),
        s.load_progress,
        s.phase_chunks,
        s.phase_elapsed_ms,
        s.active,
    )
    .map(|p| format!(" | {p}"))
    .unwrap_or_default();
    let short = if s.short_residency_switches > 0 {
        format!(" | short switches {}", s.short_residency_switches)
    } else {
        String::new()
    };
    let blocked_suffix = if s.blocked {
        control::format_blocked_inline(s.blocked_reason, s.blocked_detail.as_deref())
    } else {
        s.blocked_reason
            .map(|r| format!(" ({r:?})"))
            .unwrap_or_default()
    };
    format!(
        "{} | {} | last profile {}{} | active {} | queued {} | blocked {}{} | draining {}{}",
        s.run_id,
        s.listener,
        s.last_verified_profile.as_deref().unwrap_or("none"),
        phase,
        s.active,
        s.queued,
        s.blocked,
        blocked_suffix,
        s.draining,
        short
    )
}

fn format_status_text(s: &control::Status) -> String {
    let phase = control::format_phase(
        s.phase,
        s.active_profile.as_deref(),
        s.load_progress,
        s.phase_chunks,
        s.phase_elapsed_ms,
        s.active,
    )
    .map(|p| format!("\nActivity: {p}"))
    .unwrap_or_default();
    let short = if s.short_residency_switches > 0 {
        format!(" | short switches {}", s.short_residency_switches)
    } else {
        String::new()
    };
    let remote_suffix = if !s.backend.ip().is_loopback() {
        " (remote backend - unencrypted)"
    } else {
        ""
    };
    let mut text = format!(
        "Run {} (PID {}) | {}\nListener http://{} | backend http://{}{} | stop owned desktop or listener on Stop: {}\nLast verified profile: {} (current residency unknown){}\nActive {} | queued {} | blocked {}{} | draining {}{}",
        s.run_id,
        s.pid,
        s.mode,
        s.listener,
        s.backend,
        remote_suffix,
        s.desktop_close,
        s.last_verified_profile.as_deref().unwrap_or("none"),
        phase,
        s.active,
        s.queued,
        s.blocked,
        s.blocked_reason
            .map(|r| format!(" ({r:?})"))
            .unwrap_or_default(),
        s.draining,
        short
    );
    if s.blocked {
        text.push('\n');
        text.push_str(&control::format_blocked_details(
            s.blocked_reason,
            s.blocked_detail.as_deref(),
        ));
    }
    text
}

fn operator(action: &str, selected: Option<String>, json: bool) -> Result<(), Error> {
    let ids = control::runs()?;
    let stop = action == "stop";
    let targets = match selected {
        Some(id) if ids.iter().any(|v| v == &id) => vec![id],
        Some(_) => {
            eprintln!("Run not found or stale.");
            return Err(Error::Unverified);
        }
        None if ids.is_empty() => {
            eprintln!("No running ModelRelay instance found.");
            return Err(Error::Disconnected);
        }
        None if stop && ids.len() > 1 => {
            eprintln!(
                "Multiple candidate runs. Choose --run ID from {}",
                ids.join(", ")
            );
            return Err(Error::Busy);
        }
        None => ids,
    };
    let rt = runtime()?;
    if action == "watch" {
        let mut last = std::collections::BTreeMap::new();
        let mut transient_errors = 0u8;
        eprintln!(
            "Watching for changes. Ctrl+C exits the monitor and leaves the background relay running."
        );
        loop {
            let mut retry_soon = false;
            for id in &targets {
                let s = match rt.block_on(control::request(id, false)) {
                    Ok(status) => {
                        transient_errors = 0;
                        status
                    }
                    Err(err @ (Error::Disconnected | Error::Unverified | Error::Timeout)) => {
                        let available = control::runs()?;
                        if !targets.iter().all(|t| available.contains(t)) {
                            println!(
                                "Run no longer available. Check the stop result for cleanup status."
                            );
                            return Ok(());
                        }
                        transient_errors = transient_errors.saturating_add(1);
                        if transient_errors >= 4 {
                            return Err(err);
                        }
                        retry_soon = true;
                        break;
                    }
                    Err(err) => return Err(err),
                };
                let line = format_watch_line(&s);
                if last.get(id) != Some(&line) {
                    println!("{line}");
                    last.insert(id, line);
                }
            }
            std::thread::sleep(if retry_soon {
                Duration::from_millis(250)
            } else {
                Duration::from_secs(1)
            });
            let available = control::runs()?;
            if !targets.iter().all(|id| available.contains(id)) {
                println!("Run no longer available. Check the stop result for cleanup status.");
                return Ok(());
            }
        }
    }
    let rows = targets
        .iter()
        .map(|id| rt.block_on(control::request(id, stop)))
        .collect::<Result<Vec<_>, _>>()?;
    if stop {
        if rows[0].mode == "operator" {
            println!(
                "Stopped run {}. Verified empty at shutdown. {}",
                rows[0].run_id,
                if rows[0].desktop_close {
                    "Owned desktop or listener shutdown verified."
                } else {
                    "External backend left running."
                }
            );
        } else {
            println!(
                "Stopped run {}. Backend residency remains unverified.",
                rows[0].run_id
            )
        }
    } else if json {
        let result = match rows.as_slice() {
            [one] => serde_json::to_string(one),
            _ => serde_json::to_string(&rows),
        };
        println!("{}", result.map_err(|_| Error::Protocol)?)
    } else {
        for s in rows {
            println!("{}", format_status_text(&s))
        }
    }
    Ok(())
}
fn diagnostics(
    action: cli::DiagnosticAction,
    selected: Option<String>,
    json: bool,
) -> Result<(), Error> {
    use cli::{DiagnosticAction::*, Level};
    if let Report { file } = action {
        let report = modelrelay_ops::diagnostics_report::analyze_file(&file).map_err(|error| {
            eprintln!("Diagnostics report failed: {error}");
            Error::Cancelled
        })?;
        if json {
            let formatted = serde_json::to_string_pretty(&report).map_err(|error| {
                eprintln!("Diagnostics report failed: {error}");
                Error::Cancelled
            })?;
            println!("{formatted}");
        } else {
            print!(
                "{}",
                modelrelay_ops::diagnostics_report::format_report_text(&report)
            );
        }
        return Ok(());
    }
    use control::Diagnostics as Op;
    let op = match action {
        Start {
            level: Level::Standard,
        } => Op::Standard,
        Start {
            level: Level::Detailed,
        } => Op::Detailed,
        Status => Op::Status,
        Stop => Op::Stop,
        Export => Op::Export,
        Report { .. } => unreachable!(),
    };
    let id = match selected {
        Some(id) => id,
        None => match control::runs()?.as_slice() {
            [] => {
                eprintln!("No running ModelRelay instance found.");
                return Err(Error::Disconnected);
            }
            [id] => id.clone(),
            _ => {
                eprintln!("Choose --run ID from modelrelay status.");
                return Err(Error::Busy);
            }
        },
    };
    let snapshot = runtime()?.block_on(control::diagnostics(&id, op))?;
    if json {
        #[derive(serde::Serialize)]
        struct DiagnosticsJson<'a> {
            run_id: &'a str,
            diagnostics: &'a str,
        }
        println!(
            "{}",
            serde_json::to_string(&DiagnosticsJson {
                run_id: &id,
                diagnostics: &snapshot.diagnostics,
            })
            .map_err(|_| Error::Protocol)?
        );
    } else {
        println!("Run {id} | diagnostics {}", snapshot.diagnostics);
    }
    Ok(())
}

fn simulate(root: &Path, port: u16) -> Result<(), Error> {
    let host = Supervisor::open(root, Duration::from_secs(3))?;
    runtime()?.block_on(async move {
        modelrelay_core::proxy::Simulation::bind(host, ([127, 0, 0, 1], port).into())
            .await?
            .serve()
            .await
    })
}

fn logs_cmd(
    tail: usize,
    level: Option<cli::LogLevelArg>,
    component: Option<String>,
    run: Option<String>,
    file: Option<std::path::PathBuf>,
    json: bool,
) -> Result<(), Error> {
    let exe = std::env::current_exe().map_err(|_| Error::Path)?;
    let install_dir = exe.parent().ok_or(Error::Path)?;
    let query = modelrelay_ops::logs::LogQuery {
        tail,
        min_level: level.map(Into::into),
        component,
        run_id: run,
        file,
    };
    let res = modelrelay_ops::logs::inspect_logs(install_dir, &query).map_err(|error| {
        eprintln!("Logs inspection failed: {error}");
        Error::Cancelled
    })?;
    if json {
        let formatted = serde_json::to_string_pretty(&res).map_err(|_| Error::Protocol)?;
        println!("{formatted}");
    } else {
        print!("{}", modelrelay_ops::logs::format_logs_text(&res));
    }
    Ok(())
}

fn run(command: Command) -> Result<(), Error> {
    let summary = match command {
        Command::Logs {
            tail,
            level,
            component,
            run,
            file,
            json,
        } => return logs_cmd(tail, level, component, run, file, json),
        Command::Diagnostics { action, run, json } => return diagnostics(action, run, json),
        Command::Benchmark { action } => {
            return benchmark::run(*action).map_err(|error| {
                eprintln!("Benchmark failed: {error}");
                Error::Cancelled
            });
        }
        Command::Mcp { role, relay_url } => {
            return modelrelay_mcp::mcp::Server::new(role.map(Into::into), relay_url)
                .serve_stdio()
                .map_err(|_| Error::Protocol);
        }
        Command::Preset(args) => {
            return preset::run(args).map_err(|error| {
                eprintln!("Preset blocked: {error}");
                Error::Cancelled
            });
        }
        Command::Provider { action } => {
            return provider::run(action).map_err(|error| {
                eprintln!("Provider blocked: {error}");
                Error::Cancelled
            });
        }
        Command::Plugins(args) => {
            return plugins::run(args).map_err(|error| {
                eprintln!("Plugins blocked: {error}");
                Error::Cancelled
            });
        }
        Command::Autostart { action } => {
            return autostart::run(action).map_err(|error| {
                eprintln!("Autostart blocked: {error}");
                Error::Cancelled
            });
        }
        Command::Update { action } => {
            return update::run(action).map_err(|error| {
                eprintln!("Update blocked: {error}");
                Error::Cancelled
            });
        }
        Command::ApplyUpdate(args) => {
            return update::run_apply_helper(args).map_err(|error| {
                eprintln!("Update helper failed: {error}");
                Error::Cancelled
            });
        }
        Command::Tray { port } => {
            #[cfg(windows)]
            {
                return modelrelay_core::live::launch_tray(port);
            }
            #[cfg(not(windows))]
            {
                let _ = port;
                return Err(Error::Unsupported);
            }
        }
        Command::Skills { action } => {
            return skills::run(action).map_err(|error| {
                eprintln!("Skills blocked: {error}");
                // The command already reported a specific diagnostic.
                Error::Cancelled
            });
        }
        Command::Project { action } => {
            return project::run(action).map_err(|error| {
                eprintln!("Project settings blocked: {error}");
                Error::Cancelled
            });
        }
        Command::Operator { parent } => {
            return runtime()?.block_on(modelrelay_core::live::background(&parent));
        }
        Command::Doctor { port } => {
            runtime()?.block_on(modelrelay_core::live::run(port, true))?;
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
            {
                let _ = modelrelay_ops::update::run_deferred_cleanup(dir);
                println!(
                    "Login companion  {}",
                    modelrelay_ops::autostart::doctor_summary(dir)
                );
                println!("Updates          {}", update::doctor_summary(dir));
            }
            return Ok(());
        }
        Command::Start {
            directory: None,
            port,
        } => {
            // A dangling end-of-options marker must never select live mode.
            if std::env::args_os().any(|arg| arg == "--") {
                return Err(Error::Config);
            }
            return runtime()?.block_on(modelrelay_core::live::run(port.unwrap_or(1236), false));
        }
        Command::Start {
            directory: Some(root),
            port,
        } => return simulate(&root, port.unwrap_or(0)),
        Command::Simulate { directory } => return simulate(&directory, 0),
        Command::Status { run, json } => return operator("status", run, json),
        Command::Watch { run } => return operator("watch", run, false),
        Command::Stop { run } => return operator("stop", run, false),
        Command::Qualify {
            directory,
            relay_sha256,
            max_requests,
            seconds,
            exclusive_use,
            accept_identifier_unload_race,
            accept_experimental_idle,
        } => {
            if !(exclusive_use && accept_identifier_unload_race && accept_experimental_idle) {
                return Err(Error::Config);
            }
            return runtime()?.block_on(modelrelay_core::proxy::qualify(
                &directory,
                &relay_sha256,
                max_requests,
                seconds,
                [
                    "--exclusive-use".as_ref(),
                    "--accept-identifier-unload-race".as_ref(),
                    "--accept-experimental-idle".as_ref(),
                ],
            ));
        }
        Command::Discover { directory } => serde_json::to_string(&discover(&directory)?),
        Command::Observe { directory } => {
            serde_json::to_string(&Supervisor::open(&directory, Duration::from_secs(7))?.observe()?)
        }
        Command::Check { directory } => {
            let mut host = Supervisor::open(&directory, Duration::from_secs(3))?;
            host.connect()?;
            host.inspect()?;
            serde_json::to_string(&host.status())
        }
    }
    .map_err(|_| Error::Protocol)?;
    println!("{summary}");
    Ok(())
}

fn main() -> ExitCode {
    let Some(command) = Cli::parse().command else {
        return match Cli::command().print_long_help() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    };
    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error::DesktopClose) => {
            eprintln!(
                "Relay stopped. Owned desktop or listener shutdown skipped or unverified. Check the desktop and listener before restarting."
            );
            ExitCode::from(3)
        }
        Err(Error::Cancelled) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("blocked ({reason:?})");
            if reason == Error::Config {
                eprintln!(
                    "Check configuration and arguments. Run modelrelay help COMMAND for an example."
                );
            } else {
                match reason {
                    Error::File | Error::Path => {
                        eprintln!("Check the directory, required files and access permissions.")
                    }
                    Error::Endpoint => eprintln!(
                        "Check the loopback address and port. Omit --port for automatic simulation port selection."
                    ),
                    Error::Unverified => eprintln!(
                        "Check the run ID, Windows account and executable path. Do not assume the operation succeeded."
                    ),
                    Error::Timeout | Error::Blocked => eprintln!(
                        "Keep the recovery history. Verify the last operation before restarting."
                    ),
                    Error::Integrity => eprintln!(
                        "A file failed verification. Check the reviewed hashes before continuing."
                    ),
                    _ => {}
                }
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_status(blocked: bool) -> control::Status {
        control::Status {
            active_preset: None,
            default_preset: None,
            available_presets: Vec::new(),
            version: modelrelay_core::version::BUILD_VERSION.into(),
            diagnostics: "off".into(),
            run_id: "28532-01dd92430a46816b".into(),
            pid: 28532,
            mode: "operator".into(),
            listener: "127.0.0.1:1236".parse().unwrap(),
            backend: "127.0.0.1:1234".parse().unwrap(),
            desktop_close: false,
            last_verified_profile: Some("architect".into()),
            active_profile: None,
            phase: control::Phase::Idle,
            load_progress: None,
            phase_chunks: 0,
            phase_elapsed_ms: 0,
            short_residency_switches: 0,
            capacity: serde_json::Value::Null,
            active: 0,
            queued: 0,
            blocked,
            blocked_reason: blocked.then_some(control::BlockReason::QuiescenceUnverified),
            blocked_detail: blocked.then_some(
                "prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
                    .into(),
            ),
            draining: false,
        }
    }

    #[test]
    fn status_and_watch_format_blocked_details_verbosely() {
        let ok = format_status_text(&sample_status(false));
        assert!(ok.contains("blocked false"));
        assert!(!ok.contains("Blocked details:"));

        let blocked = format_status_text(&sample_status(true));
        assert!(blocked.contains("blocked true (QuiescenceUnverified)"));
        assert!(blocked.contains("Blocked details:"));
        assert!(blocked.contains("Reason: Idle check failed (QuiescenceUnverified)"));
        assert!(blocked.contains(
            "Cause: prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
        ));
        assert!(blocked.contains("What happened:"));
        assert!(blocked.contains("Next step:"));

        let watch = format_watch_line(&sample_status(true));
        assert!(watch.contains(
            "blocked true (QuiescenceUnverified: prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty)"
        ));
    }
}
