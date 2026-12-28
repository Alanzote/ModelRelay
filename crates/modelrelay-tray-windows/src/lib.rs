//! Windows platform implementation of `modelrelay-tray-platform`.
//!
//! Hosts the hidden Win32 `Shell_NotifyIconW` (`NOTIFYICON_VERSION_4`) message window
//! on a dedicated background thread, computes DPI/monitor-aware popover anchors,
//! enforces `Local\ModelRelay.Tray` single-instance ownership with existing-window
//! focus wake, and recovers cleanly on `TaskbarCreated`.
use modelrelay_core::{Error, Result};
use modelrelay_tray_platform::{
    AnchorRect, FilePicker, HostLifetime, IndependentHostOutcome, MonitorWorkArea, OsTheme,
    PlatformTray, SingleInstance, SingleInstanceOutcome, TrayAnchor, TrayEvent, TrayIconState,
};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
};

pub const TRAY_WINDOW_CLASS: &str = "ModelRelay.Tray.Window";
pub const TRAY_WINDOW_TITLE: &str = "ModelRelay";
pub const SINGLE_INSTANCE_MUTEX: &str = "Local\\ModelRelay.Tray";
pub const FOCUS_MESSAGE_NAME: &str = "ModelRelay.Tray.Focus";

/// Cross-platform native file picker backed by `rfd`.
#[derive(Default)]
pub struct RfdFilePicker;

impl FilePicker for RfdFilePicker {
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    fn pick_file(&self, title: &str, filter_name: &str, extensions: &[&str]) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter_name, extensions)
            .pick_file()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::{
        os::windows::io::{FromRawHandle, OwnedHandle},
        ptr::{null, null_mut},
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicU32, Ordering},
        },
        thread::{self, JoinHandle},
    };
    use windows_sys::Win32::{
        Foundation::*,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::{CreateMutexW, GetCurrentProcessId},
        },
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
                NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    };

    const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    const WM_TRAY_UPDATE: u32 = WM_APP + 2;
    const WM_TRAY_SHUTDOWN: u32 = WM_APP + 3;
    const ICON_ID: u32 = 1;
    const MAX_TIP_UTF16: usize = 127;

    struct SharedTrayState {
        icon: TrayIconState,
        tooltip: String,
        events: mpsc::Sender<TrayEvent>,
        wake: Arc<dyn Fn() + Send + Sync>,
    }

    static TASKBAR_MSG: AtomicU32 = AtomicU32::new(0);
    static FOCUS_MSG: AtomicU32 = AtomicU32::new(0);
    static LAST_DBLCLK_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static SHARED: OnceLock<Mutex<Option<SharedTrayState>>> = OnceLock::new();

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn emit_event(ev: TrayEvent) {
        let target = SHARED.get().and_then(|lock| {
            let guard = lock.lock().ok()?;
            let state = guard.as_ref()?;
            Some((state.events.clone(), state.wake.clone()))
        });
        if let Some((tx, wake)) = target {
            let _ = tx.send(ev);
            wake();
        }
    }

    fn fallback_icon(state: TrayIconState) -> HICON {
        let bytes: &[u8] = match state {
            TrayIconState::Running => include_bytes!("../../../resources/windows/modelrelay.ico"),
            TrayIconState::Busy => include_bytes!("../../../resources/windows/busy.ico"),
            TrayIconState::Pending => include_bytes!("../../../resources/windows/pending.ico"),
            TrayIconState::Error => include_bytes!("../../../resources/windows/error.ico"),
            TrayIconState::Stopped => include_bytes!("../../../resources/windows/stopped.ico"),
        };
        let size = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
        let offset = u32::from_le_bytes(bytes[18..22].try_into().unwrap()) as usize;
        let dib = &bytes[offset..offset + size as usize];
        unsafe {
            CreateIconFromResourceEx(
                dib.as_ptr(),
                size,
                1,
                0x30000,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            )
        }
    }

    fn apply_notify_icon(hwnd: HWND, op: u32, icon_state: TrayIconState, tooltip: &str) -> bool {
        unsafe {
            #[cfg(not(target_env = "msvc"))]
            let icon = fallback_icon(icon_state);
            #[cfg(target_env = "msvc")]
            let icon = {
                let res = LoadImageW(
                    GetModuleHandleW(null()),
                    icon_state as u16 as usize as *const u16,
                    IMAGE_ICON,
                    GetSystemMetrics(SM_CXSMICON),
                    GetSystemMetrics(SM_CYSMICON),
                    0,
                ) as HICON;
                if res.is_null() {
                    fallback_icon(icon_state)
                } else {
                    res
                }
            };
            if icon.is_null() {
                return false;
            }
            let mut data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: ICON_ID,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: icon,
                ..Default::default()
            };
            let tip_units: Vec<u16> = tooltip.encode_utf16().take(MAX_TIP_UTF16).collect();
            for (slot, unit) in data.szTip.iter_mut().zip(tip_units) {
                *slot = unit;
            }
            let mut ok = Shell_NotifyIconW(op, &data) != 0;
            if ok && op == NIM_ADD {
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                ok = Shell_NotifyIconW(NIM_SETVERSION, &data) != 0;
            }
            DestroyIcon(icon);
            ok
        }
    }

    fn query_anchor(hwnd: HWND, wparam: WPARAM) -> TrayAnchor {
        unsafe {
            let ident = NOTIFYICONIDENTIFIER {
                cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: ICON_ID,
                ..Default::default()
            };
            let mut rect = RECT::default();
            let got_rect = Shell_NotifyIconGetRect(&ident, &mut rect) == 0
                && rect.right > rect.left
                && rect.bottom > rect.top;

            let (ax, ay, aw, ah, probe_pt) = if got_rect {
                let cx = (rect.left + rect.right) / 2;
                let cy = (rect.top + rect.bottom) / 2;
                (
                    rect.left as f32,
                    rect.top as f32,
                    (rect.right - rect.left) as f32,
                    (rect.bottom - rect.top) as f32,
                    POINT { x: cx, y: cy },
                )
            } else {
                let mut pt = POINT {
                    x: (wparam & 0xFFFF) as u16 as i16 as i32,
                    y: ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32,
                };
                if pt.x == -1 && pt.y == -1 || (pt.x == 0 && pt.y == 0) {
                    GetCursorPos(&mut pt);
                }
                (pt.x as f32, pt.y as f32, 24.0, 24.0, pt)
            };

            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let hmon = MonitorFromPoint(probe_pt, MONITOR_DEFAULTTONEAREST);
            let work = if !hmon.is_null() && GetMonitorInfoW(hmon, &mut mi) != 0 {
                mi.rcWork
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: GetSystemMetrics(SM_CXSCREEN),
                    bottom: GetSystemMetrics(SM_CYSCREEN),
                }
            };
            let dpi = GetDpiForWindow(hwnd);
            let scale_factor = if dpi >= 48 { dpi as f32 / 96.0 } else { 1.0 };

            TrayAnchor {
                rect: AnchorRect {
                    x: ax,
                    y: ay,
                    width: aw,
                    height: ah,
                },
                work_area: MonitorWorkArea {
                    left: work.left as f32,
                    top: work.top as f32,
                    right: work.right as f32,
                    bottom: work.bottom as f32,
                    scale_factor,
                },
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let taskbar = TASKBAR_MSG.load(Ordering::Relaxed);
            if taskbar != 0 && msg == taskbar {
                let snap = SHARED.get().and_then(|lock| {
                    let guard = lock.lock().ok()?;
                    let state = guard.as_ref()?;
                    Some((state.icon, state.tooltip.clone()))
                });
                if let Some((icon, tooltip)) = snap {
                    let _ = apply_notify_icon(hwnd, NIM_ADD, icon, &tooltip);
                }
                emit_event(TrayEvent::TaskbarRestored);
                return 0;
            }
            let focus = FOCUS_MSG.load(Ordering::Relaxed);
            if focus != 0 && msg == focus {
                emit_event(TrayEvent::FocusMainWindow);
                return 0;
            }
            if msg == WM_TRAY_ICON {
                // Under NOTIFYICON_VERSION_4, Windows delivers WM_LBUTTONUP followed immediately
                // by NIN_SELECT (and WM_RBUTTONUP followed by WM_CONTEXTMENU). Handle ONLY the
                // canonical v4 notifications so a single click never double-fires open+close.
                let code = (lparam & 0xFFFF) as u32;
                match code {
                    WM_LBUTTONDBLCLK => {
                        LAST_DBLCLK_MS.store(now_ms(), Ordering::Relaxed);
                        AllowSetForegroundWindow(GetCurrentProcessId());
                        SetForegroundWindow(hwnd);
                        emit_event(TrayEvent::DoubleClick);
                    }
                    NIN_SELECT | NIN_KEYSELECT => {
                        let since_dbl =
                            now_ms().saturating_sub(LAST_DBLCLK_MS.load(Ordering::Relaxed));
                        if since_dbl > 400 {
                            let anchor = query_anchor(hwnd, wparam);
                            AllowSetForegroundWindow(GetCurrentProcessId());
                            SetForegroundWindow(hwnd);
                            emit_event(TrayEvent::LeftClick(anchor));
                        }
                    }
                    WM_CONTEXTMENU => {
                        let anchor = query_anchor(hwnd, wparam);
                        AllowSetForegroundWindow(GetCurrentProcessId());
                        SetForegroundWindow(hwnd);
                        emit_event(TrayEvent::RightClick(anchor));
                    }
                    _ => {}
                }
                return 0;
            }
            if msg == WM_TRAY_UPDATE {
                let snap = SHARED.get().and_then(|lock| {
                    let guard = lock.lock().ok()?;
                    let state = guard.as_ref()?;
                    Some((state.icon, state.tooltip.clone()))
                });
                if let Some((icon, tooltip)) = snap {
                    let _ = apply_notify_icon(hwnd, NIM_MODIFY, icon, &tooltip);
                }
                return 0;
            }
            if msg == WM_TRAY_SHUTDOWN {
                let data = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: ICON_ID,
                    ..Default::default()
                };
                Shell_NotifyIconW(NIM_DELETE, &data);
                DestroyWindow(hwnd);
                PostQuitMessage(0);
                return 0;
            }
            if msg == WM_CLOSE {
                emit_event(TrayEvent::QuitRequested);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    pub struct WindowsSingleInstanceGuard {
        _mutex: OwnedHandle,
    }

    pub struct WindowsSingleInstance;

    impl SingleInstance for WindowsSingleInstance {
        type Guard = WindowsSingleInstanceGuard;

        fn acquire_or_focus_existing() -> Result<(SingleInstanceOutcome, Option<Self::Guard>)> {
            unsafe {
                let mutex = CreateMutexW(null(), 0, wide(SINGLE_INSTANCE_MUTEX).as_ptr());
                if mutex.is_null() {
                    return Err(Error::Launch);
                }
                let exists = GetLastError() == ERROR_ALREADY_EXISTS;
                let guard = OwnedHandle::from_raw_handle(mutex);
                if exists {
                    let focus = RegisterWindowMessageW(wide(FOCUS_MESSAGE_NAME).as_ptr());
                    let existing = FindWindowW(
                        wide(TRAY_WINDOW_CLASS).as_ptr(),
                        wide(TRAY_WINDOW_TITLE).as_ptr(),
                    );
                    if !existing.is_null() && focus != 0 {
                        PostMessageW(existing, focus, 0, 0);
                    }
                    return Ok((SingleInstanceOutcome::FocusedExisting, None));
                }
                Ok((
                    SingleInstanceOutcome::Acquired,
                    Some(WindowsSingleInstanceGuard { _mutex: guard }),
                ))
            }
        }
    }

    pub struct WindowsHostLifetime;

    impl HostLifetime for WindowsHostLifetime {
        fn verify_independent_host() -> Result<()> {
            modelrelay_core::live::verify_independent_host()
        }

        fn ensure_independent_host(relaunch_args: &str) -> Result<IndependentHostOutcome> {
            if modelrelay_core::live::verify_independent_host().is_ok() {
                return Ok(IndependentHostOutcome::AlreadyIndependent);
            }
            modelrelay_core::live::relaunch_self_outside_jobs(relaunch_args)?;
            Ok(IndependentHostOutcome::RelaunchedIndependent)
        }
    }

    pub struct WindowsOsTheme;

    impl OsTheme for WindowsOsTheme {
        fn is_dark_mode() -> bool {
            unsafe {
                let subkey =
                    wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
                let value = wide("AppsUseLightTheme");
                let mut data: u32 = 1;
                let mut size = std::mem::size_of::<u32>() as u32;
                let status = RegGetValueW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_DWORD,
                    null_mut(),
                    (&mut data as *mut u32).cast(),
                    &mut size,
                );
                if status == ERROR_SUCCESS {
                    data == 0
                } else {
                    true
                }
            }
        }
    }

    pub struct WindowsTray {
        hwnd: usize,
        rx: mpsc::Receiver<TrayEvent>,
        thread: Option<JoinHandle<()>>,
    }

    impl WindowsTray {
        pub fn start(
            initial_icon: TrayIconState,
            initial_tooltip: String,
            wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Self> {
            Self::start_with_retry(
                initial_icon,
                initial_tooltip,
                wake,
                std::time::Duration::ZERO,
            )
        }

        /// Start the notification-area icon host, retrying `NIM_ADD` every 500 ms up to
        /// `retry_budget` (used on Windows sign-in while Explorer finishes initializing).
        pub fn start_with_retry(
            initial_icon: TrayIconState,
            initial_tooltip: String,
            wake: Arc<dyn Fn() + Send + Sync>,
            retry_budget: std::time::Duration,
        ) -> Result<Self> {
            let (ev_tx, ev_rx) = mpsc::channel();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<usize>>(1);
            let slot = SHARED.get_or_init(|| Mutex::new(None));
            {
                let mut guard = slot.lock().map_err(|_| Error::Launch)?;
                *guard = Some(SharedTrayState {
                    icon: initial_icon,
                    tooltip: initial_tooltip.clone(),
                    events: ev_tx,
                    wake,
                });
            }

            let handle = thread::Builder::new()
                .name("modelrelay-tray-win32".into())
                .spawn(move || unsafe {
                    let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
                    let focus = RegisterWindowMessageW(wide(FOCUS_MESSAGE_NAME).as_ptr());
                    if taskbar == 0 || focus == 0 {
                        let _ = ready_tx.send(Err(Error::Launch));
                        return;
                    }
                    TASKBAR_MSG.store(taskbar, Ordering::Relaxed);
                    FOCUS_MSG.store(focus, Ordering::Relaxed);

                    let class = wide(TRAY_WINDOW_CLASS);
                    let hinstance = GetModuleHandleW(null());
                    let wc = WNDCLASSW {
                        hInstance: hinstance,
                        lpfnWndProc: Some(wnd_proc),
                        lpszClassName: class.as_ptr(),
                        ..Default::default()
                    };
                    // Class may already be registered in-process during tests.
                    let _ = RegisterClassW(&wc);

                    let hwnd = CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        class.as_ptr(),
                        null(),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        null_mut(),
                        null_mut(),
                        hinstance,
                        null(),
                    );
                    if hwnd.is_null() {
                        let _ = ready_tx.send(Err(Error::Launch));
                        return;
                    }
                    let deadline = std::time::Instant::now() + retry_budget;
                    let mut added =
                        apply_notify_icon(hwnd, NIM_ADD, initial_icon, &initial_tooltip);
                    while !added && std::time::Instant::now() < deadline {
                        thread::sleep(std::time::Duration::from_millis(500));
                        added = apply_notify_icon(hwnd, NIM_ADD, initial_icon, &initial_tooltip);
                    }
                    if !added || SetWindowTextW(hwnd, wide(TRAY_WINDOW_TITLE).as_ptr()) == 0 {
                        let data = NOTIFYICONDATAW {
                            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                            hWnd: hwnd,
                            uID: ICON_ID,
                            ..Default::default()
                        };
                        Shell_NotifyIconW(NIM_DELETE, &data);
                        DestroyWindow(hwnd);
                        let _ = ready_tx.send(Err(Error::Launch));
                        return;
                    }
                    let _ = ready_tx.send(Ok(hwnd as usize));

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if let Some(lock) = SHARED.get()
                        && let Ok(mut guard) = lock.lock()
                    {
                        *guard = None;
                    }
                })
                .map_err(|_| Error::Launch)?;

            match ready_rx.recv() {
                Ok(Ok(hwnd)) => Ok(Self {
                    hwnd,
                    rx: ev_rx,
                    thread: Some(handle),
                }),
                _ => {
                    let _ = handle.join();
                    Err(Error::Launch)
                }
            }
        }
    }

    impl PlatformTray for WindowsTray {
        fn set_state(&self, icon: TrayIconState, tooltip: &str) -> Result<()> {
            if let Some(lock) = SHARED.get()
                && let Ok(mut guard) = lock.lock()
                && let Some(state) = guard.as_mut()
            {
                if state.icon == icon && state.tooltip == tooltip {
                    return Ok(());
                }
                state.icon = icon;
                state.tooltip = tooltip.to_owned();
            }
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_TRAY_UPDATE, 0, 0);
            }
            Ok(())
        }

        fn events(&self) -> &mpsc::Receiver<TrayEvent> {
            &self.rx
        }

        fn shutdown(mut self) {
            self.stop_inner();
        }
    }

    impl WindowsTray {
        /// Raw Win32 HWND of the hidden `ModelRelay.Tray.Window` message receiver (for desktop tests).
        pub fn hwnd_raw(&self) -> usize {
            self.hwnd
        }

        fn stop_inner(&mut self) {
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_TRAY_SHUTDOWN, 0, 0);
                }
                self.hwnd = 0;
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    impl Drop for WindowsTray {
        fn drop(&mut self) {
            self.stop_inner();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct WindowsSingleInstanceGuard;
    pub struct WindowsSingleInstance;
    impl SingleInstance for WindowsSingleInstance {
        type Guard = WindowsSingleInstanceGuard;
        fn acquire_or_focus_existing() -> Result<(SingleInstanceOutcome, Option<Self::Guard>)> {
            Err(Error::Unsupported)
        }
    }

    pub struct WindowsHostLifetime;
    impl HostLifetime for WindowsHostLifetime {
        fn verify_independent_host() -> Result<()> {
            Err(Error::Unsupported)
        }
    }

    pub struct WindowsOsTheme;
    impl OsTheme for WindowsOsTheme {
        fn is_dark_mode() -> bool {
            true
        }
    }

    pub struct WindowsTray {
        rx: mpsc::Receiver<TrayEvent>,
    }

    impl WindowsTray {
        pub fn start(
            _initial_icon: TrayIconState,
            _initial_tooltip: String,
            _wake: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Self> {
            Err(Error::Unsupported)
        }

        pub fn start_with_retry(
            _initial_icon: TrayIconState,
            _initial_tooltip: String,
            _wake: Arc<dyn Fn() + Send + Sync>,
            _retry_budget: std::time::Duration,
        ) -> Result<Self> {
            Err(Error::Unsupported)
        }
    }

    impl PlatformTray for WindowsTray {
        fn set_state(&self, _icon: TrayIconState, _tooltip: &str) -> Result<()> {
            Err(Error::Unsupported)
        }
        fn events(&self) -> &mpsc::Receiver<TrayEvent> {
            &self.rx
        }
        fn shutdown(self) {}
    }
}

pub use imp::{
    WindowsHostLifetime, WindowsOsTheme, WindowsSingleInstance, WindowsSingleInstanceGuard,
    WindowsTray,
};
