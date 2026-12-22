//! Safe PATH installation and removal for `modelrelay-agent.exe` with ownership receipts.
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

const NAME: &str = "modelrelay-agent.exe";
const RECEIPT_SUFFIX: &str = ".modelrelay.json";
const MAX_RECEIPT_BYTES: u64 = 16 * 1024;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(clap::Args)]
pub struct Target {
    /// Existing user PATH directory (defaults to %USERPROFILE%\.local\bin)
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Path to modelrelay-agent.exe (defaults to binary adjacent to modelrelay.exe)
    #[arg(long)]
    source: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview installing modelrelay-agent.exe onto PATH without writing
    Plan(Target),
    /// Verify the installed receipt, binary digest, and PATH resolution
    Status(Target),
    /// Install modelrelay-agent.exe onto PATH with an ownership receipt
    Install {
        #[command(flatten)]
        target: Target,
        /// Approved SHA-256 digest of the source binary (skips interactive APPLY prompt)
        #[arg(long)]
        sha256: Option<String>,
    },
    /// Remove an owned modelrelay-agent.exe installation after verifying its SHA-256
    Remove {
        #[command(flatten)]
        target: Target,
        /// Reviewed SHA-256 digest of the currently installed binary
        #[arg(long)]
        sha256: String,
    },
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: u32,
    path: String,
    sha256: String,
}

fn check_node(path: &Path, expect_dir: bool, allow_hardlinks: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_attributes() & 0x400 != 0 || meta.file_type().is_symlink() {
        return Err(format!("linked path refused: {}", path.display()).into());
    }
    if expect_dir {
        if !meta.is_dir() {
            return Err(format!("expected directory: {}", path.display()).into());
        }
        return Ok(());
    }
    if !meta.is_file() {
        return Err(format!("expected regular file: {}", path.display()).into());
    }
    if !allow_hardlinks {
        let file = File::options()
            .read(true)
            .share_mode(1)
            .custom_flags(0x00200000)
            .open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: valid open file handle and mutable info struct.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
            || info.dwFileAttributes & 0x400 != 0
        {
            return Err(format!("unsafe file link: {}", path.display()).into());
        }
    }
    Ok(())
}

fn check_dir_chain(dir: &Path) -> Result<()> {
    if !dir.is_absolute() {
        return Err("target directory must be absolute".into());
    }
    let mut ancestors: Vec<&Path> = dir.ancestors().collect();
    ancestors.reverse();
    for ancestor in ancestors {
        check_node(ancestor, true, true)?;
    }
    Ok(())
}

fn file_digest(path: &Path, allow_hardlinks: bool) -> Result<String> {
    check_node(path, false, allow_hardlinks)?;
    let bytes = fs::read(path)?;
    modelrelay::sha256(&bytes).map_err(|_| "SHA-256 failed".into())
}

fn norm_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

fn path_entries() -> Vec<PathBuf> {
    env::var_os("PATH")
        .map(|raw| {
            env::split_paths(&raw)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn check_on_path_and_unshadowed(dir: &Path, target: &Path) -> Result<()> {
    let entries = path_entries();
    let dir_key = norm_path(dir);
    let target_key = norm_path(target);
    let mut found_dir = false;
    for entry in &entries {
        if norm_path(entry) == dir_key {
            found_dir = true;
            break;
        }
        for candidate in [
            entry.join(NAME),
            entry.join("modelrelay-agent.cmd"),
            entry.join("modelrelay-agent.bat"),
        ] {
            if candidate.exists() && norm_path(&candidate) != target_key {
                return Err(format!(
                    "another command shadows modelrelay-agent on PATH: {}",
                    candidate.display()
                )
                .into());
            }
        }
    }
    if !found_dir {
        return Err(format!("directory is not on PATH: {}", dir.display()).into());
    }
    Ok(())
}

fn resolve_target(target: &Target) -> Result<(PathBuf, PathBuf)> {
    let dir = match &target.dir {
        Some(d) => d.clone(),
        None => {
            let profile = env::var_os("USERPROFILE").ok_or("USERPROFILE not set")?;
            PathBuf::from(profile).join(".local").join("bin")
        }
    };
    let source = match &target.source {
        Some(s) => s.clone(),
        None => env::current_exe()?
            .parent()
            .ok_or("missing executable directory")?
            .join(NAME),
    };
    Ok((dir, source))
}

fn read_receipt(receipt_path: &Path) -> Result<Receipt> {
    check_node(receipt_path, false, false)?;
    let mut text = String::new();
    File::open(receipt_path)?
        .take(MAX_RECEIPT_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_RECEIPT_BYTES {
        return Err("oversized receipt".into());
    }
    Ok(serde_json::from_str(&text)?)
}

fn verify_owned(receipt_path: &Path, target: &Path) -> Result<Receipt> {
    let record = read_receipt(receipt_path)?;
    let actual = file_digest(target, false)?;
    if record.version != 1
        || norm_path(Path::new(&record.path)) != norm_path(target)
        || record.sha256 != actual
    {
        return Err("receipt or installed binary changed".into());
    }
    Ok(record)
}

pub fn run(action: Action) -> Result<()> {
    let (target_arg, mode) = match &action {
        Action::Plan(t) => (t, "plan"),
        Action::Status(t) => (t, "status"),
        Action::Install { target, .. } => (target, "install"),
        Action::Remove { target, .. } => (target, "remove"),
    };
    let (dir, source) = resolve_target(target_arg)?;
    check_dir_chain(&dir)?;
    let target = dir.join(NAME);
    let receipt_path = dir.join(format!("{NAME}{RECEIPT_SUFFIX}"));
    check_on_path_and_unshadowed(&dir, &target)?;

    let receipt_exists = fs::symlink_metadata(&receipt_path).is_ok();
    let target_exists = fs::symlink_metadata(&target).is_ok();

    if receipt_exists {
        let record = verify_owned(&receipt_path, &target)?;
        match action {
            Action::Status(_) => {
                println!(
                    "Installed {} | SHA-256 {} | receipt verified",
                    target.display(),
                    record.sha256
                );
                return Ok(());
            }
            Action::Plan(_) => {
                let src_pin = file_digest(&source, true)?;
                if src_pin == record.sha256 {
                    println!(
                        "Current {} | SHA-256 {} (no changes needed)",
                        target.display(),
                        record.sha256
                    );
                } else {
                    println!(
                        "Installed SHA-256 {} differs from source {}. Run `modelrelay agent remove --sha256 {}` first, then install.",
                        record.sha256, src_pin, record.sha256
                    );
                }
                return Ok(());
            }
            Action::Remove { sha256, .. } => {
                if record.sha256 != sha256.to_ascii_lowercase() {
                    return Err("review installed digest before removal".into());
                }
                fs::remove_file(&target)?;
                fs::remove_file(&receipt_path)?;
                println!("Removed {} and ownership receipt.", target.display());
                return Ok(());
            }
            Action::Install { .. } => {
                let src_pin = file_digest(&source, true)?;
                if record.sha256 == src_pin {
                    println!("Current {} | SHA-256 {}", target.display(), record.sha256);
                    return Ok(());
                }
                return Err(format!(
                    "remove reviewed prior version first (installed SHA-256 {})",
                    record.sha256
                )
                .into());
            }
        }
    }

    if target_exists {
        return Err(format!("unowned {} exists without receipt", target.display()).into());
    }

    match action {
        Action::Status(_) => {
            println!("Not installed in {}", dir.display());
            Ok(())
        }
        Action::Remove { .. } => Err("no installation receipt".into()),
        Action::Plan(_) => {
            let pin = file_digest(&source, true)?;
            println!(
                "Plan: create {} and {} from {} | SHA-256 {}",
                target.display(),
                receipt_path.display(),
                source.display(),
                pin
            );
            Ok(())
        }
        Action::Install { sha256, .. } => {
            let pin = file_digest(&source, true)?;
            if let Some(expected) = sha256 {
                if pin != expected.to_ascii_lowercase() {
                    return Err("source differs from approved digest".into());
                }
            } else {
                println!(
                    "Plan: create {} from {} | SHA-256 {}",
                    target.display(),
                    source.display(),
                    pin
                );
                println!("Type APPLY to confirm installation.");
                io::stdout().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if answer.trim_end_matches(['\r', '\n']) != "APPLY" {
                    return Err("confirmation declined".into());
                }
            }
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let stage_dir = dir.join(format!(".modelrelay-agent-stage-{nonce}"));
            fs::create_dir(&stage_dir)?;
            let install_result = (|| -> Result<()> {
                let staged_bin = stage_dir.join(NAME);
                fs::copy(&source, &staged_bin)?;
                if file_digest(&staged_bin, false)? != pin {
                    return Err("staged digest mismatch".into());
                }
                let receipt = Receipt {
                    version: 1,
                    path: target.to_string_lossy().into_owned(),
                    sha256: pin.clone(),
                };
                let staged_receipt = stage_dir.join("receipt.json");
                {
                    let mut f = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&staged_receipt)?;
                    f.write_all(serde_json::to_string(&receipt)?.as_bytes())?;
                    f.sync_all()?;
                }
                fs::rename(&staged_bin, &target)?;
                if let Err(err) = fs::rename(&staged_receipt, &receipt_path) {
                    if file_digest(&target, false).ok().as_deref() == Some(pin.as_str()) {
                        let _ = fs::remove_file(&target);
                    }
                    return Err(err.into());
                }
                Ok(())
            })();
            let _ = fs::remove_dir_all(&stage_dir);
            install_result?;
            println!(
                "Installed {} | SHA-256 {} (mode: {mode})",
                target.display(),
                pin
            );
            Ok(())
        }
    }
}
