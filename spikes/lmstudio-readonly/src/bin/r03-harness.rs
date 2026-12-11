use modelrelay_lmstudio_readonly_protocol_spike::{Error, r03_harness as r};
use std::{
    io::{self, Read},
    path::Path,
};
fn read(path: &str) -> Result<Vec<u8>, Error> {
    let mut b = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| Error::State)?
        .take(1_048_577)
        .read_to_end(&mut b)
        .map_err(|_| Error::State)?;
    if b.len() > 1_048_576 {
        return Err(Error::TooLarge);
    }
    Ok(b)
}
fn run() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = match args.as_slice() {
        [mode, uuid, model, expires, node, sdk, node_hash, sdk_hash]
            if mode == "plan" || mode == "plan-tool-followup" =>
        {
            r::plan_for_mode(
                uuid,
                model,
                expires.parse().map_err(|_| Error::State)?,
                &modelrelay_lmstudio_readonly_protocol_spike::r02_observer::configuration(
                    node, sdk, node_hash, sdk_hash,
                )?,
                if mode == "plan" {
                    r::ExperimentMode::FullFive
                } else {
                    r::ExperimentMode::ToolFollowup
                },
            )?
        }
        [mode, manifest, receipt, token] if mode == "execute" => {
            r::execute(&read(manifest)?, &read(receipt)?, token, Path::new("."))?
        }
        _ => return Err(Error::State),
    };
    use std::io::Write;
    io::stdout()
        .write_all(
            serde_json::to_string_pretty(&value)
                .map_err(|_| Error::State)?
                .as_bytes(),
        )
        .map_err(|_| Error::State)?;
    Ok(())
}
fn main() {
    if run().is_err() {
        eprintln!(
            "BLOCKED: no retry or force cleanup; backend left running; inspect manually. Usage: plan|plan-tool-followup <v4-uuid> <model-key> <expires-unix> <absolute-node-exe> <absolute-sdk-mjs> <node-sha256> <sdk-sha256> | execute <reviewed-manifest.json> <separate-operator-consent.json> <approval-token>. Raw identities only to ignored local output."
        );
        std::process::exit(2);
    }
}
