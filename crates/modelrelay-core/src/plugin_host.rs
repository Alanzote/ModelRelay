//! Generic pinned plugin host for `provider` and `skill_binding` plugins.
//! Uses shared typed contracts and wire envelopes from `modelrelay-plugin-sdk`.
use crate::{Error, Result, config::pin_image, executable_hash};
pub use modelrelay_plugin_sdk::manifest::{PinEntry, PinsFile, PluginManifest};
use modelrelay_plugin_sdk::{
    framing::{DEFAULT_MAX_FRAME, IncomingReply, OutgoingRequest},
    manifest::{HelloParams, HelloReply},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(10);

fn valid_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn checked_child(parent: &Path, name: &str) -> Result<PathBuf> {
    let path = parent.join(name);
    const REPARSE_POINT: u32 = 0x400;
    let meta = fs::symlink_metadata(&path).map_err(|_| Error::File)?;
    if meta.file_type().is_symlink() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(Error::Path);
    }
    let canon = path.canonicalize().map_err(|_| Error::File)?;
    if canon.parent() != Some(parent) {
        return Err(Error::Path);
    }
    Ok(canon)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path).map_err(|_| Error::File)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Error::File);
    }
    let mut out = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|_| Error::File)?;
    if out.len() as u64 > limit {
        return Err(Error::File);
    }
    Ok(out)
}

pub fn default_plugins_dir(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return dir.canonicalize().map_err(|_| Error::File);
    }
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| Error::Path)?;
    let home = exe.parent().ok_or(Error::Path)?;
    checked_child(home, "plugins")
}

pub fn load_pins(plugins_dir: &Path) -> Result<PinsFile> {
    let canon = plugins_dir.canonicalize().map_err(|_| Error::File)?;
    let path = checked_child(&canon, "pins.json")?;
    let bytes = read_bounded(&path, 65_536)?;
    let pins: PinsFile = serde_json::from_slice(&bytes).map_err(|_| Error::Config)?;
    if pins.schema != 1 {
        return Err(Error::Config);
    }
    for (id, entry) in &pins.plugins {
        if !valid_id(id)
            || !matches!(
                entry.kind.as_str(),
                "backend" | "provider" | "skill_binding"
            )
            || !is_hex64(&entry.manifest_sha256)
            || !is_hex64(&entry.executable_sha256)
        {
            return Err(Error::Config);
        }
    }
    Ok(pins)
}

/// If exactly one enabled plugin of `kind` exists in `pins.json`, return its ID.
/// Otherwise fail closed so the caller must specify the plugin ID explicitly.
pub fn sole_enabled_plugin(plugins_dir: &Path, kind: &str) -> Result<String> {
    let pins = load_pins(plugins_dir)?;
    let mut matches: Vec<&String> = pins
        .plugins
        .iter()
        .filter(|(_, entry)| entry.kind == kind)
        .map(|(id, _)| id)
        .collect();
    if matches.len() == 1 {
        Ok(matches.remove(0).clone())
    } else if matches.is_empty() {
        Err(Error::Disabled)
    } else {
        Err(Error::Duplicate)
    }
}

pub struct PluginClient {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: mpsc::Receiver<Result<Vec<u8>>>,
    next_id: u64,
    pub manifest: PluginManifest,
}

impl PluginClient {
    pub fn start(
        plugins_dir: &Path,
        plugin_id: &str,
        expected_kind: &str,
        required_caps: &[&str],
    ) -> Result<Self> {
        if !valid_id(plugin_id) {
            return Err(Error::Config);
        }
        let base = plugins_dir.canonicalize().map_err(|_| Error::File)?;
        let pins = load_pins(&base)?;
        let pin = pins.plugins.get(plugin_id).ok_or(Error::Disabled)?;
        if pin.kind != expected_kind {
            return Err(Error::Unsupported);
        }
        let dir = checked_child(&base, plugin_id)?;
        let manifest_path = checked_child(&dir, "plugin.json")?;
        if executable_hash(&manifest_path)? != pin.manifest_sha256 {
            return Err(Error::Integrity);
        }
        let manifest: PluginManifest =
            serde_json::from_slice(&read_bounded(&manifest_path, 16_384)?)
                .map_err(|_| Error::Manifest)?;
        let mut seen = BTreeSet::new();
        if manifest.id != plugin_id
            || manifest.schema != 1
            || manifest.kind != expected_kind
            || manifest.host != 1
            || manifest.min != 1
            || manifest.max < 1
            || !manifest
                .capabilities
                .iter()
                .all(|c| valid_id(c) && seen.insert(c.as_str()))
        {
            return Err(Error::Manifest);
        }
        for cap in required_caps {
            if !seen.contains(*cap) {
                return Err(Error::Unsupported);
            }
        }
        if !manifest
            .executable
            .strip_suffix(".exe")
            .is_some_and(valid_id)
        {
            return Err(Error::Path);
        }
        let exe_path = checked_child(&dir, &manifest.executable)?;
        if !exe_path.is_file() {
            return Err(Error::Path);
        }
        let _guard = pin_image(&exe_path, &pin.executable_sha256)?;
        let mut child = Command::new(&exe_path)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Error::Launch)?;
        drop(_guard);
        let stdin = child.stdin.take().ok_or(Error::Launch)?;
        let stdout = child.stdout.take().ok_or(Error::Launch)?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || read_frames(stdout, tx));

        let mut client = Self {
            child,
            stdin: Some(stdin),
            rx,
            next_id: 0,
            manifest,
        };
        let hello: HelloReply = client
            .call_typed("hello", HelloParams::V1)
            .map_err(|_| Error::Handshake)?;
        let expected_set: BTreeSet<&str> = client
            .manifest
            .capabilities
            .iter()
            .map(String::as_str)
            .collect();
        let actual_set: BTreeSet<&str> = hello.capabilities.iter().map(String::as_str).collect();
        if hello.plugin != client.manifest.id || hello.version != 1 || actual_set != expected_set {
            return Err(Error::Handshake);
        }
        Ok(client)
    }

    pub fn call_typed<P: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: P,
    ) -> std::result::Result<R, (Error, Option<String>)> {
        self.next_id += 1;
        let id = self.next_id;
        let payload = serde_json::to_vec(&OutgoingRequest { id, method, params })
            .map_err(|_| (Error::Protocol, None))?;
        if payload.len() > DEFAULT_MAX_FRAME {
            return Err((Error::Protocol, None));
        }
        let stdin = self.stdin.as_mut().ok_or((Error::Disconnected, None))?;
        stdin
            .write_all(&(payload.len() as u32).to_be_bytes())
            .and_then(|()| stdin.write_all(&payload))
            .and_then(|()| stdin.flush())
            .map_err(|_| (Error::Disconnected, None))?;
        let raw = match self.rx.recv_timeout(TIMEOUT) {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(err)) => return Err((err, None)),
            Err(mpsc::RecvTimeoutError::Timeout) => return Err((Error::Timeout, None)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err((Error::Disconnected, None)),
        };
        let reply: IncomingReply =
            serde_json::from_slice(&raw).map_err(|_| (Error::Protocol, None))?;
        if reply.id != id {
            return Err((Error::Protocol, None));
        }
        match (reply.result, reply.error) {
            (Some(val), None) => {
                serde_json::from_str(val.get()).map_err(|_| (Error::Protocol, None))
            }
            (None, Some(_)) => Err((Error::Rejected, reply.detail)),
            _ => Err((Error::Protocol, None)),
        }
    }
}

impl Drop for PluginClient {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_frames(mut stdout: ChildStdout, tx: mpsc::Sender<Result<Vec<u8>>>) {
    loop {
        let mut header = [0u8; 4];
        if stdout.read_exact(&mut header).is_err() {
            let _ = tx.send(Err(Error::Disconnected));
            return;
        }
        let size = u32::from_be_bytes(header) as usize;
        if size == 0 || size > DEFAULT_MAX_FRAME {
            let _ = tx.send(Err(Error::Protocol));
            return;
        }
        let mut body = vec![0u8; size];
        if stdout.read_exact(&mut body).is_err() {
            let _ = tx.send(Err(Error::Disconnected));
            return;
        }
        if tx.send(Ok(body)).is_err() {
            return;
        }
    }
}
