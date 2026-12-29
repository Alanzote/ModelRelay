//! Ownership receipt management, first-time adoption, drift checks, and atomic 3-link pin reconciliation.
use crate::{
    OpsResult,
    config_mgr::{self, ConfigPinsDoc, RelayConfigDoc},
    fs_safe::{
        Document, MAX_DOC_BYTES, atomic_replace, check_directory_chain, digest, is_hex64,
        read_regular_text, safe_rel_path, valid_id,
    },
    update::manifest::{PluginBundleEntry, TargetBundle, UPDATE_SCHEMA},
};
use modelrelay_core::{
    CLI_BINARY, TRAY_BINARY, UpdateChannel,
    plugin_host::{PinEntry, PinsFile},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub const UPDATE_STATE_DIR: &str = "update-state";
pub const RECEIPT_FILE: &str = "receipt.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedPluginReceipt {
    pub id: String,
    pub kind: String,
    pub version: String,
    pub manifest_sha256: String,
    pub executable_sha256: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateReceipt {
    pub schema: u32,
    pub version: String,
    pub channel: UpdateChannel,
    pub transaction: u64,
    pub applied_at_unix_s: u64,
    pub tracked_files: BTreeMap<String, String>,
    pub tracked_plugins: BTreeMap<String, TrackedPluginReceipt>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DriftItem {
    pub path: String,
    pub expected_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
}

#[derive(Clone, Debug)]
pub struct InstallInspection {
    pub receipt: Option<UpdateReceipt>,
    pub adoption: bool,
    pub selected_core_files: BTreeMap<String, String>,
    pub selected_plugins: Vec<PluginBundleEntry>,
    pub selected_files: BTreeMap<String, String>,
    pub drift: Vec<DriftItem>,
}

#[derive(Clone, Debug)]
pub struct ReconciledConfigs {
    pub plugins_pins: Option<Document>,
    pub relay_config: Option<Document>,
    pub config_pins: Option<Document>,
    pub summary: Vec<String>,
}

pub fn state_dir(install_dir: &Path) -> std::path::PathBuf {
    install_dir.join(UPDATE_STATE_DIR)
}

pub fn load_receipt(install_dir: &Path) -> OpsResult<Option<UpdateReceipt>> {
    let dir = state_dir(install_dir);
    if !check_directory_chain(&dir)? {
        return Ok(None);
    }
    let path = dir.join(RECEIPT_FILE);
    let Some(doc) = read_regular_text(&path, MAX_DOC_BYTES)? else {
        return Ok(None);
    };
    let receipt: UpdateReceipt = serde_json::from_str(&doc.text)
        .map_err(|e| format!("invalid update-state/receipt.json: {e}"))?;
    if receipt.schema != UPDATE_SCHEMA {
        return Err(format!(
            "unsupported update-state/receipt.json schema {}",
            receipt.schema
        ));
    }
    for (rel, sha) in &receipt.tracked_files {
        if !safe_rel_path(rel) || !is_hex64(sha) {
            return Err("corrupt tracked_files entry in update-state/receipt.json".to_owned());
        }
    }
    for (id, p) in &receipt.tracked_plugins {
        if id != &p.id
            || !valid_id(id)
            || !is_hex64(&p.manifest_sha256)
            || !is_hex64(&p.executable_sha256)
        {
            return Err("corrupt tracked_plugins entry in update-state/receipt.json".to_owned());
        }
        for (rel, sha) in &p.files {
            if !safe_rel_path(rel) || !is_hex64(sha) {
                return Err("corrupt plugin file digest in update-state/receipt.json".to_owned());
            }
        }
    }
    Ok(Some(receipt))
}

pub fn write_receipt(install_dir: &Path, receipt: &UpdateReceipt) -> OpsResult<()> {
    let mut text = serde_json::to_string_pretty(receipt)
        .map_err(|e| format!("serialize update receipt: {e}"))?;
    text.push('\n');
    let path = state_dir(install_dir).join(RECEIPT_FILE);
    atomic_replace(&path, text.as_bytes(), ".receipt.tmp")
}

fn read_pins_file(install_dir: &Path) -> OpsResult<Option<PinsFile>> {
    let plugins_dir = install_dir.join("plugins");
    if !check_directory_chain(&plugins_dir)? {
        return Ok(None);
    }
    let Some(doc) = read_regular_text(&plugins_dir.join("pins.json"), 65_536)? else {
        return Ok(None);
    };
    let pins: PinsFile =
        serde_json::from_str(&doc.text).map_err(|e| format!("invalid plugins/pins.json: {e}"))?;
    if pins.schema != 1 {
        return Err("unsupported plugins/pins.json schema".to_owned());
    }
    Ok(Some(pins))
}

fn hash_optional_file(install_dir: &Path, rel: &str) -> OpsResult<Option<String>> {
    let full = install_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    match fs::symlink_metadata(&full) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot inspect {}: {e}", full.display())),
        Ok(meta) => {
            #[cfg(windows)]
            let reparse = {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 != 0
            };
            #[cfg(not(windows))]
            let reparse = false;
            if !meta.is_file() || meta.file_type().is_symlink() || reparse {
                return Err(format!("unsafe non-regular file at {}", full.display()));
            }
            let sha = modelrelay_core::executable_hash(&full)
                .map_err(|_| format!("cannot hash {}", full.display()))?;
            Ok(Some(sha))
        }
    }
}

/// Inspect the current installation against a verified target bundle:
/// - Determines whether this is a first-time adoption (missing `update-state/receipt.json`).
/// - Selects only tracked core binaries and tracked/pinned first-party plugins.
/// - Checks local disk drift against existing receipt hashes.
pub fn inspect_install(install_dir: &Path, target: &TargetBundle) -> OpsResult<InstallInspection> {
    let receipt = load_receipt(install_dir)?;
    let existing_pins = read_pins_file(install_dir)?;

    let mut selected_core_files = BTreeMap::new();
    let mut selected_plugins = Vec::new();
    let mut selected_files = BTreeMap::new();
    let mut drift = Vec::new();

    let (adoption, tracked_plugin_ids, tracked_core_names): (
        bool,
        BTreeSet<String>,
        BTreeSet<String>,
    ) = if let Some(ref r) = receipt {
        for (rel, expected) in &r.tracked_files {
            let actual = hash_optional_file(install_dir, rel)?;
            if actual.as_deref() != Some(expected.as_str()) {
                drift.push(DriftItem {
                    path: rel.clone(),
                    expected_sha256: expected.clone(),
                    actual_sha256: actual,
                });
            }
        }
        for plugin in r.tracked_plugins.values() {
            for (rel, expected) in &plugin.files {
                let actual = hash_optional_file(install_dir, rel)?;
                if actual.as_deref() != Some(expected.as_str()) {
                    drift.push(DriftItem {
                        path: rel.clone(),
                        expected_sha256: expected.clone(),
                        actual_sha256: actual,
                    });
                }
            }
        }
        (
            false,
            r.tracked_plugins.keys().cloned().collect(),
            r.tracked_files.keys().cloned().collect(),
        )
    } else {
        let mut core_names = BTreeSet::new();
        for candidate in [CLI_BINARY, TRAY_BINARY] {
            if hash_optional_file(install_dir, candidate)?.is_some() {
                core_names.insert(candidate.to_owned());
            }
        }
        if core_names.is_empty() {
            core_names.insert(CLI_BINARY.to_owned());
        }
        let mut plugin_ids = BTreeSet::new();
        if let Some(ref pins) = existing_pins {
            for id in pins.plugins.keys() {
                plugin_ids.insert(id.clone());
            }
        }
        (true, plugin_ids, core_names)
    };

    for core in &target.core_files {
        if tracked_core_names.contains(&core.path) || core.path == CLI_BINARY {
            selected_core_files.insert(core.path.clone(), core.sha256.clone());
            selected_files.insert(core.path.clone(), core.sha256.clone());
        }
    }

    for plugin in &target.plugins {
        if tracked_plugin_ids.contains(&plugin.id) {
            for f in &plugin.files {
                selected_files.insert(f.path.clone(), f.sha256.clone());
            }
            selected_plugins.push(plugin.clone());
        }
    }

    Ok(InstallInspection {
        receipt,
        adoption,
        selected_core_files,
        selected_plugins,
        selected_files,
        drift,
    })
}

/// Atomically compute reconciled `plugins/pins.json`, `config/relay.json` (`backends[].sha256`),
/// and `config/pins.json` (`relay_sha256`) for updated tracked first-party plugins while preserving
/// third-party plugins, user profiles/routes/roles, and `desktop` (including Authenticode) verbatim.
pub fn compute_reconciled_configs(
    install_dir: &Path,
    updated_plugins: &[PluginBundleEntry],
) -> OpsResult<ReconciledConfigs> {
    if updated_plugins.is_empty() {
        return Ok(ReconciledConfigs {
            plugins_pins: None,
            relay_config: None,
            config_pins: None,
            summary: Vec::new(),
        });
    }

    let mut summary = Vec::new();
    let updated_by_id: BTreeMap<&str, &PluginBundleEntry> =
        updated_plugins.iter().map(|p| (p.id.as_str(), p)).collect();

    // 1. Reconcile plugins/pins.json (only entries matching updated first-party plugins)
    let plugins_pins = if let Some(mut pins) = read_pins_file(install_dir)? {
        let mut changed = false;
        for (id, entry) in &mut pins.plugins {
            if let Some(bundle) = updated_by_id.get(id.as_str())
                && (entry.manifest_sha256 != bundle.manifest_sha256
                    || entry.executable_sha256 != bundle.executable_sha256
                    || entry.kind != bundle.kind)
            {
                *entry = PinEntry {
                    kind: bundle.kind.clone(),
                    manifest_sha256: bundle.manifest_sha256.clone(),
                    executable_sha256: bundle.executable_sha256.clone(),
                };
                changed = true;
                summary.push(format!(
                    "plugins/pins.json: update '{}' -> v{} ({}…)",
                    id,
                    bundle.version,
                    &bundle.executable_sha256[..12]
                ));
            }
        }
        if changed {
            let mut text = serde_json::to_string_pretty(&pins)
                .map_err(|e| format!("serialize plugins/pins.json: {e}"))?;
            text.push('\n');
            let sha256 = digest(text.as_bytes())?;
            Some(Document { sha256, text })
        } else {
            None
        }
    } else {
        None
    };

    // 2 & 3. Reconcile config/relay.json (backends[].sha256) and config/pins.json (relay_sha256)
    let (relay_config, config_pins) =
        if let Some(loaded) = config_mgr::load_operator_config(install_dir)? {
            let mut relay: RelayConfigDoc = loaded.relay;
            let mut relay_changed = false;
            for backend in &mut relay.backends {
                if let Some(bundle) = updated_by_id.get(backend.plugin.as_str())
                    && bundle.kind == "backend"
                    && backend.sha256 != bundle.executable_sha256
                {
                    backend.sha256 = bundle.executable_sha256.clone();
                    relay_changed = true;
                    summary.push(format!(
                        "config/relay.json: update backend '{}' ('{}') sha256 -> {}…",
                        backend.id,
                        backend.plugin,
                        &bundle.executable_sha256[..12]
                    ));
                }
            }
            if relay_changed {
                let mut relay_text = serde_json::to_string_pretty(&relay)
                    .map_err(|e| format!("serialize config/relay.json: {e}"))?;
                relay_text.push('\n');
                let relay_sha256 = digest(relay_text.as_bytes())?;
                let mut pins: ConfigPinsDoc = loaded.pins;
                pins.relay_sha256 = relay_sha256.clone();
                let mut pins_text = serde_json::to_string_pretty(&pins)
                    .map_err(|e| format!("serialize config/pins.json: {e}"))?;
                pins_text.push('\n');
                let pins_sha256 = digest(pins_text.as_bytes())?;
                summary.push(format!(
                    "config/pins.json: recompute relay_sha256 -> {}…",
                    &relay_sha256[..12]
                ));
                (
                    Some(Document {
                        sha256: relay_sha256,
                        text: relay_text,
                    }),
                    Some(Document {
                        sha256: pins_sha256,
                        text: pins_text,
                    }),
                )
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

    Ok(ReconciledConfigs {
        plugins_pins,
        relay_config,
        config_pins,
        summary,
    })
}

pub fn build_next_receipt(
    version: &str,
    channel: UpdateChannel,
    transaction: u64,
    now_unix_s: u64,
    selected_core_files: BTreeMap<String, String>,
    selected_plugins: &[PluginBundleEntry],
) -> UpdateReceipt {
    let mut tracked_plugins = BTreeMap::new();
    for p in selected_plugins {
        let mut files = BTreeMap::new();
        for f in &p.files {
            files.insert(f.path.clone(), f.sha256.clone());
        }
        tracked_plugins.insert(
            p.id.clone(),
            TrackedPluginReceipt {
                id: p.id.clone(),
                kind: p.kind.clone(),
                version: p.version.clone(),
                manifest_sha256: p.manifest_sha256.clone(),
                executable_sha256: p.executable_sha256.clone(),
                files,
            },
        );
    }
    UpdateReceipt {
        schema: UPDATE_SCHEMA,
        version: version.to_owned(),
        channel,
        transaction,
        applied_at_unix_s: now_unix_s,
        tracked_files: selected_core_files,
        tracked_plugins,
    }
}
