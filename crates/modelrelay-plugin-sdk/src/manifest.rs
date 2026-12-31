//! Shared plugin manifest, pinning, and `hello` handshake contracts.
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};

/// Maximum Unicode scalar length for optional plugin display names.
pub const MAX_DISPLAY_NAME_CHARS: usize = 80;
/// Maximum Unicode scalar length for optional plugin descriptions.
pub const MAX_DESCRIPTION_CHARS: usize = 300;
/// Maximum Unicode scalar length for optional plugin authors.
pub const MAX_AUTHOR_CHARS: usize = 80;
/// Maximum ASCII byte length for optional plugin homepage URLs.
pub const MAX_HOMEPAGE_CHARS: usize = 256;

fn is_valid_single_line_text(value: &str, max_chars: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.chars().count() <= max_chars
        && !value.chars().any(char::is_control)
}

/// Validate an identifier used for plugin IDs, capabilities, and executable stems.
pub fn is_valid_plugin_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Validate a plugin manifest `executable` field and resolve it to the exact
/// filename expected on the current OS (fail-closed).
///
/// Accepts extensionless valid stems on all OSes (appending `std::env::consts::EXE_SUFFIX`,
/// e.g. `.exe` on Windows and empty on Unix) and also accepts `<valid-stem>.exe` on Windows
/// for backward compatibility with existing pinned Windows manifests.
pub fn resolve_executable_filename(raw: &str) -> Option<String> {
    let stem = if cfg!(windows) {
        raw.strip_suffix(".exe").unwrap_or(raw)
    } else {
        raw
    };
    if !is_valid_plugin_id(stem) {
        return None;
    }
    Some(format!("{stem}{}", std::env::consts::EXE_SUFFIX))
}

/// Validate an optional human-readable plugin display name.
pub fn is_valid_display_name(value: &str) -> bool {
    is_valid_single_line_text(value, MAX_DISPLAY_NAME_CHARS)
}

/// Validate an optional human-readable plugin description.
pub fn is_valid_description(value: &str) -> bool {
    is_valid_single_line_text(value, MAX_DESCRIPTION_CHARS)
}

/// Validate an optional human-readable plugin author name.
pub fn is_valid_author(value: &str) -> bool {
    is_valid_single_line_text(value, MAX_AUTHOR_CHARS)
}

/// Validate an optional plugin homepage URL (`https://` or `http://` only, ASCII, no credentials).
pub fn is_valid_homepage(value: &str) -> bool {
    if value.is_empty()
        || value.len() > MAX_HOMEPAGE_CHARS
        || !value.is_ascii()
        || value
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return false;
    }
    let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.starts_with('-')
        || host.ends_with('-')
        || host.contains("..")
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return false;
    }
    if let Some(p) = port {
        let Ok(num) = p.parse::<u16>() else {
            return false;
        };
        if num == 0 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    true
}

fn title_case_identifier(raw: &str) -> String {
    let mut words = Vec::new();
    for seg in raw.split(['_', '-']).filter(|s| !s.is_empty()) {
        let mut chars = seg.chars();
        if let Some(first) = chars.next() {
            let mut word = String::with_capacity(seg.len());
            for up in first.to_uppercase() {
                word.push(up);
            }
            word.push_str(chars.as_str());
            words.push(word);
        }
    }
    if words.is_empty() {
        raw.to_owned()
    } else {
        words.join(" ")
    }
}

/// Human-friendly metadata describing a generic plugin kind (`backend`, `provider`, `platform`, etc.).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginKindInfo {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub summary: &'static str,
}

/// Describe a plugin `kind` with a vendor-neutral label and plain-English summary.
pub fn describe_plugin_kind(kind: &str) -> PluginKindInfo {
    match kind {
        "backend" => PluginKindInfo {
            id: Cow::Borrowed("backend"),
            label: Cow::Borrowed("Model Backend"),
            summary: "Manages local or remote inference engine lifecycle and validation.",
        },
        "provider" => PluginKindInfo {
            id: Cow::Borrowed("provider"),
            label: Cow::Borrowed("Agent Provider"),
            summary: "Configures an AI coding client to route through ModelRelay.",
        },
        "platform" => PluginKindInfo {
            id: Cow::Borrowed("platform"),
            label: Cow::Borrowed("Host Platform"),
            summary: "Integrates host tools, MCP setup, and role skill bindings.",
        },
        "skill_binding" => PluginKindInfo {
            id: Cow::Borrowed("skill_binding"),
            label: Cow::Borrowed("Skill Binding"),
            summary: "Supplies platform-specific delegation and role skill instructions.",
        },
        other => PluginKindInfo {
            id: Cow::Owned(other.to_owned()),
            label: Cow::Owned(title_case_identifier(other)),
            summary: "Custom plugin type.",
        },
    }
}

/// Visual/ordering tier for plugin capabilities.
/// Ordered from highest user salience (`Primary`) to baseline plumbing (`Core`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityTier {
    Primary,
    Feature,
    Mode,
    Core,
}

/// Human-friendly descriptor for a generic plugin capability identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityInfo {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub summary: &'static str,
    pub tier: CapabilityTier,
}

/// Describe a protocol capability identifier with a user-friendly label, summary, and tier.
pub fn describe_capability(cap: &str) -> CapabilityInfo {
    match cap {
        "lifecycle" => CapabilityInfo {
            id: Cow::Borrowed("lifecycle"),
            label: Cow::Borrowed("Model Lifecycle"),
            summary: "Loads and unloads models on demand with verified residency.",
            tier: CapabilityTier::Primary,
        },
        "provider" => CapabilityInfo {
            id: Cow::Borrowed("provider"),
            label: Cow::Borrowed("LLM Provider"),
            summary: "Configures ModelRelay as a model provider in the client.",
            tier: CapabilityTier::Primary,
        },
        "mcp_config" => CapabilityInfo {
            id: Cow::Borrowed("mcp_config"),
            label: Cow::Borrowed("MCP Server"),
            summary: "Registers or guides setup for the ModelRelay MCP server.",
            tier: CapabilityTier::Primary,
        },
        "skill_binding" => CapabilityInfo {
            id: Cow::Borrowed("skill_binding"),
            label: Cow::Borrowed("Role Skills"),
            summary: "Supplies platform-specific delegation and role skill instructions.",
            tier: CapabilityTier::Primary,
        },
        "skills_layout" => CapabilityInfo {
            id: Cow::Borrowed("skills_layout"),
            label: Cow::Borrowed("Skills Directory"),
            summary: "Defines where project role skill files are installed.",
            tier: CapabilityTier::Primary,
        },
        "http_cancel" => CapabilityInfo {
            id: Cow::Borrowed("http_cancel"),
            label: Cow::Borrowed("Fast Abort"),
            summary: "Cancels disconnected requests upstream and verifies idle state.",
            tier: CapabilityTier::Feature,
        },
        "raw_engine_benchmark" => CapabilityInfo {
            id: Cow::Borrowed("raw_engine_benchmark"),
            label: Cow::Borrowed("Raw Benchmarking"),
            summary: "Discovers local runtimes and runs isolated engine benchmarks.",
            tier: CapabilityTier::Feature,
        },
        "discover_models" => CapabilityInfo {
            id: Cow::Borrowed("discover_models"),
            label: Cow::Borrowed("Model Discovery"),
            summary: "Lists available models directly from the backend.",
            tier: CapabilityTier::Feature,
        },
        "settings_schema" => CapabilityInfo {
            id: Cow::Borrowed("settings_schema"),
            label: Cow::Borrowed("Guided Settings"),
            summary: "Exposes structured configuration fields in the companion UI.",
            tier: CapabilityTier::Feature,
        },
        "starter_presets" => CapabilityInfo {
            id: Cow::Borrowed("starter_presets"),
            label: Cow::Borrowed("Starter Presets"),
            summary: "Provides ready-to-use profile templates during initial setup.",
            tier: CapabilityTier::Feature,
        },
        "project_config" => CapabilityInfo {
            id: Cow::Borrowed("project_config"),
            label: Cow::Borrowed("Project Configuration"),
            summary: "Renders local configuration for disposable workspaces.",
            tier: CapabilityTier::Feature,
        },
        "provider_routes" => CapabilityInfo {
            id: Cow::Borrowed("provider_routes"),
            label: Cow::Borrowed("Route Limits"),
            summary: "Maps per-route context and output token limits into client config.",
            tier: CapabilityTier::Feature,
        },
        "observation" => CapabilityInfo {
            id: Cow::Borrowed("observation"),
            label: Cow::Borrowed("Read-Only Observer"),
            summary: "Inspects backend state without loading or unloading models.",
            tier: CapabilityTier::Mode,
        },
        "simulation" => CapabilityInfo {
            id: Cow::Borrowed("simulation"),
            label: Cow::Borrowed("Offline Simulator"),
            summary: "Simulates backend lifecycle and responses for offline testing.",
            tier: CapabilityTier::Mode,
        },
        "validate" => CapabilityInfo {
            id: Cow::Borrowed("validate"),
            label: Cow::Borrowed("Config Validation"),
            summary: "Validates profile and backend settings before launch.",
            tier: CapabilityTier::Core,
        },
        "inspect" => CapabilityInfo {
            id: Cow::Borrowed("inspect"),
            label: Cow::Borrowed("Live Inspection"),
            summary: "Reads resident model state and idle status.",
            tier: CapabilityTier::Core,
        },
        "probe" => CapabilityInfo {
            id: Cow::Borrowed("probe"),
            label: Cow::Borrowed("Health Probe"),
            summary: "Checks backend connectivity and readiness probes.",
            tier: CapabilityTier::Core,
        },
        other => CapabilityInfo {
            id: Cow::Owned(other.to_owned()),
            label: Cow::Owned(title_case_identifier(other)),
            summary: "Third-party plugin capability.",
            tier: CapabilityTier::Feature,
        },
    }
}

/// Return capability slices stably sorted by user salience (`Primary -> Feature -> Mode -> Core`).
pub fn sort_capabilities_for_display<'a>(capabilities: &'a [String]) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = capabilities.iter().map(String::as_str).collect();
    out.sort_by_key(|c| describe_capability(c).tier);
    out
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
}

impl PluginManifest {
    /// Validate optional human-readable metadata fields (`display_name`, `description`, `author`, `homepage`).
    pub fn has_valid_metadata(&self) -> bool {
        self.display_name
            .as_deref()
            .is_none_or(is_valid_display_name)
            && self.description.as_deref().is_none_or(is_valid_description)
            && self.author.as_deref().is_none_or(is_valid_author)
            && self.homepage.as_deref().is_none_or(is_valid_homepage)
    }

    /// Return the human-friendly display name if present, otherwise fall back to `id`.
    pub fn display_title(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.id)
    }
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
    use super::*;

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

    #[test]
    fn validates_optional_manifest_metadata_and_homepage_urls() {
        let legacy_json = r#"{"schema":1,"host":1,"kind":"backend","id":"sample","version":"0.1.0","executable":"sample.exe","min":1,"max":1,"capabilities":["inspect","validate"]}"#;
        let legacy: PluginManifest = serde_json::from_str(legacy_json).unwrap();
        assert!(legacy.has_valid_metadata());
        assert_eq!(legacy.display_title(), "sample");

        let full_json = r#"{"schema":1,"host":1,"kind":"backend","id":"sample","version":"0.1.0","executable":"sample.exe","min":1,"max":1,"capabilities":["inspect","validate"],"display_name":"Sample Backend","description":"Runs local inference.","author":"Example Org","homepage":"https://example.org/plugins/sample"}"#;
        let full: PluginManifest = serde_json::from_str(full_json).unwrap();
        assert!(full.has_valid_metadata());
        assert_eq!(full.display_title(), "Sample Backend");
        let roundtrip: PluginManifest =
            serde_json::from_str(&serde_json::to_string(&full).unwrap()).unwrap();
        assert_eq!(roundtrip, full);

        assert!(!is_valid_display_name(""));
        assert!(!is_valid_display_name(" leading"));
        assert!(!is_valid_display_name("line1\nline2"));
        assert!(!is_valid_display_name(
            &"a".repeat(MAX_DISPLAY_NAME_CHARS + 1)
        ));
        assert!(!is_valid_description(
            &"d".repeat(MAX_DESCRIPTION_CHARS + 1)
        ));
        assert!(!is_valid_author("\tauthor"));

        for ok_url in [
            "https://example.com",
            "https://github.com/org/repo/tree/main/plugins/sample",
            "http://localhost:8080/docs",
        ] {
            assert!(is_valid_homepage(ok_url), "expected valid url: {ok_url}");
        }
        for bad_url in [
            "",
            "file:///C:/Windows/cmd.exe",
            "javascript:alert(1)",
            "ftp://example.com/plugin",
            "https://",
            "https:///path",
            "https://user:pass@example.com",
            "https://example.com/has space",
            "https://bad..host.com",
            "https://example.com:0",
            "https://example.com/a\nb",
        ] {
            assert!(
                !is_valid_homepage(bad_url),
                "expected invalid url: {bad_url}"
            );
        }
    }

    #[test]
    fn describes_kinds_capabilities_and_sorts_by_tier() {
        assert_eq!(describe_plugin_kind("backend").label, "Model Backend");
        assert_eq!(describe_plugin_kind("provider").label, "Agent Provider");
        assert_eq!(describe_plugin_kind("platform").label, "Host Platform");
        assert_eq!(describe_plugin_kind("skill_binding").label, "Skill Binding");
        assert_eq!(describe_plugin_kind("custom_bridge").label, "Custom Bridge");

        let caps = vec![
            "validate".to_owned(),
            "inspect".to_owned(),
            "http_cancel".to_owned(),
            "lifecycle".to_owned(),
            "simulation".to_owned(),
            "custom_extra".to_owned(),
        ];
        let sorted = sort_capabilities_for_display(&caps);
        assert_eq!(
            sorted,
            vec![
                "lifecycle",
                "http_cancel",
                "custom_extra",
                "simulation",
                "validate",
                "inspect",
            ]
        );
        assert_eq!(describe_capability("http_cancel").label, "Fast Abort");
        assert_eq!(describe_capability("custom_extra").label, "Custom Extra");
        assert_eq!(
            describe_capability("custom_extra").tier,
            CapabilityTier::Feature
        );
    }

    #[test]
    fn resolves_platform_executable_filenames_fail_closed() {
        let expected = format!("sample-plugin{}", std::env::consts::EXE_SUFFIX);
        assert_eq!(
            resolve_executable_filename("sample-plugin").as_deref(),
            Some(expected.as_str())
        );
        if cfg!(windows) {
            assert_eq!(
                resolve_executable_filename("sample-plugin.exe").as_deref(),
                Some("sample-plugin.exe")
            );
        } else {
            assert!(resolve_executable_filename("sample-plugin.exe").is_none());
        }
        for bad in [
            "",
            ".exe",
            "../sample",
            "sub/sample",
            r"sub\sample.exe",
            r"C:\windows\cmd.exe",
            "sample.sh",
            "sample name",
            "sample.exe.exe",
        ] {
            assert!(
                resolve_executable_filename(bad).is_none(),
                "expected invalid executable: {bad}"
            );
        }
    }
}
