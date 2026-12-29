//! Consent-gated GitHub Release updater shared identically by `modelrelay-cli` and `modelrelay-ui`.
//!
//! Enforces Ed25519 manifest signing, SHA-256 verification, anti-rollback, local drift checks,
//! active MCP `BatchGuard`, idle-relay shutdown, atomic 3-link pin reconciliation, crash-safe
//! staged swaps (`__apply-update`), 1-step rollback, and read-only downstream drift advisories.
pub mod archive;
pub mod manifest;
pub mod reconcile;
pub mod swap;
pub mod transport;
pub mod trust;

use crate::{
    OpsResult, config_mgr,
    fs_safe::{MAX_DOC_BYTES, atomic_replace, check_directory_chain, read_regular_text},
    plugins, provider, skills,
};
use modelrelay_core::{
    CLI_BINARY, UpdateChannel, UpdatePolicy,
    control::{self, Phase},
    version::{BUILD_VERSION, VERSION, is_dev_build},
};
use serde::Serialize;
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub use manifest::{
    CompatSpec, FileDigestEntry, PluginBundleEntry, ReleaseManifest, SemVer, SignatureEnvelope,
    TargetBundle, UPDATE_SCHEMA, current_target_triple,
};
pub use reconcile::{DriftItem, TrackedPluginReceipt, UpdateReceipt};
pub use swap::{ApplyHelperArgs, PendingJournal, RollbackManifest, run_deferred_cleanup};
pub use transport::{
    ConditionalResponse, DEFAULT_GITHUB_REPO, DiscoveredRelease, DiscoveryEndpoints, HttpTransport,
    UpdateCacheDoc, UpdateTransport,
};
pub use trust::{PROD_KEYRING, VerifiedSignature, active_keyring, sign_manifest_bytes};

const CACHE_FILE: &str = "cache.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpdateOptions {
    pub channel: Option<UpdateChannel>,
    pub allow_downgrade: bool,
    pub force_drift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateAvailability {
    UpToDate,
    UpdateAvailable,
    DevBuildSameVersion,
    DowngradeBlocked,
    Incompatible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    Checking,
    Downloading,
    Verifying,
    StoppingRelay,
    HandingOff,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateProgress {
    pub phase: UpdatePhase,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginVersionDiff {
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
    pub target_version: String,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateStatus {
    pub current_version: String,
    pub current_build_version: String,
    pub is_dev_build: bool,
    pub target_triple: String,
    pub policy: UpdatePolicy,
    pub managed_receipt: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_version: Option<String>,
    pub transaction: u64,
    pub tracked_plugins: Vec<String>,
    pub rollback_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback_target_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_lock: Option<PendingJournal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_checked_unix_s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_verified_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub trusted_keys_configured: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub current_build_version: String,
    pub is_dev_build: bool,
    pub channel: UpdateChannel,
    pub available_version: String,
    pub tag: String,
    pub published_at: String,
    pub release_url: String,
    pub release_notes: String,
    pub signing_key_id: String,
    pub availability: UpdateAvailability,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility_detail: Option<String>,
    pub from_etag_cache: bool,
    pub plugin_diffs: Vec<PluginVersionDiff>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdatePlan {
    pub check: UpdateCheckResult,
    pub transaction: u64,
    pub first_time_adoption: bool,
    pub can_apply: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub core_files: Vec<String>,
    pub plugin_diffs: Vec<PluginVersionDiff>,
    pub pin_reconciliation: Vec<String>,
    pub drift: Vec<DriftItem>,
    pub relay_running: bool,
    pub relay_idle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_port: Option<u16>,
    pub archive_url: String,
    pub archive_name: String,
    pub archive_size: u64,
    pub archive_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RollbackPlan {
    pub transaction: u64,
    pub current_version: String,
    pub target_version: String,
    pub file_count: usize,
    pub can_rollback: bool,
    pub blockers: Vec<String>,
    pub relay_running: bool,
    pub relay_idle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateHandoffResult {
    pub transaction: u64,
    pub target_version: String,
    pub helper_pid: u32,
    pub stopped_relay: bool,
    pub relaunch_relay: bool,
    pub relaunch_tray: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DownstreamAdvisories {
    pub outdated_providers: Vec<String>,
    pub outdated_projects: Vec<PathBuf>,
}

impl DownstreamAdvisories {
    pub fn is_empty(&self) -> bool {
        self.outdated_providers.is_empty() && self.outdated_projects.is_empty()
    }
}

pub struct PreparedUpdate {
    pub plan: UpdatePlan,
    manifest: ReleaseManifest,
    target: TargetBundle,
    inspection: reconcile::InstallInspection,
    reconciled: reconcile::ReconciledConfigs,
    endpoints: DiscoveryEndpoints,
}

pub fn load_policy(install_dir: &Path) -> UpdatePolicy {
    config_mgr::load_operator_config(install_dir)
        .ok()
        .flatten()
        .and_then(|c| c.pins.update)
        .unwrap_or_default()
}

pub fn load_cache(install_dir: &Path) -> OpsResult<Option<UpdateCacheDoc>> {
    let dir = reconcile::state_dir(install_dir);
    if !check_directory_chain(&dir)? {
        return Ok(None);
    }
    let Some(doc) = read_regular_text(&dir.join(CACHE_FILE), MAX_DOC_BYTES)? else {
        return Ok(None);
    };
    let parsed: UpdateCacheDoc = serde_json::from_str(&doc.text)
        .map_err(|e| format!("corrupt update-state/cache.json: {e}"))?;
    Ok(Some(parsed))
}

fn save_cache(install_dir: &Path, cache: &UpdateCacheDoc) -> OpsResult<()> {
    let mut text =
        serde_json::to_string_pretty(cache).map_err(|e| format!("serialize cache.json: {e}"))?;
    text.push('\n');
    atomic_replace(
        &reconcile::state_dir(install_dir).join(CACHE_FILE),
        text.as_bytes(),
        ".cache.tmp",
    )
}

/// Whether the opt-in periodic update check interval has elapsed.
/// Always returns `false` unless `config/pins.json` explicitly sets `update.auto_check = true`.
pub fn should_run_periodic_check(install_dir: &Path) -> bool {
    let policy = load_policy(install_dir);
    if !policy.auto_check || !policy.is_valid() {
        return false;
    }
    let now = swap::now_unix_s();
    let interval_s = u64::from(policy.check_interval_hours) * 3600;
    match load_cache(install_dir).ok().flatten() {
        Some(c) => match c.last_checked_unix_s {
            Some(last) => now.saturating_sub(last) >= interval_s,
            None => true,
        },
        None => true,
    }
}

/// Inspect local update state strictly offline (zero outbound network requests).
pub fn status(install_dir: &Path) -> OpsResult<UpdateStatus> {
    let policy = load_policy(install_dir);
    let receipt = reconcile::load_receipt(install_dir)?;
    let last_backup = swap::load_last_backup(install_dir)?;
    let pending_lock = swap::read_pending(install_dir)?;
    let cache = load_cache(install_dir).ok().flatten();
    let keyring_len = active_keyring().map_or(0, |k| k.len());

    Ok(UpdateStatus {
        current_version: VERSION.to_owned(),
        current_build_version: BUILD_VERSION.to_owned(),
        is_dev_build: is_dev_build(),
        target_triple: current_target_triple().to_owned(),
        policy,
        managed_receipt: receipt.is_some(),
        receipt_version: receipt.as_ref().map(|r| r.version.clone()),
        transaction: receipt.as_ref().map_or(0, |r| r.transaction),
        tracked_plugins: receipt
            .as_ref()
            .map(|r| r.tracked_plugins.keys().cloned().collect())
            .unwrap_or_default(),
        rollback_available: last_backup.is_some(),
        rollback_target_version: last_backup.map(|b| b.from_version),
        pending_lock,
        last_checked_unix_s: cache.as_ref().and_then(|c| c.last_checked_unix_s),
        last_verified_version: cache.as_ref().and_then(|c| c.last_verified_version.clone()),
        last_error: cache.as_ref().and_then(|c| c.last_error.clone()),
        trusted_keys_configured: keyring_len,
    })
}

fn evaluate_availability(
    current_base: &SemVer,
    dev_build: bool,
    manifest: &ReleaseManifest,
) -> OpsResult<(UpdateAvailability, Option<String>)> {
    let target_ver = manifest.parsed_version()?;
    let min_updater = SemVer::parse(&manifest.compat.min_updater_version)?;
    if *current_base < min_updater {
        return Ok((
            UpdateAvailability::Incompatible,
            Some(format!(
                "Release {} requires updater version >= {} (current is {}). Install an intermediate release first.",
                manifest.version, manifest.compat.min_updater_version, current_base
            )),
        ));
    }
    match target_ver.cmp(current_base) {
        Ordering::Greater => Ok((UpdateAvailability::UpdateAvailable, None)),
        Ordering::Equal => {
            if dev_build {
                Ok((UpdateAvailability::DevBuildSameVersion, None))
            } else {
                Ok((UpdateAvailability::UpToDate, None))
            }
        }
        Ordering::Less => Ok((
            UpdateAvailability::DowngradeBlocked,
            Some(format!(
                "Target {} is older than installed {} (anti-rollback blocks downgrades by default).",
                manifest.version, current_base
            )),
        )),
    }
}

fn build_plugin_diffs(
    install_dir: &Path,
    selected_plugins: &[PluginBundleEntry],
    receipt: Option<&UpdateReceipt>,
) -> Vec<PluginVersionDiff> {
    let scanned = plugins::scan_plugins(&install_dir.join("plugins")).unwrap_or_default();
    let mut diffs = Vec::new();
    for p in selected_plugins {
        let cur_ver = receipt
            .and_then(|r| r.tracked_plugins.get(&p.id))
            .map(|tp| tp.version.clone())
            .or_else(|| {
                scanned
                    .iter()
                    .find(|d| d.id == p.id)
                    .and_then(|d| d.version.clone())
            });
        let cur_exe = receipt
            .and_then(|r| r.tracked_plugins.get(&p.id))
            .map(|tp| tp.executable_sha256.as_str())
            .or_else(|| {
                scanned
                    .iter()
                    .find(|d| d.id == p.id)
                    .and_then(|d| d.executable_sha256.as_deref())
            });
        let changed = cur_ver.as_deref() != Some(p.version.as_str())
            || cur_exe != Some(p.executable_sha256.as_str());
        diffs.push(PluginVersionDiff {
            id: p.id.clone(),
            kind: p.kind.clone(),
            current_version: cur_ver,
            target_version: p.version.clone(),
            changed,
        });
    }
    diffs
}

/// Fetch and cryptographically verify the latest release manifest from GitHub.
pub fn check(install_dir: &Path, opts: UpdateOptions) -> OpsResult<UpdateCheckResult> {
    let endpoints = DiscoveryEndpoints::resolve()?;
    let transport = HttpTransport::new(endpoints.allow_loopback_http)?;
    let keyring = active_keyring()?;
    let policy = load_policy(install_dir);
    let channel = opts.channel.unwrap_or(policy.channel);
    check_with_transport(install_dir, &transport, &endpoints, channel, &keyring)
}

pub fn check_with_transport(
    install_dir: &Path,
    transport: &dyn UpdateTransport,
    endpoints: &DiscoveryEndpoints,
    channel: UpdateChannel,
    keyring: &[(String, [u8; 32])],
) -> OpsResult<UpdateCheckResult> {
    let prev_cache = load_cache(install_dir).ok().flatten();
    let discovered = match transport::discover_release(
        transport,
        endpoints,
        channel,
        prev_cache.as_ref(),
        keyring,
    ) {
        Ok(d) => d,
        Err(err) => {
            let mut next = prev_cache.unwrap_or(UpdateCacheDoc {
                schema: UPDATE_SCHEMA,
                ..Default::default()
            });
            next.schema = UPDATE_SCHEMA;
            next.last_checked_unix_s = Some(swap::now_unix_s());
            next.last_channel = Some(channel);
            next.last_error = Some(err.clone());
            let _ = save_cache(install_dir, &next);
            return Err(err);
        }
    };

    let cache_doc = UpdateCacheDoc {
        schema: UPDATE_SCHEMA,
        last_checked_unix_s: Some(swap::now_unix_s()),
        last_channel: Some(channel),
        prerelease_etag: if channel == UpdateChannel::Prerelease {
            discovered.etag.clone()
        } else {
            prev_cache.and_then(|c| c.prerelease_etag)
        },
        last_verified_version: Some(discovered.manifest.version.clone()),
        last_verified_manifest_json: String::from_utf8(discovered.raw_manifest.clone()).ok(),
        last_verified_sig_json: String::from_utf8(discovered.raw_sig.clone()).ok(),
        last_error: None,
    };
    let _ = save_cache(install_dir, &cache_doc);

    let target = discovered.manifest.target_for_current()?;
    let inspection = reconcile::inspect_install(install_dir, target)?;
    let current_ver = SemVer::parse(VERSION)?;
    let (availability, compat_detail) =
        evaluate_availability(&current_ver, is_dev_build(), &discovered.manifest)?;
    let plugin_diffs = build_plugin_diffs(
        install_dir,
        &inspection.selected_plugins,
        inspection.receipt.as_ref(),
    );

    Ok(UpdateCheckResult {
        current_version: VERSION.to_owned(),
        current_build_version: BUILD_VERSION.to_owned(),
        is_dev_build: is_dev_build(),
        channel,
        available_version: discovered.manifest.version,
        tag: discovered.manifest.tag,
        published_at: discovered.manifest.published_at,
        release_url: discovered.manifest.release_url,
        release_notes: discovered.manifest.release_notes,
        signing_key_id: discovered.verified.key_id,
        availability,
        compatibility_detail: compat_detail,
        from_etag_cache: discovered.from_etag_cache,
        plugin_diffs,
    })
}

struct RelayGuardState {
    running: bool,
    idle: bool,
    run_id: Option<String>,
    port: Option<u16>,
    blocker: Option<String>,
}

async fn inspect_relay_guard() -> RelayGuardState {
    let ids = match control::runs() {
        Ok(ids) => ids,
        Err(e) => {
            return RelayGuardState {
                running: false,
                idle: false,
                run_id: None,
                port: None,
                blocker: Some(format!("Unable to inspect running relay state ({e:?}).")),
            };
        }
    };
    match ids.as_slice() {
        [] => RelayGuardState {
            running: false,
            idle: true,
            run_id: None,
            port: None,
            blocker: None,
        },
        [id] => match control::request(id, false).await {
            Ok(st) => {
                let is_idle = st.active == 0
                    && st.queued == 0
                    && !st.blocked
                    && !st.draining
                    && st.phase == Phase::Idle;
                let blocker = if is_idle {
                    None
                } else if st.blocked {
                    Some(
                        "Relay is currently blocked; resolve or stop the relay before updating."
                            .to_owned(),
                    )
                } else {
                    Some(format!(
                        "Relay is busy ({} active, {} queued, phase {:?}); wait for requests to finish before updating.",
                        st.active, st.queued, st.phase
                    ))
                };
                RelayGuardState {
                    running: true,
                    idle: is_idle,
                    run_id: Some(id.clone()),
                    port: Some(st.listener.port()),
                    blocker,
                }
            }
            Err(e) => RelayGuardState {
                running: true,
                idle: false,
                run_id: Some(id.clone()),
                port: None,
                blocker: Some(format!(
                    "Unable to query running relay {id} ({e:?}); stop it manually before updating."
                )),
            },
        },
        many => RelayGuardState {
            running: true,
            idle: false,
            run_id: None,
            port: None,
            blocker: Some(format!(
                "{} relay runs are active; stop extra runs before updating.",
                many.len()
            )),
        },
    }
}

fn check_active_batch_blockers(install_dir: &Path) -> Vec<String> {
    let mut blockers = Vec::new();
    match skills::list_managed_projects(install_dir) {
        Ok(projects) => {
            for p in projects {
                match p.batch_guard {
                    crate::BatchGuard::None | crate::BatchGuard::Closed { .. } => {}
                    crate::BatchGuard::Active { batch, state } => {
                        blockers.push(format!(
                            "Active MCP batch '{batch}' ({state}) in {}; finish or close the batch before updating.",
                            p.project.display()
                        ));
                    }
                    crate::BatchGuard::CorruptOrUnverified { reason } => {
                        blockers.push(format!(
                            "Corrupt MCP batch state in {} ({reason}); resolve before updating.",
                            p.project.display()
                        ));
                    }
                }
            }
        }
        Err(e) => {
            blockers.push(format!(
                "Unable to verify active MCP batch guard across managed projects: {e}"
            ));
        }
    }
    blockers
}

/// Build a full dry-run update plan (verifying signature, compatibility, drift, `BatchGuard`,
/// relay idle state, and 3-link pin reconciliation without mutating any live files).
pub async fn plan(install_dir: &Path, opts: UpdateOptions) -> OpsResult<PreparedUpdate> {
    let endpoints = DiscoveryEndpoints::resolve()?;
    let transport = HttpTransport::new(endpoints.allow_loopback_http)?;
    let keyring = active_keyring()?;
    let policy = load_policy(install_dir);
    let channel = opts.channel.unwrap_or(policy.channel);
    plan_with_transport(install_dir, &transport, &endpoints, channel, opts, &keyring).await
}

pub async fn plan_with_transport(
    install_dir: &Path,
    transport: &dyn UpdateTransport,
    endpoints: &DiscoveryEndpoints,
    channel: UpdateChannel,
    opts: UpdateOptions,
    keyring: &[(String, [u8; 32])],
) -> OpsResult<PreparedUpdate> {
    let prev_cache = load_cache(install_dir).ok().flatten();
    let discovered =
        transport::discover_release(transport, endpoints, channel, prev_cache.as_ref(), keyring)?;
    let target = discovered.manifest.target_for_current()?.clone();
    let inspection = reconcile::inspect_install(install_dir, &target)?;
    let reconciled =
        reconcile::compute_reconciled_configs(install_dir, &inspection.selected_plugins)?;
    let current_ver = SemVer::parse(VERSION)?;
    let (availability, compat_detail) =
        evaluate_availability(&current_ver, is_dev_build(), &discovered.manifest)?;
    let plugin_diffs = build_plugin_diffs(
        install_dir,
        &inspection.selected_plugins,
        inspection.receipt.as_ref(),
    );

    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    if let Some(pending) = swap::read_pending(install_dir)? {
        blockers.push(format!(
            "An interrupted update transaction (tx-{}) left update-state/pending.json behind{}. Inspect logs/backups before retrying.",
            pending.transaction,
            pending
                .error
                .as_deref()
                .map(|e| format!(" ({e})"))
                .unwrap_or_default()
        ));
    }

    match availability {
        UpdateAvailability::Incompatible => {
            blockers.push(
                compat_detail.clone().unwrap_or_else(|| {
                    "Release is incompatible with this installation.".to_owned()
                }),
            );
        }
        UpdateAvailability::DowngradeBlocked => {
            if opts.allow_downgrade {
                warnings.push(format!(
                    "Downgrade explicitly authorized (--allow-downgrade): {} -> {}.",
                    VERSION, discovered.manifest.version
                ));
            } else {
                blockers.push(
                    compat_detail
                        .clone()
                        .unwrap_or_else(|| "Downgrades are blocked by default.".to_owned()),
                );
            }
        }
        UpdateAvailability::DevBuildSameVersion => {
            warnings.push(format!(
                "Current installation is an untracked local dev build ({BUILD_VERSION}); applying replaces it with signed release {}.",
                discovered.manifest.version
            ));
        }
        UpdateAvailability::UpToDate => {
            warnings.push(format!(
                "Installation is already at version {}.",
                discovered.manifest.version
            ));
        }
        UpdateAvailability::UpdateAvailable => {}
    }

    if inspection.adoption {
        warnings.push(
            "First-time adoption: no update-state/receipt.json found. Existing binaries and pinned first-party plugins will be backed up and adopted upon consent."
                .to_owned(),
        );
    }

    if !inspection.drift.is_empty() {
        let paths: Vec<&str> = inspection.drift.iter().map(|d| d.path.as_str()).collect();
        if opts.force_drift {
            warnings.push(format!(
                "Local binary drift override (--force-drift) active for: {}",
                paths.join(", ")
            ));
        } else {
            blockers.push(format!(
                "Local installation files drifted from update-state/receipt.json: {}. Pass --force-drift to override.",
                paths.join(", ")
            ));
        }
    }

    blockers.extend(check_active_batch_blockers(install_dir));
    let relay = inspect_relay_guard().await;
    if let Some(b) = relay.blocker {
        blockers.push(b);
    }

    let next_tx = inspection.receipt.as_ref().map_or(1, |r| r.transaction + 1);
    let check_res = UpdateCheckResult {
        current_version: VERSION.to_owned(),
        current_build_version: BUILD_VERSION.to_owned(),
        is_dev_build: is_dev_build(),
        channel,
        available_version: discovered.manifest.version.clone(),
        tag: discovered.manifest.tag.clone(),
        published_at: discovered.manifest.published_at.clone(),
        release_url: discovered.manifest.release_url.clone(),
        release_notes: discovered.manifest.release_notes.clone(),
        signing_key_id: discovered.verified.key_id,
        availability,
        compatibility_detail: compat_detail,
        from_etag_cache: discovered.from_etag_cache,
        plugin_diffs: plugin_diffs.clone(),
    };

    let plan = UpdatePlan {
        check: check_res,
        transaction: next_tx,
        first_time_adoption: inspection.adoption,
        can_apply: blockers.is_empty(),
        blockers,
        warnings,
        core_files: inspection.selected_core_files.keys().cloned().collect(),
        plugin_diffs,
        pin_reconciliation: reconciled.summary.clone(),
        drift: inspection.drift.clone(),
        relay_running: relay.running,
        relay_idle: relay.idle,
        relay_port: relay.port,
        archive_url: target.archive_url.clone(),
        archive_name: target.archive_name.clone(),
        archive_size: target.archive_size,
        archive_sha256: target.archive_sha256.clone(),
    };

    Ok(PreparedUpdate {
        plan,
        manifest: discovered.manifest,
        target,
        inspection,
        reconciled,
        endpoints: endpoints.clone(),
    })
}

/// Download & verify the release archive, stop an idle relay cleanly if running, and hand off
/// atomic replacement to the detached staged `modelrelay __apply-update` helper.
pub async fn stage_and_handoff_apply(
    install_dir: &Path,
    prepared: PreparedUpdate,
    relaunch_tray: bool,
    mut on_progress: impl FnMut(UpdateProgress),
) -> OpsResult<UpdateHandoffResult> {
    let transport = HttpTransport::new(prepared.endpoints.allow_loopback_http)?;
    stage_and_handoff_apply_with_transport(
        install_dir,
        prepared,
        &transport,
        relaunch_tray,
        &mut on_progress,
    )
    .await
}

pub async fn stage_and_handoff_apply_with_transport(
    install_dir: &Path,
    prepared: PreparedUpdate,
    transport: &dyn UpdateTransport,
    relaunch_tray: bool,
    on_progress: &mut dyn FnMut(UpdateProgress),
) -> OpsResult<UpdateHandoffResult> {
    if !prepared.plan.can_apply {
        return Err(format!(
            "cannot apply update: {}",
            prepared.plan.blockers.join("; ")
        ));
    }

    // Re-check active batches and relay state right before downloading/staging.
    let fresh_batches = check_active_batch_blockers(install_dir);
    if !fresh_batches.is_empty() {
        return Err(fresh_batches.join("; "));
    }
    if swap::read_pending(install_dir)?.is_some() {
        return Err("another update transaction is pending (update-state/pending.json)".to_owned());
    }

    let tx_id = prepared.plan.transaction;
    let st_dir = reconcile::state_dir(install_dir);
    let stage_dir = st_dir.join(format!("stage-{tx_id}"));
    let _ = fs::remove_dir_all(&stage_dir);
    fs::create_dir_all(&stage_dir).map_err(|e| format!("cannot create staging directory: {e}"))?;
    check_directory_chain(&stage_dir)?;

    let zip_path = stage_dir.join(&prepared.target.archive_name);
    on_progress(UpdateProgress {
        phase: UpdatePhase::Downloading,
        message: format!("Downloading {}...", prepared.target.archive_name),
        downloaded_bytes: Some(0),
        total_bytes: Some(prepared.target.archive_size),
    });

    let (dl_bytes, dl_sha) = transport.download_file(
        &prepared.target.archive_url,
        &zip_path,
        manifest::MAX_ARCHIVE_BYTES,
        &mut |done, total| {
            on_progress(UpdateProgress {
                phase: UpdatePhase::Downloading,
                message: format!("Downloading {}...", prepared.target.archive_name),
                downloaded_bytes: Some(done),
                total_bytes: total.or(Some(prepared.target.archive_size)),
            });
        },
    )?;
    if dl_bytes != prepared.target.archive_size {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(format!(
            "downloaded archive size mismatch (expected {}, got {dl_bytes})",
            prepared.target.archive_size
        ));
    }
    if dl_sha != prepared.target.archive_sha256 {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err("downloaded archive SHA-256 mismatch".to_owned());
    }

    on_progress(UpdateProgress {
        phase: UpdatePhase::Verifying,
        message: "Verifying archive & per-file SHA-256 digests...".to_owned(),
        downloaded_bytes: Some(dl_bytes),
        total_bytes: Some(dl_bytes),
    });

    let stage_new_dir = stage_dir.join("new");
    if let Err(e) = archive::extract_verified_archive(
        &zip_path,
        &prepared.target.archive_sha256,
        &prepared.inspection.selected_files,
        &stage_new_dir,
    ) {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(e);
    }

    // Write reconciled pin/config files into `stage-<tx>/new/` and record all swapped files.
    let mut all_staged_files: BTreeMap<String, String> = prepared.inspection.selected_files.clone();
    for (rel, doc_opt) in [
        ("plugins/pins.json", &prepared.reconciled.plugins_pins),
        ("config/relay.json", &prepared.reconciled.relay_config),
        ("config/pins.json", &prepared.reconciled.config_pins),
    ] {
        if let Some(doc) = doc_opt {
            let dest = stage_new_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create staged config dir: {e}"))?;
            }
            fs::write(&dest, doc.text.as_bytes())
                .map_err(|e| format!("cannot write staged {rel}: {e}"))?;
            all_staged_files.insert(rel.to_owned(), doc.sha256.clone());
        }
    }

    let next_receipt = reconcile::build_next_receipt(
        &prepared.manifest.version,
        prepared.plan.check.channel,
        tx_id,
        swap::now_unix_s(),
        prepared.inspection.selected_core_files,
        &prepared.inspection.selected_plugins,
    );

    let swap_plan = swap::StagedSwapPlan {
        schema: UPDATE_SCHEMA,
        transaction: tx_id,
        from_version: BUILD_VERSION.to_owned(),
        target_version: prepared.manifest.version.clone(),
        files: all_staged_files,
        next_receipt,
        previous_receipt: prepared.inspection.receipt,
    };
    let mut plan_text = serde_json::to_string_pretty(&swap_plan)
        .map_err(|e| format!("serialize staged plan.json: {e}"))?;
    plan_text.push('\n');
    atomic_replace(
        &stage_dir.join("plan.json"),
        plan_text.as_bytes(),
        ".plan.tmp",
    )?;

    // Stop running idle relay cleanly right before handoff.
    let relay = inspect_relay_guard().await;
    if let Some(blocker) = relay.blocker {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(blocker);
    }
    let mut stopped_relay = false;
    let mut relaunch_relay = false;
    let relay_port = relay.port.unwrap_or(1236);
    if relay.running
        && let Some(ref run_id) = relay.run_id
    {
        on_progress(UpdateProgress {
            phase: UpdatePhase::StoppingRelay,
            message: "Stopping idle relay cleanly (external backend stays running)...".to_owned(),
            downloaded_bytes: None,
            total_bytes: None,
        });
        control::request(run_id, true)
            .await
            .map_err(|e| format!("failed to stop idle relay cleanly ({e:?})"))?;
        stopped_relay = true;
        relaunch_relay = true;
    }

    let staged_cli = stage_new_dir.join(CLI_BINARY);
    if !staged_cli.is_file() {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(format!(
            "staged helper executable '{}' not found in release bundle",
            staged_cli.display()
        ));
    }

    on_progress(UpdateProgress {
        phase: UpdatePhase::HandingOff,
        message: "Applying verified update and restarting...".to_owned(),
        downloaded_bytes: None,
        total_bytes: None,
    });

    let helper_args = ApplyHelperArgs {
        tx_id,
        wait_pid: std::process::id(),
        install_dir: install_dir.to_path_buf(),
        relaunch_tray,
        relaunch_relay,
        relay_port,
        rollback: false,
    };
    let helper_pid = swap::spawn_apply_helper(&staged_cli, &helper_args)?;

    Ok(UpdateHandoffResult {
        transaction: tx_id,
        target_version: prepared.manifest.version,
        helper_pid,
        stopped_relay,
        relaunch_relay,
        relaunch_tray,
    })
}

/// Preview a 1-step rollback from `update-state/backups/tx-<last>/`.
pub async fn plan_rollback(install_dir: &Path) -> OpsResult<RollbackPlan> {
    let rb = swap::load_last_backup(install_dir)?
        .ok_or_else(|| "no reversible update backup is available for rollback".to_owned())?;
    let mut blockers = Vec::new();
    if let Some(pending) = swap::read_pending(install_dir)? {
        blockers.push(format!(
            "Pending update lock exists (tx-{}); inspect update-state/pending.json first.",
            pending.transaction
        ));
    }
    blockers.extend(check_active_batch_blockers(install_dir));
    let relay = inspect_relay_guard().await;
    if let Some(b) = relay.blocker {
        blockers.push(b);
    }
    Ok(RollbackPlan {
        transaction: rb.transaction,
        current_version: BUILD_VERSION.to_owned(),
        target_version: rb.from_version,
        file_count: rb.files.len(),
        can_rollback: blockers.is_empty(),
        blockers,
        relay_running: relay.running,
        relay_idle: relay.idle,
        relay_port: relay.port,
    })
}

/// Hand off a 1-step rollback to a detached helper copy of `modelrelay`.
pub async fn stage_and_handoff_rollback(
    install_dir: &Path,
    relaunch_tray: bool,
    mut on_progress: impl FnMut(UpdateProgress),
) -> OpsResult<UpdateHandoffResult> {
    let plan = plan_rollback(install_dir).await?;
    if !plan.can_rollback {
        return Err(format!("cannot rollback: {}", plan.blockers.join("; ")));
    }
    let tx_id = plan.transaction;
    let helper_dir = reconcile::state_dir(install_dir).join(format!("rollback-helper-{tx_id}"));
    let _ = fs::remove_dir_all(&helper_dir);
    fs::create_dir_all(&helper_dir)
        .map_err(|e| format!("cannot create rollback helper dir: {e}"))?;
    let live_cli = install_dir.join(CLI_BINARY);
    let staged_cli = helper_dir.join(CLI_BINARY);
    fs::copy(&live_cli, &staged_cli)
        .map_err(|e| format!("cannot stage rollback helper executable: {e}"))?;

    let relay = inspect_relay_guard().await;
    if let Some(b) = relay.blocker {
        let _ = fs::remove_dir_all(&helper_dir);
        return Err(b);
    }
    let mut stopped_relay = false;
    let mut relaunch_relay = false;
    let relay_port = relay.port.unwrap_or(1236);
    if relay.running
        && let Some(ref run_id) = relay.run_id
    {
        on_progress(UpdateProgress {
            phase: UpdatePhase::StoppingRelay,
            message: "Stopping idle relay cleanly before rollback...".to_owned(),
            downloaded_bytes: None,
            total_bytes: None,
        });
        control::request(run_id, true)
            .await
            .map_err(|e| format!("failed to stop idle relay cleanly ({e:?})"))?;
        stopped_relay = true;
        relaunch_relay = true;
    }

    on_progress(UpdateProgress {
        phase: UpdatePhase::HandingOff,
        message: "Restoring previous version from backup...".to_owned(),
        downloaded_bytes: None,
        total_bytes: None,
    });
    let helper_args = ApplyHelperArgs {
        tx_id,
        wait_pid: std::process::id(),
        install_dir: install_dir.to_path_buf(),
        relaunch_tray,
        relaunch_relay,
        relay_port,
        rollback: true,
    };
    let helper_pid = swap::spawn_apply_helper(&staged_cli, &helper_args)?;

    Ok(UpdateHandoffResult {
        transaction: tx_id,
        target_version: plan.target_version,
        helper_pid,
        stopped_relay,
        relaunch_relay,
        relaunch_tray,
    })
}

/// Strictly read-only inspection of managed providers (`provider-state/`) and managed projects
/// (`skill-state/`) to surface actionable post-update advisories without ever mutating external files.
pub fn check_downstream_advisories(install_dir: &Path) -> DownstreamAdvisories {
    let mut out = DownstreamAdvisories::default();

    // 1. Managed project role skills
    if let Ok(projects) = skills::list_managed_projects(install_dir) {
        for p in projects {
            if matches!(p.drift_state, skills::SkillDriftState::Drift)
                || p.installed_version.as_deref().is_some_and(|v| v != VERSION)
            {
                out.outdated_projects.push(p.project);
            }
        }
    }

    // 2. Managed external provider configs (only for plugins already having a receipt in provider-state/)
    let prov_state_dir = install_dir.join("provider-state");
    if prov_state_dir.is_dir()
        && let Ok(entries) = fs::read_dir(&prov_state_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !path.join("receipt.json").is_file() {
                continue;
            }
            let Some(plugin_id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let opts = provider::Options {
                plugin: plugin_id.clone(),
                target: provider::Target::All,
                config: None,
                relay_url: "http://127.0.0.1:1236/v1".to_owned(),
                mcp_role: None,
                plugins_dir: Some(install_dir.join("plugins")),
                installation_dir: Some(install_dir.to_path_buf()),
                modelrelay_exe: Some(install_dir.join(CLI_BINARY)),
            };
            if let Ok(prepared) = provider::prepare(provider::Action::Plan, &opts)
                && let provider::IntegrationDelivery::ManagedFile {
                    owned: true,
                    is_noop: false,
                    ..
                } = prepared.preview.delivery
            {
                out.outdated_providers.push(plugin_id);
            }
        }
    }

    out.outdated_providers.sort();
    out.outdated_projects.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_safe::digest;
    use std::{io::Write, sync::Mutex};
    use zip::write::SimpleFileOptions;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-update-test-{name}-{}-{}",
            std::process::id(),
            swap::now_unix_s()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_zip(files: &[(&str, &[u8])], dest: &Path) -> (u64, String) {
        let f = fs::File::create(dest).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        for (name, bytes) in files {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(bytes).unwrap();
        }
        zw.finish().unwrap();
        let meta = fs::metadata(dest).unwrap();
        let sha = modelrelay_core::executable_hash(dest).unwrap();
        (meta.len(), sha)
    }

    fn sample_manifest(version: &str, zip_path: &Path, files: &[(&str, &[u8])]) -> ReleaseManifest {
        let (zip_size, zip_sha) = sample_zip(files, zip_path);
        let core_bytes = files.iter().find(|(n, _)| *n == CLI_BINARY).unwrap().1;
        let plugin_manifest = files
            .iter()
            .find(|(n, _)| *n == "plugins/sample/plugin.json")
            .unwrap()
            .1;
        let plugin_exe = files
            .iter()
            .find(|(n, _)| *n == "plugins/sample/sample-backend.exe")
            .unwrap()
            .1;

        let mut targets = BTreeMap::new();
        targets.insert(
            current_target_triple().to_owned(),
            TargetBundle {
                archive_name: format!("modelrelay-v{version}-{}.zip", current_target_triple()),
                archive_url: format!("http://127.0.0.1:9999/modelrelay-v{version}.zip"),
                archive_size: zip_size,
                archive_sha256: zip_sha,
                core_files: vec![FileDigestEntry {
                    path: CLI_BINARY.to_owned(),
                    sha256: digest(core_bytes).unwrap(),
                    size: core_bytes.len() as u64,
                }],
                plugins: vec![PluginBundleEntry {
                    id: "sample".to_owned(),
                    kind: "backend".to_owned(),
                    version: "0.2.0".to_owned(),
                    manifest_path: "plugins/sample/plugin.json".to_owned(),
                    manifest_sha256: digest(plugin_manifest).unwrap(),
                    executable_path: "plugins/sample/sample-backend.exe".to_owned(),
                    executable_sha256: digest(plugin_exe).unwrap(),
                    files: vec![
                        FileDigestEntry {
                            path: "plugins/sample/plugin.json".to_owned(),
                            sha256: digest(plugin_manifest).unwrap(),
                            size: plugin_manifest.len() as u64,
                        },
                        FileDigestEntry {
                            path: "plugins/sample/sample-backend.exe".to_owned(),
                            sha256: digest(plugin_exe).unwrap(),
                            size: plugin_exe.len() as u64,
                        },
                    ],
                }],
            },
        );
        ReleaseManifest {
            schema: UPDATE_SCHEMA,
            version: version.to_owned(),
            tag: format!("v{version}"),
            channel: if version.contains('-') {
                UpdateChannel::Prerelease
            } else {
                UpdateChannel::Stable
            },
            published_at: "2026-12-29T12:00:00Z".to_owned(),
            release_url: format!("http://127.0.0.1:9999/releases/tag/v{version}"),
            release_notes: "### Added\n- Test release".to_owned(),
            compat: CompatSpec {
                min_updater_version: "0.1.0".to_owned(),
                config_schema: 1,
                plugin_host_protocol: 1,
            },
            targets,
        }
    }

    struct MockTransport {
        responses: BTreeMap<String, Vec<u8>>,
        conditional_etag: Mutex<Option<String>>,
        zip_source: PathBuf,
    }

    impl UpdateTransport for MockTransport {
        fn fetch_bytes(&self, url: &str, _max_bytes: usize) -> OpsResult<Vec<u8>> {
            self.responses
                .get(url)
                .cloned()
                .ok_or_else(|| format!("404 {url}"))
        }

        fn fetch_conditional(
            &self,
            url: &str,
            etag: Option<&str>,
            _max_bytes: usize,
        ) -> OpsResult<ConditionalResponse> {
            let cur = self.conditional_etag.lock().unwrap().clone();
            if etag.is_some() && etag == cur.as_deref() {
                return Ok(ConditionalResponse::NotModified);
            }
            let bytes = self.fetch_bytes(url, 512 * 1024)?;
            Ok(ConditionalResponse::Ok { bytes, etag: cur })
        }

        fn download_file(
            &self,
            _url: &str,
            dest: &Path,
            _max_bytes: u64,
            on_progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> OpsResult<(u64, String)> {
            fs::copy(&self.zip_source, dest).map_err(|e| e.to_string())?;
            let len = fs::metadata(dest).unwrap().len();
            on_progress(len, Some(len));
            let sha = modelrelay_core::executable_hash(dest).unwrap();
            Ok((len, sha))
        }
    }

    #[test]
    fn semver_precedence_and_validation() {
        let a = SemVer::parse("0.1.0-alpha.1").unwrap();
        let b = SemVer::parse("0.1.0-alpha.2").unwrap();
        let c = SemVer::parse("0.1.0-beta.1").unwrap();
        let d = SemVer::parse("0.1.0").unwrap();
        let e = SemVer::parse("0.1.0+g1234abc").unwrap();
        let f = SemVer::parse("0.2.0").unwrap();
        assert!(a < b && b < c && c < d && d == e && e < f);
        assert!(SemVer::parse("01.0.0").is_err());
        assert!(SemVer::parse("1.2").is_err());
    }

    #[test]
    fn ed25519_verification_tamper_wrong_key_and_rotation() {
        let seed1 = [7u8; 32];
        let seed2 = [9u8; 32];
        let pk1 = trust::public_key_from_seed(&seed1);
        let pk2 = trust::public_key_from_seed(&seed2);
        let keyring = vec![("k1".to_owned(), pk1), ("k2".to_owned(), pk2)];

        let payload = br#"{"schema":1,"version":"0.2.0"}"#;
        let sig1 = sign_manifest_bytes(payload, "k1", &seed1).unwrap();
        let sig1_bytes = serde_json::to_vec(&sig1).unwrap();
        assert_eq!(
            trust::verify_manifest_signature(payload, &sig1_bytes, &keyring)
                .unwrap()
                .key_id,
            "k1"
        );

        // Tampered manifest fails closed.
        let tampered = br#"{"schema":1,"version":"0.9.9"}"#;
        assert!(trust::verify_manifest_signature(tampered, &sig1_bytes, &keyring).is_err());

        // Rotation to k2 verifies cleanly.
        let sig2 = sign_manifest_bytes(payload, "k2", &seed2).unwrap();
        let sig2_bytes = serde_json::to_vec(&sig2).unwrap();
        assert_eq!(
            trust::verify_manifest_signature(payload, &sig2_bytes, &keyring)
                .unwrap()
                .key_id,
            "k2"
        );

        // Unknown key fails closed.
        let sig3 = sign_manifest_bytes(payload, "unknown", &seed1).unwrap();
        let sig3_bytes = serde_json::to_vec(&sig3).unwrap();
        assert!(trust::verify_manifest_signature(payload, &sig3_bytes, &keyring).is_err());
    }

    #[test]
    fn archive_rejects_zip_slip_and_hash_mismatch() {
        let dir = temp_dir("zipslip");
        let bad_zip = dir.join("bad.zip");
        let (_, sha) = sample_zip(&[("../escape.txt", b"evil")], &bad_zip);
        let mut wanted = BTreeMap::new();
        wanted.insert("../escape.txt".to_owned(), digest(b"evil").unwrap());
        let err = archive::extract_verified_archive(&bad_zip, &sha, &wanted, &dir.join("out"))
            .unwrap_err();
        assert!(err.contains("unsafe path"));

        let good_zip = dir.join("good.zip");
        let (_, gsha) = sample_zip(&[(CLI_BINARY, b"new-cli")], &good_zip);
        let mut wrong_hash = BTreeMap::new();
        wrong_hash.insert(CLI_BINARY.to_owned(), "0".repeat(64));
        let err2 =
            archive::extract_verified_archive(&good_zip, &gsha, &wrong_hash, &dir.join("out2"))
                .unwrap_err();
        assert!(err2.contains("SHA-256 mismatch"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconcile_updates_three_link_pins_and_preserves_third_party_and_authenticode() {
        let dir = temp_dir("reconcile");
        fs::create_dir_all(dir.join("plugins")).unwrap();
        fs::create_dir_all(dir.join("config")).unwrap();

        let old_exe_sha = digest(b"old-sample-exe").unwrap();
        let old_man_sha = digest(b"old-sample-manifest").unwrap();
        let third_exe_sha = digest(b"third-party-exe").unwrap();
        let third_man_sha = digest(b"third-party-man").unwrap();

        let pins_json = format!(
            r#"{{
  "schema": 1,
  "plugins": {{
    "sample": {{
      "kind": "backend",
      "manifest_sha256": "{old_man_sha}",
      "executable_sha256": "{old_exe_sha}"
    }},
    "custom-third-party": {{
      "kind": "provider",
      "manifest_sha256": "{third_man_sha}",
      "executable_sha256": "{third_exe_sha}"
    }}
  }}
}}"#
        );
        fs::write(dir.join("plugins/pins.json"), &pins_json).unwrap();

        let relay_json = format!(
            r#"{{
  "schema": 1,
  "backends": [{{
    "id": "b1",
    "plugin": "sample",
    "sha256": "{old_exe_sha}",
    "endpoint": "127.0.0.1:1234"
  }}],
  "models": [{{ "id": "m1", "key": "test-model" }}],
  "profiles": [{{ "id": "p1", "model": "m1", "backend": "b1", "context": 32768, "settings": {{}} }}],
  "routes": [{{ "id": "r1", "profile": "p1", "output_cap": 4096 }}],
  "roles": [{{ "id": "developer", "route": "r1" }}]
}}
"#
        );
        let old_relay_sha = digest(relay_json.as_bytes()).unwrap();
        fs::write(dir.join("config/relay.json"), &relay_json).unwrap();
        let cfg_pins_json = format!(
            r#"{{
  "relay_sha256": "{old_relay_sha}",
  "cancel_mode": "abort",
  "desktop": {{
    "image": "C:\\Program Files\\Vendor\\App.exe",
    "sha256": "",
    "verify": "authenticode"
  }},
  "update": {{
    "channel": "prerelease",
    "auto_check": true,
    "check_interval_hours": 12
  }}
}}
"#
        );
        fs::write(dir.join("config/pins.json"), &cfg_pins_json).unwrap();

        let new_exe_sha = digest(b"new-sample-exe").unwrap();
        let new_man_sha = digest(b"new-sample-manifest").unwrap();
        let updated = vec![PluginBundleEntry {
            id: "sample".to_owned(),
            kind: "backend".to_owned(),
            version: "0.2.0".to_owned(),
            manifest_path: "plugins/sample/plugin.json".to_owned(),
            manifest_sha256: new_man_sha.clone(),
            executable_path: "plugins/sample/sample-backend.exe".to_owned(),
            executable_sha256: new_exe_sha.clone(),
            files: vec![],
        }];

        let rec = reconcile::compute_reconciled_configs(&dir, &updated).unwrap();
        let new_pins: modelrelay_core::plugin_host::PinsFile =
            serde_json::from_str(&rec.plugins_pins.as_ref().unwrap().text).unwrap();
        assert_eq!(new_pins.plugins["sample"].executable_sha256, new_exe_sha);
        assert_eq!(new_pins.plugins["sample"].manifest_sha256, new_man_sha);
        assert_eq!(
            new_pins.plugins["custom-third-party"].executable_sha256,
            third_exe_sha
        );

        let new_relay_doc = rec.relay_config.as_ref().unwrap();
        let new_relay: config_mgr::RelayConfigDoc =
            serde_json::from_str(&new_relay_doc.text).unwrap();
        assert_eq!(new_relay.backends[0].sha256, new_exe_sha);
        assert_eq!(new_relay.profiles[0].context, 32768);

        let new_cfg_pins: config_mgr::ConfigPinsDoc =
            serde_json::from_str(&rec.config_pins.as_ref().unwrap().text).unwrap();
        assert_eq!(new_cfg_pins.relay_sha256, new_relay_doc.sha256);
        assert_eq!(new_cfg_pins.cancel_mode, modelrelay_core::CancelMode::Abort);
        assert_eq!(
            new_cfg_pins.desktop.as_ref().unwrap().verify,
            modelrelay_core::DesktopVerifyMode::Authenticode
        );
        assert_eq!(
            new_cfg_pins.update.as_ref().unwrap().check_interval_hours,
            12
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_with_mock_transport_handles_stable_prerelease_etag_and_anti_rollback() {
        let dir = temp_dir("check-mock");
        let zip_path = dir.join("bundle.zip");
        let files: &[(&str, &[u8])] = &[
            (CLI_BINARY, b"new-cli-binary"),
            ("plugins/sample/plugin.json", b"{\"id\":\"sample\"}"),
            ("plugins/sample/sample-backend.exe", b"new-plugin-exe"),
        ];
        let manifest = sample_manifest("0.2.0-rc.1", &zip_path, files);
        let raw_manifest = serde_json::to_vec(&manifest).unwrap();
        let seed = [3u8; 32];
        let pk = trust::public_key_from_seed(&seed);
        let sig = sign_manifest_bytes(&raw_manifest, "test-k1", &seed).unwrap();
        let raw_sig = serde_json::to_vec(&sig).unwrap();

        let releases_json = r#"[{"tag_name":"v0.2.0-rc.1","draft":false,"assets":[{"name":"release-manifest.json","browser_download_url":"http://127.0.0.1:9999/m.json"},{"name":"release-manifest.json.sig","browser_download_url":"http://127.0.0.1:9999/m.sig"}]}]"#.to_owned();
        let mut responses = BTreeMap::new();
        responses.insert(
            "http://127.0.0.1:9999/api/releases?per_page=10".to_owned(),
            releases_json.into_bytes(),
        );
        responses.insert("http://127.0.0.1:9999/m.json".to_owned(), raw_manifest);
        responses.insert("http://127.0.0.1:9999/m.sig".to_owned(), raw_sig);

        let transport = MockTransport {
            responses,
            conditional_etag: Mutex::new(Some("\"etag-1\"".to_owned())),
            zip_source: zip_path.clone(),
        };
        let endpoints = DiscoveryEndpoints {
            web_base: "http://127.0.0.1:9999".to_owned(),
            api_base: "http://127.0.0.1:9999/api".to_owned(),
            repo: DEFAULT_GITHUB_REPO.to_owned(),
            allow_loopback_http: true,
        };
        let keyring = vec![("test-k1".to_owned(), pk)];

        let first = check_with_transport(
            &dir,
            &transport,
            &endpoints,
            UpdateChannel::Prerelease,
            &keyring,
        )
        .unwrap();
        assert_eq!(first.available_version, "0.2.0-rc.1");
        assert_eq!(first.availability, UpdateAvailability::UpdateAvailable);
        assert!(!first.from_etag_cache);

        // Second check hits ETag 304 cache and still verifies signature cleanly.
        let second = check_with_transport(
            &dir,
            &transport,
            &endpoints,
            UpdateChannel::Prerelease,
            &keyring,
        )
        .unwrap();
        assert!(second.from_etag_cache);
        assert_eq!(second.available_version, "0.2.0-rc.1");

        // Anti-rollback test against an older version (0.0.1).
        let old_m = sample_manifest("0.0.1", &dir.join("old.zip"), files);
        let cur = SemVer::parse("0.1.0").unwrap();
        let (avail, detail) = evaluate_availability(&cur, false, &old_m).unwrap();
        assert_eq!(avail, UpdateAvailability::DowngradeBlocked);
        assert!(detail.is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
