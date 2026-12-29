//! Direct operator entry point for a trusted, reviewed portable installation.
use crate::{
    Error, Result, Supervisor,
    config::{child, pin_image, read},
    executable_hash, platform,
    plugin_host::{PinEntry, PinsFile, load_pins},
    proxy, sha256,
};
mod desktop;
mod interruption;
#[cfg(windows)]
use interruption::Pending;
#[cfg(windows)]
use interruption::event;
pub(crate) use interruption::{blocked, event as diagnostic, preflight_failed};
use modelrelay_plugin_sdk::provider::ProviderRouteSpec;
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

#[cfg(windows)]
use crate::control::{generation, peer, request};
#[cfg(windows)]
use std::os::windows::{
    ffi::OsStrExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
#[cfg(windows)]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, ServerOptions},
    time::timeout,
};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::WAIT_TIMEOUT,
    System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW,
        GetCurrentProcess, GetExitCodeProcess, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
        TerminateProcess, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId},
};

#[cfg(windows)]
fn launch_name(id: &str) -> String {
    format!(r"\\.\pipe\ModelRelay-launch-{id}")
}

static LAST_STARTUP_DETAIL: Mutex<Option<String>> = Mutex::new(None);

pub fn take_last_startup_detail() -> Option<String> {
    LAST_STARTUP_DETAIL.lock().unwrap().take()
}

/// Opt-in helper for Setup Wizard model discovery: verifies the draft desktop policy
/// (Windows Authenticode or SHA-256 + canonical executable path), starts the local backend
/// app (and service listener if configured) until it listens on `port`, and leaves it open
/// without claiming a relay run lock. Never loads any model.
pub async fn ensure_desktop_ready_for_discovery(desktop_json: &str, port: u16) -> Result<()> {
    if port == 0 {
        return Err(Error::Config);
    }
    let desk: desktop::Desktop = serde_json::from_str(desktop_json).map_err(|_| Error::Config)?;
    let _run = desk.ensure(port, false).await?;
    Ok(())
}

#[cfg(windows)]
pub(crate) struct Launch(
    NamedPipeClient,
    pub(crate) Option<desktop::DesktopRun>,
    Option<Pending>,
);
#[cfg(windows)]
impl Launch {
    pub(crate) async fn ready(&mut self) -> Result<()> {
        if let Some(pending) = self.2.take() {
            self.1.as_ref().ok_or(Error::Blocked)?.verify_listener()?;
            pending.resolve()?;
        }
        timeout(Duration::from_secs(8), async {
            self.0.write_u8(1).await.map_err(|_| Error::Disconnected)?;
            if self.0.read_u8().await.map_err(|_| Error::Disconnected)? != 1 {
                return Err(Error::Protocol);
            }
            self.0.write_u8(2).await.map_err(|_| Error::Disconnected)
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    pub(crate) async fn fail(&mut self, detail: Option<&str>) {
        let Some(detail) = detail.and_then(crate::ipc::sanitize_detail) else {
            return;
        };
        let bytes = detail.as_bytes();
        let Ok(len) = u16::try_from(bytes.len()) else {
            return;
        };
        let _ = timeout(Duration::from_secs(2), async {
            self.0.write_u8(0).await?;
            self.0.write_u16(len).await?;
            self.0.write_all(bytes).await?;
            self.0.flush().await
        })
        .await;
    }
}

#[cfg(not(windows))]
pub(crate) struct Launch(pub(crate) (), pub(crate) Option<desktop::DesktopRun>);
#[cfg(not(windows))]
impl Launch {
    pub(crate) async fn ready(&mut self) -> Result<()> {
        Err(Error::Unsupported)
    }

    pub(crate) async fn fail(&mut self, _detail: Option<&str>) {}
}

fn operator_exe() -> Result<PathBuf> {
    let cur = std::env::current_exe().map_err(|_| Error::Path)?;
    if cur
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| platform::is_binary_name(n, platform::TRAY_BINARY))
    {
        Ok(cur.with_file_name(platform::CLI_BINARY))
    } else {
        Ok(cur)
    }
}

// Even with redirected stdio, inheriting the caller's other pipe handles
// keeps PowerShell and captured CLI invocations waiting for the server to exit.
#[cfg(windows)]
fn spawn_operator(parent: &str) -> Result<(OwnedHandle, u32)> {
    let exe = operator_exe()?;
    spawn_detached_exe(&exe, platform::CLI_BINARY, &format!("__operator {parent}"))
}

#[cfg(windows)]
pub fn spawn_tray(port: u16) -> Result<(OwnedHandle, u32)> {
    let exe = std::env::current_exe()
        .map_err(|_| Error::Path)?
        .with_file_name(platform::TRAY_BINARY);
    if !exe.is_file() {
        eprintln!(
            "Place {} beside {} and try again.",
            platform::TRAY_BINARY,
            platform::CLI_BINARY
        );
        return Err(Error::File);
    }
    spawn_detached_exe(&exe, platform::TRAY_BINARY, &format!("--port {port}"))
}

#[cfg(windows)]
pub fn launch_tray(port: u16) -> Result<()> {
    let (child, child_pid) = spawn_tray(port)?;
    let class: Vec<u16> = "ModelRelay.Tray.Window".encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "ModelRelay".encode_utf16().chain([0]).collect();
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        let mut pid = 0u32;
        // SAFETY: both strings are NUL-terminated for the duration of the call.
        unsafe {
            let h = FindWindowW(class.as_ptr(), title.as_ptr());
            if !h.is_null() {
                GetWindowThreadProcessId(h, &mut pid);
            }
        }
        if pid == child_pid {
            println!(
                "ModelRelay tray is open. Look for the M icon in the notification area or hidden icons."
            );
            return Ok(());
        }
        // SAFETY: owned child process handle remains valid throughout this bounded wait.
        if unsafe { WaitForSingleObject(child.as_raw_handle(), 40) } != WAIT_TIMEOUT {
            let mut exit_code = 1u32;
            let got = unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut exit_code) } != 0;
            if got && exit_code == 0 {
                println!("ModelRelay tray is already open; focused the existing companion window.");
                return Ok(());
            }
            eprintln!("Tray startup failed or notification icon unavailable.");
            return Err(Error::Launch);
        }
    }
    Err(Error::Timeout)
}

#[cfg(not(windows))]
pub fn launch_tray(_port: u16) -> Result<()> {
    Err(Error::Unsupported)
}

// A hidden console does not separate a child from its launcher's job.
// Check all jobs, since breakaway can stop partway up a nested job chain.
#[cfg(windows)]
fn outside_jobs(process: windows_sys::Win32::Foundation::HANDLE) -> Result<()> {
    let mut member = 0;
    // SAFETY: caller retains this process handle. Null queries membership in any job.
    if unsafe {
        windows_sys::Win32::System::JobObjects::IsProcessInJob(
            process,
            std::ptr::null_mut(),
            &mut member,
        )
    } == 0
        || member != 0
    {
        return Err(Error::Unverified);
    }
    Ok(())
}

#[cfg(windows)]
pub fn verify_independent_host() -> Result<()> {
    // SAFETY: borrowed pseudo-handle for the calling process.
    outside_jobs(unsafe { GetCurrentProcess() })
}

#[cfg(not(windows))]
pub fn verify_independent_host() -> Result<()> {
    Ok(())
}

/// Re-launch the current executable detached from a breakaway-permitting launcher job
/// (such as Windows Explorer's PCA/shell job), verifying job independence before the child runs.
#[cfg(windows)]
pub fn relaunch_self_outside_jobs(arguments: &str) -> Result<()> {
    let exe_path = std::env::current_exe().map_err(|_| Error::Path)?;
    let exe_name = exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("modelrelay-tray.exe");
    let image: Vec<u16> = exe_path.as_os_str().encode_wide().chain([0]).collect();
    let cmd = if arguments.is_empty() {
        format!("\"{exe_name}\"\0")
    } else {
        format!("\"{exe_name}\" {arguments}\0")
    };
    let mut args: Vec<u16> = cmd.encode_utf16().collect();
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: image and writable command line remain valid throughout CreateProcessW.
    unsafe {
        if CreateProcessW(
            image.as_ptr(),
            args.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_BREAKAWAY_FROM_JOB | CREATE_SUSPENDED,
            std::ptr::null(),
            std::ptr::null(),
            &startup,
            &mut info,
        ) == 0
        {
            return Err(Error::Launch);
        }
        let thread = OwnedHandle::from_raw_handle(info.hThread);
        let child = OwnedHandle::from_raw_handle(info.hProcess);
        if outside_jobs(child.as_raw_handle()).is_err() {
            TerminateProcess(child.as_raw_handle(), 1);
            return Err(Error::Unverified);
        }
        if ResumeThread(thread.as_raw_handle()) == u32::MAX {
            TerminateProcess(child.as_raw_handle(), 1);
            return Err(Error::Launch);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn relaunch_self_outside_jobs(_arguments: &str) -> Result<()> {
    Err(Error::Unsupported)
}

#[cfg(windows)]
fn spawn_detached_exe(
    exe_path: &Path,
    exe_name: &str,
    arguments: &str,
) -> Result<(OwnedHandle, u32)> {
    let image: Vec<u16> = exe_path.as_os_str().encode_wide().chain([0]).collect();
    let mut args: Vec<u16> = format!("{exe_name} {arguments}\0").encode_utf16().collect();
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: both strings are terminated and the writable command line is
    // live throughout the call. No shell, inherited handles or shared console.
    unsafe {
        if CreateProcessW(
            image.as_ptr(),
            args.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB,
            std::ptr::null(),
            std::ptr::null(),
            &startup,
            &mut info,
        ) == 0
        {
            eprintln!("Could not launch an independent host. Open ModelRelay from File Explorer.");
            return Err(Error::Launch);
        }
        drop(OwnedHandle::from_raw_handle(info.hThread));
        let child = OwnedHandle::from_raw_handle(info.hProcess);
        outside_jobs(child.as_raw_handle()).inspect_err(|_| {
            eprintln!("Cannot verify independence from the launcher job. Open ModelRelay from File Explorer.");
        })?;
        Ok((child, info.dwProcessId))
    }
}

#[cfg(windows)]
async fn launch(address: std::net::SocketAddr, digest: &str) -> Result<()> {
    // SAFETY: borrowed pseudo-handle for this process.
    let parent = generation(unsafe { GetCurrentProcess() }, std::process::id())?;
    let mut pipe = ServerOptions::new()
        .reject_remote_clients(true)
        .first_pipe_instance(true)
        .create(launch_name(&parent))
        .map_err(|_| Error::Launch)?;
    let (child, pid) = spawn_operator(&parent)?;
    let id = generation(child.as_raw_handle(), pid)?;
    let result = timeout(Duration::from_secs(60), async {
        pipe.connect().await.map_err(|_| Error::Launch)?;
        let (_process, actual) = peer(pipe.as_raw_handle(), false)?;
        if actual != id {
            return Err(Error::Unverified);
        }
        pipe.write_u16(address.port())
            .await
            .map_err(|_| Error::Disconnected)?;
        pipe.write_all(digest.as_bytes())
            .await
            .map_err(|_| Error::Disconnected)?;
        let status = pipe.read_u8().await.map_err(|_| Error::Disconnected)?;
        if status == 0 {
            if let Ok(len) = pipe.read_u16().await {
                let len = usize::from(len);
                if len > 0 && len <= crate::ipc::MAX_DETAIL_LEN {
                    let mut buf = vec![0u8; len];
                    if pipe.read_exact(&mut buf).await.is_ok()
                        && let Ok(raw) = std::str::from_utf8(&buf)
                        && let Some(clean) = crate::ipc::sanitize_detail(raw)
                    {
                        *LAST_STARTUP_DETAIL.lock().unwrap() = Some(clean);
                    }
                }
            }
            return Err(Error::Launch);
        }
        if status != 1 {
            return Err(Error::Launch);
        }
        let status = request(&id, false).await?;
        if status.listener != address
            || status.mode != "operator"
            || status.blocked
            || status.draining
        {
            return Err(Error::Unverified);
        }
        pipe.write_u8(1).await.map_err(|_| Error::Disconnected)?;
        if pipe.read_u8().await.map_err(|_| Error::Disconnected)? != 2 {
            return Err(Error::Protocol);
        }
        // SAFETY: the child handle remains owned throughout this check.
        if unsafe { WaitForSingleObject(child.as_raw_handle(), 0) }
            != windows_sys::Win32::Foundation::WAIT_TIMEOUT
        {
            return Err(Error::Launch);
        }
        Ok(())
    })
    .await
    .map_err(|_| Error::Timeout)?;
    if result.is_err() {
        // A disconnected startup pipe can precede process teardown. Give
        // the child time to release its image and flush diagnostics.
        drop(pipe);
        // SAFETY: the retained handle identifies only our launch child.
        unsafe {
            WaitForSingleObject(child.as_raw_handle(), 1000);
        }
    }
    result.inspect_err(|_| {
        if let Some(detail) = LAST_STARTUP_DETAIL.lock().unwrap().as_deref() {
            eprintln!("Background startup failed: {detail}");
        } else {
            eprintln!(
                "Background startup failed. Check the idle, empty backend, port and runs/ history."
            );
        }
    })?;
    println!("operator http://{address}\nRun {id} | modelrelay stop --run {id}");
    Ok(())
}

#[cfg(not(windows))]
async fn launch(_address: std::net::SocketAddr, _digest: &str) -> Result<()> {
    Err(Error::Unsupported)
}

/// Read the reviewed operator preset without connecting to or starting a backend.
/// The digest covers both pin files, including the verified relay.json hash.
pub fn provider_routes(base: &Path) -> Result<(String, Vec<ProviderRouteSpec>)> {
    let (_guards, digest, _, preset) = preset(base)?;
    let config = &preset.host.config;
    let routes = config
        .routes
        .iter()
        .map(|route| {
            let profile = config
                .profiles
                .iter()
                .find(|p| p.id == route.profile)
                .ok_or(Error::Config)?;
            Ok(ProviderRouteSpec {
                id: route.id.clone(),
                context: profile.context,
                input_limit: route.input_limit,
                output_cap: route.output_cap,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((digest, routes))
}

fn preset(base: &Path) -> Result<([File; 2], String, Pins, Preset)> {
    let config_root = checked(base, "config")?;
    let plugins_root = checked(base, "plugins")?;
    let config_pins_path = checked(&config_root, "pins.json")?;
    let plugin_pins_path = checked(&plugins_root, "pins.json")?;
    let config_digest = executable_hash(&config_pins_path)?;
    let plugin_digest = executable_hash(&plugin_pins_path)?;
    let config_guard = pin_image(&config_pins_path, &config_digest)?;
    let plugin_guard = pin_image(&plugin_pins_path, &plugin_digest)?;
    let digest = sha256(format!("{config_digest}:{plugin_digest}").as_bytes())?;
    let pins: Pins =
        serde_json::from_slice(&read(&config_pins_path, 4096)?).map_err(|_| Error::Config)?;
    let preset = Preset::verify(&config_root, &plugins_root, &pins)?;
    Ok(([config_guard, plugin_guard], digest, pins, preset))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    relay_sha256: String,
    #[serde(default)]
    allow_remote_backend: bool,
    #[serde(default)]
    cancel_mode: crate::CancelMode,
    #[serde(default, deserialize_with = "desktop::present")]
    desktop: Option<desktop::Desktop>,
    #[serde(default)]
    update: Option<crate::UpdatePolicy>,
}

fn checked(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| Error::File)?;
    if platform::is_reparse_or_symlink(&meta) || child(parent, name)? != path {
        return Err(Error::Path);
    }
    Ok(path)
}

struct Preset {
    host: Supervisor,
    manifest_sha256: String,
    files: [File; 3],
}

impl Preset {
    fn verify(live_root: &Path, plugins_root: &Path, pins: &Pins) -> Result<Self> {
        if pins.allow_remote_backend && pins.desktop.is_some() {
            return Err(Error::Config);
        }
        if let Some(ref update) = pins.update
            && !update.is_valid()
        {
            return Err(Error::Config);
        }
        let plugin_pins = load_pins(plugins_root)?;
        let relay = pin_image(&checked(live_root, "relay.json")?, &pins.relay_sha256)?;
        let host = Supervisor::open_with_policy(
            live_root,
            plugins_root,
            Duration::from_secs(15),
            pins.allow_remote_backend,
            pins.cancel_mode,
        )?;
        let backend = &host.config.backends[0];
        let pin = plugin_pins
            .plugins
            .get(&backend.plugin)
            .ok_or(Error::Disabled)?;
        if pin.kind != "backend" {
            return Err(Error::Unsupported);
        }
        if pin.executable_sha256 != backend.sha256 {
            return Err(Error::Integrity);
        }
        let plugin_dir = checked(plugins_root, &backend.plugin)?;
        let manifest = pin_image(&checked(&plugin_dir, "plugin.json")?, &pin.manifest_sha256)?;
        let image = checked(
            &plugin_dir,
            host.plugin
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or(Error::Path)?,
        )?;
        let endpoint_ok = if pins.allow_remote_backend {
            !backend.endpoint.ip().is_unspecified()
        } else {
            backend.endpoint.ip().is_loopback()
        };
        let cancel_ok = pins.cancel_mode != crate::CancelMode::Abort
            || host
                .plugin
                .manifest
                .capabilities
                .iter()
                .any(|s| s == "http_cancel");
        if host.plugin.path != image
            || !endpoint_ok
            || !cancel_ok
            || !host
                .plugin
                .manifest
                .capabilities
                .iter()
                .any(|s| s == "lifecycle")
        {
            return Err(Error::Unsupported);
        }
        let exe = pin_image(&image, &pin.executable_sha256)?;
        Ok(Self {
            host,
            manifest_sha256: pin.manifest_sha256.clone(),
            files: [relay, manifest, exe],
        })
    }

    fn stage(self, root: &Path, pins: &Pins) -> Result<Self> {
        fs::create_dir(root).map_err(|_| Error::File)?;
        fs::create_dir(root.join("plugins")).map_err(|_| Error::File)?;
        let plugins = checked(root, "plugins")?;
        let plugin_id = self.host.plugin.manifest.id.clone();
        let executable_sha256 = self.host.config.backends[0].sha256.clone();
        fs::create_dir(plugins.join(&plugin_id)).map_err(|_| Error::File)?;
        let folder = checked(&plugins, &plugin_id)?;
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
        let mut staged_plugins = std::collections::BTreeMap::new();
        staged_plugins.insert(
            plugin_id,
            PinEntry {
                kind: "backend".to_owned(),
                manifest_sha256: self.manifest_sha256,
                executable_sha256,
            },
        );
        let staged_pins = PinsFile {
            schema: 1,
            plugins: staged_plugins,
        };
        let bytes = serde_json::to_vec(&staged_pins).map_err(|_| Error::Config)?;
        let mut pin_file = File::create_new(plugins.join("pins.json")).map_err(|_| Error::File)?;
        pin_file.write_all(&bytes).map_err(|_| Error::File)?;
        pin_file.sync_all().map_err(|_| Error::File)?;
        Self::verify(root, &plugins, pins)
    }
}

fn receipts(journal: &Path) -> Result<Vec<PathBuf>> {
    let mut receipts = Vec::new();
    for name in [
        "completed.sha256",
        "preflight-failed.sha256",
        "recovered.sha256",
    ] {
        match fs::symlink_metadata(journal.join(name)) {
            Ok(_) => receipts.push(checked(journal, name)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(Error::File),
        }
    }
    Ok(receipts)
}

// A tray hint only. Full validation still runs under the endpoint reservation.
pub fn interruption_pending() -> Result<bool> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| Error::Path)?;
    let base = exe.parent().ok_or(Error::Path)?;
    if !base.join("runs").try_exists().map_err(|_| Error::File)? {
        return Ok(false);
    }
    let runs = checked(base, "runs")?;
    for item in fs::read_dir(&runs).map_err(|_| Error::File)? {
        let name = item.map_err(|_| Error::File)?.file_name();
        let root = checked(&runs, name.to_str().ok_or(Error::Path)?)?;
        let journal = checked(&checked(&root, ".modelrelay")?, "qualification-v1")?;
        if receipts(&journal)?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

// A terminal journal stage alone cannot distinguish drain from process loss.
// A failed read-only preflight has its own receipt. After startup only
// successful drain with all admissions completed can close the journal.
fn history(base: &Path, header: &str, recover: bool) -> Result<Option<Pending>> {
    let mut pending = None;
    match fs::symlink_metadata(base.join("runs")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        _ => {}
    }
    let runs = checked(base, "runs")?;
    for item in fs::read_dir(&runs).map_err(|_| Error::File)? {
        let name = item.map_err(|_| Error::File)?.file_name();
        let root = checked(&runs, name.to_str().ok_or(Error::Path)?)?;
        let state = checked(&root, ".modelrelay")?;
        let journal = checked(&state, "qualification-v1")?;
        let path = checked(&journal, "history")?;
        let receipts = receipts(&journal)?;
        match receipts.as_slice() {
            [receipt] => {
                let digest =
                    crate::recovery::history_hash(File::open(path).map_err(|_| Error::File)?)?;
                if read(receipt, 64)? != digest.as_bytes() {
                    return Err(Error::Blocked);
                }
            }
            [] if recover && pending.is_none() => {
                pending = Some(Pending::open(journal, path, header)?)
            }
            _ => return Err(Error::Blocked),
        }
    }
    Ok(pending)
}

fn header(preset: &Preset, pins: &Pins) -> String {
    let b = &preset.host.config.backends[0];
    format!(
        "qualification-v1 {} {} {} {} {} operator exclusive identifier-race experimental-idle cleanup",
        b.id, b.plugin, b.endpoint, b.sha256, pins.relay_sha256
    )
}

pub(crate) fn record_failed_preflight(root: &Path) -> Result<()> {
    let journal = checked(&checked(root, ".modelrelay")?, "qualification-v1")?;
    let digest = crate::recovery::history_hash(
        File::open(checked(&journal, "history")?).map_err(|_| Error::File)?,
    )?;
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
    run_guarded(port, doctor, || Ok(())).await
}

/// Verify the operator executable, `config/{relay,pins}.json`, `plugins/pins.json`,
/// backend plugin manifest/binary SHA-256, and optional desktop/probe pins offline
/// without binding the listener port or rejecting an active run's open journal.
pub fn verify_preset_offline() -> Result<()> {
    let exe = operator_exe().and_then(|p| fs::canonicalize(p).map_err(|_| Error::Path))?;
    let base = exe.parent().ok_or(Error::Path)?;
    let _image = pin_image(&exe, &executable_hash(&exe)?)?;
    let (_guard, _digest, pins, _preset) = preset(base)?;
    let _desktop = pins
        .desktop
        .as_ref()
        .map(desktop::Desktop::pin)
        .transpose()?;
    Ok(())
}

pub async fn run_guarded(
    port: u16,
    doctor: bool,
    before_launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    *LAST_STARTUP_DETAIL.lock().unwrap() = None;
    let exe = operator_exe().and_then(|p| fs::canonicalize(p).map_err(|_| Error::Path))?;
    let base = exe.parent().ok_or(Error::Path)?;
    let _image = pin_image(&exe, &executable_hash(&exe)?)?;
    let (_guard,digest,pins,preset) = preset(base).inspect_err(|_| eprintln!("Missing or invalid operator configuration, unsafe path or hash mismatch. Restore the reviewed config/ (pins.json, relay.json) and plugins/ (pins.json and pinned lifecycle backend plugin) folders beside modelrelay.exe. Omit desktop.launch_args or supply an array of long flags."))?;
    let backend = &preset.host.config.backends[0];
    if backend.endpoint.ip().is_loopback() && port == backend.endpoint.port() {
        eprintln!("Listener and backend must use different ports. Choose another --port.");
        return Err(Error::Endpoint);
    }
    // Reserve the address without queuing any traffic during preflight.
    let socket = proxy::exclusive_socket(([127, 0, 0, 1], port).into()).inspect_err(|_| {
        eprintln!("Loopback port {port} is occupied or unavailable. Run modelrelay status and check for another proxy.");
    })?;
    let address = socket.local_addr().map_err(|_| Error::Endpoint)?;
    let recover = !doctor && pins.desktop.as_ref().is_some_and(desktop::Desktop::service);
    let check_runs = || {
        history(base, &header(&preset, &pins), recover).inspect_err(|_| eprintln!("Active, blocked, interrupted or unverifiable run under runs/. Check modelrelay status. Preserve history. Start can recover a single matching interruption with a cold pinned service. Check logs/operator-*.jsonl (or run modelrelay logs) for details."))
    };
    check_runs()?;
    let _desktop = pins
        .desktop
        .as_ref()
        .map(desktop::Desktop::pin)
        .transpose()
        .inspect_err(|_| {
            eprintln!(
                "Check the absolute desktop and optional probe executable path and reviewed SHA-256 in config/pins.json. desktop.launch_args accepts up to 8 simple ASCII --flags (64 bytes each), without values or secrets."
            )
        })?;
    if doctor {
        let remote_tag = if !backend.endpoint.ip().is_loopback() {
            " [remote backend (unencrypted) — trusted LAN/VPN only]"
        } else {
            ""
        };
        let mut preview = format!(
            "ModelRelay {}\nSupervised live listener http://{address} | backend {} at {}{remote_tag}\nPlugin {} v{} SHA-256 {}\nRelay SHA-256 {} | manifest SHA-256 {}",
            crate::version::BUILD_VERSION,
            backend.id,
            backend.endpoint,
            backend.plugin,
            preset.host.plugin.manifest.version,
            backend.sha256,
            pins.relay_sha256,
            preset.manifest_sha256
        );
        if let Some(d) = &pins.desktop {
            preview.push_str(&format!("\nDesktop {}\nSHA-256 {}\nAttach or launch on demand if absent. {} Enable the loopback listener in the desktop before retrying if unavailable.",d.image.display(),d.sha256,d.policy()));
        }
        for route in &preset.host.config.routes {
            preview.push_str(&format!(
                "\nRoute {} -> profile {}",
                route.id, route.profile
            ));
        }
        preview.push_str(
        "\nRuns in the background until modelrelay stop. No session time or request limit. Requires exclusive use of an idle, empty backend throughout startup and exclusive use for the entire run. Requests may load and unload models. Idle detection is experimental. Identifier-only unload can race with replacement. Stop drains and unloads only a verified owned resident. Failures can leave residents in place.");
        println!(
            "Live preset and port {address} verified offline. Backend was not contacted.\n{preview}\nNext, ensure the backend is idle and empty, then run modelrelay start --port {port}."
        );
        return Ok(());
    }
    before_launch()?;
    check_runs()?;
    drop(socket);
    launch(address, &digest).await.inspect_err(|_| {
        if pins.desktop.is_some(){eprintln!("Verify the pinned desktop and its exclusive loopback listener at {}. Check desktop.launch_args for cold starts. The same process must own the listener, even in background mode. A desktop may still be running.",backend.endpoint);}
    })
}

// The private verb conveys no authority. Only a matching same-image launch
// server can supply the reviewed inputs and acknowledge readiness.
#[cfg(windows)]
pub async fn background(parent: &str) -> Result<()> {
    verify_independent_host()?;
    if parent.len() > 32 || !parent.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err(Error::Config);
    }
    let mut pipe = ClientOptions::new()
        .open(launch_name(parent))
        .map_err(|_| Error::Launch)?;
    let (_process, actual) = peer(pipe.as_raw_handle(), true)?;
    if actual != parent {
        return Err(Error::Unverified);
    }
    let mut expected = [0; 64];
    let port = timeout(Duration::from_secs(5), async {
        let port = pipe.read_u16().await?;
        pipe.read_exact(&mut expected).await?;
        Ok::<_, std::io::Error>(port)
    })
    .await
    .map_err(|_| Error::Timeout)?
    .map_err(|_| Error::Disconnected)?;
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| Error::Path)?;
    let base = exe.parent().ok_or(Error::Path)?;
    interruption::init(base)?;
    event("outside_launcher_jobs");
    let result = serve_operator(base, pipe, expected, port).await;
    interruption::finish(&result);
    result
}

#[cfg(windows)]
async fn serve_operator(
    base: &Path,
    pipe: NamedPipeClient,
    expected: [u8; 64],
    port: u16,
) -> Result<()> {
    let (_guard, digest, mut pins, preset) = preset(base)?;
    if digest.as_bytes() != expected {
        return Err(Error::Integrity);
    }
    let backend = &preset.host.config.backends[0];
    let socket = proxy::exclusive_socket(([127, 0, 0, 1], port).into())?;
    let guard = proxy::reserve_endpoint(backend.endpoint.port()).inspect_err(|_| {
        eprintln!(
            "Backend already reserved or unavailable. Check modelrelay status before retrying."
        )
    })?;
    let backend_port = backend.endpoint.port();

    let pending = history(
        base,
        &header(&preset, &pins),
        pins.desktop.as_ref().is_some_and(desktop::Desktop::service),
    )?;
    cleanup_sealed_runs(base);
    if pending.is_some() {
        event("recovery_pending");
    }
    let desktop = if let Some(d) = pins.desktop.take() {
        let run = d.ensure(backend_port, pending.is_some()).await?;
        if pending.is_some() {
            run.verify_empty().await?;
            event("fresh_service_empty");
        }
        Some(run)
    } else {
        None
    };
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
    let Preset { host, files, .. } = preset.stage(&root, &pins).inspect_err(|_| eprintln!("Could not create a fresh verified run. Check runs/ permissions and preserve any partial history."))?;
    let mut plugin_fields = std::collections::BTreeMap::new();
    plugin_fields.insert(
        "plugin_version".to_owned(),
        crate::logging::LogValue::Str(host.plugin.manifest.version.clone()),
    );
    crate::logging::emit_full(
        crate::logging::LogLevel::Info,
        "operator",
        "backend_plugin_verified",
        None,
        Some(&host.plugin.manifest.id),
        None,
        None,
        plugin_fields,
    );
    eprintln!("Run directory {}", root.display());
    let result = proxy::serve_qualification(
        host,
        &pins.relay_sha256,
        None,
        guard,
        listener,
        Some((&root, Launch(pipe, desktop, pending))),
    )
    .await;
    drop(files);
    cleanup_sealed_runs(base);
    result
}

#[cfg(not(windows))]
pub async fn background(_parent: &str) -> Result<()> {
    Err(Error::Unsupported)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn remove_checked_tree(parent: &Path, name: &str, depth: u8) {
    let Ok(path) = checked(parent, name) else {
        return;
    };
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return;
    };
    if meta.is_file() {
        let _ = fs::remove_file(&path);
    } else if meta.is_dir() && depth > 0 {
        if let Ok(entries) = fs::read_dir(&path) {
            for entry in entries.flatten() {
                if let Some(child_name) = entry.file_name().to_str() {
                    remove_checked_tree(&path, child_name, depth - 1);
                }
            }
        }
        let _ = fs::remove_dir(&path);
    }
}

/// Remove the staged plugin copy and relay snapshot from a verified sealed run
/// directory while preserving `.modelrelay/qualification-v1/` (history + receipt).
#[cfg_attr(not(windows), allow(dead_code))]
fn cleanup_sealed_run(root: &Path) {
    let Ok(state) = checked(root, ".modelrelay") else {
        return;
    };
    let Ok(journal) = checked(&state, "qualification-v1") else {
        return;
    };
    let Ok(history_path) = checked(&journal, "history") else {
        return;
    };
    let Ok(found) = receipts(&journal) else {
        return;
    };
    let [receipt] = found.as_slice() else {
        return;
    };
    let Ok(file) = File::open(&history_path) else {
        return;
    };
    let Ok(digest) = crate::recovery::history_hash(file) else {
        return;
    };
    let Ok(recorded) = read(receipt, 64) else {
        return;
    };
    if recorded != digest.as_bytes() {
        return;
    }
    remove_checked_tree(root, "relay.json", 0);
    remove_checked_tree(root, "plugins", 2);
}

#[cfg_attr(not(windows), allow(dead_code))]
fn cleanup_sealed_runs(base: &Path) {
    let Ok(runs) = checked(base, "runs") else {
        return;
    };
    let Ok(entries) = fs::read_dir(&runs) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Ok(root) = checked(&runs, &name) {
            cleanup_sealed_run(&root);
        }
    }
}

pub(crate) fn complete(root: &Path, digest: &str) -> Result<()> {
    write_receipt(
        &root.join(".modelrelay/qualification-v1/completed.sha256"),
        digest,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-live-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn remote_backend_opt_in_enforces_socket_addr_and_forbids_desktop() {
        let root = temp_dir("remote");
        let cfg = root.join("config");
        let plugins = root.join("plugins");
        let be = plugins.join("lmstudio");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&be).unwrap();

        let cfg = cfg.canonicalize().unwrap();
        let plugins = plugins.canonicalize().unwrap();
        let exe = be.join(format!("lmstudio-backend{}", std::env::consts::EXE_SUFFIX));
        fs::write(&exe, b"fake-backend").unwrap();
        let exe_hash = executable_hash(&exe).unwrap();
        let manifest = be.join("plugin.json");
        fs::write(
            &manifest,
            r#"{"schema":1,"host":1,"kind":"backend","id":"lmstudio","version":"0.1.0","executable":"lmstudio-backend","min":1,"max":1,"capabilities":["validate","inspect","lifecycle"]}"#,
        )
        .unwrap();
        let mut map = BTreeMap::new();
        map.insert(
            "lmstudio".to_owned(),
            PinEntry {
                kind: "backend".to_owned(),
                manifest_sha256: executable_hash(&manifest).unwrap(),
                executable_sha256: exe_hash.clone(),
            },
        );
        fs::write(
            plugins.join("pins.json"),
            serde_json::to_vec(&PinsFile {
                schema: 1,
                plugins: map,
            })
            .unwrap(),
        )
        .unwrap();

        let write_relay = |endpoint: &str| {
            let relay_path = cfg.join("relay.json");
            fs::write(
                &relay_path,
                format!(
                    r#"{{"schema":1,"backends":[{{"id":"lm","plugin":"lmstudio","sha256":"{exe_hash}","endpoint":"{endpoint}"}}],"models":[{{"id":"m","key":"sample"}}],"profiles":[{{"id":"p","model":"m","backend":"lm","context":8192,"settings":{{}}}}],"routes":[{{"id":"r","profile":"p","output_cap":1024}}],"roles":[{{"id":"developer","route":"r"}}]}}"#
                ),
            )
            .unwrap();
            executable_hash(&relay_path).unwrap()
        };

        // 1. Remote endpoint fails closed when allow_remote_backend == false (default).
        let relay_hash = write_relay("192.168.1.50:1234");
        let pins_default: Pins =
            serde_json::from_str(&format!(r#"{{"relay_sha256":"{relay_hash}"}}"#)).unwrap();
        assert!(!pins_default.allow_remote_backend);
        assert!(matches!(
            Preset::verify(&cfg, &plugins, &pins_default),
            Err(Error::Endpoint)
        ));

        // 2. Remote endpoint passes when allow_remote_backend == true and desktop is None.
        let pins_remote: Pins = serde_json::from_str(&format!(
            r#"{{"relay_sha256":"{relay_hash}","allow_remote_backend":true}}"#
        ))
        .unwrap();
        let verified = Preset::verify(&cfg, &plugins, &pins_remote).unwrap();
        assert!(verified.host.allow_remote_backend);
        drop(verified);

        // 3. Unspecified 0.0.0.0 fails even with allow_remote_backend == true.
        let unspec_hash = write_relay("0.0.0.0:1234");
        let pins_unspec: Pins = serde_json::from_str(&format!(
            r#"{{"relay_sha256":"{unspec_hash}","allow_remote_backend":true}}"#
        ))
        .unwrap();
        assert!(matches!(
            Preset::verify(&cfg, &plugins, &pins_unspec),
            Err(Error::Endpoint)
        ));

        // 4. allow_remote_backend == true with desktop policy fails closed with Error::Config.
        let pins_conflict: Pins = serde_json::from_str(&format!(
            r#"{{"relay_sha256":"{relay_hash}","allow_remote_backend":true,"desktop":{{"image":"C:\\fake\\app.exe","sha256":"{exe_hash}"}}}}"#
        ))
        .unwrap();
        assert!(matches!(
            Preset::verify(&cfg, &plugins, &pins_conflict),
            Err(Error::Config)
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_sealed_run_prunes_staged_plugins_and_preserves_verified_journal() {
        let root = temp_dir("run-cleanup");
        let base = root.canonicalize().unwrap();
        let runs = base.join("runs");
        fs::create_dir_all(&runs).unwrap();

        let make_run = |name: &str, receipt: Option<(&str, bool)>| {
            let run = runs.join(name);
            let journal = run.join(".modelrelay/qualification-v1");
            let plugin = run.join("plugins/lmstudio");
            fs::create_dir_all(&journal).unwrap();
            fs::create_dir_all(&plugin).unwrap();
            fs::write(run.join("relay.json"), b"{}").unwrap();
            fs::write(run.join("plugins/pins.json"), b"{}").unwrap();
            fs::write(plugin.join("plugin.json"), b"{}").unwrap();
            fs::write(plugin.join("lmstudio-backend.exe"), b"binary-bytes").unwrap();
            let history_path = journal.join("history");
            fs::write(&history_path, b"\"empty\"\n").unwrap();
            if let Some((receipt_name, valid)) = receipt {
                let digest = if valid {
                    crate::recovery::history_hash(File::open(&history_path).unwrap()).unwrap()
                } else {
                    "0".repeat(64)
                };
                fs::write(journal.join(receipt_name), digest.as_bytes()).unwrap();
            }
            run
        };

        let sealed = make_run("run-sealed", Some(("completed.sha256", true)));
        let unsealed = make_run("run-unsealed", None);
        let tampered = make_run("run-tampered", Some(("completed.sha256", false)));

        cleanup_sealed_runs(&base);

        // Sealed run: staged artifacts removed, journal and receipt intact.
        assert!(!sealed.join("relay.json").exists());
        assert!(!sealed.join("plugins").exists());
        assert!(
            sealed
                .join(".modelrelay/qualification-v1/history")
                .is_file()
        );
        assert!(
            sealed
                .join(".modelrelay/qualification-v1/completed.sha256")
                .is_file()
        );

        // Unsealed and tampered runs: left untouched for inspection/recovery.
        for preserved in [&unsealed, &tampered] {
            assert!(preserved.join("relay.json").is_file());
            assert!(
                preserved
                    .join("plugins/lmstudio/lmstudio-backend.exe")
                    .is_file()
            );
        }

        // Remove unsealed/tampered so history() validates the cleaned sealed run cleanly.
        fs::remove_dir_all(&unsealed).unwrap();
        fs::remove_dir_all(&tampered).unwrap();
        assert!(history(&base, "unused", false).unwrap().is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
