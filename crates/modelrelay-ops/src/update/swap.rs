//! Crash-safe staged helper swap (`__apply-update`), rollback, and deferred `.old` cleanup.
use crate::{
    OpsResult,
    fs_safe::{
        MAX_DOC_BYTES, atomic_replace, check_directory_chain, is_hex64, read_regular_text,
        safe_rel_path,
    },
    update::{
        manifest::UPDATE_SCHEMA,
        reconcile::{UpdateReceipt, state_dir, write_receipt},
    },
};
use modelrelay_core::{CLI_BINARY, TRAY_BINARY};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const PENDING_FILE: &str = "pending.json";
pub const CLEANUP_FILE: &str = "cleanup.json";
pub const BACKUPS_DIR: &str = "backups";
pub const LAST_BACKUP_FILE: &str = "last-backup.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingJournal {
    pub schema: u32,
    pub transaction: u64,
    pub is_rollback: bool,
    pub target_version: String,
    pub started_at_unix_s: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CleanupList {
    pub schema: u32,
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StagedSwapPlan {
    pub schema: u32,
    pub transaction: u64,
    pub from_version: String,
    pub target_version: String,
    pub files: BTreeMap<String, String>,
    pub next_receipt: UpdateReceipt,
    pub previous_receipt: Option<UpdateReceipt>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupFileEntry {
    pub rel_path: String,
    pub existed_before: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_sha256: Option<String>,
    pub applied_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollbackManifest {
    pub schema: u32,
    pub transaction: u64,
    pub from_version: String,
    pub applied_version: String,
    pub created_at_unix_s: u64,
    pub files: Vec<BackupFileEntry>,
    pub previous_receipt: Option<UpdateReceipt>,
    pub reversible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastBackupPointer {
    pub schema: u32,
    pub transaction: u64,
    pub from_version: String,
    pub applied_version: String,
    pub reversible: bool,
}

#[derive(Clone, Debug)]
pub struct ApplyHelperArgs {
    pub tx_id: u64,
    pub wait_pid: u32,
    pub install_dir: PathBuf,
    pub relaunch_tray: bool,
    pub relaunch_relay: bool,
    pub relay_port: u16,
    pub rollback: bool,
}

pub fn now_unix_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn read_pending(install_dir: &Path) -> OpsResult<Option<PendingJournal>> {
    let dir = state_dir(install_dir);
    if !check_directory_chain(&dir)? {
        return Ok(None);
    }
    let Some(doc) = read_regular_text(&dir.join(PENDING_FILE), 65_536)? else {
        return Ok(None);
    };
    let j: PendingJournal =
        serde_json::from_str(&doc.text).map_err(|e| format!("corrupt update pending.json: {e}"))?;
    Ok(Some(j))
}

fn write_pending(install_dir: &Path, journal: &PendingJournal) -> OpsResult<()> {
    let mut text = serde_json::to_string_pretty(journal)
        .map_err(|e| format!("serialize pending.json: {e}"))?;
    text.push('\n');
    atomic_replace(
        &state_dir(install_dir).join(PENDING_FILE),
        text.as_bytes(),
        ".pending.tmp",
    )
}

fn clear_pending(install_dir: &Path) {
    let _ = fs::remove_file(state_dir(install_dir).join(PENDING_FILE));
}

pub fn load_last_backup(install_dir: &Path) -> OpsResult<Option<RollbackManifest>> {
    let dir = state_dir(install_dir);
    if !check_directory_chain(&dir)? {
        return Ok(None);
    }
    let Some(ptr_doc) = read_regular_text(&dir.join(LAST_BACKUP_FILE), 65_536)? else {
        return Ok(None);
    };
    let ptr: LastBackupPointer = serde_json::from_str(&ptr_doc.text)
        .map_err(|e| format!("corrupt last-backup.json: {e}"))?;
    if ptr.schema != UPDATE_SCHEMA || !ptr.reversible {
        return Ok(None);
    }
    let rb_path = dir
        .join(BACKUPS_DIR)
        .join(format!("tx-{}", ptr.transaction))
        .join("rollback.json");
    let Some(rb_doc) = read_regular_text(&rb_path, MAX_DOC_BYTES)? else {
        return Ok(None);
    };
    let rb: RollbackManifest =
        serde_json::from_str(&rb_doc.text).map_err(|e| format!("corrupt rollback.json: {e}"))?;
    if rb.schema != UPDATE_SCHEMA || !rb.reversible {
        return Ok(None);
    }
    Ok(Some(rb))
}

fn record_cleanup_paths(install_dir: &Path, new_paths: &[String]) -> OpsResult<()> {
    if new_paths.is_empty() {
        return Ok(());
    }
    let dir = state_dir(install_dir);
    let path = dir.join(CLEANUP_FILE);
    let mut list = match read_regular_text(&path, 65_536)? {
        Some(doc) => serde_json::from_str::<CleanupList>(&doc.text).unwrap_or(CleanupList {
            schema: UPDATE_SCHEMA,
            paths: Vec::new(),
        }),
        None => CleanupList {
            schema: UPDATE_SCHEMA,
            paths: Vec::new(),
        },
    };
    list.schema = UPDATE_SCHEMA;
    for p in new_paths {
        if safe_rel_path(p) && !list.paths.contains(p) {
            list.paths.push(p.clone());
        }
    }
    let mut text =
        serde_json::to_string_pretty(&list).map_err(|e| format!("serialize cleanup.json: {e}"))?;
    text.push('\n');
    atomic_replace(&path, text.as_bytes(), ".cleanup.tmp")
}

/// Best-effort deferred removal of renamed `.old` binaries from earlier swaps.
/// Strictly refuses symlinks, reparse points, and paths escaping `install_dir`.
pub fn run_deferred_cleanup(install_dir: &Path) -> OpsResult<usize> {
    let dir = state_dir(install_dir);
    if !check_directory_chain(&dir)? {
        return Ok(0);
    }
    let path = dir.join(CLEANUP_FILE);
    let Some(doc) = read_regular_text(&path, 65_536)? else {
        return Ok(0);
    };
    let Ok(list) = serde_json::from_str::<CleanupList>(&doc.text) else {
        return Ok(0);
    };
    let mut remaining = Vec::new();
    let mut removed = 0usize;
    for rel in list.paths {
        if !safe_rel_path(&rel) || !rel.ends_with(".old") {
            continue;
        }
        let target = install_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        match fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) => {
                #[cfg(windows)]
                let reparse = {
                    use std::os::windows::fs::MetadataExt;
                    meta.file_attributes() & 0x400 != 0
                };
                #[cfg(not(windows))]
                let reparse = false;
                if !meta.is_file() || meta.file_type().is_symlink() || reparse {
                    continue;
                }
                if fs::remove_file(&target).is_ok() {
                    removed += 1;
                } else {
                    remaining.push(rel);
                }
            }
            Err(_) => remaining.push(rel),
        }
    }
    if remaining.is_empty() {
        let _ = fs::remove_file(&path);
    } else {
        let updated = CleanupList {
            schema: UPDATE_SCHEMA,
            paths: remaining,
        };
        if let Ok(mut text) = serde_json::to_string_pretty(&updated) {
            text.push('\n');
            let _ = atomic_replace(&path, text.as_bytes(), ".cleanup.tmp");
        }
    }
    Ok(removed)
}

fn rel_to_path(base: &Path, rel: &str) -> PathBuf {
    base.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
}

fn ensure_parent(path: &Path) -> OpsResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        check_directory_chain(parent)?;
    }
    Ok(())
}

/// Spawn the detached staged `modelrelay __apply-update` helper process.
pub fn spawn_apply_helper(staged_exe: &Path, args: &ApplyHelperArgs) -> OpsResult<u32> {
    let mut cli_args = vec![
        "__apply-update".to_owned(),
        "--tx".to_owned(),
        args.tx_id.to_string(),
        "--wait-pid".to_owned(),
        args.wait_pid.to_string(),
        "--install-dir".to_owned(),
        args.install_dir.to_string_lossy().into_owned(),
        "--port".to_owned(),
        args.relay_port.to_string(),
    ];
    if args.relaunch_tray {
        cli_args.push("--relaunch-tray".to_owned());
    }
    if args.relaunch_relay {
        cli_args.push("--relaunch-relay".to_owned());
    }
    if args.rollback {
        cli_args.push("--rollback".to_owned());
    }
    spawn_detached(staged_exe, &cli_args)
}

#[cfg(windows)]
fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            out.push_str(&"\\".repeat(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.push_str(&"\\".repeat(backslashes));
            out.push(ch);
            backslashes = 0;
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

#[cfg(windows)]
fn spawn_detached(exe: &Path, args: &[String]) -> OpsResult<u32> {
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle, io::OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION,
        STARTUPINFOW,
    };

    let image: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut cmd_parts = vec![quote_windows_arg(&exe.to_string_lossy())];
    for a in args {
        cmd_parts.push(quote_windows_arg(a));
    }
    let cmd_str = cmd_parts.join(" ");

    for flags in [
        CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB,
        CREATE_NO_WINDOW,
    ] {
        let mut cmd_wide: Vec<u16> = cmd_str.encode_utf16().chain([0]).collect();
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: wide buffers remain valid throughout CreateProcessW.
        let ok = unsafe {
            CreateProcessW(
                image.as_ptr(),
                cmd_wide.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                flags,
                std::ptr::null(),
                std::ptr::null(),
                &startup,
                &mut info,
            )
        };
        if ok != 0 {
            // SAFETY: handles returned by CreateProcessW are owned by this process.
            unsafe {
                drop(OwnedHandle::from_raw_handle(info.hThread));
                drop(OwnedHandle::from_raw_handle(info.hProcess));
            }
            return Ok(info.dwProcessId);
        }
    }
    Err(format!(
        "failed to spawn detached update helper {} ({})",
        exe.display(),
        std::io::Error::last_os_error()
    ))
}

#[cfg(not(windows))]
fn spawn_detached(exe: &Path, args: &[String]) -> OpsResult<u32> {
    let child = std::process::Command::new(exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn update helper {}: {e}", exe.display()))?;
    Ok(child.id())
}

#[cfg(windows)]
fn wait_for_pid_exit(pid: u32, max_wait: Duration) {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    if pid == 0 || pid == std::process::id() {
        return;
    }
    // SAFETY: OpenProcess returns null on error or an owned handle closed via OwnedHandle.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        return;
    }
    // SAFETY: valid owned handle from OpenProcess.
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let ms = u32::try_from(max_wait.as_millis()).unwrap_or(15_000);
    // SAFETY: handle is valid for the duration of the wait.
    let _ = unsafe { WaitForSingleObject(handle.as_raw_handle(), ms) };
}

#[cfg(not(windows))]
fn wait_for_pid_exit(pid: u32, max_wait: Duration) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let start = std::time::Instant::now();
    while start.elapsed() < max_wait {
        // Check `/proc/<pid>` on Linux or sleep briefly on other Unix targets.
        let proc_dir = PathBuf::from(format!("/proc/{pid}"));
        if !proc_dir.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Move a live file into `backup_dest`. If a lingering process (such as an idle `modelrelay mcp`
/// child) prevents moving the file across directories on Windows, rename it aside in-place as
/// `<file>.<tx>.old`, copy its bytes into `backup_dest`, and append it to `cleanup_paths`.
fn evacuate_live_file(
    install_dir: &Path,
    rel: &str,
    tx_id: u64,
    backup_dest: &Path,
    cleanup_paths: &mut Vec<String>,
) -> OpsResult<Option<String>> {
    let live_path = rel_to_path(install_dir, rel);
    match fs::symlink_metadata(&live_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot inspect {}: {e}", live_path.display())),
        Ok(meta) => {
            #[cfg(windows)]
            let reparse = {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 != 0
            };
            #[cfg(not(windows))]
            let reparse = false;
            if !meta.is_file() || meta.file_type().is_symlink() || reparse {
                return Err(format!("refusing unsafe live file {}", live_path.display()));
            }
        }
    }

    let prev_sha = modelrelay_core::executable_hash(&live_path)
        .map_err(|_| format!("cannot hash {}", live_path.display()))?;
    ensure_parent(backup_dest)?;

    if fs::rename(&live_path, backup_dest).is_ok() {
        return Ok(Some(prev_sha));
    }

    // Rename-aside fallback for Windows locked running executables (e.g. idle MCP stdio child).
    let old_rel = format!("{rel}.tx{tx_id}.old");
    let old_path = rel_to_path(install_dir, &old_rel);
    let _ = fs::remove_file(&old_path);
    fs::rename(&live_path, &old_path).map_err(|e| {
        format!(
            "cannot move or rename-aside locked file {}: {e}",
            live_path.display()
        )
    })?;
    fs::copy(&old_path, backup_dest).map_err(|e| {
        let _ = fs::rename(&old_path, &live_path);
        format!("cannot copy backup for {}: {e}", live_path.display())
    })?;
    cleanup_paths.push(old_rel);
    Ok(Some(prev_sha))
}

fn restore_from_backup(
    install_dir: &Path,
    backup_files_dir: &Path,
    entries: &[BackupFileEntry],
    tx_id: u64,
    cleanup_paths: &mut Vec<String>,
) -> OpsResult<()> {
    let mut errors = Vec::new();
    for entry in entries {
        let live_path = rel_to_path(install_dir, &entry.rel_path);
        if entry.existed_before {
            let backup_src = rel_to_path(backup_files_dir, &entry.rel_path);
            if live_path.exists() && fs::remove_file(&live_path).is_err() {
                let aside_rel = format!("{}.rb{tx_id}.old", entry.rel_path);
                let aside = rel_to_path(install_dir, &aside_rel);
                if fs::rename(&live_path, &aside).is_ok() {
                    cleanup_paths.push(aside_rel);
                }
            }
            if let Err(e) = ensure_parent(&live_path).and_then(|()| {
                fs::copy(&backup_src, &live_path)
                    .map(|_| ())
                    .map_err(|err| format!("restore {}: {err}", entry.rel_path))
            }) {
                errors.push(e);
            }
        } else if live_path.exists() {
            let _ = fs::remove_file(&live_path);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Entrypoint executed inside the detached staged helper (`modelrelay __apply-update`).
pub fn execute_apply_helper(args: &ApplyHelperArgs) -> OpsResult<()> {
    let install_dir = &args.install_dir;
    check_directory_chain(install_dir)?;
    if read_pending(install_dir)?.is_some() {
        return Err(
            "another update transaction is already pending (update-state/pending.json)".to_owned(),
        );
    }

    wait_for_pid_exit(args.wait_pid, Duration::from_secs(15));

    if args.rollback {
        execute_rollback_swap(args)
    } else {
        execute_forward_swap(args)
    }
}

fn execute_forward_swap(args: &ApplyHelperArgs) -> OpsResult<()> {
    let install_dir = &args.install_dir;
    let st_dir = state_dir(install_dir);
    let stage_dir = st_dir.join(format!("stage-{}", args.tx_id));
    let plan_doc = read_regular_text(&stage_dir.join("plan.json"), MAX_DOC_BYTES)?
        .ok_or_else(|| format!("missing staged update plan for tx {}", args.tx_id))?;
    let plan: StagedSwapPlan = serde_json::from_str(&plan_doc.text)
        .map_err(|e| format!("invalid staged plan.json: {e}"))?;
    if plan.schema != UPDATE_SCHEMA || plan.transaction != args.tx_id {
        return Err("staged plan transaction mismatch".to_owned());
    }

    let mut journal = PendingJournal {
        schema: UPDATE_SCHEMA,
        transaction: args.tx_id,
        is_rollback: false,
        target_version: plan.target_version.clone(),
        started_at_unix_s: now_unix_s(),
        error: None,
    };
    write_pending(install_dir, &journal)?;

    let backup_dir = st_dir.join(BACKUPS_DIR).join(format!("tx-{}", args.tx_id));
    let backup_files_dir = backup_dir.join("files");
    let stage_new_dir = stage_dir.join("new");
    let mut backup_entries: Vec<BackupFileEntry> = Vec::new();
    let mut cleanup_paths: Vec<String> = Vec::new();

    let swap_result = (|| -> OpsResult<()> {
        // Pre-verify all staged files exist and match declared SHA-256 before mutating live files.
        for (rel, expected_sha) in &plan.files {
            if !safe_rel_path(rel) || !is_hex64(expected_sha) {
                return Err(format!("unsafe staged file entry '{rel}'"));
            }
            let src = rel_to_path(&stage_new_dir, rel);
            let actual = modelrelay_core::executable_hash(&src)
                .map_err(|_| format!("missing or unreadable staged file '{rel}'"))?;
            if actual != *expected_sha {
                return Err(format!("staged file '{rel}' SHA-256 mismatch before swap"));
            }
        }

        // Move live files into backup and install verified staged files.
        for (rel, expected_sha) in &plan.files {
            let backup_dest = rel_to_path(&backup_files_dir, rel);
            let prev_sha = evacuate_live_file(
                install_dir,
                rel,
                args.tx_id,
                &backup_dest,
                &mut cleanup_paths,
            )?;
            backup_entries.push(BackupFileEntry {
                rel_path: rel.clone(),
                existed_before: prev_sha.is_some(),
                previous_sha256: prev_sha,
                applied_sha256: expected_sha.clone(),
            });

            let src = rel_to_path(&stage_new_dir, rel);
            let dst = rel_to_path(install_dir, rel);
            ensure_parent(&dst)?;
            if fs::rename(&src, &dst).is_err() {
                fs::copy(&src, &dst).map_err(|e| format!("failed installing '{rel}': {e}"))?;
            }
            let on_disk = modelrelay_core::executable_hash(&dst)
                .map_err(|_| format!("failed verifying installed '{rel}'"))?;
            if on_disk != *expected_sha {
                return Err(format!("post-install SHA-256 mismatch for '{rel}'"));
            }
        }

        // Write rollback manifest and last-backup pointer.
        let rb = RollbackManifest {
            schema: UPDATE_SCHEMA,
            transaction: args.tx_id,
            from_version: plan.from_version.clone(),
            applied_version: plan.target_version.clone(),
            created_at_unix_s: now_unix_s(),
            files: backup_entries.clone(),
            previous_receipt: plan.previous_receipt.clone(),
            reversible: true,
        };
        let mut rb_text = serde_json::to_string_pretty(&rb)
            .map_err(|e| format!("serialize rollback.json: {e}"))?;
        rb_text.push('\n');
        atomic_replace(
            &backup_dir.join("rollback.json"),
            rb_text.as_bytes(),
            ".rollback.tmp",
        )?;

        let ptr = LastBackupPointer {
            schema: UPDATE_SCHEMA,
            transaction: args.tx_id,
            from_version: plan.from_version.clone(),
            applied_version: plan.target_version.clone(),
            reversible: true,
        };
        let mut ptr_text = serde_json::to_string_pretty(&ptr)
            .map_err(|e| format!("serialize last-backup.json: {e}"))?;
        ptr_text.push('\n');
        atomic_replace(
            &st_dir.join(LAST_BACKUP_FILE),
            ptr_text.as_bytes(),
            ".last-backup.tmp",
        )?;

        write_receipt(install_dir, &plan.next_receipt)?;
        Ok(())
    })();

    let _ = record_cleanup_paths(install_dir, &cleanup_paths);

    if let Err(err) = swap_result {
        let mut rb_cleanup = Vec::new();
        let rb_res = restore_from_backup(
            install_dir,
            &backup_files_dir,
            &backup_entries,
            args.tx_id,
            &mut rb_cleanup,
        );
        let _ = record_cleanup_paths(install_dir, &rb_cleanup);
        match rb_res {
            Ok(()) => {
                clear_pending(install_dir);
                return Err(format!("update failed and was rolled back cleanly: {err}"));
            }
            Err(rb_err) => {
                journal.error = Some(format!("swap error: {err}; rollback error: {rb_err}"));
                let _ = write_pending(install_dir, &journal);
                return Err(format!(
                    "update failed ({err}) and rollback failed ({rb_err})"
                ));
            }
        }
    }

    clear_pending(install_dir);
    let _ = fs::remove_dir_all(&stage_dir);
    relaunch_services(args);
    Ok(())
}

fn execute_rollback_swap(args: &ApplyHelperArgs) -> OpsResult<()> {
    let install_dir = &args.install_dir;
    let st_dir = state_dir(install_dir);
    let backup_dir = st_dir.join(BACKUPS_DIR).join(format!("tx-{}", args.tx_id));
    let backup_files_dir = backup_dir.join("files");
    let rb_doc = read_regular_text(&backup_dir.join("rollback.json"), MAX_DOC_BYTES)?
        .ok_or_else(|| format!("missing rollback.json for tx {}", args.tx_id))?;
    let mut rb: RollbackManifest =
        serde_json::from_str(&rb_doc.text).map_err(|e| format!("invalid rollback.json: {e}"))?;
    if rb.schema != UPDATE_SCHEMA || !rb.reversible {
        return Err("backup is not reversible".to_owned());
    }

    let mut journal = PendingJournal {
        schema: UPDATE_SCHEMA,
        transaction: args.tx_id,
        is_rollback: true,
        target_version: rb.from_version.clone(),
        started_at_unix_s: now_unix_s(),
        error: None,
    };
    write_pending(install_dir, &journal)?;

    let mut cleanup_paths = Vec::new();
    let res = (|| -> OpsResult<()> {
        // Verify all backed-up files match their recorded pre-update hashes first.
        for entry in &rb.files {
            if entry.existed_before {
                let src = rel_to_path(&backup_files_dir, &entry.rel_path);
                let actual = modelrelay_core::executable_hash(&src)
                    .map_err(|_| format!("missing backup file '{}'", entry.rel_path))?;
                if entry.previous_sha256.as_deref() != Some(actual.as_str()) {
                    return Err(format!(
                        "backup file '{}' failed integrity verification",
                        entry.rel_path
                    ));
                }
            }
        }
        restore_from_backup(
            install_dir,
            &backup_files_dir,
            &rb.files,
            args.tx_id,
            &mut cleanup_paths,
        )?;
        for entry in &rb.files {
            if entry.existed_before {
                let dst = rel_to_path(install_dir, &entry.rel_path);
                let actual = modelrelay_core::executable_hash(&dst)
                    .map_err(|_| format!("failed verifying restored '{}'", entry.rel_path))?;
                if entry.previous_sha256.as_deref() != Some(actual.as_str()) {
                    return Err(format!(
                        "restored file '{}' SHA-256 mismatch",
                        entry.rel_path
                    ));
                }
            }
        }
        if let Some(ref prev_receipt) = rb.previous_receipt {
            write_receipt(install_dir, prev_receipt)?;
        } else {
            let _ = fs::remove_file(st_dir.join(super::reconcile::RECEIPT_FILE));
        }
        rb.reversible = false;
        let mut rb_text = serde_json::to_string_pretty(&rb)
            .map_err(|e| format!("serialize rollback.json: {e}"))?;
        rb_text.push('\n');
        atomic_replace(
            &backup_dir.join("rollback.json"),
            rb_text.as_bytes(),
            ".rollback.tmp",
        )?;
        let ptr = LastBackupPointer {
            schema: UPDATE_SCHEMA,
            transaction: rb.transaction,
            from_version: rb.from_version.clone(),
            applied_version: rb.applied_version.clone(),
            reversible: false,
        };
        let mut ptr_text = serde_json::to_string_pretty(&ptr)
            .map_err(|e| format!("serialize last-backup.json: {e}"))?;
        ptr_text.push('\n');
        atomic_replace(
            &st_dir.join(LAST_BACKUP_FILE),
            ptr_text.as_bytes(),
            ".last-backup.tmp",
        )?;
        Ok(())
    })();

    let _ = record_cleanup_paths(install_dir, &cleanup_paths);

    if let Err(err) = res {
        journal.error = Some(err.clone());
        let _ = write_pending(install_dir, &journal);
        return Err(err);
    }

    clear_pending(install_dir);
    let _ = fs::remove_dir_all(st_dir.join(format!("rollback-helper-{}", args.tx_id)));
    relaunch_services(args);
    Ok(())
}

fn relaunch_services(args: &ApplyHelperArgs) {
    if args.relaunch_relay {
        let cli = args.install_dir.join(CLI_BINARY);
        if cli.is_file() {
            let _ = spawn_detached(
                &cli,
                &[
                    "start".to_owned(),
                    "--port".to_owned(),
                    args.relay_port.to_string(),
                ],
            );
        }
    }
    if args.relaunch_tray {
        let tray = args.install_dir.join(TRAY_BINARY);
        if tray.is_file() {
            let _ = spawn_detached(&tray, &[]);
        }
    }
}
