//! Windows implementation of `modelrelay-core::platform`.
use crate::{Error, Result, config::MAX_EXECUTABLE_BYTES};
use std::{
    fs::{self, File, OpenOptions},
    io,
    net::SocketAddr,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, AsRawSocket, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::Command,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE},
    Networking::WinSock::{SO_EXCLUSIVEADDRUSE, SOL_SOCKET, setsockopt},
    System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CreateMutexW},
};

pub(crate) fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
}

pub(crate) fn open_exclusive_lock(path: &Path, create_new: bool, append: bool) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true).share_mode(0);
    if append {
        opts.append(true).create_new(create_new);
    } else {
        opts.write(true).create(true).truncate(false);
    }
    opts.open(path)
}

pub(crate) fn open_read_pinned(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).share_mode(1).open(path)
}

pub(crate) fn open_no_external_write(path: &Path) -> io::Result<File> {
    // FILE_SHARE_READ | FILE_SHARE_DELETE (5), deny external writes
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(5)
        .create_new(true)
        .open(path)
}

pub(crate) fn configure_background_command(cmd: &mut Command, new_group: bool) {
    let flags = if new_group {
        CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
    } else {
        CREATE_NO_WINDOW
    };
    cmd.creation_flags(flags);
}

/// Opaque cross-platform endpoint reservation guard (Windows named mutex).
pub(crate) struct EndpointGuard(#[allow(dead_code)] OwnedHandle);

// Existence of a named kernel object prevents another supervising process
// in a different run directory from qualifying this same loopback port.
// This cannot exclude direct clients or confer ownership of a resident.
pub(crate) fn reserve_endpoint(port: u16) -> Result<EndpointGuard> {
    let name: Vec<u16> = format!("Global\\ModelRelay-qualification-127.0.0.1-{port}\0")
        .encode_utf16()
        .collect();
    // SAFETY: NUL-terminated name lives through the call. The returned
    // non-null handle is owned exactly once, including on collision.
    unsafe {
        let raw = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        let error = GetLastError();
        if raw.is_null() {
            return Err(Error::Blocked);
        }
        let guard = OwnedHandle::from_raw_handle(raw);
        if error == ERROR_ALREADY_EXISTS {
            return Err(Error::Busy);
        }
        Ok(EndpointGuard(guard))
    }
}

pub(crate) fn exclusive_socket(addr: SocketAddr) -> Result<tokio::net::TcpSocket> {
    let socket = if addr.is_ipv4() {
        tokio::net::TcpSocket::new_v4()
    } else {
        tokio::net::TcpSocket::new_v6()
    }
    .map_err(|_| Error::Endpoint)?;
    let enabled = 1i32;
    // SAFETY: live unbound socket, pointer to a four-byte BOOL for this call.
    if unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&enabled as *const i32).cast(),
            4,
        )
    } != 0
    {
        return Err(Error::Endpoint);
    }
    socket.bind(addr).map_err(|_| Error::Endpoint)?;
    Ok(socket)
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct WinTrustFileInfo {
    cb_struct: u32,
    pcwsz_file_path: *const u16,
    h_file: HANDLE,
    pg_known_subject: *mut Guid,
}

#[repr(C)]
struct WinTrustData {
    cb_struct: u32,
    p_policy_callback_data: *mut std::ffi::c_void,
    p_sip_client_data: *mut std::ffi::c_void,
    dw_ui_choice: u32,
    fdw_revocation_checks: u32,
    dw_union_choice: u32,
    p_file: *mut WinTrustFileInfo,
    dw_state_action: u32,
    h_wvt_state_data: HANDLE,
    pwsz_url_reference: *const u16,
    dw_prov_flags: u32,
    dw_ui_context: u32,
    p_signature_settings: *mut std::ffi::c_void,
}

#[link(name = "wintrust")]
unsafe extern "system" {
    fn WinVerifyTrust(hwnd: HWND, pg_action_id: *mut Guid, p_wvt_data: *mut WinTrustData) -> i32;
}

/// Verify a Windows Authenticode PE signature against an open file handle (offline-safe, fail-closed).
pub(crate) fn verify_authenticode_handle(path: &Path, file: &File) -> Result<()> {
    let display_path = path
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(Path::new)
        .unwrap_or(path);
    let mut wide: Vec<u16> = display_path.as_os_str().encode_wide().collect();
    wide.push(0);

    // WINTRUST_ACTION_GENERIC_VERIFY_V2 = {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let mut action = Guid {
        data1: 0x00AA_C56B,
        data2: 0xCD44,
        data3: 0x11D0,
        data4: [0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE],
    };
    let mut file_info = WinTrustFileInfo {
        cb_struct: std::mem::size_of::<WinTrustFileInfo>() as u32,
        pcwsz_file_path: wide.as_ptr(),
        h_file: file.as_raw_handle() as HANDLE,
        pg_known_subject: std::ptr::null_mut(),
    };
    const WTD_UI_NONE: u32 = 2;
    const WTD_REVOKE_NONE: u32 = 0;
    const WTD_CHOICE_FILE: u32 = 1;
    const WTD_STATEACTION_VERIFY: u32 = 1;
    const WTD_STATEACTION_CLOSE: u32 = 2;
    const WTD_REVOCATION_CHECK_NONE: u32 = 0x0000_0010;
    const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 0x0000_1000;

    let mut data = WinTrustData {
        cb_struct: std::mem::size_of::<WinTrustData>() as u32,
        p_policy_callback_data: std::ptr::null_mut(),
        p_sip_client_data: std::ptr::null_mut(),
        dw_ui_choice: WTD_UI_NONE,
        fdw_revocation_checks: WTD_REVOKE_NONE,
        dw_union_choice: WTD_CHOICE_FILE,
        p_file: &mut file_info,
        dw_state_action: WTD_STATEACTION_VERIFY,
        h_wvt_state_data: std::ptr::null_mut(),
        pwsz_url_reference: std::ptr::null(),
        dw_prov_flags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL,
        dw_ui_context: 0,
        p_signature_settings: std::ptr::null_mut(),
    };

    // SAFETY: WinTrustData and WinTrustFileInfo live for both WinVerifyTrust calls;
    // WTD_STATEACTION_CLOSE always releases any allocated trust state handle.
    let status = unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE as HWND, &mut action, &mut data) };
    data.dw_state_action = WTD_STATEACTION_CLOSE;
    let _ = unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE as HWND, &mut action, &mut data) };
    if status == 0 {
        Ok(())
    } else {
        Err(Error::Integrity)
    }
}

/// Verify a Windows Authenticode signature on an executable path (offline-safe, fail-closed).
pub(crate) fn verify_authenticode(path: &Path) -> Result<()> {
    let canonical = path.canonicalize().map_err(|_| Error::Path)?;
    let file = open_read_pinned(&canonical).map_err(|_| Error::File)?;
    let meta = file.metadata().map_err(|_| Error::File)?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_EXECUTABLE_BYTES {
        return Err(Error::File);
    }
    verify_authenticode_handle(&canonical, &file)
}
