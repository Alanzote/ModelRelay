use modelrelay::{Error, Supervisor, discover};
use std::{path::Path, process::ExitCode, time::Duration};
fn run() -> Result<String, Error> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [action, root] = args.as_slice() else {
        return Err(Error::Config);
    };
    let root = Path::new(root);
    match action.to_str() {
        Some("simulate") => {
            let host = Supervisor::open(root, Duration::from_secs(3))?;
            return tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| Error::Launch)?
                .block_on(async move {
                    let proxy =
                        modelrelay::proxy::Simulation::bind(host, ([127, 0, 0, 1], 0).into())
                            .await?;
                    println!("simulation http://{}", proxy.address()?);
                    proxy.serve().await?;
                    Ok(String::new())
                });
        }
        Some("discover") => serde_json::to_string(&discover(root)?),
        Some("observe") => {
            let host = Supervisor::open(root, Duration::from_secs(7))?;
            serde_json::to_string(&host.observe()?)
        }
        Some("check") => {
            let mut host = Supervisor::open(root, Duration::from_secs(3))?;
            host.connect()?;
            host.inspect()?;
            serde_json::to_string(&host.status())
        }
        _ => return Err(Error::Config),
    }
    .map_err(|_| Error::Protocol)
}
fn main() -> ExitCode {
    match run() {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!(
                "blocked ({reason:?}). Usage: modelrelay discover|check|observe|simulate DIRECTORY"
            );
            ExitCode::FAILURE
        }
    }
}
