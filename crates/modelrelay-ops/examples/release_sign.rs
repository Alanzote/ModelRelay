//! Ed25519 release signing & verification utility for CI (`release.yml`) and offline tests.
//!
//! Private seeds are NEVER accepted via CLI flags (read from `MODELRELAY_RELEASE_SIGNING_KEY`
//! or stdin only) and are never logged.
use modelrelay_ops::update::trust::{
    decode_hex32, encode_hex, public_key_from_seed, sign_manifest_bytes, verify_manifest_signature,
};
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("release_sign error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("usage: release_sign <keygen|sign|verify> ...".to_owned());
    };
    match cmd {
        "keygen" => {
            let mut seed = [0u8; 32];
            getrandom_seed(&mut seed)?;
            let pubkey = public_key_from_seed(&seed);
            println!("PRIVATE_SEED_HEX={}", encode_hex(&seed));
            println!("PUBLIC_KEY_HEX={}", encode_hex(&pubkey));
            Ok(())
        }
        "sign" => {
            let manifest = arg_value(&args, "--manifest")?;
            let key_id = arg_value(&args, "--key-id")?;
            let out = arg_value(&args, "--out")?;
            let seed_hex = match env::var("MODELRELAY_RELEASE_SIGNING_KEY") {
                Ok(v) if !v.trim().is_empty() => v,
                _ => {
                    let mut buf = String::new();
                    io::stdin()
                        .read_to_string(&mut buf)
                        .map_err(|e| format!("failed reading signing key from stdin: {e}"))?;
                    buf
                }
            };
            let seed = decode_hex32(&seed_hex)?;
            let raw =
                fs::read(&manifest).map_err(|e| format!("cannot read manifest {manifest}: {e}"))?;
            let env = sign_manifest_bytes(&raw, &key_id, &seed)?;
            let mut text = serde_json::to_string_pretty(&env)
                .map_err(|e| format!("serialize signature: {e}"))?;
            text.push('\n');
            fs::write(&out, text.as_bytes())
                .map_err(|e| format!("cannot write signature {out}: {e}"))?;
            let pk = public_key_from_seed(&seed);
            println!(
                "Signed {manifest} -> {out} (key_id={key_id}, pubkey={})",
                encode_hex(&pk)
            );
            Ok(())
        }
        "verify" => {
            let manifest = PathBuf::from(arg_value(&args, "--manifest")?);
            let sig = PathBuf::from(arg_value(&args, "--sig")?);
            let key_id = arg_value(&args, "--key-id")?;
            let pubkey_hex = arg_value(&args, "--pubkey")?;
            let pk = decode_hex32(&pubkey_hex)?;
            let raw_m = fs::read(&manifest)
                .map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
            let raw_s =
                fs::read(&sig).map_err(|e| format!("cannot read {}: {e}", sig.display()))?;
            let verified = verify_manifest_signature(&raw_m, &raw_s, &[(key_id, pk)])?;
            println!(
                "Verified {} (key_id={}, sha256={})",
                manifest.display(),
                verified.key_id,
                verified.manifest_sha256
            );
            Ok(())
        }
        other => Err(format!(
            "unknown subcommand '{other}' (expected keygen, sign, or verify)"
        )),
    }
}

fn arg_value(args: &[String], flag: &str) -> Result<String, String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .ok_or_else(|| format!("missing required flag {flag}"))
}

fn getrandom_seed(out: &mut [u8; 32]) -> Result<(), String> {
    use ring::rand::{SecureRandom, SystemRandom};
    SystemRandom::new()
        .fill(out)
        .map_err(|_| "OS CSPRNG failed while generating Ed25519 seed".to_owned())
}
