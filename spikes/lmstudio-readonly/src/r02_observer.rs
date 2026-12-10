//! Developer-test-only official SDK subprocess; no production caller.
use crate::{Error, UniqueValue, profile};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const SCRIPT: &str = "spikes/lmstudio-readonly/tools/r02-sdk-observer.mjs";
const SOURCE: &[u8] = include_bytes!("../tools/r02-sdk-observer.mjs");
pub const SECONDS: u64 = 10;

/// No inherited credentials or Node options. Windows OpenSSL needs its OS root
/// to locate the system entropy provider; obtain it from the OS, not the environment.
fn child_environment(command: &mut Command) -> Result<(), Error> {
    command.env_clear();
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
        }
        let mut buffer = vec![0u16; 32768];
        // SAFETY: buffer is writable for the supplied number of UTF-16 elements.
        let length = unsafe { GetWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
        if length == 0 || length as usize >= buffer.len() {
            return Err(Error::State);
        }
        let directory =
            std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length as usize]));
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(Error::State);
        }
        let directory = directory.canonicalize().map_err(|_| Error::State)?;
        command.env("SystemRoot", directory);
    }
    Ok(())
}

/// Paths/hashes are explicit, externally reviewed claims; child rechecks hashes before import.
pub fn configuration(
    node: &str,
    sdk: &str,
    node_hash: &str,
    sdk_hash: &str,
) -> Result<Value, Error> {
    if [node, sdk]
        .iter()
        .any(|p| !Path::new(p).is_absolute() || p.len() > 4096)
        || [node_hash, sdk_hash].iter().any(|h| {
            h.len() != 64
                || !h
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        || sdk_hash != "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66"
    {
        return Err(Error::InvalidResult);
    }
    Ok(
        json!({"script":SCRIPT,"script_source_utf8":std::str::from_utf8(SOURCE).map_err(|_| Error::State)?,"node_executable":node,"node_sha256":node_hash,"sdk_source":sdk,"sdk_sha256":sdk_hash,"sdk_version":"2.1.0","deadline_seconds":SECONDS,"trust":"explicit installed executable and SDK are trusted user-level code; not sandboxed"}),
    )
}
pub fn validate(v: &Value) -> Result<(), Error> {
    let field = |key| v[key].as_str().ok_or(Error::InvalidResult);
    if *v
        != configuration(
            field("node_executable")?,
            field("sdk_source")?,
            field("node_sha256")?,
            field("sdk_sha256")?,
        )?
    {
        return Err(Error::InvalidResult);
    }
    Ok(())
}
pub fn disk(root: &Path, v: &Value) -> Result<(), Error> {
    validate(v)?;
    let root = root.canonicalize().map_err(|_| Error::State)?;
    let script = root.join(SCRIPT).canonicalize().map_err(|_| Error::State)?;
    if !script.starts_with(&root) || std::fs::read(script).map_err(|_| Error::State)? != SOURCE {
        return Err(Error::InvalidResult);
    }
    // Installed paths are explicit trusted choices; the child rechecks SDK realpath and hashes.
    for key in ["node_executable", "sdk_source"] {
        let p = Path::new(v[key].as_str().ok_or(Error::InvalidResult)?);
        if !p.is_file() || !p.is_absolute() {
            return Err(Error::State);
        }
    }
    Ok(())
}
fn identity(a: &Value, b: &Value) -> bool {
    [
        "type",
        "modelKey",
        "identifier",
        "instanceReference",
        "deviceIdentifier",
    ]
    .iter()
    .all(|k| a.get(*k).is_some() && a.get(*k) == b.get(*k))
}
pub fn compare(
    v: &Value,
    config: &Value,
    info: &Value,
    load: &Value,
    prediction: &Value,
) -> Result<(), Error> {
    if v.as_object().map(|m| m.len()) != Some(8)
        || v["schema"] != "modelrelay-r02-sdk-observation-v1"
        || v["sdkVersion"] != config["sdk_version"]
        || v["sdkSHA256"] != config["sdk_sha256"]
        || v["nodeSHA256"] != config["node_sha256"]
        || !identity(&v["info"], info)
        || !identity(&v["afterInfo"], info)
    {
        return Err(Error::InvalidResult);
    }
    for (actual, expected) in [(&v["loadKV"], load), (&v["basePredictionKV"], prediction)] {
        if profile::fingerprint(actual).map_err(|_| Error::InvalidResult)?
            != profile::fingerprint(expected).map_err(|_| Error::InvalidResult)?
        {
            return Err(Error::InvalidResult);
        }
    }
    Ok(())
}
/// stdout file belongs to this run; no shell, no inherited credentials, no process-tree kill.
pub fn observe(root: &Path, config: &Value, output: &Path, total: Instant) -> Result<Value, Error> {
    launch(root, config, output, total, "--observe")
}
/// Checks installed identities/version without importing SDK or contacting a backend.
pub fn preflight(root: &Path, config: &Value, output: &Path, total: Instant) -> Result<(), Error> {
    let v = launch(root, config, output, total, "--preflight")?;
    if v != json!({"schema":"modelrelay-r02-sdk-preflight-v1","sdkVersion":config["sdk_version"],"sdkSHA256":config["sdk_sha256"],"nodeSHA256":config["node_sha256"]})
    {
        return Err(Error::InvalidResult);
    }
    Ok(())
}
fn output_directory(root: &Path, output: &Path) -> Result<(), Error> {
    let parent = output
        .parent()
        .ok_or(Error::State)?
        .canonicalize()
        .map_err(|_| Error::State)?;
    for allowed in ["local/r02-executor", "local/r03-executor"] {
        if let Ok(local) = root.join(allowed).canonicalize()
            && parent
                .strip_prefix(&local)
                .is_ok_and(|relative| relative.components().count() == 1)
        {
            return Ok(());
        }
    }
    Err(Error::State)
}
fn launch(
    root: &Path,
    config: &Value,
    output: &Path,
    total: Instant,
    mode: &str,
) -> Result<Value, Error> {
    disk(root, config)?;
    output_directory(root, output)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .map_err(|_| Error::State)?;
    let mut command = Command::new(config["node_executable"].as_str().ok_or(Error::State)?);
    command
        .arg(root.join(SCRIPT).canonicalize().map_err(|_| Error::State)?)
        .arg(mode)
        .arg(config["sdk_source"].as_str().ok_or(Error::State)?)
        .arg(config["sdk_sha256"].as_str().ok_or(Error::State)?)
        .arg(config["node_sha256"].as_str().ok_or(Error::State)?)
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(Stdio::null());
    child_environment(&mut command)?;
    run_child(
        command,
        output,
        total.min(Instant::now() + Duration::from_secs(SECONDS)),
    )
}
fn run_child(mut command: Command, output: &Path, deadline: Instant) -> Result<Value, Error> {
    if Instant::now() >= deadline {
        return Err(Error::Expired);
    }
    let mut child = command.spawn().map_err(|_| Error::State)?;
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err(Error::State)
                };
            }
            Ok(None) => {}
            Err(_) => break Err(Error::State),
        }
        if Instant::now() >= deadline {
            break Err(Error::Expired);
        }
        match std::fs::metadata(output) {
            Ok(m) if m.len() <= crate::MAX_MESSAGE_BYTES as u64 => {}
            _ => break Err(Error::TooLarge),
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if outcome.is_err() {
        // Only the child handle created above. Never kill any backend/external process.
        let _ = child.kill();
        let _ = child.wait();
        return outcome.map(|_| Value::Null);
    }
    if Instant::now() >= deadline {
        return Err(Error::Expired);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(output)
        .map_err(|_| Error::State)?
        .take(crate::MAX_MESSAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::State)?;
    if bytes.len() > crate::MAX_MESSAGE_BYTES {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice::<UniqueValue>(&bytes)
        .map(|v| v.0)
        .map_err(|_| Error::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Value {
        let exe = std::env::current_exe().unwrap();
        configuration(
            exe.to_str().unwrap(),
            exe.to_str().unwrap(),
            &"a".repeat(64),
            "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66",
        )
        .unwrap()
    }
    fn snapshot() -> (Value, Value, Value, Value) {
        let c = config();
        let i = json!({"type":"llm","modelKey":"synthetic/model","identifier":"test","instanceReference":"ref","deviceIdentifier":null});
        let l = json!({"fields": (0..40).map(|n| json!({"key":format!("load.{n}"),"value":n})).collect::<Vec<_>>()});
        let p = json!({"fields": (0..9).map(|n| json!({"key":format!("prediction.{n}"),"value":n})).collect::<Vec<_>>()});
        (
            json!({"schema":"modelrelay-r02-sdk-observation-v1","sdkVersion":"2.1.0","sdkSHA256":c["sdk_sha256"],"nodeSHA256":c["node_sha256"],"info":i,"afterInfo":i,"loadKV":l,"basePredictionKV":p}),
            i,
            l,
            p,
        )
    }
    #[test]
    fn observer_output_accepts_only_bounded_r02_or_r03_run_directory() {
        let root =
            std::env::temp_dir().join(format!("modelrelay-observer-{}", rand::random::<u64>()));
        for path in [
            "local/r02-executor/run",
            "local/r03-executor/run",
            "local/unrelated/run",
            "local/r03-executor/run/nested",
        ] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        assert!(output_directory(&root, &root.join("local/r02-executor/run/sdk.json")).is_ok());
        assert!(output_directory(&root, &root.join("local/r03-executor/run/sdk.json")).is_ok());
        for path in [
            "local/unrelated/run/sdk.json",
            "local/r03-executor/sdk.json",
            "local/r03-executor/run/nested/sdk.json",
        ] {
            assert!(output_directory(&root, &root.join(path)).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn full_maps_identity_and_claims_are_exact() {
        let (v, i, l, p) = snapshot();
        assert!(compare(&v, &config(), &i, &l, &p).is_ok());
        for field in ["info", "afterInfo"] {
            for key in [
                "type",
                "modelKey",
                "identifier",
                "instanceReference",
                "deviceIdentifier",
            ] {
                let mut bad = v.clone();
                bad[field][key] = json!("wrong");
                assert!(compare(&bad, &config(), &i, &l, &p).is_err());
                bad[field].as_object_mut().unwrap().remove(key);
                assert!(compare(&bad, &config(), &i, &l, &p).is_err());
            }
        }
        for field in ["loadKV", "basePredictionKV"] {
            for fault in 0..4 {
                let mut bad = v.clone();
                let a = bad[field]["fields"].as_array_mut().unwrap();
                match fault {
                    0 => {
                        a.pop();
                    }
                    1 => {
                        a.push(json!({"key":"unknown","value":1}));
                    }
                    2 => {
                        a.push(a[0].clone());
                    }
                    _ => {
                        a[0]["value"] = json!("wrong");
                    }
                }
                assert!(compare(&bad, &config(), &i, &l, &p).is_err());
            }
        }
        for key in ["schema", "sdkVersion", "sdkSHA256", "nodeSHA256"] {
            let mut bad = v.clone();
            bad[key] = json!("drift");
            assert!(compare(&bad, &config(), &i, &l, &p).is_err());
        }
    }
    #[test]
    fn script_identity_drift_and_path_escape_block() {
        let base =
            std::env::temp_dir().join(format!("modelrelay-observer-{}", rand::random::<u64>()));
        std::fs::create_dir_all(base.join("spikes/lmstudio-readonly/tools")).unwrap();
        let script = base.join(SCRIPT);
        std::fs::write(&script, SOURCE).unwrap();
        assert!(disk(&base, &config()).is_ok());
        std::fs::write(&script, b"drift").unwrap();
        assert!(disk(&base, &config()).is_err());
        let mut bad = config();
        bad["script"] = json!("../escape");
        assert!(validate(&bad).is_err());
        bad = config();
        bad["script_source_utf8"] = json!("drift");
        assert!(validate(&bad).is_err());
        bad = config();
        bad["node_executable"] = json!("relative");
        assert!(validate(&bad).is_err());
        std::fs::remove_dir_all(base).unwrap();
    }
    // Explicit installed test interpreter; this fixture never imports the SDK or opens sockets.
    #[cfg(windows)]
    #[test]
    fn owned_child_success_timeout_nonzero_malformed_oversize_and_duplicate() {
        let base = std::env::temp_dir().join(format!(
            "modelrelay-observer-child-{}",
            rand::random::<u64>()
        ));
        std::fs::create_dir(&base).unwrap();
        for (n, source, ok) in [
            (
                0,
                "import {randomBytes} from 'node:crypto'; if(randomBytes(18).length!==18 || Object.keys(process.env).some(k=>k.toLowerCase()!=='systemroot')) process.exit(1); process.stdout.write('{\"ok\":true}')",
                true,
            ),
            (1, "setInterval(()=>{},1000)", false),
            (2, "process.exit(1)", false),
            (3, "process.stdout.write('malformed')", false),
            (4, "process.stdout.write('x'.repeat(1048577))", false),
            (5, "process.stdout.write('{\"a\":1,\"a\":2}')", false),
        ] {
            let script = base.join(format!("fixture-{n}.mjs"));
            std::fs::write(&script, source).unwrap();
            let output = base.join(format!("output-{n}.json"));
            let file = std::fs::File::create(&output).unwrap();
            let mut command = Command::new("C:/Program Files/nodejs/node.exe");
            command
                .arg(&script)
                .stdin(Stdio::null())
                .stdout(file)
                .stderr(Stdio::null());
            child_environment(&mut command).unwrap();
            let start = Instant::now();
            let result = run_child(
                command,
                &output,
                start + Duration::from_millis(if n == 1 { 100 } else { 2000 }),
            );
            assert_eq!(result.is_ok(), ok, "fixture {n}");
            assert!(start.elapsed() < Duration::from_secs(3));
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
