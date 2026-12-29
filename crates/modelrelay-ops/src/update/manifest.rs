//! Typed `schema: 1` GitHub Release manifest, signature envelope, and strict SemVer 2.0.0 logic.
use crate::{
    OpsResult,
    fs_safe::{is_hex64, safe_rel_path, valid_id},
};
use modelrelay_core::UpdateChannel;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    fmt,
};

pub const UPDATE_SCHEMA: u32 = 1;
pub const SUPPORTED_CONFIG_SCHEMA: u32 = 1;
pub const SUPPORTED_PLUGIN_HOST_PROTOCOL: u32 = 1;

pub const MAX_MANIFEST_BYTES: usize = 512 * 1024;
pub const MAX_SIG_BYTES: usize = 4 * 1024;
pub const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_EXTRACTED_BYTES: u64 = 512 * 1024 * 1024;

const ALLOWED_ARCHIVE_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Current build target triple matching `release-manifest.json` `targets` keys.
pub const fn current_target_triple() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows-aarch64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x86_64"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
    )))]
    {
        "unknown"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreId {
    Numeric(u64),
    AlphaNum(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNum(_)) => Ordering::Less,
            (Self::AlphaNum(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNum(a), Self::AlphaNum(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Strict SemVer 2.0.0 version with precedence comparison per SemVer §11.
#[derive(Clone, Debug, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<PreId>,
    pub build: Option<String>,
}

impl SemVer {
    pub fn parse(input: &str) -> OpsResult<Self> {
        if input.is_empty() || !input.is_ascii() {
            return Err(format!("invalid SemVer '{input}'"));
        }
        let (core_pre, build) = match input.split_once('+') {
            Some((left, b)) => {
                if b.is_empty()
                    || b.split('.').any(|seg| {
                        seg.is_empty()
                            || !seg.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                    })
                {
                    return Err(format!("invalid SemVer build metadata in '{input}'"));
                }
                (left, Some(b.to_owned()))
            }
            None => (input, None),
        };
        let (core, pre_str) = match core_pre.split_once('-') {
            Some((left, p)) => (left, Some(p)),
            None => (core_pre, None),
        };
        let mut nums = core.split('.');
        let major = parse_numeric_part(nums.next(), input)?;
        let minor = parse_numeric_part(nums.next(), input)?;
        let patch = parse_numeric_part(nums.next(), input)?;
        if nums.next().is_some() {
            return Err(format!("invalid SemVer '{input}'"));
        }
        let mut prerelease = Vec::new();
        if let Some(pre) = pre_str {
            if pre.is_empty() {
                return Err(format!("empty prerelease in '{input}'"));
            }
            for seg in pre.split('.') {
                if seg.is_empty() || !seg.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
                    return Err(format!("invalid prerelease identifier in '{input}'"));
                }
                if seg.bytes().all(|c| c.is_ascii_digit()) {
                    if seg.len() > 1 && seg.starts_with('0') {
                        return Err(format!("leading zero in numeric prerelease '{input}'"));
                    }
                    let n = seg
                        .parse::<u64>()
                        .map_err(|_| format!("prerelease overflow in '{input}'"))?;
                    prerelease.push(PreId::Numeric(n));
                } else {
                    prerelease.push(PreId::AlphaNum(seg.to_owned()));
                }
            }
        }
        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
            build,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.prerelease.is_empty()
    }

    pub fn has_build_metadata(&self) -> bool {
        self.build.is_some()
    }

    pub fn cmp_precedence(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(
                || match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => self.prerelease.cmp(&other.prerelease),
                },
            )
    }
}

impl PartialEq for SemVer {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_precedence(other) == Ordering::Equal
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_precedence(other)
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.prerelease.is_empty() {
            f.write_str("-")?;
            for (i, seg) in self.prerelease.iter().enumerate() {
                if i > 0 {
                    f.write_str(".")?;
                }
                match seg {
                    PreId::Numeric(n) => write!(f, "{n}")?,
                    PreId::AlphaNum(s) => f.write_str(s)?,
                }
            }
        }
        if let Some(ref b) = self.build {
            write!(f, "+{b}")?;
        }
        Ok(())
    }
}

fn parse_numeric_part(seg: Option<&str>, full: &str) -> OpsResult<u64> {
    let seg = seg.ok_or_else(|| format!("invalid SemVer '{full}'"))?;
    if seg.is_empty() || !seg.bytes().all(|c| c.is_ascii_digit()) {
        return Err(format!("invalid SemVer '{full}'"));
    }
    if seg.len() > 1 && seg.starts_with('0') {
        return Err(format!("leading zero in SemVer '{full}'"));
    }
    seg.parse::<u64>()
        .map_err(|_| format!("numeric overflow in SemVer '{full}'"))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatSpec {
    pub min_updater_version: String,
    pub config_schema: u32,
    pub plugin_host_protocol: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileDigestEntry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginBundleEntry {
    pub id: String,
    pub kind: String,
    pub version: String,
    pub manifest_path: String,
    pub manifest_sha256: String,
    pub executable_path: String,
    pub executable_sha256: String,
    pub files: Vec<FileDigestEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetBundle {
    pub archive_name: String,
    pub archive_url: String,
    pub archive_size: u64,
    pub archive_sha256: String,
    pub core_files: Vec<FileDigestEntry>,
    pub plugins: Vec<PluginBundleEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub schema: u32,
    pub version: String,
    pub tag: String,
    pub channel: UpdateChannel,
    pub published_at: String,
    pub release_url: String,
    #[serde(default)]
    pub release_notes: String,
    pub compat: CompatSpec,
    pub targets: BTreeMap<String, TargetBundle>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureEnvelope {
    pub schema: u32,
    pub algorithm: String,
    pub key_id: String,
    pub manifest_sha256: String,
    pub signature_b64: String,
}

pub fn validate_http_url(
    raw: &str,
    allowed_hosts: &[&str],
    allow_loopback_http: bool,
) -> OpsResult<()> {
    if raw.is_empty() || raw.len() > 2048 || !raw.is_ascii() {
        return Err("invalid update URL length or encoding".to_owned());
    }
    let (is_https, rest) = if let Some(r) = raw.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("unsupported URL scheme in '{raw}'"));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(format!("invalid URL authority in '{raw}'"));
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_https {
        if allowed_hosts.iter().any(|h| *h == host) {
            return Ok(());
        }
        return Err(format!(
            "disallowed HTTPS host '{host}' in release manifest"
        ));
    }
    if allow_loopback_http && matches!(host.as_str(), "127.0.0.1" | "localhost") {
        return Ok(());
    }
    Err(format!("plain HTTP URL rejected: '{raw}'"))
}

impl ReleaseManifest {
    pub fn parsed_version(&self) -> OpsResult<SemVer> {
        let v = SemVer::parse(&self.version)?;
        if v.has_build_metadata() {
            return Err("release manifest version must not include build metadata".to_owned());
        }
        Ok(v)
    }

    pub fn validate(&self, allow_loopback_http: bool) -> OpsResult<()> {
        if self.schema != UPDATE_SCHEMA {
            return Err(format!(
                "unsupported release manifest schema {} (expected {UPDATE_SCHEMA})",
                self.schema
            ));
        }
        let ver = self.parsed_version()?;
        let expected_tag = format!("v{}", self.version);
        if self.tag != expected_tag {
            return Err(format!(
                "manifest tag '{}' does not match version '{}'",
                self.tag, self.version
            ));
        }
        if ver.is_prerelease() && self.channel == UpdateChannel::Stable {
            return Err("prerelease version cannot declare stable channel".to_owned());
        }
        SemVer::parse(&self.compat.min_updater_version)?;
        if self.compat.config_schema != SUPPORTED_CONFIG_SCHEMA {
            return Err(format!(
                "release requires config schema {} (this ModelRelay supports schema {SUPPORTED_CONFIG_SCHEMA})",
                self.compat.config_schema
            ));
        }
        if self.compat.plugin_host_protocol != SUPPORTED_PLUGIN_HOST_PROTOCOL {
            return Err(format!(
                "release requires plugin host protocol {} (this ModelRelay supports protocol {SUPPORTED_PLUGIN_HOST_PROTOCOL})",
                self.compat.plugin_host_protocol
            ));
        }
        validate_http_url(&self.release_url, &["github.com"], allow_loopback_http)?;
        if self.release_notes.len() > 64 * 1024 {
            return Err("release_notes exceeds 64 KiB cap".to_owned());
        }
        if self.targets.is_empty() {
            return Err("release manifest defines no target bundles".to_owned());
        }
        for (triple, bundle) in &self.targets {
            if !valid_id(triple) {
                return Err(format!("invalid target triple '{triple}'"));
            }
            bundle.validate(allow_loopback_http)?;
        }
        Ok(())
    }

    pub fn target_for_current(&self) -> OpsResult<&TargetBundle> {
        let triple = current_target_triple();
        self.targets.get(triple).ok_or_else(|| {
            format!(
                "release {} has no bundle for target '{triple}'",
                self.version
            )
        })
    }
}

impl TargetBundle {
    pub fn validate(&self, allow_loopback_http: bool) -> OpsResult<()> {
        if !safe_rel_path(&self.archive_name)
            || self.archive_name.contains(['/', '\\'])
            || !self.archive_name.ends_with(".zip")
        {
            return Err(format!("invalid archive_name '{}'", self.archive_name));
        }
        validate_http_url(
            &self.archive_url,
            ALLOWED_ARCHIVE_HOSTS,
            allow_loopback_http,
        )?;
        if self.archive_size == 0 || self.archive_size > MAX_ARCHIVE_BYTES {
            return Err(format!(
                "archive_size {} outside allowed range (1..={MAX_ARCHIVE_BYTES})",
                self.archive_size
            ));
        }
        if !is_hex64(&self.archive_sha256) {
            return Err("invalid archive_sha256".to_owned());
        }
        if self.core_files.is_empty() {
            return Err("target bundle has no core_files".to_owned());
        }

        let mut seen_paths = BTreeSet::new();
        let mut total_size: u64 = 0;

        for f in &self.core_files {
            validate_file_entry(f, &mut seen_paths, &mut total_size)?;
            if f.path.contains(['/', '\\']) {
                return Err(format!("core file '{}' must be at install root", f.path));
            }
        }

        let mut seen_plugins = BTreeSet::new();
        for p in &self.plugins {
            if !valid_id(&p.id) || !seen_plugins.insert(p.id.as_str()) {
                return Err(format!("invalid or duplicate plugin id '{}'", p.id));
            }
            if !matches!(
                p.kind.as_str(),
                "backend" | "provider" | "skill_binding" | "platform"
            ) {
                return Err(format!("unsupported plugin kind '{}'", p.kind));
            }
            SemVer::parse(&p.version)?;
            if !is_hex64(&p.manifest_sha256) || !is_hex64(&p.executable_sha256) {
                return Err(format!("invalid plugin SHA-256 for '{}'", p.id));
            }
            let prefix = format!("plugins/{}/", p.id);
            let expected_manifest = format!("{prefix}plugin.json");
            if p.manifest_path != expected_manifest {
                return Err(format!(
                    "plugin '{}' manifest_path '{}' must be '{expected_manifest}'",
                    p.id, p.manifest_path
                ));
            }
            if !p.executable_path.starts_with(&prefix) || !safe_rel_path(&p.executable_path) {
                return Err(format!(
                    "plugin '{}' executable_path '{}' outside '{prefix}'",
                    p.id, p.executable_path
                ));
            }
            if p.files.is_empty() {
                return Err(format!("plugin '{}' declares no files", p.id));
            }
            let mut found_manifest = false;
            let mut found_exe = false;
            for f in &p.files {
                if !f.path.starts_with(&prefix) {
                    return Err(format!(
                        "plugin '{}' file '{}' escapes '{prefix}'",
                        p.id, f.path
                    ));
                }
                validate_file_entry(f, &mut seen_paths, &mut total_size)?;
                if f.path == p.manifest_path {
                    if f.sha256 != p.manifest_sha256 {
                        return Err(format!("plugin '{}' manifest_sha256 mismatch", p.id));
                    }
                    found_manifest = true;
                }
                if f.path == p.executable_path {
                    if f.sha256 != p.executable_sha256 {
                        return Err(format!("plugin '{}' executable_sha256 mismatch", p.id));
                    }
                    found_exe = true;
                }
            }
            if !found_manifest || !found_exe {
                return Err(format!(
                    "plugin '{}' files list must include manifest_path and executable_path",
                    p.id
                ));
            }
        }
        Ok(())
    }
}

fn validate_file_entry<'a>(
    entry: &'a FileDigestEntry,
    seen: &mut BTreeSet<&'a str>,
    total_size: &mut u64,
) -> OpsResult<()> {
    if !safe_rel_path(&entry.path) || entry.path.contains('\\') {
        return Err(format!("unsafe manifest path '{}'", entry.path));
    }
    if !seen.insert(entry.path.as_str()) {
        return Err(format!("duplicate manifest path '{}'", entry.path));
    }
    if !is_hex64(&entry.sha256) {
        return Err(format!("invalid sha256 for '{}'", entry.path));
    }
    if entry.size == 0 {
        return Err(format!("zero-byte file '{}'", entry.path));
    }
    *total_size = total_size
        .checked_add(entry.size)
        .filter(|&s| s <= MAX_EXTRACTED_BYTES)
        .ok_or_else(|| "manifest total extracted size exceeds safety cap".to_owned())?;
    Ok(())
}
