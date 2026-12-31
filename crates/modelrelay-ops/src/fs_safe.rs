//! Safe local filesystem helpers enforcing symlink, reparse-point, hardlink, and size bounds.
use crate::OpsResult;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

#[cfg(windows)]
use std::{
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Prefix,
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

pub const MAX_DOC_BYTES: u64 = 2_000_000;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub sha256: String,
    pub text: String,
}

pub fn digest(bytes: &[u8]) -> OpsResult<String> {
    modelrelay_core::sha256(bytes).map_err(|_| "SHA-256 failed".to_owned())
}

pub fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn valid_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn safe_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && rel.is_ascii()
        && !rel.starts_with(['/', '\\'])
        && rel.split(['/', '\\']).all(|seg| {
            !matches!(seg, "" | "." | "..")
                && !seg.contains(':')
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

pub fn strip_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    PathBuf::from(raw.strip_prefix(r"\\?\").unwrap_or(&raw))
}

pub fn verify_doc(doc: &Option<Document>) -> OpsResult<()> {
    if let Some(d) = doc
        && (!is_hex64(&d.sha256) || digest(d.text.as_bytes())? != d.sha256)
    {
        return Err("invalid backup hash in receipt".to_owned());
    }
    Ok(())
}

/// Inspect every existing directory along `path`, rejecting symlinks, reparse points, and traversal.
pub fn check_directory_chain(path: &Path) -> OpsResult<bool> {
    let mut cursor = PathBuf::new();
    for part in path.components() {
        cursor.push(part);
        match part {
            #[cfg(windows)]
            Component::Prefix(p)
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                continue;
            }
            Component::RootDir | Component::Normal(_) => (),
            _ => return Err("expected a local drive path without traversal".to_owned()),
        }
        match fs::symlink_metadata(&cursor) {
            Ok(m) => {
                #[cfg(windows)]
                let is_reparse = m.file_attributes() & 0x400 != 0;
                #[cfg(not(windows))]
                let is_reparse = false;
                if !m.is_dir() || m.file_type().is_symlink() || is_reparse {
                    return Err(format!("unsafe directory {}", cursor.display()));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(format!("unsafe directory {}", cursor.display())),
        }
    }
    Ok(true)
}

pub fn open_regular_file(path: &Path) -> OpsResult<Option<File>> {
    let metadata = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(m) => m,
        Err(e) => return Err(format!("cannot inspect {}: {e}", path.display())),
    };
    #[cfg(windows)]
    let is_reparse = metadata.file_attributes() & 0x400 != 0;
    #[cfg(not(windows))]
    let is_reparse = false;
    if !metadata.is_file() || metadata.file_type().is_symlink() || is_reparse {
        return Err(format!("unsafe file {}", path.display()));
    }
    #[cfg(windows)]
    let file = {
        let file = File::options()
            .read(true)
            .share_mode(1)
            .custom_flags(0x00200000)
            .open(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: handle and info buffer remain valid for the duration of the call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
            || info.dwFileAttributes & 0x400 != 0
        {
            return Err(format!("unsafe link {}", path.display()));
        }
        file
    };
    #[cfg(not(windows))]
    let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata().map_err(|e| e.to_string())?.nlink() != 1 {
            return Err(format!("unsafe link {}", path.display()));
        }
    }
    Ok(Some(file))
}

pub fn read_regular_text(path: &Path, limit: u64) -> OpsResult<Option<Document>> {
    let Some(file) = open_regular_file(path)? else {
        return Ok(None);
    };
    let mut text = String::new();
    file.take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if text.len() as u64 > limit {
        return Err("oversized file".to_owned());
    }
    Ok(Some(Document {
        sha256: digest(text.as_bytes())?,
        text,
    }))
}

pub fn stage_file(path: &Path, bytes: &[u8]) -> OpsResult<()> {
    let mut handle = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("cannot stage {}: {e}", path.display()))?;
    let result = handle.write_all(bytes).and_then(|()| handle.sync_all());
    drop(handle);
    if let Err(e) = result {
        let _ = fs::remove_file(path);
        return Err(format!("cannot write {}: {e}", path.display()));
    }
    Ok(())
}

pub fn atomic_replace(target: &Path, bytes: &[u8], stage_name: &str) -> OpsResult<()> {
    let parent = target
        .parent()
        .ok_or_else(|| "missing target parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    check_directory_chain(parent)?;
    let temp = parent.join(stage_name);
    let _ = fs::remove_file(&temp);
    stage_file(&temp, bytes)?;
    let expected = digest(bytes)?;
    let res = (|| -> OpsResult<()> {
        let staged = read_regular_text(&temp, MAX_DOC_BYTES)?;
        if staged.as_ref().map(|d| d.sha256.as_str()) != Some(expected.as_str()) {
            return Err("staged content changed before rename".to_owned());
        }
        fs::rename(&temp, target)
            .map_err(|e| format!("cannot replace {}: {e}", target.display()))?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&temp);
    }
    res
}

#[cfg(windows)]
pub fn open_project_identity(project: &Path) -> OpsResult<([u32; 3], File)> {
    // Hold the project without delete sharing through preview and commit.
    let handle = File::options()
        .read(true)
        .share_mode(3)
        .custom_flags(0x02000000 | 0x00200000)
        .open(project)
        .map_err(|e| format!("cannot open project {}: {e}", project.display()))?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: both the directory handle and output buffer remain valid.
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & 0x400 != 0
    {
        return Err("unverified project identity".to_owned());
    }
    Ok((
        [
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ],
        handle,
    ))
}

#[cfg(not(windows))]
pub fn open_project_identity(project: &Path) -> OpsResult<([u32; 3], File)> {
    let handle = File::open(project)
        .map_err(|e| format!("cannot open project {}: {e}", project.display()))?;
    Ok(([0, 0, 0], handle))
}
