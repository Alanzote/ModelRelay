//! Platform-agnostic transactional login companion manager (`D03`).
//!
//! Manages an optional, reversible per-user login startup entry behind the
//! [`AutostartBackend`] trait. All state, ownership receipts, SHA-256 entry hashes,
//! pre-transaction backups, crash-lock guards, and 1-step rollback live here and are
//! shared identically by `modelrelay-cli` and `modelrelay-ui`.
//!
//! On Windows, [`windows::WindowsAutostartBackend`] targets
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ModelRelay` (zero admin
//! elevation) and performs strictly read-only inspection of
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run\ModelRelay`.
//! Future macOS (`LaunchAgents`) and Linux (`XDG autostart`) backends plug directly
//! into [`AutostartBackend`].
#[cfg(windows)]
pub mod windows;

use crate::{
    OpsResult, config_mgr,
    fs_safe::{
        Document, MAX_DOC_BYTES, check_directory_chain, digest, read_regular_text, stage_file,
        strip_verbatim, verify_doc,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const AUTOSTART_SCHEMA: u32 = 1;
pub const MAX_DELAY_SECS: u16 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Plan,
    Status,
    Install,
    Update,
    Uninstall,
    Rollback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsApprovalState {
    Enabled,
    DisabledByOs,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutostartStatusKind {
    NotInstalled,
    Installed,
    RemovedExternally,
    ConflictExternal,
    UnsupportedPlatform,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutostartSpec {
    pub exe: PathBuf,
    #[serde(default)]
    pub start_relay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default)]
    pub delay_secs: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub start_relay: bool,
    pub port: Option<u16>,
    pub delay_secs: u16,
    pub installation_dir: Option<PathBuf>,
    pub companion_exe: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AutostartPreview {
    pub platform: String,
    pub target: String,
    pub status: AutostartStatusKind,
    pub approval: OsApprovalState,
    pub owned: bool,
    pub transaction: u64,
    pub reversible: bool,
    pub target_exe_exists: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_spec: Option<AutostartSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposed_spec: Option<AutostartSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposed_entry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposed_sha256: Option<String>,
    pub is_noop: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advisory: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AutostartCommitResult {
    pub transaction: u64,
    pub state_dir: PathBuf,
    pub target: String,
    pub status: AutostartStatusKind,
}

pub struct PreparedAutostart {
    pub preview: AutostartPreview,
    action: Action,
    state_dir: PathBuf,
    old_receipt: Receipt,
    live: Option<Document>,
    desired: Option<Document>,
    desired_spec: Option<AutostartSpec>,
    clearing_stale_receipt: bool,
}

impl PreparedAutostart {
    pub fn is_noop(&self) -> bool {
        self.preview.is_noop
    }
}

/// Platform-specific login startup registration adapter.
///
/// Implementations serialize a platform-native entry into canonical UTF-8 text
/// (e.g., Windows Registry `REG_SZ` command line, macOS LaunchAgent `.plist`,
/// or Linux XDG `.desktop`) so the shared transactional engine hashes, diffs,
/// backs up, and rolls back identically across operating systems.
pub trait AutostartBackend {
    fn platform_id(&self) -> &'static str;
    fn target_location(&self) -> String;
    fn is_supported(&self) -> bool {
        true
    }
    fn render_entry(&self, spec: &AutostartSpec) -> OpsResult<String>;
    fn read_entry(&self) -> OpsResult<Option<String>>;
    fn write_entry(&self, content: &str) -> OpsResult<()>;
    fn delete_entry(&self) -> OpsResult<()>;
    fn approval_state(&self) -> OpsResult<OsApprovalState>;
}

#[cfg(not(windows))]
#[derive(Default)]
struct UnsupportedAutostartBackend;

#[cfg(not(windows))]
impl AutostartBackend for UnsupportedAutostartBackend {
    fn platform_id(&self) -> &'static str {
        "unsupported"
    }

    fn target_location(&self) -> String {
        "unsupported on this operating system".to_owned()
    }

    fn is_supported(&self) -> bool {
        false
    }

    fn render_entry(&self, _spec: &AutostartSpec) -> OpsResult<String> {
        Err("login companion startup is not yet supported on this operating system".to_owned())
    }

    fn read_entry(&self) -> OpsResult<Option<String>> {
        Ok(None)
    }

    fn write_entry(&self, _content: &str) -> OpsResult<()> {
        Err("login companion startup is not yet supported on this operating system".to_owned())
    }

    fn delete_entry(&self) -> OpsResult<()> {
        Err("login companion startup is not yet supported on this operating system".to_owned())
    }

    fn approval_state(&self) -> OpsResult<OsApprovalState> {
        Ok(OsApprovalState::Unknown)
    }
}

#[cfg(windows)]
fn default_backend() -> windows::WindowsAutostartBackend {
    windows::WindowsAutostartBackend::default()
}

#[cfg(not(windows))]
fn default_backend() -> UnsupportedAutostartBackend {
    UnsupportedAutostartBackend
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema: u32,
    platform: String,
    target: String,
    transaction: u64,
    current: Option<Document>,
    previous: Option<Document>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current_spec: Option<AutostartSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_spec: Option<AutostartSpec>,
    reversible: bool,
}

#[derive(Serialize)]
struct BackupRecord<'a> {
    schema: u32,
    transaction: u64,
    action: Action,
    platform: &'a str,
    target: &'a str,
    before: &'a Option<Document>,
    after: &'a Option<Document>,
}

fn companion_binary_name() -> &'static str {
    if cfg!(windows) {
        "modelrelay-tray.exe"
    } else {
        "modelrelay-tray"
    }
}

fn resolve_install_and_companion(opts: &Options) -> OpsResult<(PathBuf, PathBuf)> {
    let install = match &opts.installation_dir {
        Some(dir) => dir
            .canonicalize()
            .map_err(|e| format!("invalid installation directory {}: {e}", dir.display()))?,
        None => {
            let cur = std::env::current_exe()
                .map_err(|e| format!("cannot resolve executable path: {e}"))?;
            let canon = cur
                .canonicalize()
                .map_err(|e| format!("cannot canonicalize executable path: {e}"))?;
            canon
                .parent()
                .ok_or_else(|| "missing installation directory".to_owned())?
                .to_owned()
        }
    };
    let install = strip_verbatim(&install);
    check_directory_chain(&install)?;

    let companion = match &opts.companion_exe {
        Some(p) => p.clone(),
        None => install.join(companion_binary_name()),
    };
    Ok((install, companion))
}

fn verify_regular_companion(path: &Path) -> OpsResult<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| "companion executable must have a parent directory".to_owned())?;
    check_directory_chain(parent)?;
    let meta = fs::symlink_metadata(path).map_err(|_| {
        format!(
            "companion executable not found at {} (expected beside modelrelay)",
            path.display()
        )
    })?;
    #[cfg(windows)]
    let is_reparse = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let is_reparse = false;
    if !meta.is_file() || meta.file_type().is_symlink() || is_reparse {
        return Err(format!(
            "companion executable {} must be a regular non-symlink file",
            path.display()
        ));
    }
    let canon = path.canonicalize().map_err(|e| {
        format!(
            "cannot resolve companion executable {}: {e}",
            path.display()
        )
    })?;
    let clean = strip_verbatim(&canon);
    if !clean.is_absolute() {
        return Err("companion executable path must be absolute".to_owned());
    }
    Ok(clean)
}

fn check_regular_exists(path: &Path) -> bool {
    verify_regular_companion(path).is_ok()
}

fn state_dir_for(installation: &Path) -> OpsResult<PathBuf> {
    check_directory_chain(installation)?;
    Ok(installation.join("autostart-state"))
}

fn load_receipt(state_dir: &Path, platform: &str, target: &str) -> OpsResult<Receipt> {
    let path = state_dir.join("receipt.json");
    if check_directory_chain(state_dir)?
        && let Some(doc) = read_regular_text(&path, MAX_DOC_BYTES)?
    {
        let receipt: Receipt = serde_json::from_str(&doc.text)
            .map_err(|e| format!("corrupt autostart receipt: {e}"))?;
        if receipt.schema != AUTOSTART_SCHEMA || receipt.transaction == 0 {
            return Err("invalid or unsupported autostart ownership receipt".to_owned());
        }
        if receipt.platform != platform || receipt.target != target {
            return Err(format!(
                "autostart receipt targets {} ({}) instead of {} ({})",
                receipt.target, receipt.platform, target, platform
            ));
        }
        verify_doc(&receipt.current)?;
        verify_doc(&receipt.previous)?;
        return Ok(receipt);
    }
    Ok(Receipt {
        schema: AUTOSTART_SCHEMA,
        platform: platform.to_owned(),
        target: target.to_owned(),
        transaction: 0,
        current: None,
        previous: None,
        current_spec: None,
        previous_spec: None,
        reversible: false,
    })
}

fn read_live_doc<B: AutostartBackend>(backend: &B) -> OpsResult<Option<Document>> {
    match backend.read_entry()? {
        Some(text) => Ok(Some(Document {
            sha256: digest(text.as_bytes())?,
            text,
        })),
        None => Ok(None),
    }
}

fn classify_status(
    owned: bool,
    expected: &Option<Document>,
    live: &Option<Document>,
) -> AutostartStatusKind {
    match (owned, live) {
        (false, None) => AutostartStatusKind::NotInstalled,
        (false, Some(_)) => AutostartStatusKind::ConflictExternal,
        (true, None) => AutostartStatusKind::RemovedExternally,
        (true, Some(_)) if live == expected => AutostartStatusKind::Installed,
        (true, Some(_)) => AutostartStatusKind::ConflictExternal,
    }
}

fn validate_option_flags(opts: &Options) -> OpsResult<()> {
    if opts.delay_secs > MAX_DELAY_SECS {
        return Err(format!(
            "startup delay {} s exceeds maximum of {MAX_DELAY_SECS} s",
            opts.delay_secs
        ));
    }
    if opts.delay_secs > 0 && !opts.start_relay {
        return Err("--delay requires --start-relay".to_owned());
    }
    Ok(())
}

fn build_spec(install_dir: &Path, companion: &Path, opts: &Options) -> OpsResult<AutostartSpec> {
    validate_option_flags(opts)?;
    let verified_exe = verify_regular_companion(companion)?;
    if opts.start_relay {
        match config_mgr::load_operator_config(install_dir)? {
            Some(_) => {}
            None => {
                return Err(
                    "enabling --start-relay requires a valid operator configuration (config/relay.json and config/pins.json)"
                        .to_owned(),
                );
            }
        }
    }
    Ok(AutostartSpec {
        exe: verified_exe,
        start_relay: opts.start_relay,
        port: opts.port,
        delay_secs: opts.delay_secs,
    })
}

fn advisory_for(
    status: AutostartStatusKind,
    approval: OsApprovalState,
    target_exe_exists: bool,
    owned: bool,
) -> Option<String> {
    match status {
        AutostartStatusKind::UnsupportedPlatform => {
            Some("Login companion startup is not yet implemented for this operating system.".into())
        }
        AutostartStatusKind::ConflictExternal if owned => Some(
            "The OS login entry was modified outside ModelRelay and does not match the ownership receipt. Inspect and resolve it manually before retrying."
                .into(),
        ),
        AutostartStatusKind::ConflictExternal => Some(
            "An existing OS login entry is already present and not owned by this installation. ModelRelay will not overwrite it."
                .into(),
        ),
        AutostartStatusKind::RemovedExternally => Some(
            "The OS login entry was removed outside ModelRelay. Run uninstall to clear the stale local receipt before reinstalling."
                .into(),
        ),
        AutostartStatusKind::Installed if approval == OsApprovalState::DisabledByOs => Some(
            "Disabled in Windows Startup Apps (Task Manager). Re-enable it in Windows Settings -> Apps -> Startup, or uninstall and reinstall."
                .into(),
        ),
        AutostartStatusKind::Installed if !target_exe_exists => Some(
            "The registered companion executable is missing or no longer a regular file. Restore it or uninstall login startup."
                .into(),
        ),
        _ => None,
    }
}

/// Prepare a read-only status/plan or transactional mutation using the platform's default backend.
pub fn prepare(action: Action, opts: &Options) -> OpsResult<PreparedAutostart> {
    let backend = default_backend();
    prepare_with_backend(&backend, action, opts)
}

/// Prepare a read-only status/plan or transactional mutation against an explicit [`AutostartBackend`].
pub fn prepare_with_backend<B: AutostartBackend>(
    backend: &B,
    action: Action,
    opts: &Options,
) -> OpsResult<PreparedAutostart> {
    let platform = backend.platform_id().to_owned();
    let target = backend.target_location();

    if !backend.is_supported() {
        if matches!(action, Action::Status | Action::Plan) {
            let empty_receipt = Receipt {
                schema: AUTOSTART_SCHEMA,
                platform: platform.clone(),
                target: target.clone(),
                transaction: 0,
                current: None,
                previous: None,
                current_spec: None,
                previous_spec: None,
                reversible: false,
            };
            return Ok(PreparedAutostart {
                preview: AutostartPreview {
                    platform,
                    target,
                    status: AutostartStatusKind::UnsupportedPlatform,
                    approval: OsApprovalState::Unknown,
                    owned: false,
                    transaction: 0,
                    reversible: false,
                    target_exe_exists: false,
                    current_spec: None,
                    proposed_spec: None,
                    current_entry: None,
                    proposed_entry: None,
                    current_sha256: None,
                    proposed_sha256: None,
                    is_noop: true,
                    advisory: advisory_for(
                        AutostartStatusKind::UnsupportedPlatform,
                        OsApprovalState::Unknown,
                        false,
                        false,
                    ),
                },
                action,
                state_dir: PathBuf::new(),
                old_receipt: empty_receipt,
                live: None,
                desired: None,
                desired_spec: None,
                clearing_stale_receipt: false,
            });
        }
        return Err("login companion startup is not yet supported on this operating system".into());
    }

    let (install_dir, companion_path) = resolve_install_and_companion(opts)?;
    let state_dir = state_dir_for(&install_dir)?;
    if check_directory_chain(&state_dir)?
        && read_regular_text(&state_dir.join("pending.json"), MAX_DOC_BYTES)?.is_some()
    {
        return Err(format!(
            "active or interrupted autostart transaction; preserve {} for recovery",
            state_dir.display()
        ));
    }

    let old = load_receipt(&state_dir, &platform, &target)?;
    let live = read_live_doc(backend)?;
    let approval = backend.approval_state()?;
    let owned = old.transaction > 0 && old.current.is_some();
    let status = classify_status(owned, &old.current, &live);
    let target_exe_exists = old.current_spec.as_ref().map_or_else(
        || check_regular_exists(&companion_path),
        |s| check_regular_exists(&s.exe),
    );

    if action == Action::Status {
        return Ok(PreparedAutostart {
            preview: AutostartPreview {
                platform,
                target,
                status,
                approval,
                owned,
                transaction: old.transaction,
                reversible: old.reversible
                    && matches!(
                        status,
                        AutostartStatusKind::Installed | AutostartStatusKind::NotInstalled
                    ),
                target_exe_exists,
                current_spec: old.current_spec.clone(),
                proposed_spec: None,
                current_entry: live.as_ref().map(|d| d.text.clone()),
                proposed_entry: None,
                current_sha256: live.as_ref().map(|d| d.sha256.clone()),
                proposed_sha256: None,
                is_noop: true,
                advisory: advisory_for(status, approval, target_exe_exists, owned),
            },
            action,
            state_dir,
            old_receipt: old,
            live,
            desired: None,
            desired_spec: None,
            clearing_stale_receipt: false,
        });
    }

    // Validate CLI option invariants before inspecting ownership conflicts.
    if matches!(action, Action::Plan | Action::Install | Action::Update) {
        validate_option_flags(opts)?;
    }

    // Mutating actions and Plan enforce strict ownership & conflict rules.
    if status == AutostartStatusKind::ConflictExternal {
        return Err(format!(
            "ownership conflict on {}: existing entry ({}) does not match this installation's receipt ({}); resolve manually",
            target,
            live.as_ref().map_or("missing", |d| d.text.as_str()),
            old.current.as_ref().map_or("none", |d| d.text.as_str()),
        ));
    }

    let mut clearing_stale_receipt = false;
    let (desired, desired_spec): (Option<Document>, Option<AutostartSpec>) = match action {
        Action::Rollback => {
            if status == AutostartStatusKind::RemovedExternally {
                return Err(
                    "OS login entry was removed externally; run uninstall first to clear the stale ownership receipt"
                        .to_owned(),
                );
            }
            if !old.reversible {
                return Err("no autostart transaction available to roll back".to_owned());
            }
            (old.previous.clone(), old.previous_spec.clone())
        }
        Action::Uninstall => match status {
            AutostartStatusKind::Installed => (None, None),
            AutostartStatusKind::RemovedExternally => {
                clearing_stale_receipt = true;
                (None, None)
            }
            AutostartStatusKind::NotInstalled => {
                return Err("login companion is not installed; nothing to uninstall".to_owned());
            }
            AutostartStatusKind::ConflictExternal | AutostartStatusKind::UnsupportedPlatform => {
                unreachable!()
            }
        },
        Action::Install => match status {
            AutostartStatusKind::NotInstalled => {
                let spec = build_spec(&install_dir, &companion_path, opts)?;
                let rendered = backend.render_entry(&spec)?;
                let doc = Document {
                    sha256: digest(rendered.as_bytes())?,
                    text: rendered,
                };
                (Some(doc), Some(spec))
            }
            AutostartStatusKind::Installed => {
                return Err("login companion is already installed; use update".to_owned());
            }
            AutostartStatusKind::RemovedExternally => {
                return Err(
                    "OS login entry was removed externally; run uninstall first to clear the stale ownership receipt"
                        .to_owned(),
                );
            }
            AutostartStatusKind::ConflictExternal | AutostartStatusKind::UnsupportedPlatform => {
                unreachable!()
            }
        },
        Action::Update => match status {
            AutostartStatusKind::Installed => {
                let spec = build_spec(&install_dir, &companion_path, opts)?;
                let rendered = backend.render_entry(&spec)?;
                let doc = Document {
                    sha256: digest(rendered.as_bytes())?,
                    text: rendered,
                };
                (Some(doc), Some(spec))
            }
            AutostartStatusKind::NotInstalled => {
                return Err("login companion is not installed; use install".to_owned());
            }
            AutostartStatusKind::RemovedExternally => {
                return Err(
                    "OS login entry was removed externally; run uninstall first to clear the stale ownership receipt"
                        .to_owned(),
                );
            }
            AutostartStatusKind::ConflictExternal | AutostartStatusKind::UnsupportedPlatform => {
                unreachable!()
            }
        },
        Action::Plan => match status {
            AutostartStatusKind::NotInstalled | AutostartStatusKind::Installed => {
                let spec = build_spec(&install_dir, &companion_path, opts)?;
                let rendered = backend.render_entry(&spec)?;
                let doc = Document {
                    sha256: digest(rendered.as_bytes())?,
                    text: rendered,
                };
                (Some(doc), Some(spec))
            }
            AutostartStatusKind::RemovedExternally => {
                return Err(
                    "OS login entry was removed externally; run uninstall first to clear the stale ownership receipt"
                        .to_owned(),
                );
            }
            AutostartStatusKind::ConflictExternal | AutostartStatusKind::UnsupportedPlatform => {
                unreachable!()
            }
        },
        Action::Status => unreachable!(),
    };

    let is_noop = !clearing_stale_receipt && desired == live;
    let preview = AutostartPreview {
        platform,
        target,
        status,
        approval,
        owned,
        transaction: old.transaction,
        reversible: old.reversible,
        target_exe_exists,
        current_spec: old.current_spec.clone(),
        proposed_spec: desired_spec.clone(),
        current_entry: live.as_ref().map(|d| d.text.clone()),
        proposed_entry: desired.as_ref().map(|d| d.text.clone()),
        current_sha256: live.as_ref().map(|d| d.sha256.clone()),
        proposed_sha256: desired.as_ref().map(|d| d.sha256.clone()),
        is_noop,
        advisory: advisory_for(status, approval, target_exe_exists, owned),
    };

    Ok(PreparedAutostart {
        preview,
        action,
        state_dir,
        old_receipt: old,
        live,
        desired,
        desired_spec,
        clearing_stale_receipt,
    })
}

/// Commit a previously prepared login companion transaction using the default OS backend.
pub fn commit(prepared: PreparedAutostart) -> OpsResult<AutostartCommitResult> {
    let backend = default_backend();
    commit_with_backend(&backend, prepared)
}

/// Commit a previously prepared login companion transaction against an explicit [`AutostartBackend`].
pub fn commit_with_backend<B: AutostartBackend>(
    backend: &B,
    prepared: PreparedAutostart,
) -> OpsResult<AutostartCommitResult> {
    if matches!(prepared.action, Action::Plan | Action::Status) {
        return Err("cannot commit a read-only plan or status operation".to_owned());
    }
    if !backend.is_supported() {
        return Err("login companion startup is not yet supported on this operating system".into());
    }

    let platform = backend.platform_id();
    let target = backend.target_location();
    if prepared.old_receipt.platform != platform || prepared.old_receipt.target != target {
        return Err("prepared autostart backend target mismatch".to_owned());
    }

    // Re-verify live OS entry and local receipt immediately prior to mutation.
    if read_live_doc(backend)? != prepared.live
        || load_receipt(&prepared.state_dir, platform, &target)? != prepared.old_receipt
    {
        return Err("OS login entry or ownership receipt changed after confirmation".to_owned());
    }

    let next_tx = prepared
        .old_receipt
        .transaction
        .checked_add(1)
        .ok_or_else(|| "autostart transaction counter overflow".to_owned())?;

    let new_receipt = if prepared.clearing_stale_receipt {
        Receipt {
            schema: AUTOSTART_SCHEMA,
            platform: platform.to_owned(),
            target: target.clone(),
            transaction: next_tx,
            current: None,
            previous: None,
            current_spec: None,
            previous_spec: None,
            reversible: false,
        }
    } else {
        Receipt {
            schema: AUTOSTART_SCHEMA,
            platform: platform.to_owned(),
            target: target.clone(),
            transaction: next_tx,
            current: prepared.desired.clone(),
            previous: prepared.live.clone(),
            current_spec: prepared.desired_spec.clone(),
            previous_spec: prepared.old_receipt.current_spec.clone(),
            reversible: prepared.action != Action::Rollback,
        }
    };

    fs::create_dir_all(&prepared.state_dir)
        .map_err(|e| format!("cannot create {}: {e}", prepared.state_dir.display()))?;
    check_directory_chain(&prepared.state_dir)?;

    let backups_dir = prepared.state_dir.join("backups");
    fs::create_dir_all(&backups_dir)
        .map_err(|e| format!("cannot create {}: {e}", backups_dir.display()))?;
    check_directory_chain(&backups_dir)?;

    let backup_path = backups_dir.join(format!("tx-{next_tx}-before.json"));
    let backup_bytes = serde_json::to_vec_pretty(&BackupRecord {
        schema: AUTOSTART_SCHEMA,
        transaction: next_tx,
        action: prepared.action,
        platform,
        target: &target,
        before: &prepared.live,
        after: &prepared.desired,
    })
    .map_err(|e| format!("cannot serialize autostart backup: {e}"))?;
    stage_file(&backup_path, &backup_bytes)?;

    let pending_path = prepared.state_dir.join("pending.json");
    let receipt_bytes = serde_json::to_vec_pretty(&new_receipt)
        .map_err(|e| format!("cannot serialize autostart receipt: {e}"))?;
    if receipt_bytes.len() as u64 > MAX_DOC_BYTES {
        return Err("autostart receipt too large".to_owned());
    }
    stage_file(&pending_path, &receipt_bytes)?;

    let apply_res = (|| -> OpsResult<()> {
        if !prepared.clearing_stale_receipt {
            match &prepared.desired {
                Some(doc) => backend.write_entry(&doc.text)?,
                None => backend.delete_entry()?,
            }
            if read_live_doc(backend)? != prepared.desired {
                return Err("post-write OS login entry verification failed".to_owned());
            }
        }
        fs::rename(&pending_path, prepared.state_dir.join("receipt.json"))
            .map_err(|e| format!("cannot finalize autostart receipt: {e}"))?;
        Ok(())
    })();

    if let Err(err) = apply_res {
        if !prepared.clearing_stale_receipt {
            let _ = match &prepared.live {
                Some(prev) => backend.write_entry(&prev.text),
                None => backend.delete_entry(),
            };
        }
        let _ = fs::remove_file(&pending_path);
        return Err(err);
    }

    let final_status = if new_receipt.current.is_some() {
        AutostartStatusKind::Installed
    } else {
        AutostartStatusKind::NotInstalled
    };
    Ok(AutostartCommitResult {
        transaction: next_tx,
        state_dir: prepared.state_dir,
        target,
        status: final_status,
    })
}

/// Strictly read-only one-line status summary for `modelrelay doctor`.
pub fn doctor_summary(install_dir: &Path) -> String {
    let backend = default_backend();
    doctor_summary_with_backend(&backend, install_dir)
}

pub fn doctor_summary_with_backend<B: AutostartBackend>(backend: &B, install_dir: &Path) -> String {
    let opts = Options {
        installation_dir: Some(install_dir.to_path_buf()),
        ..Options::default()
    };
    match prepare_with_backend(backend, Action::Status, &opts) {
        Ok(prep) => {
            let p = prep.preview;
            match p.status {
                AutostartStatusKind::NotInstalled => "not installed".to_owned(),
                AutostartStatusKind::UnsupportedPlatform => {
                    "unsupported on this OS".to_owned()
                }
                AutostartStatusKind::RemovedExternally => {
                    "removed externally (run `modelrelay autostart uninstall` to clear stale receipt)"
                        .to_owned()
                }
                AutostartStatusKind::ConflictExternal => {
                    "conflict — external entry present (inspect with `modelrelay autostart status`)"
                        .to_owned()
                }
                AutostartStatusKind::Installed => {
                    let mode = match p.current_spec.as_ref() {
                        Some(spec) if spec.start_relay => {
                            let mut s = "tray + auto-start relay".to_owned();
                            if let Some(port) = spec.port {
                                s.push_str(&format!(", port {port}"));
                            }
                            if spec.delay_secs > 0 {
                                s.push_str(&format!(", delay {}s", spec.delay_secs));
                            }
                            s
                        }
                        _ => "tray only".to_owned(),
                    };
                    match p.approval {
                        OsApprovalState::DisabledByOs => {
                            format!("disabled in Windows Startup Apps ({mode})")
                        }
                        OsApprovalState::Enabled if !p.target_exe_exists => {
                            format!("enabled ({mode}; warning: companion executable missing)")
                        }
                        OsApprovalState::Enabled => format!("enabled ({mode})"),
                        OsApprovalState::Unknown => {
                            format!("installed ({mode}, OS approval state unknown)")
                        }
                    }
                }
            }
        }
        Err(err) => format!("unverified ({err})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::Mutex,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct MemoryBackend {
        entry: Mutex<Option<String>>,
        approval: Mutex<OsApprovalState>,
        supported: bool,
    }

    impl MemoryBackend {
        fn new() -> Self {
            Self {
                entry: Mutex::new(None),
                approval: Mutex::new(OsApprovalState::Enabled),
                supported: true,
            }
        }

        fn unsupported() -> Self {
            Self {
                entry: Mutex::new(None),
                approval: Mutex::new(OsApprovalState::Unknown),
                supported: false,
            }
        }

        fn set_raw(&self, val: Option<&str>) {
            *self.entry.lock().unwrap() = val.map(str::to_owned);
        }

        fn set_approval(&self, state: OsApprovalState) {
            *self.approval.lock().unwrap() = state;
        }

        fn get_raw(&self) -> Option<String> {
            self.entry.lock().unwrap().clone()
        }
    }

    impl AutostartBackend for MemoryBackend {
        fn platform_id(&self) -> &'static str {
            if self.supported {
                "memory-test"
            } else {
                "unsupported"
            }
        }

        fn target_location(&self) -> String {
            if self.supported {
                "MEMORY\\Run\\ModelRelay".to_owned()
            } else {
                "unsupported".to_owned()
            }
        }

        fn is_supported(&self) -> bool {
            self.supported
        }

        fn render_entry(&self, spec: &AutostartSpec) -> OpsResult<String> {
            let mut s = format!("\"{}\" --login", spec.exe.display());
            if spec.start_relay {
                s.push_str(" --start-relay");
            }
            if let Some(port) = spec.port {
                s.push_str(&format!(" --port {port}"));
            }
            if spec.delay_secs > 0 {
                s.push_str(&format!(" --delay {}", spec.delay_secs));
            }
            Ok(s)
        }

        fn read_entry(&self) -> OpsResult<Option<String>> {
            Ok(self.entry.lock().unwrap().clone())
        }

        fn write_entry(&self, content: &str) -> OpsResult<()> {
            *self.entry.lock().unwrap() = Some(content.to_owned());
            Ok(())
        }

        fn delete_entry(&self) -> OpsResult<()> {
            *self.entry.lock().unwrap() = None;
            Ok(())
        }

        fn approval_state(&self) -> OpsResult<OsApprovalState> {
            Ok(*self.approval.lock().unwrap())
        }
    }

    fn scratch_install(name: &str, with_config: bool) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-autostart-test-{name}-{}-{uniq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(companion_binary_name()), b"tray-v1").unwrap();
        if with_config {
            let cfg_dir = dir.join("config");
            fs::create_dir_all(&cfg_dir).unwrap();
            let relay_json = serde_json::json!({
                "schema": 1,
                "backends": [{
                    "id": "primary",
                    "plugin": "mock",
                    "sha256": "a".repeat(64),
                    "endpoint": "127.0.0.1:1234"
                }],
                "models": [{"id": "m", "key": "k"}],
                "profiles": [{
                    "id": "p",
                    "model": "m",
                    "backend": "primary",
                    "context": 4096,
                    "settings": {}
                }],
                "routes": [{"id": "r", "profile": "p", "output_cap": 512}],
                "roles": [{"id": "developer", "route": "r"}]
            })
            .to_string();
            let relay_sha = digest(relay_json.as_bytes()).unwrap();
            let pins_json = serde_json::json!({
                "relay_sha256": relay_sha
            })
            .to_string();
            fs::write(cfg_dir.join("relay.json"), relay_json).unwrap();
            fs::write(cfg_dir.join("pins.json"), pins_json).unwrap();
        }
        dir
    }

    #[test]
    fn full_lifecycle_install_update_rollback_uninstall_and_in_place_upgrade() {
        let dir = scratch_install("lifecycle", true);
        let backend = MemoryBackend::new();
        let tray_opts = Options {
            start_relay: false,
            port: None,
            delay_secs: 0,
            installation_dir: Some(dir.clone()),
            companion_exe: None,
        };

        // Initial status: NotInstalled
        let st0 = prepare_with_backend(&backend, Action::Status, &tray_opts).unwrap();
        assert_eq!(st0.preview.status, AutostartStatusKind::NotInstalled);
        assert!(!st0.preview.owned);
        assert_eq!(doctor_summary_with_backend(&backend, &dir), "not installed");

        // Install tray-only
        let p_install = prepare_with_backend(&backend, Action::Install, &tray_opts).unwrap();
        assert!(!p_install.is_noop());
        let r1 = commit_with_backend(&backend, p_install).unwrap();
        assert_eq!(r1.transaction, 1);
        assert_eq!(r1.status, AutostartStatusKind::Installed);
        assert!(
            dir.join("autostart-state/backups/tx-1-before.json")
                .is_file()
        );
        assert_eq!(
            doctor_summary_with_backend(&backend, &dir),
            "enabled (tray only)"
        );

        // In-place binary upgrade does NOT trigger spurious drift!
        fs::write(dir.join(companion_binary_name()), b"tray-v2-upgraded-bytes").unwrap();
        let st_upgraded = prepare_with_backend(&backend, Action::Status, &tray_opts).unwrap();
        assert_eq!(st_upgraded.preview.status, AutostartStatusKind::Installed);
        assert!(st_upgraded.preview.target_exe_exists);

        // Update to --start-relay --port 1238 --delay 5
        let relay_opts = Options {
            start_relay: true,
            port: Some(1238),
            delay_secs: 5,
            installation_dir: Some(dir.clone()),
            companion_exe: None,
        };
        let p_upd = prepare_with_backend(&backend, Action::Update, &relay_opts).unwrap();
        assert!(!p_upd.is_noop());
        let r2 = commit_with_backend(&backend, p_upd).unwrap();
        assert_eq!(r2.transaction, 2);
        assert!(
            backend
                .get_raw()
                .unwrap()
                .ends_with("--login --start-relay --port 1238 --delay 5")
        );
        assert_eq!(
            doctor_summary_with_backend(&backend, &dir),
            "enabled (tray + auto-start relay, port 1238, delay 5s)"
        );

        // Rollback restores tray-only entry
        let p_rb = prepare_with_backend(&backend, Action::Rollback, &tray_opts).unwrap();
        let r3 = commit_with_backend(&backend, p_rb).unwrap();
        assert_eq!(r3.transaction, 3);
        assert!(backend.get_raw().unwrap().ends_with("--login"));
        // Second rollback fails closed (reversible == false)
        assert!(prepare_with_backend(&backend, Action::Rollback, &tray_opts).is_err());

        // Uninstall deletes OS entry & remains 1-step reversible
        let p_un = prepare_with_backend(&backend, Action::Uninstall, &tray_opts).unwrap();
        let r4 = commit_with_backend(&backend, p_un).unwrap();
        assert_eq!(r4.status, AutostartStatusKind::NotInstalled);
        assert_eq!(backend.get_raw(), None);

        // Rollback after uninstall restores tray-only entry
        let p_rb2 = prepare_with_backend(&backend, Action::Rollback, &tray_opts).unwrap();
        let r5 = commit_with_backend(&backend, p_rb2).unwrap();
        assert_eq!(r5.status, AutostartStatusKind::Installed);
        assert!(backend.get_raw().unwrap().ends_with("--login"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fail_closed_on_conflicts_external_deletion_validation_and_crash_lock() {
        let dir = scratch_install("safety", false);
        let backend = MemoryBackend::new();
        let base_opts = Options {
            start_relay: false,
            port: None,
            delay_secs: 0,
            installation_dir: Some(dir.clone()),
            companion_exe: None,
        };

        // 1. Validation: --start-relay rejected when config/relay.json + pins.json missing
        let start_opts = Options {
            start_relay: true,
            ..base_opts.clone()
        };
        assert!(
            prepare_with_backend(&backend, Action::Install, &start_opts)
                .err()
                .unwrap()
                .contains("valid operator configuration")
        );

        // 2. Validation: --delay without --start-relay rejected; >300 rejected
        let bad_delay = Options {
            delay_secs: 5,
            ..base_opts.clone()
        };
        assert!(
            prepare_with_backend(&backend, Action::Install, &bad_delay)
                .err()
                .unwrap()
                .contains("--delay requires --start-relay")
        );
        let huge_delay = Options {
            start_relay: true,
            delay_secs: 301,
            ..base_opts.clone()
        };
        assert!(
            prepare_with_backend(&backend, Action::Install, &huge_delay)
                .err()
                .unwrap()
                .contains("exceeds maximum")
        );

        // 3. Pre-existing external OS entry blocks install (ConflictExternal)
        backend.set_raw(Some("\"C:\\OtherInstall\\modelrelay-tray.exe\" --login"));
        let st_conf = prepare_with_backend(&backend, Action::Status, &base_opts).unwrap();
        assert_eq!(
            st_conf.preview.status,
            AutostartStatusKind::ConflictExternal
        );
        assert!(prepare_with_backend(&backend, Action::Install, &base_opts).is_err());

        // Clear external entry and install cleanly
        backend.set_raw(None);
        let prep = prepare_with_backend(&backend, Action::Install, &base_opts).unwrap();
        commit_with_backend(&backend, prep).unwrap();

        // 4. DisabledByOs surfaced cleanly without blocking status
        backend.set_approval(OsApprovalState::DisabledByOs);
        let st_dis = prepare_with_backend(&backend, Action::Status, &base_opts).unwrap();
        assert_eq!(st_dis.preview.approval, OsApprovalState::DisabledByOs);
        assert!(
            st_dis
                .preview
                .advisory
                .as_deref()
                .unwrap()
                .contains("Startup Apps")
        );
        assert!(
            doctor_summary_with_backend(&backend, &dir)
                .contains("disabled in Windows Startup Apps")
        );

        // 5. External modification blocks update, uninstall, and rollback
        backend.set_raw(Some("\"C:\\Tampered\\evil.exe\""));
        let st_tamp = prepare_with_backend(&backend, Action::Status, &base_opts).unwrap();
        assert_eq!(
            st_tamp.preview.status,
            AutostartStatusKind::ConflictExternal
        );
        assert!(prepare_with_backend(&backend, Action::Update, &base_opts).is_err());
        assert!(prepare_with_backend(&backend, Action::Uninstall, &base_opts).is_err());
        assert!(prepare_with_backend(&backend, Action::Rollback, &base_opts).is_err());

        // 6. External deletion -> RemovedExternally; install/update/rollback blocked, uninstall cleans stale receipt
        backend.set_raw(None);
        let st_rem = prepare_with_backend(&backend, Action::Status, &base_opts).unwrap();
        assert_eq!(
            st_rem.preview.status,
            AutostartStatusKind::RemovedExternally
        );
        assert!(prepare_with_backend(&backend, Action::Install, &base_opts).is_err());
        assert!(prepare_with_backend(&backend, Action::Update, &base_opts).is_err());
        assert!(prepare_with_backend(&backend, Action::Rollback, &base_opts).is_err());

        let clean_un = prepare_with_backend(&backend, Action::Uninstall, &base_opts).unwrap();
        assert!(!clean_un.is_noop());
        let cleaned = commit_with_backend(&backend, clean_un).unwrap();
        assert_eq!(cleaned.status, AutostartStatusKind::NotInstalled);

        // Now fresh install works again
        let reinstall = prepare_with_backend(&backend, Action::Install, &base_opts).unwrap();
        commit_with_backend(&backend, reinstall).unwrap();

        // 7. pending.json crash lock blocks all operations
        fs::write(dir.join("autostart-state/pending.json"), b"{}").unwrap();
        assert!(
            prepare_with_backend(&backend, Action::Status, &base_opts)
                .err()
                .unwrap()
                .contains("interrupted autostart transaction")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsupported_platform_reports_cleanly_and_refuses_mutations() {
        let dir = scratch_install("unsupported", false);
        let backend = MemoryBackend::unsupported();
        let opts = Options {
            installation_dir: Some(dir.clone()),
            ..Options::default()
        };
        let st = prepare_with_backend(&backend, Action::Status, &opts).unwrap();
        assert_eq!(st.preview.status, AutostartStatusKind::UnsupportedPlatform);
        assert!(prepare_with_backend(&backend, Action::Install, &opts).is_err());
        assert_eq!(
            doctor_summary_with_backend(&backend, &dir),
            "unsupported on this OS"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
