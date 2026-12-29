//! Non-Windows (Unix/POSIX) implementation of `modelrelay-core::platform`.
use crate::{Error, Result};
use std::{
    fs::{self, File, OpenOptions},
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

pub(crate) fn open_exclusive_lock(path: &Path, create_new: bool, append: bool) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if append {
        opts.append(true).create_new(create_new);
    } else {
        opts.write(true).create(true).truncate(false);
    }
    opts.open(path)
}

pub(crate) fn open_read_pinned(path: &Path) -> io::Result<File> {
    File::open(path)
}

pub(crate) fn open_no_external_write(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

pub(crate) fn configure_background_command(_cmd: &mut Command, _new_group: bool) {}

/// Opaque cross-platform endpoint reservation guard (exclusive lockfile on Unix).
pub(crate) struct EndpointGuard {
    path: PathBuf,
    _file: File,
}

impl Drop for EndpointGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn reserve_endpoint(port: u16) -> Result<EndpointGuard> {
    let dir = std::env::temp_dir().join("modelrelay-locks");
    fs::create_dir_all(&dir).map_err(|_| Error::Blocked)?;
    let path = dir.join(format!("qualification-127.0.0.1-{port}.lock"));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(&path) {
        Ok(file) => Ok(EndpointGuard { path, _file: file }),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(Error::Busy),
        Err(_) => Err(Error::Blocked),
    }
}

pub(crate) fn exclusive_socket(addr: SocketAddr) -> Result<tokio::net::TcpSocket> {
    let socket = if addr.is_ipv4() {
        tokio::net::TcpSocket::new_v4()
    } else {
        tokio::net::TcpSocket::new_v6()
    }
    .map_err(|_| Error::Endpoint)?;
    // On POSIX, binding without SO_REUSEADDR enforces exclusive port ownership.
    socket.bind(addr).map_err(|_| Error::Endpoint)?;
    Ok(socket)
}

#[allow(dead_code)]
pub(crate) fn verify_authenticode_handle(_path: &Path, _file: &File) -> Result<()> {
    Err(Error::Unsupported)
}

pub(crate) fn verify_authenticode(_path: &Path) -> Result<()> {
    Err(Error::Unsupported)
}
