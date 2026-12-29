use super::*;
#[cfg(windows)]
use std::{fs::OpenOptions, io::Read, os::windows::fs::OpenOptionsExt, ptr::null};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCP_STATE_TIME_WAIT, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL,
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
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub verify: crate::DesktopVerifyMode,
    #[serde(default)]
    launch_args: Vec<String>,
    #[serde(default, deserialize_with = "present")]
    close: Option<Close>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Close {
    #[serde(default, deserialize_with = "present")]
    window_class: Option<String>,
    #[serde(default, deserialize_with = "present")]
    service: Option<Service>,
    probe_image: PathBuf,
    #[serde(default)]
    probe_sha256: String,
    probe_args: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    status_args: Vec<String>,
    start_args: Vec<String>,
    #[serde(default, deserialize_with = "present")]
    stop_args: Option<Vec<String>>,
}

#[cfg(windows)]
fn invalid_command(args: &[String]) -> bool {
    args.is_empty()
        || args.len() > 32
        || args
            .iter()
            .any(|a| a.trim().is_empty() || a.len() > 256 || a.chars().any(char::is_control))
}

#[cfg(windows)]
pub(crate) struct DesktopRun {
    handle: OwnedHandle,
    id: String,
    pid: u32,
    port: u16,
    launched: bool,
    desktop: Desktop,
    _pins: (File, Option<File>),
}

#[cfg(not(windows))]
pub(crate) struct DesktopRun;

// Omission preserves existing packages. Explicit null is invalid.
pub(super) fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl Desktop {
    pub fn policy(&self) -> String {
        let close: String = match &self.close {
            None => "Leave open after Stop.".into(),
            Some(c) if c.service.is_some() => {
                let v = c.service.as_ref().unwrap();
                let pin_label = if self.verify == crate::DesktopVerifyMode::Authenticode {
                    "Authenticode".to_owned()
                } else {
                    format!("SHA-256 {}", c.probe_sha256)
                };
                format!(
                    "Controller {} {pin_label} status {:?} start {:?} idle probe {:?}. {} Attached listeners stay open. The runtime stays open. Exclusive use required because another client or runtime could race the final checks.",
                    c.probe_image.display(),
                    v.status_args,
                    v.start_args,
                    c.probe_args,
                    v.stop_args.as_ref().map_or_else(
                        || "Leave listener open.".to_string(),
                        |a| format!(
                            "Stop only a listener started by this run after idle checks with {a:?}."
                        )
                    )
                )
            }
            Some(c) => {
                let pin_label = if self.verify == crate::DesktopVerifyMode::Authenticode {
                    "Authenticode".to_owned()
                } else {
                    format!("SHA-256 {}", c.probe_sha256)
                };
                format!(
                    "Stop and Restart request graceful close only for a desktop launched by this run after idle checks. Attached desktops stay open. Window class {:?}\nProbe {} {pin_label} args {:?}",
                    c.window_class.as_deref().unwrap_or_default(),
                    c.probe_image.display(),
                    c.probe_args
                )
            }
        };
        if self.launch_args.is_empty() {
            close
        } else {
            format!(
                "Cold launch only: {}. The desktop may start in the background without a window. Existing sessions receive no flags. {close}",
                self.launch_args.join(" ")
            )
        }
    }

    pub(super) fn service(&self) -> bool {
        self.close.as_ref().is_some_and(|c| c.service.is_some())
    }
}

#[cfg(not(windows))]
impl Desktop {
    pub fn pin(&self) -> Result<(File, Option<File>)> {
        Err(Error::Unsupported)
    }

    pub async fn ensure(self, _port: u16, _recovery: bool) -> Result<DesktopRun> {
        Err(Error::Unsupported)
    }
}

#[cfg(not(windows))]
impl DesktopRun {
    pub fn eligible(&self) -> bool {
        false
    }

    pub fn close(self, _control: tokio::task::AbortHandle) -> Result<()> {
        Err(Error::Unsupported)
    }

    pub(in crate::live) fn verify_listener(&self) -> Result<()> {
        Err(Error::Unsupported)
    }

    pub(in crate::live) async fn verify_empty(&self) -> Result<()> {
        Err(Error::Unsupported)
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;

    impl Desktop {
        pub fn pin(&self) -> Result<(File, Option<File>)> {
            // Each flag is one unquoted Windows argument. Never accept values.
            if self.launch_args.len() > 8
                || self.launch_args.iter().any(|arg| {
                    arg.len() > 64
                        || !arg.strip_prefix("--").is_some_and(|name| {
                            name.starts_with(|c: char| c.is_ascii_alphabetic())
                                && name.split('-').all(|part| {
                                    !part.is_empty()
                                        && part.bytes().all(|b| b.is_ascii_alphanumeric())
                                })
                        })
                })
            {
                return Err(Error::Config);
            }
            let probe = if let Some(c) = &self.close {
                if (c.service.is_none() && c.window_class.is_none())
                    || c.window_class.as_ref().is_some_and(|w| {
                        w.is_empty()
                            || w.encode_utf16().count() > 255
                            || w.chars().any(char::is_control)
                    })
                    || c.service.as_ref().is_some_and(|v| {
                        invalid_command(&v.status_args)
                            || invalid_command(&v.start_args)
                            || v.stop_args.as_ref().is_some_and(|a| invalid_command(a))
                            || invalid_command(&c.probe_args)
                    })
                    || c.probe_args.iter().any(|a| a.chars().any(char::is_control))
                {
                    return Err(Error::Config);
                }
                Some(
                    Desktop {
                        image: c.probe_image.clone(),
                        sha256: c.probe_sha256.clone(),
                        verify: self.verify,
                        launch_args: Vec::new(),
                        close: None,
                    }
                    .pin_image()?,
                )
            } else {
                None
            };
            Ok((self.pin_image()?, probe))
        }
        fn pin_image(&self) -> Result<File> {
            let path = &self.image;
            let s = path.to_str().ok_or(Error::Path)?;
            let valid_sha = self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'));
            if !path.is_absolute()
                || !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
                || s[2..].contains(':')
                || s.chars().any(char::is_control)
                || !s.to_ascii_lowercase().ends_with(".exe")
                || (self.verify == crate::DesktopVerifyMode::Sha256 && !valid_sha)
                || (self.verify == crate::DesktopVerifyMode::Authenticode
                    && !self.sha256.is_empty()
                    && !valid_sha)
            {
                return Err(Error::Config);
            }
            let canonical = path.canonicalize().map_err(|_| Error::Path)?;
            if canonical.to_str().and_then(|v| v.strip_prefix(r"\\?\")) != Some(s) {
                return Err(Error::Path);
            }
            let mut file = OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&canonical)
                .map_err(|_| Error::File)?;
            let meta = file.metadata().map_err(|_| Error::File)?;
            if !meta.is_file() || meta.len() == 0 || meta.len() > crate::MAX_EXECUTABLE_BYTES {
                return Err(Error::File);
            }
            match self.verify {
                crate::DesktopVerifyMode::Sha256 => {
                    if crate::config::sha256_file(&mut file, crate::MAX_EXECUTABLE_BYTES)?
                        != self.sha256
                    {
                        return Err(Error::Integrity);
                    }
                }
                crate::DesktopVerifyMode::Authenticode => {
                    crate::config::verify_authenticode_handle(&canonical, &file)?;
                }
            }
            Ok(file)
        }

        pub async fn ensure(self, port: u16, recovery: bool) -> Result<DesktopRun> {
            let pins = self.pin()?;
            if self.close.as_ref().is_some_and(|c| c.service.is_some()) {
                return self.ensure_service(port, pins, recovery).await;
            }
            let pid = match listener(port)? {
                Some(pid) => Some(pid),
                None => self.running()?,
            };
            let launched = pid.is_none();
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
                            || unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) }
                                != WAIT_TIMEOUT
                        {
                            return Err(Error::Unverified);
                        }
                        return Ok(DesktopRun {
                            handle,
                            id,
                            pid,
                            port,
                            launched,
                            desktop: self,
                            _pins: pins,
                        });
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
                        && self.close.as_ref().is_none_or(|c| c.service.is_none())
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
            let mut command = format!("\"{}\"", self.image.display());
            for flag in &self.launch_args {
                command.push(' ');
                command.push_str(flag);
            }
            let mut command = command.encode_utf16().chain([0]).collect::<Vec<_>>();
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
        tcp(port, false)
    }
    fn tcp(port: u16, idle: bool) -> Result<Option<u32>> {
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
                TCP_TABLE_OWNER_PID_ALL,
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
            if u16::from_be(row.dwLocalPort as u16) != port {
                continue;
            }
            if row.dwState != MIB_TCP_STATE_LISTEN as u32 {
                if idle && row.dwState != MIB_TCP_STATE_TIME_WAIT as u32 {
                    return Err(Error::Busy);
                }
                continue;
            }
            if row.dwLocalAddr.to_ne_bytes() != [127, 0, 0, 1]
                || row.dwOwningPid == 0
                || found.replace(row.dwOwningPid).is_some()
            {
                return Err(Error::Unverified);
            }
        }
        Ok(found)
    }
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, WAIT_OBJECT_0},
        UI::WindowsAndMessaging::*,
    };

    impl Close {
        fn probe(&self) -> Result<()> {
            let bytes = self.command(&self.probe_args)?;
            if !serde_json::from_slice::<Vec<serde_json::Value>>(&bytes)
                .is_ok_and(|items| items.is_empty())
            {
                return Err(Error::Unverified);
            }
            Ok(())
        }
        fn status(&self, v: &Service) -> Result<u32> {
            #[derive(Deserialize)]
            struct Status {
                status: String,
                pid: u32,
            }
            let state: Status = serde_json::from_slice(&self.command(&v.status_args)?)
                .map_err(|_| Error::Unverified)?;
            if state.status != "running" || state.pid == 0 {
                return Err(Error::Unverified);
            }
            Ok(state.pid)
        }
        fn command(&self, args: &[String]) -> Result<Vec<u8>> {
            use std::{
                os::windows::process::CommandExt,
                process::{Command, Stdio},
                sync::mpsc,
            };
            let mut child = Command::new(&self.probe_image)
                .args(args)
                .current_dir(self.probe_image.parent().ok_or(Error::Path)?)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|_| Error::Launch)?;
            let out = child.stdout.take().ok_or(Error::Disconnected)?;
            let (tx, rx) = mpsc::channel();
            // A descendant may inherit stdout. Never block shutdown waiting for EOF.
            std::thread::Builder::new()
                .spawn(move || {
                    let mut bytes = Vec::new();
                    let bounded =
                        out.take(4097).read_to_end(&mut bytes).is_ok() && bytes.len() <= 4096;
                    let _ = tx.send(bounded.then_some(bytes));
                })
                .map_err(|_| Error::Launch)?;
            let limit = Duration::from_secs(5);
            let start = std::time::Instant::now();
            let bytes = rx
                .recv_timeout(limit)
                .map_err(|_| Error::Timeout)?
                .ok_or(Error::Unverified)?;
            while start.elapsed() < limit {
                if let Some(status) = child.try_wait().map_err(|_| Error::Unverified)? {
                    return status.success().then_some(bytes).ok_or(Error::Unverified);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(Error::Timeout)
        }
    }

    struct Search<'a> {
        pid: u32,
        class: &'a [u16],
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
        // SAFETY: EnumWindows calls synchronously with the live Search pointer.
        unsafe {
            let search = &mut *(param as *mut Search<'_>);
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, &mut pid) == 0 {
                return 0;
            }
            if search.pid == pid {
                let mut class = [0u16; 257];
                let n = GetClassNameW(hwnd, class.as_mut_ptr(), 257);
                if n <= 0
                    || (&class[..n as usize] == search.class
                        && search.found.replace(hwnd).is_some())
                {
                    return 0;
                }
            }
        }
        1
    }
    impl DesktopRun {
        pub fn eligible(&self) -> bool {
            self.launched
                && self
                    .desktop
                    .close
                    .as_ref()
                    .is_some_and(|c| c.service.as_ref().is_none_or(|v| v.stop_args.is_some()))
        }
        fn window(&self, c: &Close) -> Result<HWND> {
            let class = c
                .window_class
                .as_ref()
                .ok_or(Error::Config)?
                .encode_utf16()
                .collect::<Vec<_>>();
            let mut search = Search {
                pid: self.pid,
                class: &class,
                found: None,
            };
            // SAFETY: retained generation handle and synchronous callback. Include hidden windows.
            unsafe {
                if WaitForSingleObject(self.handle.as_raw_handle(), 0) != WAIT_TIMEOUT
                    || crate::control::verified_process(self.pid, &self.desktop.image)?.1 != self.id
                    || tcp(self.port, true)? != Some(self.pid)
                    || EnumWindows(Some(visit), std::ptr::addr_of_mut!(search) as LPARAM) == 0
                {
                    return Err(Error::Unverified);
                }
            }
            search.found.ok_or(Error::Unverified)
        }
        pub fn close(self, control: tokio::task::AbortHandle) -> Result<()> {
            if !self.eligible() {
                return Ok(());
            }
            let c = self.desktop.close.as_ref().ok_or(Error::Config)?;
            if let Some(v) = &c.service {
                return self.stop_service(c, v, control);
            }
            let hwnd = self.window(c)?;
            c.probe()?;
            std::thread::sleep(Duration::from_millis(300));
            if self.window(c)? != hwnd {
                return Err(Error::Unverified);
            }
            c.probe()?;
            if self.window(c)? != hwnd || control.is_finished() || crate::control::interrupted() {
                return Err(Error::Unverified);
            }
            let mut pid = 0;
            // SAFETY: recheck HWND ownership immediately before the one asynchronous request.
            unsafe {
                if GetWindowThreadProcessId(hwnd, &mut pid) == 0
                    || pid != self.pid
                    || PostMessageW(hwnd, WM_CLOSE, 0, 0) == 0
                    || WaitForSingleObject(self.handle.as_raw_handle(), 10000) != WAIT_OBJECT_0
                    || listener(self.port)?.is_some()
                {
                    return Err(Error::Unverified);
                }
            }
            Ok(())
        }
    }

    impl Desktop {
        async fn ensure_service(
            self,
            port: u16,
            pins: (File, Option<File>),
            recovery: bool,
        ) -> Result<DesktopRun> {
            let c = self.close.as_ref().ok_or(Error::Config)?;
            let v = c.service.as_ref().ok_or(Error::Config)?;
            let initial = listener(port)?;
            let cold = initial.is_none() && self.running()?.is_none();
            if recovery && !cold {
                super::event("recovery_requires_service_reset");
                return Err(Error::Blocked);
            }
            let (handle, id, pid) = if cold {
                if listener(port)?.is_some() || self.running()?.is_some() {
                    return Err(Error::Busy);
                }
                let (handle, pid) = self.launch()?;
                let id = generation(handle.as_raw_handle(), pid)?;
                (handle, id, pid)
            } else {
                let pid = c.status(v)?;
                if initial.is_some_and(|p| p != pid) {
                    return Err(Error::Unverified);
                }
                let (handle, id) = crate::control::verified_process(pid, &self.image)?;
                (handle, id, pid)
            };
            let mut run = DesktopRun {
                handle,
                id,
                pid,
                port,
                launched: false,
                desktop: self,
                _pins: pins,
            };
            let c = run.desktop.close.as_ref().ok_or(Error::Config)?;
            let v = c.service.as_ref().ok_or(Error::Config)?;
            let start = std::time::Instant::now();
            let mut ready = !cold;
            loop {
                if start.elapsed() >= Duration::from_secs(20) {
                    return Err(Error::Timeout);
                }
                run.verify_runtime()?;
                let owner = listener(port)?;
                if owner.is_some_and(|p| p != pid) || (initial.is_some() && owner.is_none()) {
                    return Err(Error::Unverified);
                }
                if !ready || owner.is_some() {
                    match c.status(v) {
                        Ok(p) if p == pid => ready = true,
                        Err(_) if !ready => {}
                        _ => return Err(Error::Unverified),
                    }
                }
                if ready && owner.is_some() {
                    run.verify_runtime()?;
                    if listener(port)? != Some(pid) {
                        return Err(Error::Unverified);
                    }
                    // A listener restored by the exact process we launched also belongs to this run.
                    run.launched |= cold;
                    return Ok(run);
                }
                // Give a cold runtime time to restore its own listener.
                if ready && !run.launched && (!cold || start.elapsed() >= Duration::from_secs(3)) {
                    if c.status(v)? != pid {
                        return Err(Error::Unverified);
                    }
                    run.verify_runtime()?;
                    let current = listener(port)?;
                    if current.is_some_and(|p| p != pid) {
                        return Err(Error::Unverified);
                    }
                    if current.is_none() {
                        if crate::control::interrupted() {
                            return Err(Error::Unverified);
                        }
                        c.command(&v.start_args)?;
                        run.launched = true;
                        if c.status(v)? != pid {
                            return Err(Error::Unverified);
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }

    impl DesktopRun {
        pub(in crate::live) fn verify_listener(&self) -> Result<()> {
            self.verify_runtime()?;
            if listener(self.port)? != Some(self.pid) {
                return Err(Error::Unverified);
            }
            Ok(())
        }
        pub(in crate::live) async fn verify_empty(&self) -> Result<()> {
            let c = self.desktop.close.as_ref().ok_or(Error::Config)?;
            let v = c.service.as_ref().ok_or(Error::Config)?;
            for _ in 0..2 {
                self.verify_listener()?;
                if tcp(self.port, true)? != Some(self.pid) || c.status(v)? != self.pid {
                    return Err(Error::Unverified);
                }
                c.probe()?;
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            self.verify_listener()
        }
        fn verify_runtime(&self) -> Result<()> {
            // SAFETY: the retained process handle belongs to this run.
            if crate::control::verified_process(self.pid, &self.desktop.image)?.1 != self.id
                || unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 0) } != WAIT_TIMEOUT
            {
                return Err(Error::Unverified);
            }
            Ok(())
        }
        fn stop_service(
            &self,
            c: &Close,
            v: &Service,
            control: tokio::task::AbortHandle,
        ) -> Result<()> {
            let check = || {
                self.verify_runtime()?;
                if tcp(self.port, true)? != Some(self.pid)
                    || control.is_finished()
                    || crate::control::interrupted()
                {
                    return Err(Error::Unverified);
                }
                Ok(())
            };
            check()?;
            c.probe()?;
            std::thread::sleep(Duration::from_millis(300));
            check()?;
            c.probe()?;
            if c.status(v)? != self.pid {
                return Err(Error::Unverified);
            }
            check()?;
            c.command(v.stop_args.as_ref().ok_or(Error::Config)?)?;
            for _ in 0..50 {
                self.verify_runtime()?;
                match tcp(self.port, true)? {
                    None => return Ok(()),
                    Some(pid) if pid == self.pid => std::thread::sleep(Duration::from_millis(100)),
                    _ => return Err(Error::Unverified),
                }
            }
            Err(Error::Timeout)
        }
    }
} // mod win_impl
