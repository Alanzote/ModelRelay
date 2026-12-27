use crate::{Error, Result};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Read,
    net::SocketAddr,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

pub(crate) fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|_| Error::File)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Error::File);
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::File)?;
    if bytes.len() as u64 > limit {
        return Err(Error::File);
    }
    Ok(bytes)
}

pub fn executable_hash(path: &Path) -> Result<String> {
    let data = read(path, 128 * 1024 * 1024)?;
    sha256(&data)
}

pub fn sha256(data: &[u8]) -> Result<String> {
    if data.len() > u32::MAX as usize {
        return Err(Error::Integrity);
    }
    let mut digest = [0u8; 32];
    // SAFETY: Windows CNG's SHA-256 pseudo-handle takes no secret. The input
    // is bounded below u32::MAX and both slices live until this call returns.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            digest.as_mut_ptr(),
            32,
        )
    };
    if status != 0 {
        return Err(Error::Integrity);
    }
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Hold a read-only share through CreateProcess so ordinary writers cannot
/// replace or edit the image between verification and launch.
pub(crate) fn pin_image(path: &Path, expected: &str) -> Result<File> {
    let guard = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| Error::Integrity)?;
    if path.canonicalize().map_err(|_| Error::Path)? != path || executable_hash(path)? != expected {
        return Err(Error::Integrity);
    }
    Ok(guard)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub id: String,
    pub version: String,
    schema: u32,
    kind: String,
    executable: String,
    host: u32,
    min: u32,
    max: u32,
    pub capabilities: Vec<String>,
}
pub(crate) struct Plugin {
    pub manifest: Manifest,
    pub path: PathBuf,
}
pub(crate) type Registry = BTreeMap<String, Plugin>;

fn valid(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) fn child(root: &Path, name: &str) -> Result<PathBuf> {
    let path = root.join(name);
    if fs::symlink_metadata(&path)
        .map_err(|_| Error::File)?
        .file_type()
        .is_symlink()
    {
        return Err(Error::Path);
    }
    let path = path.canonicalize().map_err(|_| Error::File)?;
    if path.parent() != Some(root) {
        return Err(Error::Path);
    }
    Ok(path)
}

pub(crate) fn registry_from_dir(plugins: &Path, backend_only: bool) -> Result<Registry> {
    if fs::symlink_metadata(plugins)
        .map_err(|_| Error::File)?
        .file_type()
        .is_symlink()
    {
        return Err(Error::Path);
    }
    let plugins = plugins.canonicalize().map_err(|_| Error::File)?;
    let mut found = Registry::new();
    for entry in fs::read_dir(&plugins).map_err(|_| Error::File)? {
        let entry = entry.map_err(|_| Error::File)?;
        let name = entry.file_name();
        let name_str = name.to_str().ok_or(Error::Path)?;
        let dir = child(&plugins, name_str)?;
        if !dir.is_dir() {
            continue;
        }
        let m: Manifest = serde_json::from_slice(&read(&child(&dir, "plugin.json")?, 16384)?)
            .map_err(|_| Error::Manifest)?;
        let known_kind = matches!(
            m.kind.as_str(),
            "backend" | "provider" | "skill_binding" | "platform"
        );
        if !known_kind {
            return Err(Error::Manifest);
        }
        if backend_only && m.kind != "backend" {
            continue;
        }
        let valid_caps = if m.kind == "backend" {
            capabilities(&m.capabilities)
        } else {
            let mut seen = std::collections::BTreeSet::new();
            !m.capabilities.is_empty()
                && m.capabilities
                    .iter()
                    .all(|s| valid(s) && seen.insert(s.as_str()))
        };
        if !valid(&m.id)
            || !modelrelay_plugin_sdk::manifest::is_valid_semver(&m.version)
            || m.schema != 1
            || m.host != 1
            || m.min != 1
            || m.max < 1
            || !valid_caps
        {
            return Err(Error::Manifest);
        }
        if !m.executable.strip_suffix(".exe").is_some_and(valid) {
            return Err(Error::Path);
        }
        let path = child(&dir, &m.executable)?;
        if !path.is_file() {
            return Err(Error::Path);
        }
        if found
            .insert(m.id.clone(), Plugin { manifest: m, path })
            .is_some()
        {
            return Err(Error::Duplicate);
        }
    }
    Ok(found)
}

pub(crate) fn registry_all(root: &Path, backend_only: bool) -> Result<Registry> {
    let base = root.canonicalize().map_err(|_| Error::File)?;
    let plugins = child(&base, "plugins")?;
    registry_from_dir(&plugins, backend_only)
}

pub(crate) fn capabilities(values: &[String]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    values.iter().all(|s| valid(s) && seen.insert(s.as_str()))
        && seen.contains("inspect")
        && seen.contains("validate")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    schema: u32,
    pub backends: Vec<Backend>,
    pub models: Vec<Model>,
    pub profiles: Vec<Profile>,
    pub routes: Vec<Route>,
    pub roles: Vec<Role>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Backend {
    pub id: String,
    pub plugin: String,
    pub sha256: String,
    pub endpoint: SocketAddr,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Model {
    pub id: String,
    pub key: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub id: String,
    pub model: String,
    pub backend: String,
    pub context: u32,
    #[serde(default = "one")]
    pub max_parallel: u32,
    #[serde(default)]
    pub unified_kv_cache: bool,
    #[serde(default)]
    pub switch_grace_ms: u64,
    pub settings: Box<RawValue>,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub id: String,
    pub profile: String,
    /// Advertised client input budget. Does not change backend context or admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_limit: Option<u32>,
    pub output_cap: u32,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub id: String,
    pub route: String,
}

fn index<T>(items: &[T], key: impl Fn(&T) -> &str) -> Result<BTreeMap<&str, &T>> {
    let mut result = BTreeMap::new();
    if items.is_empty() {
        return Err(Error::Config);
    }
    for item in items {
        let id = key(item);
        if !valid(id) || result.insert(id, item).is_some() {
            return Err(Error::Config);
        }
    }
    Ok(result)
}

impl Config {
    pub fn load_with_options(
        root: &Path,
        registry: &Registry,
        allow_remote_backend: bool,
    ) -> Result<Self> {
        let base = root.canonicalize().map_err(|_| Error::File)?;
        let c: Self = serde_json::from_slice(&read(&child(&base, "relay.json")?, 262144)?)
            .map_err(|_| Error::Config)?;
        if c.schema != 1 {
            return Err(Error::Config);
        }
        let backends = index(&c.backends, |b| &b.id)?;
        let models = index(&c.models, |m| &m.id)?;
        let profiles = index(&c.profiles, |p| &p.id)?;
        let routes = index(&c.routes, |r| &r.id)?;
        index(&c.roles, |r| &r.id)?;
        for backend in &c.backends {
            let plugin = registry.get(&backend.plugin).ok_or(Error::Disabled)?;
            let endpoint_ok = if allow_remote_backend {
                !backend.endpoint.ip().is_unspecified() && backend.endpoint.port() != 0
            } else {
                backend.endpoint.ip().is_loopback() && backend.endpoint.port() != 0
            };
            if !endpoint_ok {
                return Err(Error::Endpoint);
            }
            if executable_hash(&plugin.path)? != backend.sha256 {
                return Err(Error::Integrity);
            }
        }
        if c.models.iter().any(|m| {
            m.key.trim().is_empty() || m.key.len() > 512 || m.key.chars().any(char::is_control)
        }) {
            return Err(Error::Config);
        }
        for p in &c.profiles {
            if !backends.contains_key(p.backend.as_str())
                || !models.contains_key(p.model.as_str())
                || p.context == 0
                || !(1..=4).contains(&p.max_parallel)
                || (p.max_parallel > 1 && !p.unified_kv_cache)
                || p.switch_grace_ms > 15000
                || p.settings.get().len() > 60000
                || !p.settings.get().starts_with('{')
            {
                return Err(Error::Config);
            }
        }
        for r in &c.routes {
            let profile = profiles.get(r.profile.as_str()).ok_or(Error::Config)?;
            if !(1..=profile.context).contains(&r.output_cap)
                || r.input_limit
                    .is_some_and(|n| !(1..=profile.context).contains(&n))
            {
                return Err(Error::Config);
            }
        }
        if c.roles
            .iter()
            .any(|r| !routes.contains_key(r.route.as_str()))
        {
            return Err(Error::Config);
        }
        Ok(c)
    }
}

fn one() -> u32 {
    1
}
