use crate::{Error, Result};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    net::SocketAddr,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE},
    Security::Cryptography::{
        BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
        BCryptFinishHash, BCryptHash, BCryptHashData,
    },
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

/// Stream-hash an open regular file via Windows CNG SHA-256 without loading the entire file into RAM.
pub(crate) fn sha256_file(file: &mut File, limit: u64) -> Result<String> {
    let meta = file.metadata().map_err(|_| Error::File)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(Error::File);
    }
    file.seek(SeekFrom::Start(0)).map_err(|_| Error::File)?;

    struct HashGuard(BCRYPT_HASH_HANDLE);
    impl Drop for HashGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: handle created by BCryptCreateHash in this scope.
                unsafe {
                    BCryptDestroyHash(self.0);
                }
            }
        }
    }

    let mut handle: BCRYPT_HASH_HANDLE = std::ptr::null_mut();
    // SAFETY: BCRYPT_SHA256_ALG_HANDLE is a Windows CNG pseudo-handle; null object buffer lets CNG allocate.
    let status = unsafe {
        BCryptCreateHash(
            BCRYPT_SHA256_ALG_HANDLE,
            &mut handle,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            0,
            0,
        )
    };
    if status != 0 || handle.is_null() {
        return Err(Error::Integrity);
    }
    let _guard = HashGuard(handle);

    let mut buf = vec![0u8; 1024 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|_| Error::File)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > limit {
            return Err(Error::File);
        }
        // SAFETY: handle is valid and buf[..n] is readable for this call.
        let status = unsafe { BCryptHashData(handle, buf.as_ptr(), n as u32, 0) };
        if status != 0 {
            return Err(Error::Integrity);
        }
    }

    let mut digest = [0u8; 32];
    // SAFETY: handle is valid and digest is a 32-byte writable buffer for SHA-256.
    let status = unsafe { BCryptFinishHash(handle, digest.as_mut_ptr(), 32, 0) };
    if status != 0 {
        return Err(Error::Integrity);
    }
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn executable_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|_| Error::File)?;
    sha256_file(&mut file, MAX_EXECUTABLE_BYTES)
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct WinTrustFileInfo {
    cb_struct: u32,
    pcwsz_file_path: *const u16,
    h_file: HANDLE,
    pg_known_subject: *mut Guid,
}

#[repr(C)]
struct WinTrustData {
    cb_struct: u32,
    p_policy_callback_data: *mut std::ffi::c_void,
    p_sip_client_data: *mut std::ffi::c_void,
    dw_ui_choice: u32,
    fdw_revocation_checks: u32,
    dw_union_choice: u32,
    p_file: *mut WinTrustFileInfo,
    dw_state_action: u32,
    h_wvt_state_data: HANDLE,
    pwsz_url_reference: *const u16,
    dw_prov_flags: u32,
    dw_ui_context: u32,
    p_signature_settings: *mut std::ffi::c_void,
}

#[link(name = "wintrust")]
unsafe extern "system" {
    fn WinVerifyTrust(hwnd: HWND, pg_action_id: *mut Guid, p_wvt_data: *mut WinTrustData) -> i32;
}

/// Verify a Windows Authenticode PE signature against an open file handle (offline-safe, fail-closed).
pub(crate) fn verify_authenticode_handle(path: &Path, file: &File) -> Result<()> {
    let display_path = path
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(Path::new)
        .unwrap_or(path);
    let mut wide: Vec<u16> = display_path.as_os_str().encode_wide().collect();
    wide.push(0);

    // WINTRUST_ACTION_GENERIC_VERIFY_V2 = {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let mut action = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };
    let mut file_info = WinTrustFileInfo {
        cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
        pcwsz_file_path: wide.as_ptr(),
        h_file: file.as_raw_handle() as HANDLE,
        pg_known_subject: std::ptr::null_mut(),
    };
    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const WTD_REVOCATION_CHECK_NONE: u32 = 0x0000_0010;
    const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x0000_1000;

    let mut data = WinTrustData {
        cb_struct: std::mem::size_of::<WinTrustData>() as u32,
        p_policy_callback_data: std::ptr::null_mut(),
        p_sip_client_data: std::ptr::null_mut(),
        dw_ui_choice: WTD_UI_NONE,
        fdw_revocation_checks: WTD_REVOKE_NONE,
        dw_union_choice: WTD_CHOICE_FILE,
        p_file: &mut file_info,
        dw_state_action: WTD_STATEACTION_VERIFY,
        h_wvt_state_data: std::ptr::null_mut(),
        pwsz_url_reference: std::ptr::null(),
        dw_prov_flags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        dw_ui_context: 0,
        p_signature_settings: std::ptr::null_mut(),
    };

    // SAFETY: WinTrustData and WinTrustFileInfo live for both WinVerifyTrust calls;
    // WTD_STATEACTION_CLOSE always releases any allocated trust state handle.
    let status = unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE as HWND, &mut action, &mut data) };
    data.dw_state_action = WTD_STATEACTION_CLOSE;
    let _ = unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE as HWND, &mut action, &mut data) };
    if status == 0 {
        Ok(())
    } else {
        Err(Error::Integrity)
    }
}

/// Verify a Windows Authenticode signature on an executable path (offline-safe, fail-closed).
pub fn verify_authenticode(path: &Path) -> Result<()> {
    let canonical = path.canonicalize().map_err(|_| Error::Path)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&canonical)
        .map_err(|_| Error::File)?;
    let meta = file.metadata().map_err(|_| Error::File)?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_EXECUTABLE_BYTES {
        return Err(Error::File);
    }
    verify_authenticode_handle(&canonical, &file)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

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
