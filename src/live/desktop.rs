use super::*;
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, ptr::null};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::AF_INET,
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Desktop {
    pub image: PathBuf,
    pub sha256: String,
}

// Omission preserves existing packages. Explicit null is invalid.
pub(super) fn present<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Desktop>, D::Error> {
    Desktop::deserialize(d).map(Some)
}

impl Desktop {
    pub fn pin(&self) -> Result<File> {
        let path = &self.image;
        let s = path.to_str().ok_or(Error::Path)?;
        if !path.is_absolute()
            || !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
            || s[2..].contains(':')
            || s.chars().any(char::is_control)
            || !s.to_ascii_lowercase().ends_with(".exe")
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return Err(Error::Config);
        }
        let canonical = path.canonicalize().map_err(|_| Error::Path)?;
        if canonical.to_str().and_then(|v| v.strip_prefix(r"\\?\")) != Some(s) {
            return Err(Error::Path);
        }
        let file = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&canonical)
            .map_err(|_| Error::File)?;
        let meta = file.metadata().map_err(|_| Error::File)?;
        const LIMIT: u64 = 256 * 1024 * 1024;
        if !meta.is_file() || meta.len() == 0 || meta.len() > LIMIT {
            return Err(Error::File);
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        (&file)
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::File)?;
        if bytes.len() as u64 != meta.len() || crate::config::sha256(&bytes)? != self.sha256 {
            return Err(Error::Integrity);
        }
        Ok(file)
    }

    pub async fn ensure(&self, port: u16) -> Result<OwnedHandle> {
        let pid = match listener(port)? {
            Some(pid) => Some(pid),
            None => self.running()?,
        };
        let (handle, id, pid) = if let Some(pid) = pid {
            let (handle, id) = crate::control::verified_process(pid, &self.image)?;
            (handle, id, pid)
        } else {
            if listener(port)?.is_some() {
                return Err(Error::Busy);
            }
            let (handle, pid) = self.launch()?;
            let id = generation(handle.as_raw_handle(), pid)?;
            (handle, id, pid)
        };
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                // SAFETY: retained process handle pins this generation throughout polling.
                if unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } != WAIT_TIMEOUT {
                    return Err(Error::Launch);
                }
                if let Some(owner) = listener(port)? {
                    if owner != pid
                        || crate::control::verified_process(owner, &self.image)?.1 != id
                        || listener(port)? != Some(pid)
                        || unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } != WAIT_TIMEOUT
                    {
                        return Err(Error::Unverified);
                    }
                    return Ok(handle);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    fn running(&self) -> Result<Option<u32>> {
        let name = self
            .image
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or(Error::Path)?;
        let mut found = None;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: snapshot is owned through enumeration and entry is sized for the W API.
        unsafe {
            let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if raw == INVALID_HANDLE_VALUE {
                return Err(Error::Unverified);
            }
            let _snapshot = OwnedHandle::from_raw_handle(raw);
            if Process32FirstW(raw, &mut entry) == 0 {
                return Err(Error::Unverified);
            }
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .ok_or(Error::Unverified)?;
                if String::from_utf16(&entry.szExeFile[..end])
                    .map_err(|_| Error::Unverified)?
                    .to_lowercase()
                    == name.to_lowercase()
                    && found.replace(entry.th32ProcessID).is_some()
                {
                    return Err(Error::Busy);
                }
                if Process32NextW(raw, &mut entry) == 0 {
                    if GetLastError() != ERROR_NO_MORE_FILES {
                        return Err(Error::Unverified);
                    }
                    return Ok(found);
                }
            }
        }
    }

    fn launch(&self) -> Result<(OwnedHandle, u32)> {
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let image = wide(&self.image);
        let cwd = wide(self.image.parent().ok_or(Error::Path)?);
        let mut command = format!("\"{}\"\0", self.image.display())
            .encode_utf16()
            .collect::<Vec<_>>();
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            dwFlags: windows_sys::Win32::System::Threading::STARTF_USESTDHANDLES,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: terminated strings, writable command, null stdio, no inherited handles.
        unsafe {
            if CreateProcessW(
                image.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NO_WINDOW,
                null(),
                cwd.as_ptr(),
                &startup,
                &mut info,
            ) == 0
            {
                return Err(Error::Launch);
            }
            drop(OwnedHandle::from_raw_handle(info.hThread));
            Ok((
                OwnedHandle::from_raw_handle(info.hProcess),
                info.dwProcessId,
            ))
        }
    }
}

fn listener(port: u16) -> Result<Option<u32>> {
    // A DWORD count followed by DWORD-aligned owner rows. Fail on overflow or API error.
    let mut table = vec![0u32; 256 * 1024];
    let mut size = (table.len() * 4) as u32;
    // SAFETY: the supplied byte count covers exactly the allocated buffer.
    if unsafe {
        GetExtendedTcpTable(
            table.as_mut_ptr().cast(),
            &mut size,
            0,
            AF_INET.into(),
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    } != 0
    {
        return Err(Error::Unverified);
    }
    let count = table[0] as usize;
    if count > (table.len() - 1) * 4 / size_of::<MIB_TCPROW_OWNER_PID>() {
        return Err(Error::Unverified);
    }
    // SAFETY: checked row count and alignment above. All fields are DWORDs.
    let rows = unsafe {
        std::slice::from_raw_parts(table[1..].as_ptr().cast::<MIB_TCPROW_OWNER_PID>(), count)
    };
    let mut found = None;
    for row in rows {
        if u16::from_be(row.dwLocalPort as u16) == port
            && (row.dwLocalAddr.to_ne_bytes() != [127, 0, 0, 1]
                || row.dwOwningPid == 0
                || found.replace(row.dwOwningPid).is_some())
        {
            return Err(Error::Unverified);
        }
    }
    Ok(found)
}
