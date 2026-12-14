//! Direct operator entry point for a trusted, reviewed portable installation.
use crate::{
    Error, Result, Supervisor,
    config::{child, pin_image, read},
    executable_hash, proxy,
};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{BufRead, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};

const REQUESTS: u64 = 32;
const SECONDS: u64 = 1800;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    relay_sha256: String,
    manifest_sha256: String,
}

fn checked(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    const REPARSE_POINT: u32 = 0x400;
    if fs::symlink_metadata(&path)
        .map_err(|_| Error::File)?
        .file_attributes()
        & REPARSE_POINT
        != 0
        || child(parent, name)? != path
    {
        return Err(Error::Path);
    }
    Ok(path)
}

struct Preset {
    host: Supervisor,
    files: [File; 3],
}

impl Preset {
    fn verify(root: &Path, pins: &Pins) -> Result<Self> {
        let plugins = checked(root, "plugins")?;
        let mut entries = fs::read_dir(&plugins).map_err(|_| Error::File)?;
        let entry = entries
            .next()
            .ok_or(Error::Manifest)?
            .map_err(|_| Error::File)?;
        let name = entry.file_name();
        let native = checked(&plugins, name.to_str().ok_or(Error::Path)?)?;
        if entries.next().is_some() {
            return Err(Error::Duplicate);
        }
        let relay = pin_image(&checked(root, "relay.json")?, &pins.relay_sha256)?;
        let manifest = pin_image(&checked(&native, "plugin.json")?, &pins.manifest_sha256)?;
        let host = Supervisor::open(root, Duration::from_secs(15))?;
        let image = checked(
            &native,
            host.plugin
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or(Error::Path)?,
        )?;
        let backend = &host.config.backends[0];
        if host.plugin.path != image
            || backend.endpoint.ip() != std::net::Ipv4Addr::LOCALHOST
            || !host
                .plugin
                .manifest
                .capabilities
                .iter()
                .any(|s| s == "qualification")
        {
            return Err(Error::Unsupported);
        }
        let exe = pin_image(&image, &backend.sha256)?;
        Ok(Self {
            host,
            files: [relay, manifest, exe],
        })
    }

    fn stage(self, root: &Path, pins: &Pins) -> Result<Self> {
        fs::create_dir(root).map_err(|_| Error::File)?;
        fs::create_dir(root.join("plugins")).map_err(|_| Error::File)?;
        let plugins = checked(root, "plugins")?;
        fs::create_dir(plugins.join("native")).map_err(|_| Error::File)?;
        checked(&plugins, "native")?;
        let folder = plugins.join("native");
        let image = self.host.plugin.path.file_name().ok_or(Error::Path)?;
        let paths = [
            root.join("relay.json"),
            folder.join("plugin.json"),
            folder.join(image),
        ];
        for (path, mut source) in paths.into_iter().zip(self.files) {
            let mut target = File::create_new(path).map_err(|_| Error::File)?;
            std::io::copy(&mut source, &mut target).map_err(|_| Error::File)?;
            target.sync_all().map_err(|_| Error::File)?;
        }
        Self::verify(root, pins)
    }
}

// A terminal journal stage alone cannot distinguish drain from process loss.
// A failed read-only preflight has its own receipt. After startup only
// successful drain with all admissions completed can close the journal.
fn history(base: &Path) -> Result<()> {
    match fs::symlink_metadata(base.join("runs")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        _ => {}
    }
    let runs = checked(base, "runs")?;
    for item in fs::read_dir(&runs).map_err(|_| Error::File)? {
        let name = item.map_err(|_| Error::File)?.file_name();
        let root = checked(&runs, name.to_str().ok_or(Error::Path)?)?;
        let state = checked(&root, ".modelrelay")?;
        let journal = checked(&state, "qualification-v1")?;
        let digest = executable_hash(&checked(&journal, "history")?)?;
        let receipt = if journal
            .join("preflight-failed.sha256")
            .try_exists()
            .map_err(|_| Error::File)?
        {
            "preflight-failed.sha256"
        } else {
            "completed.sha256"
        };
        if read(&checked(&journal, receipt)?, 64)? != digest.as_bytes() {
            return Err(Error::Blocked);
        }
    }
    Ok(())
}

pub(crate) fn record_failed_preflight(root: &Path) -> Result<()> {
    let journal = checked(&checked(root, ".modelrelay")?, "qualification-v1")?;
    let digest = executable_hash(&checked(&journal, "history")?)?;
    write_receipt(&journal.join("preflight-failed.sha256"), &digest)
}

fn write_receipt(path: &Path, digest: &str) -> Result<()> {
    let mut receipt = File::create_new(path).map_err(|_| Error::File)?;
    receipt
        .write_all(digest.as_bytes())
        .and_then(|_| receipt.sync_all())
        .map_err(|_| Error::File)
}

pub async fn run(port: u16, doctor: bool) -> Result<()> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| Error::Path)?;
    let base = exe.parent().ok_or(Error::Path)?;
    let load = || {
        let root = checked(base, "live")?;
        let pins: Pins = serde_json::from_slice(&read(&checked(&root, "pins.json")?, 4096)?)
            .map_err(|_| Error::Config)?;
        let preset = Preset::verify(&root, &pins)?;
        Ok::<_, Error>((pins, preset))
    };
    let (pins, preset) = load().inspect_err(|_| eprintln!("Missing or invalid live preset, unsafe path or hash mismatch. Restore the reviewed live/ folder beside modelrelay.exe with pins.json, relay.json and exactly one pinned qualification plugin."))?;
    let backend = &preset.host.config.backends[0];
    if port == backend.endpoint.port() {
        eprintln!("Listener and backend must use different ports. Choose another --port.");
        return Err(Error::Endpoint);
    }
    // Reserve the address without queuing any traffic while awaiting consent.
    let socket = proxy::exclusive_socket(([127, 0, 0, 1], port).into()).inspect_err(|_| {
        eprintln!("Loopback port {port} is occupied or unavailable. Run modelrelay status and check for another proxy.");
    })?;
    let address = socket.local_addr().map_err(|_| Error::Endpoint)?;
    let check_runs = || {
        history(base).inspect_err(|_| eprintln!("Active, blocked, interrupted or unverifiable run under runs/. Check modelrelay status. Preserve history and independently resolve any outstanding work before archiving the affected run outside runs/."))
    };
    check_runs()?;
    if doctor {
        println!(
            "Live preset and port {address} verified offline. Backend was not contacted.\nNext, ensure the backend is idle and empty, then run modelrelay start."
        );
        return Ok(());
    }
    eprintln!(
        "Supervised live listener http://{address} | backend {} at {}\nPlugin {} SHA-256 {}\nRelay SHA-256 {} | manifest SHA-256 {}",
        backend.id,
        backend.endpoint,
        backend.plugin,
        backend.sha256,
        pins.relay_sha256,
        pins.manifest_sha256
    );
    for route in &preset.host.config.routes {
        eprintln!("Route {} -> profile {}", route.id, route.profile);
    }
    eprintln!(
        "Limit {REQUESTS} requests / {SECONDS} seconds. Requires exclusive use of an idle, empty backend throughout startup and exclusive use for the entire run. Requests may load and unload models. Idle detection is experimental. Identifier-only unload can race with replacement. Exit leaves residents in place.\nType START to accept these risks and begin, or press Enter to cancel."
    );
    let mut answer = Vec::new();
    if std::io::stdin()
        .lock()
        .take(8)
        .read_until(b'\n', &mut answer)
        .is_err()
        || !matches!(answer.as_slice(), b"START\n" | b"START\r\n")
    {
        eprintln!("Cancelled. No backend access.");
        return Err(Error::Cancelled);
    }
    let guard = proxy::reserve_endpoint(backend.endpoint.port()).inspect_err(|_| {
        eprintln!(
            "Backend already reserved or unavailable. Check modelrelay status before retrying."
        )
    })?;
    check_runs()?;
    let listener = socket.listen(128).map_err(|_| Error::Endpoint)?;
    let runs = base.join("runs");
    match fs::create_dir(&runs) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err(Error::File),
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| Error::File)?
        .as_nanos();
    let root = checked(base, "runs")?.join(format!("run-{stamp}-{}", std::process::id()));
    let staged = preset.stage(&root, &pins).inspect_err(|_| eprintln!("Could not create a fresh verified run. Check runs/ permissions and preserve any partial history."))?;
    eprintln!("Run directory {}", root.display());
    let digest = proxy::serve_qualification(staged.host, &pins.relay_sha256, REQUESTS, SECONDS, guard, listener, Some(&root))
        .await.inspect_err(|_| {
            if !root.join(".modelrelay/qualification-v1/preflight-failed.sha256").exists() {
                eprintln!("Run incomplete. Preserve this run and verify outstanding work independently. No automatic cleanup.");
            }
        })?
        .ok_or(Error::Blocked)?;
    write_receipt(
        &root.join(".modelrelay/qualification-v1/completed.sha256"),
        &digest,
    )
}
