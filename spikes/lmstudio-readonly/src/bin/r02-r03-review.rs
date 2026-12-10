//! Offline only: stdout manifest generation or bounded stdin validation. No sockets.
use modelrelay_lmstudio_readonly_protocol_spike::review_manifest::Manifest;
use std::io::{self, Read};
fn run() -> Result<(), ()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode, uuid, model] if mode == "plan" => {
            let p = Manifest::generate(uuid, model).map_err(|_| ())?;
            println!(
                "{}",
                serde_json::to_string_pretty(p.json()).map_err(|_| ())?
            );
        }
        [mode, uuid, model] if mode == "preflight" => {
            let mut bytes = Vec::new();
            io::stdin()
                .take(1_048_577)
                .read_to_end(&mut bytes)
                .map_err(|_| ())?;
            Manifest::validate_expected(&bytes, uuid, model).map_err(|_| ())?;
            println!(
                "offline-passed: exact versioned manifest; live-not-run; all live operations blocked; consent ungranted"
            );
        }
        _ => return Err(()),
    }
    Ok(())
}
fn main() {
    if run().is_err() {
        eprintln!(
            "rejected: use plan <lowercase-v4-uuid> <exact-model-key> or preflight <expected-uuid> <expected-model-key> < manifest.json; offline only"
        );
        std::process::exit(2);
    }
}
