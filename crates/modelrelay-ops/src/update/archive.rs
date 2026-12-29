//! Hardened `.zip` archive verification and extraction (zip-slip, symlink & size-bomb safe).
use crate::{
    OpsResult,
    fs_safe::{check_directory_chain, safe_rel_path},
    update::manifest::MAX_EXTRACTED_BYTES,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};
use zip::ZipArchive;

/// Verify archive SHA-256 and extract ONLY `selected_files` (`rel_path -> expected_sha256`)
/// into `dest_dir`, verifying every extracted file's SHA-256 against the signed manifest.
pub fn extract_verified_archive(
    zip_path: &Path,
    expected_zip_sha256: &str,
    selected_files: &BTreeMap<String, String>,
    dest_dir: &Path,
) -> OpsResult<()> {
    let actual_zip_sha = modelrelay_core::executable_hash(zip_path)
        .map_err(|_| "failed hashing staged update archive".to_owned())?;
    if actual_zip_sha != expected_zip_sha256 {
        return Err(format!(
            "downloaded archive SHA-256 mismatch (expected {}, got {actual_zip_sha})",
            &expected_zip_sha256[..12.min(expected_zip_sha256.len())]
        ));
    }

    fs::create_dir_all(dest_dir).map_err(|e| format!("cannot create staging extract dir: {e}"))?;
    check_directory_chain(dest_dir)?;

    let file = File::open(zip_path)
        .map_err(|e| format!("cannot open archive {}: {e}", zip_path.display()))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("invalid zip archive: {e}"))?;

    let mut seen_names = BTreeSet::new();
    let mut extracted = BTreeSet::new();
    let mut total_bytes: u64 = 0;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("cannot read zip entry #{idx}: {e}"))?;

        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|m| (m & 0o170000) == 0o120000)
        {
            return Err(format!(
                "refusing symlink entry in archive: '{}'",
                entry.name()
            ));
        }

        let raw_name = entry.name().replace('\\', "/");
        if entry.is_dir() || raw_name.ends_with('/') {
            continue;
        }
        let clean = raw_name.strip_prefix("./").unwrap_or(&raw_name);
        if !safe_rel_path(clean) {
            return Err(format!("unsafe path inside zip archive: '{raw_name}'"));
        }
        if !seen_names.insert(clean.to_owned()) {
            return Err(format!("duplicate entry inside zip archive: '{clean}'"));
        }

        let Some(expected_sha) = selected_files.get(clean) else {
            continue;
        };

        let out_path = dest_dir.join(clean.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            check_directory_chain(parent)?;
        }

        let mut out_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out_path)
            .map_err(|e| format!("cannot write {}: {e}", out_path.display()))?;

        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("failed reading archive entry '{clean}': {e}"))?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes
                .checked_add(n as u64)
                .ok_or_else(|| "archive extraction size overflow".to_owned())?;
            if total_bytes > MAX_EXTRACTED_BYTES {
                return Err(format!(
                    "archive extracted size exceeded {MAX_EXTRACTED_BYTES}-byte safety cap"
                ));
            }
            out_file
                .write_all(&buf[..n])
                .map_err(|e| format!("failed writing '{}': {e}", out_path.display()))?;
        }
        out_file
            .sync_all()
            .map_err(|e| format!("failed syncing '{}': {e}", out_path.display()))?;
        drop(out_file);

        let actual_sha = modelrelay_core::executable_hash(&out_path)
            .map_err(|_| format!("failed hashing extracted file '{clean}'"))?;
        if actual_sha != *expected_sha {
            return Err(format!(
                "extracted file '{clean}' SHA-256 mismatch (expected {}, got {actual_sha})",
                &expected_sha[..12.min(expected_sha.len())]
            ));
        }

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let perm = mode & 0o755;
            if perm != 0 {
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(perm));
            }
        }

        extracted.insert(clean.to_owned());
    }

    for required in selected_files.keys() {
        if !extracted.contains(required) {
            return Err(format!(
                "expected file '{required}' missing from release archive"
            ));
        }
    }

    Ok(())
}
