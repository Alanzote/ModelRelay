//! Inert plugin directory inspection and transactional `plugins/pins.json` pin management.
//! Never executes any plugin binary.
use crate::{
    OpsResult,
    fs_safe::{
        MAX_DOC_BYTES, atomic_replace, check_directory_chain, is_hex64, read_regular_text, valid_id,
    },
};
use modelrelay_core::{
    executable_hash,
    plugin_host::{PinEntry, PinsFile, PluginManifest, load_pins},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

const MAX_MANIFEST_BYTES: u64 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginPinStatus {
    PinnedAndVerified,
    Unpinned,
    HashMismatch,
    Missing,
    InvalidManifest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiscoveredPlugin {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub version: Option<String>,
    pub kind: Option<String>,
    pub executable: Option<String>,
    pub capabilities: Vec<String>,
    pub manifest_sha256: Option<String>,
    pub executable_sha256: Option<String>,
    pub pinned_kind: Option<String>,
    pub pinned_manifest_sha256: Option<String>,
    pub pinned_executable_sha256: Option<String>,
    pub status: PluginPinStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl DiscoveredPlugin {
    /// Human-friendly display name if declared in `plugin.json`, otherwise falls back to `id`.
    pub fn display_title(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.id)
    }

    /// Friendly label pairing `display_name` with the technical `id` when they differ,
    /// e.g. `"Sample Plugin (sample)"`.
    pub fn display_label_with_id(&self) -> String {
        match self.display_name.as_deref() {
            Some(name) if name != self.id => format!("{name} ({})", self.id),
            _ => self.id.clone(),
        }
    }
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = meta.file_attributes() & 0x400 != 0;
    #[cfg(not(windows))]
    let reparse = false;
    meta.file_type().is_symlink() || reparse
}

fn read_existing_pins(plugins_dir: &Path) -> OpsResult<PinsFile> {
    let pins_path = plugins_dir.join("pins.json");
    match read_regular_text(&pins_path, 65_536)? {
        None => Ok(PinsFile {
            schema: 1,
            plugins: BTreeMap::new(),
        }),
        Some(doc) => {
            let pins: PinsFile =
                serde_json::from_str(&doc.text).map_err(|e| format!("invalid pins.json: {e}"))?;
            if pins.schema != 1 {
                return Err("unsupported pins.json schema".to_owned());
            }
            Ok(pins)
        }
    }
}

fn validate_manifest_inert(
    dir_name: &str,
    dir: &Path,
) -> Result<(PluginManifest, String, String), String> {
    let manifest_path = dir.join("plugin.json");
    let meta =
        fs::symlink_metadata(&manifest_path).map_err(|_| "missing plugin.json".to_owned())?;
    if !meta.is_file() || is_reparse_or_symlink(&meta) {
        return Err("unsafe plugin.json".to_owned());
    }
    let doc = read_regular_text(&manifest_path, MAX_MANIFEST_BYTES)?
        .ok_or_else(|| "missing plugin.json".to_owned())?;
    let manifest: PluginManifest =
        serde_json::from_str(&doc.text).map_err(|_| "malformed plugin.json".to_owned())?;
    let mut seen = BTreeSet::new();
    let known_kind = matches!(
        manifest.kind.as_str(),
        "backend" | "provider" | "skill_binding" | "platform"
    );
    if manifest.id != dir_name
        || !valid_id(&manifest.id)
        || !modelrelay_plugin_sdk::manifest::is_valid_semver(&manifest.version)
        || manifest.schema != 1
        || !known_kind
        || manifest.host != 1
        || manifest.min != 1
        || manifest.max < 1
        || manifest.capabilities.is_empty()
        || !manifest
            .capabilities
            .iter()
            .all(|c| valid_id(c) && seen.insert(c.as_str()))
    {
        return Err("invalid plugin manifest fields".to_owned());
    }
    if manifest.kind == "backend" && (!seen.contains("inspect") || !seen.contains("validate")) {
        return Err("backend manifest must advertise inspect and validate".to_owned());
    }
    if !manifest.has_valid_metadata() {
        return Err(
            "invalid plugin metadata (display_name, description, author, or homepage)".to_owned(),
        );
    }
    let Some(exe_name) =
        modelrelay_plugin_sdk::manifest::resolve_executable_filename(&manifest.executable)
    else {
        return Err("invalid plugin executable name".to_owned());
    };
    let exe_path = dir.join(&exe_name);
    let exe_meta =
        fs::symlink_metadata(&exe_path).map_err(|_| format!("missing executable {exe_name}"))?;
    if !exe_meta.is_file() || is_reparse_or_symlink(&exe_meta) {
        return Err(format!("unsafe executable {exe_name}"));
    }
    let exe_sha = executable_hash(&exe_path).map_err(|_| "cannot hash plugin executable")?;
    if !is_hex64(&doc.sha256) || !is_hex64(&exe_sha) {
        return Err("invalid computed SHA-256 digest".to_owned());
    }
    Ok((manifest, doc.sha256, exe_sha))
}

/// Inertly inspect `<plugins_dir>/*/plugin.json` against `plugins/pins.json` without executing
/// any plugin binary.
pub fn scan_plugins(plugins_dir: &Path) -> OpsResult<Vec<DiscoveredPlugin>> {
    if !check_directory_chain(plugins_dir)? {
        return Ok(Vec::new());
    }
    let canon = plugins_dir
        .canonicalize()
        .map_err(|e| format!("cannot access {}: {e}", plugins_dir.display()))?;
    let pins = read_existing_pins(&canon)?;
    let mut seen_ids = BTreeSet::new();
    let mut results = Vec::new();

    for entry in fs::read_dir(&canon).map_err(|e| format!("cannot list plugins: {e}"))? {
        let entry = entry.map_err(|e| format!("cannot read plugin entry: {e}"))?;
        let name = entry.file_name();
        let Some(id) = name.to_str() else {
            continue;
        };
        let path = canon.join(id);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if !meta.is_dir() {
            continue;
        }
        seen_ids.insert(id.to_owned());
        let pin = pins.plugins.get(id);
        if is_reparse_or_symlink(&meta) {
            results.push(DiscoveredPlugin {
                id: id.to_owned(),
                display_name: None,
                description: None,
                author: None,
                homepage: None,
                version: None,
                kind: None,
                executable: None,
                capabilities: Vec::new(),
                manifest_sha256: None,
                executable_sha256: None,
                pinned_kind: pin.map(|p| p.kind.clone()),
                pinned_manifest_sha256: pin.map(|p| p.manifest_sha256.clone()),
                pinned_executable_sha256: pin.map(|p| p.executable_sha256.clone()),
                status: PluginPinStatus::InvalidManifest,
                detail: Some("unsafe symlink or reparse-point plugin directory".to_owned()),
            });
            continue;
        }
        match validate_manifest_inert(id, &path) {
            Ok((manifest, manifest_sha, exe_sha)) => {
                let status = match pin {
                    None => PluginPinStatus::Unpinned,
                    Some(p)
                        if p.kind == manifest.kind
                            && p.manifest_sha256 == manifest_sha
                            && p.executable_sha256 == exe_sha =>
                    {
                        PluginPinStatus::PinnedAndVerified
                    }
                    Some(_) => PluginPinStatus::HashMismatch,
                };
                results.push(DiscoveredPlugin {
                    id: manifest.id,
                    display_name: manifest.display_name,
                    description: manifest.description,
                    author: manifest.author,
                    homepage: manifest.homepage,
                    version: Some(manifest.version),
                    kind: Some(manifest.kind),
                    executable: Some(manifest.executable),
                    capabilities: manifest.capabilities,
                    manifest_sha256: Some(manifest_sha),
                    executable_sha256: Some(exe_sha),
                    pinned_kind: pin.map(|p| p.kind.clone()),
                    pinned_manifest_sha256: pin.map(|p| p.manifest_sha256.clone()),
                    pinned_executable_sha256: pin.map(|p| p.executable_sha256.clone()),
                    status,
                    detail: None,
                });
            }
            Err(reason) => {
                results.push(DiscoveredPlugin {
                    id: id.to_owned(),
                    display_name: None,
                    description: None,
                    author: None,
                    homepage: None,
                    version: None,
                    kind: None,
                    executable: None,
                    capabilities: Vec::new(),
                    manifest_sha256: None,
                    executable_sha256: None,
                    pinned_kind: pin.map(|p| p.kind.clone()),
                    pinned_manifest_sha256: pin.map(|p| p.manifest_sha256.clone()),
                    pinned_executable_sha256: pin.map(|p| p.executable_sha256.clone()),
                    status: PluginPinStatus::InvalidManifest,
                    detail: Some(reason),
                });
            }
        }
    }

    for (id, pin) in &pins.plugins {
        if !seen_ids.contains(id) {
            results.push(DiscoveredPlugin {
                id: id.clone(),
                display_name: None,
                description: None,
                author: None,
                homepage: None,
                version: None,
                kind: None,
                executable: None,
                capabilities: Vec::new(),
                manifest_sha256: None,
                executable_sha256: None,
                pinned_kind: Some(pin.kind.clone()),
                pinned_manifest_sha256: Some(pin.manifest_sha256.clone()),
                pinned_executable_sha256: Some(pin.executable_sha256.clone()),
                status: PluginPinStatus::Missing,
                detail: Some("pinned plugin directory not found on disk".to_owned()),
            });
        }
    }

    results.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(results)
}

fn write_pins_with_backup(plugins_dir: &Path, pins: &PinsFile) -> OpsResult<()> {
    let pins_path = plugins_dir.join("pins.json");
    if let Some(existing) = read_regular_text(&pins_path, MAX_DOC_BYTES)? {
        let backup = plugins_dir.join("pins.json.bak");
        atomic_replace(&backup, existing.text.as_bytes(), ".pins-bak-stage")?;
    }
    let mut bytes = serde_json::to_vec_pretty(pins).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    atomic_replace(&pins_path, &bytes, ".pins-stage")?;
    load_pins(plugins_dir)
        .map_err(|e| format!("post-write pins.json verification failed ({e:?})"))?;
    Ok(())
}

/// Inertly verify `<plugins_dir>/<plugin_id>` and pin (or re-pin) its manifest and executable
/// SHA-256 digests in `plugins/pins.json`.
pub fn pin_plugin(plugins_dir: &Path, plugin_id: &str) -> OpsResult<PinEntry> {
    pin_plugin_inner(plugins_dir, plugin_id, None)
}

/// Inertly verify `<plugins_dir>/<plugin_id>` and pin its digests only if they still match
/// the exact manifest and executable SHA-256 hashes reviewed during preview.
pub fn pin_plugin_verified(
    plugins_dir: &Path,
    plugin_id: &str,
    expected_manifest_sha256: &str,
    expected_executable_sha256: &str,
) -> OpsResult<PinEntry> {
    pin_plugin_inner(
        plugins_dir,
        plugin_id,
        Some((expected_manifest_sha256, expected_executable_sha256)),
    )
}

fn pin_plugin_inner(
    plugins_dir: &Path,
    plugin_id: &str,
    expected_hashes: Option<(&str, &str)>,
) -> OpsResult<PinEntry> {
    if !valid_id(plugin_id) {
        return Err("invalid plugin id".to_owned());
    }
    if !check_directory_chain(plugins_dir)? {
        return Err("plugins directory does not exist".to_owned());
    }
    let canon = plugins_dir
        .canonicalize()
        .map_err(|e| format!("cannot access plugins directory: {e}"))?;
    let dir = canon.join(plugin_id);
    let meta = fs::symlink_metadata(&dir)
        .map_err(|_| format!("plugin directory '{}' not found", plugin_id))?;
    if !meta.is_dir() || is_reparse_or_symlink(&meta) {
        return Err(format!("unsafe plugin directory '{}'", plugin_id));
    }
    let (manifest, manifest_sha256, executable_sha256) = validate_manifest_inert(plugin_id, &dir)?;
    if let Some((exp_manifest, exp_exe)) = expected_hashes
        && (manifest_sha256 != exp_manifest || executable_sha256 != exp_exe)
    {
        return Err(format!(
            "plugin '{}' files changed since preview; re-run preview before approving",
            plugin_id
        ));
    }
    let entry = PinEntry {
        kind: manifest.kind,
        manifest_sha256,
        executable_sha256,
    };
    let mut pins = read_existing_pins(&canon)?;
    pins.plugins.insert(plugin_id.to_owned(), entry.clone());
    write_pins_with_backup(&canon, &pins)?;
    Ok(entry)
}

/// Remove `plugin_id` from `plugins/pins.json` (never deletes plugin files on disk).
pub fn unpin_plugin(plugins_dir: &Path, plugin_id: &str) -> OpsResult<bool> {
    if !valid_id(plugin_id) {
        return Err("invalid plugin id".to_owned());
    }
    if !check_directory_chain(plugins_dir)? {
        return Err("plugins directory does not exist".to_owned());
    }
    let canon = plugins_dir
        .canonicalize()
        .map_err(|e| format!("cannot access plugins directory: {e}"))?;
    let mut pins = read_existing_pins(&canon)?;
    if pins.plugins.remove(plugin_id).is_none() {
        return Ok(false);
    }
    write_pins_with_backup(&canon, &pins)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-ops-plugins-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn inert_scan_pin_mismatch_unpin_and_missing() {
        let root = temp_dir("scan");
        let plugins = root.join("plugins");
        let t3 = plugins.join("t3-code");
        fs::create_dir_all(&t3).unwrap();
        let exe = t3.join(format!("t3-code{}", std::env::consts::EXE_SUFFIX));
        fs::write(&exe, b"fake-binary-v1").unwrap();
        fs::write(
            t3.join("plugin.json"),
            r#"{"schema":1,"host":1,"kind":"platform","id":"t3-code","version":"0.1.0","executable":"t3-code","min":1,"max":1,"capabilities":["skill_binding","mcp_config"],"display_name":"Sample Host","description":"Integrates host tools.","author":"Example","homepage":"https://example.org/host"}"#,
        )
        .unwrap();

        // Initially unpinned, metadata populated.
        let list = scan_plugins(&plugins).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, PluginPinStatus::Unpinned);
        assert_eq!(list[0].kind.as_deref(), Some("platform"));
        assert_eq!(list[0].display_title(), "Sample Host");
        assert_eq!(list[0].display_label_with_id(), "Sample Host (t3-code)");
        assert_eq!(list[0].author.as_deref(), Some("Example"));
        assert_eq!(
            list[0].homepage.as_deref(),
            Some("https://example.org/host")
        );

        // Verified pin rejects mismatched preview hashes fail-closed.
        assert!(
            pin_plugin_verified(&plugins, "t3-code", &"0".repeat(64), &"0".repeat(64)).is_err()
        );

        // Pin inertly with matching preview hashes -> PinnedAndVerified.
        let pinned = pin_plugin_verified(
            &plugins,
            "t3-code",
            list[0].manifest_sha256.as_deref().unwrap(),
            list[0].executable_sha256.as_deref().unwrap(),
        )
        .unwrap();
        assert_eq!(pinned.kind, "platform");
        let list = scan_plugins(&plugins).unwrap();
        assert_eq!(list[0].status, PluginPinStatus::PinnedAndVerified);

        // Mutate binary -> HashMismatch.
        fs::write(&exe, b"fake-binary-v2").unwrap();
        let list = scan_plugins(&plugins).unwrap();
        assert_eq!(list[0].status, PluginPinStatus::HashMismatch);

        // Re-pin -> PinnedAndVerified again (and creates pins.json.bak).
        let repinned = pin_plugin(&plugins, "t3-code").unwrap();
        assert_ne!(repinned.executable_sha256, pinned.executable_sha256);
        assert!(plugins.join("pins.json.bak").is_file());
        assert_eq!(
            scan_plugins(&plugins).unwrap()[0].status,
            PluginPinStatus::PinnedAndVerified
        );

        // Remove directory while still pinned -> Missing.
        fs::remove_dir_all(&t3).unwrap();
        let list = scan_plugins(&plugins).unwrap();
        assert_eq!(list[0].status, PluginPinStatus::Missing);

        // Unpin removes entry cleanly.
        assert!(unpin_plugin(&plugins, "t3-code").unwrap());
        assert!(!unpin_plugin(&plugins, "t3-code").unwrap());
        assert!(scan_plugins(&plugins).unwrap().is_empty());

        let _ = fs::remove_dir_all(&root);
    }
}
