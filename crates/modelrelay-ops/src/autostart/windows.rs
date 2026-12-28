//! Windows per-user login companion backend (`HKCU\...\Run` + read-only `StartupApproved\Run`).
//!
//! Zero admin elevation. Never mutates `StartupApproved`. Fails closed on unexpected
//! registry value types or encoding errors.
use super::{AutostartBackend, AutostartSpec, OsApprovalState};
use crate::OpsResult;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE,
        REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    },
};

pub const DEFAULT_RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
pub const DEFAULT_APPROVED_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
pub const DEFAULT_VALUE_NAME: &str = "ModelRelay";
const MAX_REG_VALUE_BYTES: u32 = 16 * 1024;

struct HkeyGuard(HKEY);

impl Drop for HkeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle was opened by RegOpenKeyExW / RegCreateKeyExW and is owned by this guard.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(super) fn parse_startup_approved_bytes(reg_type: u32, bytes: &[u8]) -> OsApprovalState {
    if reg_type != REG_BINARY || bytes.is_empty() {
        return OsApprovalState::Unknown;
    }
    // Windows StartupApproved binary format uses bit 0 of byte 0:
    // 0x02 / 0x06 (even) => enabled, 0x03 / 0x07 (odd) => disabled by user/OS.
    match bytes[0] {
        0x02 | 0x06 => OsApprovalState::Enabled,
        0x03 | 0x07 => OsApprovalState::DisabledByOs,
        b if b & 1 == 0 => OsApprovalState::Enabled,
        _ => OsApprovalState::DisabledByOs,
    }
}

/// Windows per-user Registry `Run` key backend for `AutostartBackend`.
#[derive(Clone, Debug)]
pub struct WindowsAutostartBackend {
    run_subkey: String,
    approved_subkey: String,
    value_name: String,
}

impl Default for WindowsAutostartBackend {
    fn default() -> Self {
        Self {
            run_subkey: DEFAULT_RUN_SUBKEY.to_owned(),
            approved_subkey: DEFAULT_APPROVED_SUBKEY.to_owned(),
            value_name: DEFAULT_VALUE_NAME.to_owned(),
        }
    }
}

impl WindowsAutostartBackend {
    /// Construct a backend pointed at explicit HKCU subkeys (used by isolated tests so
    /// automated runs never touch `Software\Microsoft\Windows\CurrentVersion\Run`).
    pub fn with_subkeys(
        run_subkey: impl Into<String>,
        approved_subkey: impl Into<String>,
        value_name: impl Into<String>,
    ) -> Self {
        Self {
            run_subkey: run_subkey.into(),
            approved_subkey: approved_subkey.into(),
            value_name: value_name.into(),
        }
    }
}

impl AutostartBackend for WindowsAutostartBackend {
    fn platform_id(&self) -> &'static str {
        "windows-run-key"
    }

    fn target_location(&self) -> String {
        format!("HKCU\\{}\\{}", self.run_subkey, self.value_name)
    }

    fn render_entry(&self, spec: &AutostartSpec) -> OpsResult<String> {
        let exe_str = spec
            .exe
            .to_str()
            .ok_or_else(|| "companion executable path must be valid UTF-8".to_owned())?;
        if exe_str.is_empty()
            || exe_str
                .bytes()
                .any(|b| b == b'"' || b == b'\r' || b == b'\n' || b == 0 || b < 0x20)
        {
            return Err("companion executable path contains disallowed characters".to_owned());
        }
        let mut cmd = format!("\"{exe_str}\" --login");
        if spec.start_relay {
            cmd.push_str(" --start-relay");
        }
        if let Some(port) = spec.port {
            cmd.push_str(&format!(" --port {port}"));
        }
        if spec.delay_secs > 0 {
            cmd.push_str(&format!(" --delay {}", spec.delay_secs));
        }
        Ok(cmd)
    }

    fn read_entry(&self) -> OpsResult<Option<String>> {
        let subkey = wide(&self.run_subkey);
        let value = wide(&self.value_name);
        let mut raw_key: HKEY = null_mut();
        // SAFETY: subkey is NUL-terminated and raw_key receives an owned HKEY on ERROR_SUCCESS.
        let open_status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_READ,
                &mut raw_key,
            )
        };
        if open_status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if open_status != ERROR_SUCCESS {
            return Err(format!(
                "cannot open {} (Win32 error {open_status})",
                self.target_location()
            ));
        }
        let key = HkeyGuard(raw_key);

        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        // SAFETY: querying value type and required byte length on a live HKEY.
        let probe_status = unsafe {
            RegQueryValueExW(
                key.0,
                value.as_ptr(),
                null_mut(),
                &mut reg_type,
                null_mut(),
                &mut byte_len,
            )
        };
        if probe_status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if probe_status != ERROR_SUCCESS {
            return Err(format!(
                "cannot inspect {} (Win32 error {probe_status})",
                self.target_location()
            ));
        }
        if reg_type != REG_SZ {
            return Err(format!(
                "existing {} has unsupported registry type {reg_type} (expected REG_SZ)",
                self.target_location()
            ));
        }
        if byte_len > MAX_REG_VALUE_BYTES {
            return Err(format!(
                "existing {} exceeds maximum supported size ({byte_len} bytes)",
                self.target_location()
            ));
        }
        if byte_len == 0 {
            return Ok(Some(String::new()));
        }
        if !byte_len.is_multiple_of(2) {
            return Err(format!(
                "existing {} has malformed odd UTF-16 byte length ({byte_len})",
                self.target_location()
            ));
        }
        let mut buf = vec![0u16; (byte_len as usize) / 2];
        let mut read_len = byte_len;
        // SAFETY: buf has exact byte capacity read_len and stays alive for the call.
        let read_status = unsafe {
            RegQueryValueExW(
                key.0,
                value.as_ptr(),
                null_mut(),
                &mut reg_type,
                buf.as_mut_ptr().cast::<u8>(),
                &mut read_len,
            )
        };
        if read_status != ERROR_SUCCESS {
            return Err(format!(
                "cannot read {} (Win32 error {read_status})",
                self.target_location()
            ));
        }
        if reg_type != REG_SZ || !read_len.is_multiple_of(2) || read_len > byte_len {
            return Err(format!(
                "registry value {} changed or became malformed during read",
                self.target_location()
            ));
        }
        let units = (read_len as usize) / 2;
        buf.truncate(units);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        let text = String::from_utf16(&buf).map_err(|_| {
            format!(
                "existing {} contains invalid UTF-16 data",
                self.target_location()
            )
        })?;
        Ok(Some(text))
    }

    fn write_entry(&self, content: &str) -> OpsResult<()> {
        let subkey = wide(&self.run_subkey);
        let value = wide(&self.value_name);
        let data = wide(content);
        let byte_len = u32::try_from(data.len().saturating_mul(2))
            .map_err(|_| "registry entry exceeds maximum byte length".to_owned())?;
        if byte_len > MAX_REG_VALUE_BYTES {
            return Err("registry entry exceeds maximum supported size".to_owned());
        }
        let mut raw_key: HKEY = null_mut();
        // SAFETY: subkey is NUL-terminated; raw_key receives an owned handle on ERROR_SUCCESS.
        let create_status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut raw_key,
                null_mut(),
            )
        };
        if create_status != ERROR_SUCCESS {
            return Err(format!(
                "cannot open {} for writing (Win32 error {create_status})",
                self.target_location()
            ));
        }
        let key = HkeyGuard(raw_key);
        // SAFETY: data is NUL-terminated UTF-16 with exact byte length byte_len.
        let set_status = unsafe {
            RegSetValueExW(
                key.0,
                value.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast::<u8>(),
                byte_len,
            )
        };
        if set_status != ERROR_SUCCESS {
            return Err(format!(
                "cannot write {} (Win32 error {set_status})",
                self.target_location()
            ));
        }
        Ok(())
    }

    fn delete_entry(&self) -> OpsResult<()> {
        let subkey = wide(&self.run_subkey);
        let value = wide(&self.value_name);
        let mut raw_key: HKEY = null_mut();
        // SAFETY: subkey is NUL-terminated.
        let open_status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut raw_key,
            )
        };
        if open_status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_status != ERROR_SUCCESS {
            return Err(format!(
                "cannot open {} for deletion (Win32 error {open_status})",
                self.target_location()
            ));
        }
        let key = HkeyGuard(raw_key);
        // SAFETY: key is live and value is NUL-terminated.
        let del_status = unsafe { RegDeleteValueW(key.0, value.as_ptr()) };
        if del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!(
                "cannot delete {} (Win32 error {del_status})",
                self.target_location()
            ))
        }
    }

    fn approval_state(&self) -> OpsResult<OsApprovalState> {
        let subkey = wide(&self.approved_subkey);
        let value = wide(&self.value_name);
        let mut raw_key: HKEY = null_mut();
        // SAFETY: strictly read-only inspection of StartupApproved\Run.
        let open_status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_READ,
                &mut raw_key,
            )
        };
        if open_status == ERROR_FILE_NOT_FOUND {
            return Ok(OsApprovalState::Enabled);
        }
        if open_status != ERROR_SUCCESS {
            return Ok(OsApprovalState::Unknown);
        }
        let key = HkeyGuard(raw_key);

        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        // SAFETY: probing StartupApproved value metadata.
        let probe_status = unsafe {
            RegQueryValueExW(
                key.0,
                value.as_ptr(),
                null_mut(),
                &mut reg_type,
                null_mut(),
                &mut byte_len,
            )
        };
        if probe_status == ERROR_FILE_NOT_FOUND {
            return Ok(OsApprovalState::Enabled);
        }
        if probe_status != ERROR_SUCCESS || byte_len == 0 || byte_len > 256 {
            return Ok(OsApprovalState::Unknown);
        }
        let mut buf = vec![0u8; byte_len as usize];
        let mut read_len = byte_len;
        // SAFETY: reading StartupApproved binary bytes into exact-sized buffer.
        let read_status = unsafe {
            RegQueryValueExW(
                key.0,
                value.as_ptr(),
                null_mut(),
                &mut reg_type,
                buf.as_mut_ptr(),
                &mut read_len,
            )
        };
        if read_status != ERROR_SUCCESS {
            return Ok(OsApprovalState::Unknown);
        }
        buf.truncate(read_len as usize);
        Ok(parse_startup_approved_bytes(reg_type, &buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autostart::{
        Action, AutostartStatusKind, Options, commit_with_backend, prepare_with_backend,
    };
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };
    use windows_sys::Win32::System::Registry::{REG_DWORD, RegDeleteTreeW};

    struct IsolatedRegRoot {
        root_subkey: String,
        backend: WindowsAutostartBackend,
        scratch_dir: PathBuf,
    }

    impl IsolatedRegRoot {
        fn new(tag: &str) -> Self {
            let uniq = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let pid = std::process::id();
            let root_subkey = format!("Software\\ModelRelay\\TestAutostart\\{tag}-{pid}-{uniq}");
            let run_subkey = format!("{root_subkey}\\Run");
            let approved_subkey = format!("{root_subkey}\\StartupApproved");
            let scratch_dir =
                std::env::temp_dir().join(format!("modelrelay-autostart-win-{tag}-{pid}-{uniq}"));
            fs::create_dir_all(&scratch_dir).unwrap();
            fs::write(scratch_dir.join("modelrelay-tray.exe"), b"stub-tray-binary").unwrap();
            Self {
                root_subkey,
                backend: WindowsAutostartBackend::with_subkeys(
                    run_subkey,
                    approved_subkey,
                    "ModelRelay",
                ),
                scratch_dir,
            }
        }

        fn write_raw(&self, subkey: &str, reg_type: u32, bytes: &[u8]) {
            let sk = wide(subkey);
            let val = wide(&self.backend.value_name);
            let mut raw_key: HKEY = null_mut();
            unsafe {
                assert_eq!(
                    RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        sk.as_ptr(),
                        0,
                        null(),
                        REG_OPTION_NON_VOLATILE,
                        KEY_SET_VALUE,
                        null(),
                        &mut raw_key,
                        null_mut(),
                    ),
                    ERROR_SUCCESS
                );
                let guard = HkeyGuard(raw_key);
                assert_eq!(
                    RegSetValueExW(
                        guard.0,
                        val.as_ptr(),
                        0,
                        reg_type,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                    ),
                    ERROR_SUCCESS
                );
            }
        }
    }

    impl Drop for IsolatedRegRoot {
        fn drop(&mut self) {
            let sk = wide(&self.root_subkey);
            // SAFETY: deletes only our unique test scratch subtree under Software\ModelRelay\TestAutostart.
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, sk.as_ptr());
            }
            let _ = fs::remove_dir_all(&self.scratch_dir);
        }
    }

    #[test]
    fn isolated_registry_roundtrip_and_startup_approved_detection() {
        let iso = IsolatedRegRoot::new("roundtrip");
        assert_eq!(iso.backend.read_entry().unwrap(), None);
        assert_eq!(
            iso.backend.approval_state().unwrap(),
            OsApprovalState::Enabled
        );

        let opts = Options {
            start_relay: false,
            port: None,
            delay_secs: 0,
            installation_dir: Some(iso.scratch_dir.clone()),
            companion_exe: Some(iso.scratch_dir.join("modelrelay-tray.exe")),
        };

        // Install into isolated HKCU scratch key
        let prep = prepare_with_backend(&iso.backend, Action::Install, &opts).unwrap();
        assert_eq!(prep.preview.status, AutostartStatusKind::NotInstalled);
        assert!(
            prep.preview
                .proposed_entry
                .as_deref()
                .unwrap()
                .ends_with("modelrelay-tray.exe\" --login")
        );
        let committed = commit_with_backend(&iso.backend, prep).unwrap();
        assert_eq!(committed.transaction, 1);
        assert_eq!(committed.status, AutostartStatusKind::Installed);

        // Status reflects live Windows StartupApproved disabled blob (read-only)
        let disabled_blob = [0x03u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        iso.write_raw(&iso.backend.approved_subkey, REG_BINARY, &disabled_blob);
        let st = prepare_with_backend(&iso.backend, Action::Status, &opts).unwrap();
        assert_eq!(st.preview.status, AutostartStatusKind::Installed);
        assert_eq!(st.preview.approval, OsApprovalState::DisabledByOs);

        // Enabled blob (0x02) restores Enabled
        let enabled_blob = [0x02u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        iso.write_raw(&iso.backend.approved_subkey, REG_BINARY, &enabled_blob);
        let st2 = prepare_with_backend(&iso.backend, Action::Status, &opts).unwrap();
        assert_eq!(st2.preview.approval, OsApprovalState::Enabled);

        // Uninstall deletes Run value and leaves StartupApproved untouched
        let prep_un = prepare_with_backend(&iso.backend, Action::Uninstall, &opts).unwrap();
        let res_un = commit_with_backend(&iso.backend, prep_un).unwrap();
        assert_eq!(res_un.status, AutostartStatusKind::NotInstalled);
        assert_eq!(iso.backend.read_entry().unwrap(), None);

        // Rollback restores Run value
        let prep_rb = prepare_with_backend(&iso.backend, Action::Rollback, &opts).unwrap();
        let res_rb = commit_with_backend(&iso.backend, prep_rb).unwrap();
        assert_eq!(res_rb.status, AutostartStatusKind::Installed);
        assert!(iso.backend.read_entry().unwrap().is_some());
    }

    #[test]
    fn isolated_registry_fails_closed_on_non_string_value_type() {
        let iso = IsolatedRegRoot::new("badtype");
        iso.write_raw(&iso.backend.run_subkey, REG_DWORD, &1u32.to_le_bytes());
        let err = iso.backend.read_entry().unwrap_err();
        assert!(err.contains("unsupported registry type"), "err={err}");
    }
}
