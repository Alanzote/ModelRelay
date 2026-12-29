//! OS abstraction seam for `modelrelay-core`.
//!
//! Keeps core proxy, scheduler, supervisor, recovery, logging, and plugin host
//! code free of direct `windows_sys` or `std::os::windows` calls so non-Windows
//! targets compile cleanly and future Linux/macOS adapters drop in at one seam.
use std::{io, path::PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use self::windows::*;

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
pub(crate) use self::unix::*;

/// Platform filename of the headless CLI executable (`modelrelay.exe` on Windows, `modelrelay` on Unix).
pub const CLI_BINARY: &str = if cfg!(windows) {
    "modelrelay.exe"
} else {
    "modelrelay"
};

/// Platform filename of the tray companion executable (`modelrelay-tray.exe` on Windows, `modelrelay-tray` on Unix).
pub const TRAY_BINARY: &str = if cfg!(windows) {
    "modelrelay-tray.exe"
} else {
    "modelrelay-tray"
};

/// Compare an executable filename against an expected binary name using OS case rules.
pub fn is_binary_name(actual: &str, expected: &str) -> bool {
    if cfg!(windows) {
        actual.eq_ignore_ascii_case(expected)
    } else {
        actual == expected
    }
}

/// Whether this OS supports native Windows Authenticode executable verification.
pub const fn supports_authenticode() -> bool {
    cfg!(windows)
}

/// Resolve the local diagnostics storage directory (`diagnostics-v1`).
///
/// Honors an explicit absolute non-UNC `MODELRELAY_DIAGNOSTICS_DIR` override on all OSes.
/// Otherwise uses:
/// - Windows: `%LOCALAPPDATA%\ModelRelay\diagnostics-v1`
/// - macOS: `$HOME/Library/Application Support/ModelRelay/diagnostics-v1`
/// - Linux/other Unix: `$XDG_STATE_HOME/modelrelay/diagnostics-v1` (fallback `$HOME/.local/state/modelrelay/diagnostics-v1`)
pub fn diagnostics_base_dir() -> io::Result<PathBuf> {
    if let Some(override_dir) = std::env::var_os("MODELRELAY_DIAGNOSTICS_DIR")
        && !override_dir.is_empty()
    {
        let dir = PathBuf::from(override_dir);
        if !dir.is_absolute() || dir.to_string_lossy().starts_with(r"\\") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        return Ok(dir);
    }

    #[cfg(windows)]
    {
        let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
        if !base.is_absolute() || base.to_string_lossy().starts_with(r"\\") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(base.join("ModelRelay").join("diagnostics-v1"))
    }

    #[cfg(target_os = "macos")]
    {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?);
        if !home.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(home
            .join("Library")
            .join("Application Support")
            .join("ModelRelay")
            .join("diagnostics-v1"))
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_STATE_HOME")
            && !xdg.is_empty()
        {
            let base = PathBuf::from(xdg);
            if !base.is_absolute() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            return Ok(base.join("modelrelay").join("diagnostics-v1"));
        }
        let home = PathBuf::from(std::env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?);
        if !home.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(home
            .join(".local")
            .join("state")
            .join("modelrelay")
            .join("diagnostics-v1"))
    }
}
