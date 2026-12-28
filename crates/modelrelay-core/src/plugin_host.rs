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
                "backend" | "provider" | "skill_binding" | "platform"
            )
            || !is_hex64(&entry.manifest_sha256)
            || !is_hex64(&entry.executable_sha256)
        {
            return Err(Error::Config);
        }
    }
    Ok(pins)
}

/// Inert metadata for a pinned plugin verified against `plugins/pins.json` without executing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedPluginInfo {
    pub id: String,
    pub version: String,
    pub kind: String,
    pub executable: String,
    pub manifest_sha256: String,
    pub executable_sha256: String,
    pub capabilities: Vec<String>,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    pub homepage: Option<String>,
}

fn read_verified_manifest(
    base: &Path,
    plugin_id: &str,
    pin: &PinEntry,
) -> Result<(PathBuf, PluginManifest)> {
    let dir = checked_child(base, plugin_id)?;
    let manifest_path = checked_child(&dir, "plugin.json")?;
    if executable_hash(&manifest_path)? != pin.manifest_sha256 {
        return Err(Error::Integrity);
    }
    let manifest: PluginManifest = serde_json::from_slice(&read_bounded(&manifest_path, 16_384)?)
        .map_err(|_| Error::Manifest)?;
    let mut seen = BTreeSet::new();
    if manifest.id != plugin_id
        || !modelrelay_plugin_sdk::manifest::is_valid_semver(&manifest.version)
        || manifest.schema != 1
        || manifest.kind != pin.kind
        || manifest.host != 1
        || manifest.min != 1
        || manifest.max < 1
        || manifest.capabilities.is_empty()
        || !manifest
            .capabilities
            .iter()
            .all(|c| valid_id(c) && seen.insert(c.as_str()))
        || !manifest.has_valid_metadata()
    {
        return Err(Error::Manifest);
    }
    if !manifest
        .executable
        .strip_suffix(".exe")
        .is_some_and(valid_id)
    {
        return Err(Error::Path);
    }
    Ok((dir, manifest))
}

/// Inspect all pinned plugins in `plugins/pins.json` without executing any plugin binary.
pub fn list_pinned_plugins(plugins_dir: &Path) -> Result<Vec<PinnedPluginInfo>> {
    let base = plugins_dir.canonicalize().map_err(|_| Error::File)?;
    let pins = load_pins(&base)?;
    let mut out = Vec::with_capacity(pins.plugins.len());
    for (id, pin) in &pins.plugins {
        let (_, manifest) = read_verified_manifest(&base, id, pin)?;
        out.push(PinnedPluginInfo {
            id: manifest.id,
            version: manifest.version,
            kind: manifest.kind,
            executable: manifest.executable,
            manifest_sha256: pin.manifest_sha256.clone(),
            executable_sha256: pin.executable_sha256.clone(),
            capabilities: manifest.capabilities,
            display_name: manifest.display_name,
            description: manifest.description,
            author: manifest.author,
            homepage: manifest.homepage,
        });
    }
    Ok(out)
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

/// If exactly one pinned non-backend plugin advertises `cap`, return its ID.
/// Otherwise fail closed (`Error::Disabled` if none, `Error::Duplicate` if multiple).
pub fn sole_plugin_with_capability(plugins_dir: &Path, cap: &str) -> Result<String> {
    let plugins = list_pinned_plugins(plugins_dir)?;
    let mut matches: Vec<String> = plugins
        .into_iter()
        .filter(|p| p.kind != "backend" && p.capabilities.iter().any(|c| c == cap))
        .map(|p| p.id)
        .collect();
    if matches.len() == 1 {
        Ok(matches.remove(0))
    } else if matches.is_empty() {
        Err(Error::Disabled)
    } else {
        Err(Error::Duplicate)
    }
}

enum KindPolicy<'a> {
    Exact(&'a str),
    NonBackend,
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
        Self::start_with_policy(
            plugins_dir,
            plugin_id,
            KindPolicy::Exact(expected_kind),
            required_caps,
            None,
        )
    }

    /// Start any pinned non-backend integration plugin (`provider`, `skill_binding`, `platform`)
    /// that advertises all `required_caps`. Strictly refuses `kind: "backend"`.
    pub fn start_integration(
        plugins_dir: &Path,
        plugin_id: &str,
        required_caps: &[&str],
    ) -> Result<Self> {
        Self::start_with_policy(
            plugins_dir,
            plugin_id,
            KindPolicy::NonBackend,
            required_caps,
            None,
        )
    }

    /// Start a pinned `backend` plugin for short-lived read-only queries (`settings_schema`,
    /// `discover_models`, `starter_presets`, `validate`) without entering lifecycle supervision.
    pub fn start_backend_query(
        plugins_dir: &Path,
        plugin_id: &str,
        required_caps: &[&str],
    ) -> Result<Self> {
        Self::start_with_policy(
            plugins_dir,
            plugin_id,
            KindPolicy::Exact("backend"),
            required_caps,
            None,
        )
    }

    /// Start a pinned `backend` plugin with an explicit isolated working directory (so
    /// per-session journals like `native.history` stay inside the caller's run directory
    /// and never collide in `plugins/<id>/`).
    pub fn start_backend_in_dir(
        plugins_dir: &Path,
        plugin_id: &str,
        work_dir: &Path,
        required_caps: &[&str],
    ) -> Result<Self> {
        Self::start_with_policy(
            plugins_dir,
            plugin_id,
            KindPolicy::Exact("backend"),
            required_caps,
            Some(work_dir),
        )
    }

    fn start_with_policy(
        plugins_dir: &Path,
        plugin_id: &str,
        policy: KindPolicy<'_>,
        required_caps: &[&str],
        work_dir: Option<&Path>,
    ) -> Result<Self> {
        if !valid_id(plugin_id) {
            return Err(Error::Config);
        }
        let base = plugins_dir.canonicalize().map_err(|_| Error::File)?;
        let pins = load_pins(&base)?;
        let pin = pins.plugins.get(plugin_id).ok_or(Error::Disabled)?;
        match policy {
            KindPolicy::Exact(expected) if pin.kind != expected => return Err(Error::Unsupported),
            KindPolicy::NonBackend if pin.kind == "backend" => return Err(Error::Unsupported),
            _ => (),
        }
        let (dir, manifest) = read_verified_manifest(&base, plugin_id, pin)?;
        for cap in required_caps {
            if !manifest.capabilities.iter().any(|c| c == cap) {
                return Err(Error::Unsupported);
            }
        }
        let exe_path = checked_child(&dir, &manifest.executable)?;
        if !exe_path.is_file() {
            return Err(Error::Path);
        }
        let _guard = pin_image(&exe_path, &pin.executable_sha256)?;
        let mut cmd = Command::new(&exe_path);
        cmd.current_dir(work_dir.unwrap_or(&dir))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|_| Error::Launch)?;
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

    pub fn capabilities(&self) -> &[String] {
        &self.manifest.capabilities
    }

    pub fn has_capability(&self, cap: &str) -> bool {
        self.manifest.capabilities.iter().any(|c| c == cap)
    }

    pub fn call_typed<P: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: P,
    ) -> std::result::Result<R, (Error, Option<String>)> {
        self.call_typed_with_progress(method, params, TIMEOUT, |_| {})
    }

    pub fn call_typed_with_timeout<P: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: P,
        timeout: Duration,
    ) -> std::result::Result<R, (Error, Option<String>)> {
        self.call_typed_with_progress(method, params, timeout, |_| {})
    }

    pub fn call_typed_with_progress<P: Serialize, R: DeserializeOwned, F: FnMut(u8)>(
        &mut self,
        method: &str,
        params: P,
        timeout: Duration,
        mut on_progress: F,
    ) -> std::result::Result<R, (Error, Option<String>)> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct ProgressFrame {
            id: u64,
            progress: u8,
        }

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
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Err((Error::Timeout, None));
            }
            let raw = match self.rx.recv_timeout(remaining) {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(err)) => return Err((err, None)),
                Err(mpsc::RecvTimeoutError::Timeout) => return Err((Error::Timeout, None)),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err((Error::Disconnected, None));
                }
            };
            if let Ok(prog) = serde_json::from_slice::<ProgressFrame>(&raw)
                && prog.id == id
            {
                on_progress(prog.progress.min(100));
                continue;
            }
            let reply: IncomingReply =
                serde_json::from_slice(&raw).map_err(|_| (Error::Protocol, None))?;
            if reply.id != id {
                return Err((Error::Protocol, None));
            }
            return match (reply.result, reply.error) {
                (Some(val), None) => {
                    serde_json::from_str(val.get()).map_err(|_| (Error::Protocol, None))
                }
                (None, Some(_)) => Err((
                    Error::Rejected,
                    reply.detail.and_then(|d| crate::ipc::sanitize_detail(&d)),
                )),
                _ => Err((Error::Protocol, None)),
            };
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
            "modelrelay-plugin-host-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn platform_kind_capability_inspection_and_backend_segregation() {
        let root = temp_dir("platform");
        let plugins = root.join("plugins");
        let t3_dir = plugins.join("t3-code");
        let be_dir = plugins.join("lmstudio");
        fs::create_dir_all(&t3_dir).unwrap();
        fs::create_dir_all(&be_dir).unwrap();

        let t3_exe = t3_dir.join("t3-code.exe");
        let be_exe = be_dir.join("lmstudio-backend.exe");
        fs::write(&t3_exe, b"fake-t3-exe").unwrap();
        fs::write(&be_exe, b"fake-be-exe").unwrap();

        let t3_manifest = t3_dir.join("plugin.json");
        fs::write(
            &t3_manifest,
            r#"{"schema":1,"host":1,"kind":"platform","id":"t3-code","version":"0.1.0","executable":"t3-code.exe","min":1,"max":1,"capabilities":["skill_binding","mcp_config"]}"#,
        )
        .unwrap();
        let be_manifest = be_dir.join("plugin.json");
        fs::write(
            &be_manifest,
            r#"{"schema":1,"host":1,"kind":"backend","id":"lmstudio","version":"0.1.0","executable":"lmstudio-backend.exe","min":1,"max":1,"capabilities":["validate","inspect","lifecycle","settings_schema"]}"#,
        )
        .unwrap();

        let mut map = BTreeMap::new();
        map.insert(
            "t3-code".to_owned(),
            PinEntry {
                kind: "platform".to_owned(),
                manifest_sha256: executable_hash(&t3_manifest).unwrap(),
                executable_sha256: executable_hash(&t3_exe).unwrap(),
            },
        );
        map.insert(
            "lmstudio".to_owned(),
            PinEntry {
                kind: "backend".to_owned(),
                manifest_sha256: executable_hash(&be_manifest).unwrap(),
                executable_sha256: executable_hash(&be_exe).unwrap(),
            },
        );
        fs::write(
            plugins.join("pins.json"),
            serde_json::to_vec(&PinsFile {
                schema: 1,
                plugins: map.clone(),
            })
            .unwrap(),
        )
        .unwrap();

        let listed = list_pinned_plugins(&plugins).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].display_name, None);
        assert_eq!(
            sole_plugin_with_capability(&plugins, "skill_binding").unwrap(),
            "t3-code"
        );
        assert_eq!(
            sole_plugin_with_capability(&plugins, "mcp_config").unwrap(),
            "t3-code"
        );
        // Backend capabilities are excluded from non-backend capability resolution.
        assert_eq!(
            sole_plugin_with_capability(&plugins, "settings_schema"),
            Err(Error::Disabled)
        );
        // start_integration must refuse kind == "backend" fail-closed.
        assert!(matches!(
            PluginClient::start_integration(&plugins, "lmstudio", &["settings_schema"]),
            Err(Error::Unsupported)
        ));

        // Optional metadata fields round-trip when valid and fail closed when malformed.
        fs::write(
            &t3_manifest,
            r#"{"schema":1,"host":1,"kind":"platform","id":"t3-code","version":"0.1.0","executable":"t3-code.exe","min":1,"max":1,"capabilities":["skill_binding","mcp_config"],"display_name":"Sample Host","description":"Integrates host tooling.","author":"Example","homepage":"https://example.org/host"}"#,
        )
        .unwrap();
        map.get_mut("t3-code").unwrap().manifest_sha256 = executable_hash(&t3_manifest).unwrap();
        fs::write(
            plugins.join("pins.json"),
            serde_json::to_vec(&PinsFile {
                schema: 1,
                plugins: map.clone(),
            })
            .unwrap(),
        )
        .unwrap();
        let listed = list_pinned_plugins(&plugins).unwrap();
        let host_entry = listed.iter().find(|p| p.id == "t3-code").unwrap();
        assert_eq!(host_entry.display_name.as_deref(), Some("Sample Host"));
        assert_eq!(
            host_entry.description.as_deref(),
            Some("Integrates host tooling.")
        );
        assert_eq!(host_entry.author.as_deref(), Some("Example"));
        assert_eq!(
            host_entry.homepage.as_deref(),
            Some("https://example.org/host")
        );

        fs::write(
            &t3_manifest,
            r#"{"schema":1,"host":1,"kind":"platform","id":"t3-code","version":"0.1.0","executable":"t3-code.exe","min":1,"max":1,"capabilities":["skill_binding","mcp_config"],"homepage":"file:///C:/bad.exe"}"#,
        )
        .unwrap();
        map.get_mut("t3-code").unwrap().manifest_sha256 = executable_hash(&t3_manifest).unwrap();
        fs::write(
            plugins.join("pins.json"),
            serde_json::to_vec(&PinsFile {
                schema: 1,
                plugins: map,
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(list_pinned_plugins(&plugins), Err(Error::Manifest));

        let _ = fs::remove_dir_all(&root);
    }
}
