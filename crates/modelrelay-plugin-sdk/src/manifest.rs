//! Shared plugin manifest, pinning, and `hello` handshake contracts.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Validate a strict SemVer 2.0.0 version string (`MAJOR.MINOR.PATCH[-prerelease][+build]`).
pub fn is_valid_semver(version: &str) -> bool {
    if version.is_empty() || version.len() > 128 || !version.is_ascii() {
        return false;
    }
    let (core_and_pre, build) = match version.split_once('+') {
        Some((left, right)) => (left, Some(right)),
        None => (version, None),
    };
    if let Some(build) = build
        && (build.is_empty()
            || !build.split('.').all(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
    {
        return false;
    }
    let (core, pre) = match core_and_pre.split_once('-') {
        Some((left, right)) => (left, Some(right)),
        None => (core_and_pre, None),
    };
    let mut parts = core.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let valid_num = |s: &str| {
        !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_digit())
            && (s.len() == 1 || !s.starts_with('0'))
            && s.parse::<u16>().is_ok()
    };
    if !(valid_num(major) && valid_num(minor) && valid_num(patch)) {
        return false;
    }
    if let Some(pre) = pre {
        if pre.is_empty() {
            return false;
        }
        for id in pre.split('.') {
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return false;
            }
            if id.bytes().all(|b| b.is_ascii_digit()) && id.len() > 1 && id.starts_with('0') {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloParams {
    pub min: u32,
    pub max: u32,
}

impl HelloParams {
    pub const V1: Self = Self { min: 1, max: 1 };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloReply {
    pub plugin: String,
    pub version: u32,
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    pub version: String,
    pub schema: u32,
    pub kind: String,
    pub executable: String,
    pub host: u32,
    pub min: u32,
    pub max: u32,
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinEntry {
    pub kind: String,
    pub manifest_sha256: String,
    pub executable_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinsFile {
    pub schema: u32,
    pub plugins: BTreeMap<String, PinEntry>,
}

#[cfg(test)]
mod tests {
    use super::is_valid_semver;

    #[test]
    fn validates_semver_strings() {
        for ok in [
            "0.1.0",
            "1.0.0",
            "1.2.3-rc.1",
            "0.1.0+gabcdef1",
            "0.1.0+gabcdef1.dirty",
            "2.0.0-alpha.1+build.42",
        ] {
            assert!(is_valid_semver(ok), "expected valid semver: {ok}");
        }
        for bad in [
            "",
            "v0.1.0",
            "0.1",
            "01.0.0",
            "0.01.0",
            "0.1.0-",
            "0.1.0+",
            "0.1.0-01",
            "0.1.0+bad_meta",
            "65536.0.0",
            "1.2.3.4",
        ] {
            assert!(!is_valid_semver(bad), "expected invalid semver: {bad}");
        }
    }
}
