use modelrelay::{Error, Supervisor, control, discover};
use std::{ffi::OsString, path::Path, process::ExitCode, time::Duration};

const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "doctor",
        "[--port PORT]",
        "Verify the adjacent live preset, history and loopback bind offline. Default 1236, 0 selects an ephemeral port.",
    ),
    (
        "start",
        "[--port PORT]",
        "Preview persistent background use (default 1236, 0 ephemeral). Type START only with exclusive access to an idle, empty backend. May load and unload models.",
    ),
    (
        "start",
        "DIRECTORY [--port PORT]",
        "Start simulation only on 127.0.0.1. Omit PORT or use 0 for an ephemeral port.",
    ),
    (
        "simulate",
        "DIRECTORY",
        "Start the simulation listener on an ephemeral loopback port.",
    ),
    (
        "status",
        "[--run ID] [--json]",
        "Show listener, backend, last verified profile and admission state. Residency may have changed.",
    ),
    (
        "watch",
        "[--run ID]",
        "Show status changes once per second. Ctrl+C closes this monitor. A background relay keeps running.",
    ),
    (
        "stop",
        "[--run ID]",
        "Close admission and drain for up to 10 seconds. Operator runs verify and unload only their owned resident. Qualification leaves residents intact. External services stay running.",
    ),
    (
        "discover",
        "DIRECTORY",
        "List installed plugin IDs without executing plugins.",
    ),
    (
        "check",
        "DIRECTORY",
        "Validate the pinned plugin and inspect for verified empty state.",
    ),
    (
        "observe",
        "DIRECTORY",
        "Sample a read-only backend without authorizing changes.",
    ),
    (
        "qualify",
        "DIRECTORY RELAY_SHA256 MAX_REQUESTS SECONDS --exclusive-use --accept-identifier-unload-race --accept-experimental-idle",
        "Supervised qualification only. Requires a fresh approved plan and exclusive use. May load and unload models. Limits are 1-32 requests and 1-1800 seconds.",
    ),
    (
        "help",
        "[COMMAND]",
        "Show general or command-specific help.",
    ),
];
fn help(filter: Option<&str>) -> Result<(), Error> {
    if filter.is_some_and(|f| !COMMANDS.iter().any(|c| c.0 == f)) {
        return Err(Error::Config);
    }
    println!("ModelRelay - local Windows proxy\n\nUsage");
    for &(name, usage, description) in COMMANDS {
        if filter.is_none_or(|f| f == name) {
            println!("  modelrelay {name} {usage}\n    {description}")
        }
    }
    let example = match filter {
        Some("discover") => r"modelrelay discover .\simulation",
        Some("check") => r"modelrelay check .\simulation",
        Some("observe") => r"modelrelay observe .\review",
        Some("simulate") => r"modelrelay simulate .\simulation",
        Some("status") => "modelrelay status --json\n  modelrelay status --run ID",
        Some("stop") => "modelrelay status\n  modelrelay stop --run ID",
        Some("qualify") => {
            "modelrelay qualify .\\review RELAY_SHA256 8 600 --exclusive-use --accept-identifier-unload-race --accept-experimental-idle"
        }
        Some("doctor") => "modelrelay doctor --port 1236",
        Some("start") => {
            r"modelrelay start
  modelrelay start .\simulation --port 8080"
        }
        Some("watch") => "modelrelay watch",
        _ => {
            "modelrelay doctor\n  modelrelay start\n  modelrelay status\n  modelrelay watch\n  modelrelay stop"
        }
    };
    println!("\nExample\n  {example}");
    if matches!(
        filter,
        None | Some("start" | "simulate" | "qualify" | "status" | "stop")
    ) {
        println!(
            "\nBackground start returns when ready. Use the same executable for status and stop. Ctrl+C applies to foreground simulation and qualification.\nRun modelrelay status to find the run ID. With several runs, use modelrelay stop --run ID."
        );
    }
    if filter.is_none() {
        println!("Use modelrelay help COMMAND for details.");
    }
    Ok(())
}
fn runtime() -> Result<tokio::runtime::Runtime, Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Launch)
}
fn operator(action: &str, mut args: &[OsString]) -> Result<(), Error> {
    let mut selected = None;
    let mut json = false;
    while !args.is_empty() {
        match args {
            [flag, rest @ ..] if flag == "--json" && action == "status" && !json => {
                json = true;
                args = rest
            }
            [flag, id, rest @ ..] if flag == "--run" && selected.is_none() => {
                selected = Some(id.to_str().ok_or(Error::Config)?);
                args = rest
            }
            _ => return Err(Error::Config),
        }
    }
    let ids = control::runs()?;
    let stop = action == "stop";
    let targets = match selected {
        Some(id) if ids.iter().any(|v| v == id) => vec![id.to_owned()],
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
        eprintln!(
            "Watching for changes. Ctrl+C exits the monitor and leaves the background relay running."
        );
        loop {
            for id in &targets {
                let s = rt.block_on(control::request(id, false))?;
                let line = format!(
                    "{} | {} | last profile {} | active {} | queued {} | blocked {} | draining {}",
                    s.run_id,
                    s.listener,
                    s.last_verified_profile.as_deref().unwrap_or("none"),
                    s.active,
                    s.queued,
                    s.blocked,
                    s.draining
                );
                if last.get(id) != Some(&line) {
                    println!("{line}");
                    last.insert(id, line);
                }
            }
            std::thread::sleep(Duration::from_secs(1));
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
                "Stopped run {}. Verified empty at shutdown. External backend left running.",
                rows[0].run_id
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
            println!(
                "Run {} (PID {}) | {}\nListener http://{} | backend http://{}\nLast verified profile: {} (current residency unknown)\nActive {} | queued {} | blocked {} | draining {}",
                s.run_id,
                s.pid,
                s.mode,
                s.listener,
                s.backend,
                s.last_verified_profile.as_deref().unwrap_or("none"),
                s.active,
                s.queued,
                s.blocked,
                s.draining
            )
        }
    }
    Ok(())
}
fn run() -> Result<(), Error> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        return help(None);
    };
    let action = command.to_str().ok_or(Error::Config)?;
    if matches!(rest, [flag] if flag == "--help" || flag == "-h") {
        return help(Some(action));
    }
    if let ("__operator", [parent]) = (action, rest) {
        return runtime()?.block_on(modelrelay::live::background(
            parent.to_str().ok_or(Error::Config)?,
        ));
    }
    if action == "doctor" || (action == "start" && (rest.is_empty() || rest[0] == "--port")) {
        let port = match rest {
            [] => 1236,
            [flag, value] if flag == "--port" => value
                .to_str()
                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse::<u16>().ok())
                .ok_or(Error::Config)?,
            _ => return Err(Error::Config),
        };
        return runtime()?.block_on(modelrelay::live::run(port, action == "doctor"));
    }
    if matches!(rest, [root, ..] if root.to_string_lossy().starts_with('-'))
        && !matches!(action, "status" | "stop" | "watch")
    {
        return Err(Error::Config);
    }
    match (action, rest) {
        ("help" | "--help" | "-h", []) => help(None),
        ("help", [name]) => help(Some(name.to_str().ok_or(Error::Config)?)),
        ("status" | "stop" | "watch", _) => operator(action, rest),
        ("qualify", [root, digest, requests, seconds, exclusive, race, idle]) => {
            let parse = |arg: &OsString| {
                arg.to_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or(Error::Config)
            };
            runtime()?.block_on(modelrelay::proxy::qualify(
                Path::new(root),
                digest.to_str().ok_or(Error::Config)?,
                parse(requests)?,
                parse(seconds)?,
                [exclusive, race, idle],
            ))
        }
        ("start" | "simulate", [root, options @ ..]) => {
            let port = match options {
                [] => 0,
                [flag, value] if action == "start" && flag == "--port" => value
                    .to_str()
                    .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|v| v.parse::<u16>().ok())
                    .ok_or(Error::Config)?,
                _ => return Err(Error::Config),
            };
            let host = Supervisor::open(Path::new(root), Duration::from_secs(3))?;
            runtime()?.block_on(async move {
                modelrelay::proxy::Simulation::bind(host, ([127, 0, 0, 1], port).into())
                    .await?
                    .serve()
                    .await
            })
        }
        (_, [root]) => {
            let root = Path::new(root);
            let summary = match action {
                "discover" => serde_json::to_string(&discover(root)?),
                "observe" => serde_json::to_string(
                    &Supervisor::open(root, Duration::from_secs(7))?.observe()?,
                ),
                "check" => {
                    let mut host = Supervisor::open(root, Duration::from_secs(3))?;
                    host.connect()?;
                    host.inspect()?;
                    serde_json::to_string(&host.status())
                }
                _ => return Err(Error::Config),
            }
            .map_err(|_| Error::Protocol)?;
            println!("{summary}");
            Ok(())
        }
        _ => Err(Error::Config),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error::Cancelled) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("blocked ({reason:?})");
            if reason == Error::Config {
                let action = std::env::args_os().nth(1);
                if let Some((name, usage, _)) = COMMANDS
                    .iter()
                    .find(|c| action.as_deref() == Some(std::ffi::OsStr::new(c.0)))
                {
                    eprintln!(
                        "Usage: modelrelay {name} {usage}\nRun modelrelay help {name} for an example."
                    );
                } else {
                    eprintln!("Unknown command. Run modelrelay --help to list commands.")
                }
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
