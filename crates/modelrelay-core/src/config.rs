use crate::{Error, Result, crypto, platform};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    net::SocketAddr,
    path::{Path, PathBuf},
};

/// Maximum executable size accepted for SHA-256 pinning or Authenticode checks (512 MiB).
pub const MAX_EXECUTABLE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopVerifyMode {
    #[default]
    Sha256,
    Authenticode,
}

impl DesktopVerifyMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Sha256)
    }
}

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

/// Stream-hash an open regular file via pure-Rust SHA-256 without loading the entire file into RAM.
pub(crate) fn sha256_file(file: &mut File, limit: u64) -> Result<String> {
    let meta = file.metadata().map_err(|_| Error::File)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(Error::File);
    }
    file.seek(SeekFrom::Start(0)).map_err(|_| Error::File)?;
    crypto::sha256_reader(file, Some(limit))
}

pub fn executable_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|_| Error::File)?;
    sha256_file(&mut file, MAX_EXECUTABLE_BYTES)
}

#[cfg(windows)]
pub(crate) fn verify_authenticode_handle(path: &Path, file: &File) -> Result<()> {
    platform::verify_authenticode_handle(path, file)
}

/// Verify a Windows Authenticode signature on an executable path (offline-safe, fail-closed).
/// Returns `Err(Error::Unsupported)` on non-Windows platforms.
pub fn verify_authenticode(path: &Path) -> Result<()> {
    platform::verify_authenticode(path)
}

pub fn sha256(data: &[u8]) -> Result<String> {
    Ok(crypto::sha256_bytes(data))
}

/// Hold a read-only share through process launch so ordinary writers cannot
/// replace or edit the image between verification and launch.
pub(crate) fn pin_image(path: &Path, expected: &str) -> Result<File> {
    let guard = platform::open_read_pinned(path).map_err(|_| Error::Integrity)?;
    if path.canonicalize().map_err(|_| Error::Path)? != path || executable_hash(path)? != expected {
        return Err(Error::Integrity);
    }
    Ok(guard)
}

pub(crate) use modelrelay_plugin_sdk::manifest::PluginManifest as Manifest;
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
            || !m.has_valid_metadata()
        {
            return Err(Error::Manifest);
        }
        let Some(exe_name) =
            modelrelay_plugin_sdk::manifest::resolve_executable_filename(&m.executable)
        else {
            return Err(Error::Path);
        };
        let path = child(&dir, &exe_name)?;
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<RoutePreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutePreset {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub routes: Vec<Route>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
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
        c.validate_routing()?;
        Ok(c)
    }

    fn validate_routing(&self) -> Result<()> {
        let profiles = index(&self.profiles, |p| &p.id)?;
        if !self.presets.is_empty() {
            index(&self.presets, |p| &p.id)?;
        }
        if let Some(id) = &self.default_preset
            && !self
                .presets
                .iter()
                .any(|p| &p.id == id && p.routes == self.routes)
        {
            return Err(Error::Config);
        }
        for table in std::iter::once(&self.routes).chain(self.presets.iter().map(|p| &p.routes)) {
            let routes = index(table, |r| &r.id)?;
            for r in table {
                let profile = profiles.get(r.profile.as_str()).ok_or(Error::Config)?;
                if !(1..=profile.context).contains(&r.output_cap)
                    || r.input_limit
                        .is_some_and(|n| !(1..=profile.context).contains(&n))
                {
                    return Err(Error::Config);
                }
            }
            if self
                .roles
                .iter()
                .any(|r| !routes.contains_key(r.route.as_str()))
            {
                return Err(Error::Config);
            }
        }
        Ok(())
    }
}

fn one() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn route_presets_validate_all_tables_and_default_identity() {
        let mut c: Config = serde_json::from_str(
            r#"{
            "schema":1,"backends":[],"models":[],
            "profiles":[{"id":"a","backend":"b","model":"m","context":100,"settings":{}}],
            "routes":[{"id":"main","profile":"a","output_cap":10}],
            "roles":[{"id":"review","route":"main"}]
        }"#,
        )
        .unwrap();
        assert!(c.presets.is_empty() && c.default_preset.is_none());
        c.validate_routing().unwrap();
        let base = RoutePreset {
            id: "base".into(),
            description: None,
            routes: c.routes.clone(),
        };
        c.presets.push(base.clone());
        c.default_preset = Some("base".into());
        c.validate_routing().unwrap();
        c.routes[0].output_cap = 20;
        assert_eq!(c.validate_routing(), Err(Error::Config));
        c.default_preset = Some("missing".into());
        assert_eq!(c.validate_routing(), Err(Error::Config));
        c.default_preset = None;
        c.presets.push(base.clone());
        assert_eq!(c.validate_routing(), Err(Error::Config));
        c.presets.pop();
        c.presets[0].id = "bad id".into();
        assert_eq!(c.validate_routing(), Err(Error::Config));
        c.presets[0] = base.clone();
        let route = &base.routes[0];
        for routes in [
            vec![],
            vec![route.clone(), route.clone()],
            vec![Route {
                id: "other".into(),
                ..route.clone()
            }],
            vec![Route {
                profile: "absent".into(),
                ..route.clone()
            }],
            vec![Route {
                output_cap: 0,
                ..route.clone()
            }],
            vec![Route {
                output_cap: 101,
                ..route.clone()
            }],
            vec![Route {
                input_limit: Some(0),
                ..route.clone()
            }],
            vec![Route {
                input_limit: Some(101),
                ..route.clone()
            }],
        ] {
            c.presets[0].routes = routes;
            assert_eq!(c.validate_routing(), Err(Error::Config));
        }
    }

    fn temp_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "modelrelay-cfg-{name}-{}-{nanos}.exe",
            std::process::id()
        ))
    }

    #[test]
    fn streaming_executable_hash_matches_oneshot_across_multi_megabyte_chunks() {
        let path = temp_file("stream-hash");
        let payload = vec![0x5Au8; 2 * 1024 * 1024 + 137];
        fs::write(&path, &payload).unwrap();
        let streamed = executable_hash(&path).unwrap();
        let oneshot = sha256(&payload).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(streamed, oneshot);
    }

    #[cfg(windows)]
    #[test]
    fn authenticode_rejects_unsigned_file_and_accepts_embedded_signed_binary() {
        let unsigned = temp_file("unsigned");
        fs::write(&unsigned, b"MZnot-a-signed-pe-binary").unwrap();
        let err = verify_authenticode(&unsigned);
        let _ = fs::remove_file(&unsigned);
        assert_eq!(err, Err(Error::Integrity));

        // Verify against a real embedded-Authenticode signed executable when present locally
        // (Windows inbox binaries like cmd.exe are catalog-signed rather than embedded PE-signed).
        let mut candidates = vec![
            PathBuf::from(r"C:\Program Files\Git\cmd\git.exe"),
            PathBuf::from(r"C:\Program Files\Git\bin\git.exe"),
        ];
        if let Some(home) = std::env::var_os("USERPROFILE") {
            candidates.push(PathBuf::from(home).join(r".lmstudio\bin\lms.exe"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join(r"Programs\LM Studio\LM Studio.exe"));
        }
        for signed in candidates.into_iter().filter(|p| p.is_file()) {
            assert_eq!(verify_authenticode(&signed), Ok(()), "{}", signed.display());
        }
    }
}
