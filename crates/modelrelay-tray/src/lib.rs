//! The window owns presentation only. One worker at a time uses the CLI contracts.
use modelrelay_core::{
    Error, Result,
    control::{self, Status},
    live,
};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{CreateMutexW, WaitForSingleObject},
    },
    UI::{Shell::*, WindowsAndMessaging::*},
};

const CLASS: &str = "ModelRelay.Tray.Window";
const TITLE: &str = "ModelRelay";
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const ICON: u32 = WM_APP + 1;
const RESTORE: u32 = WM_APP + 2;
const DETAILS: u32 = 1;
const REFRESH: u32 = 2;
const START: u32 = 3;
const STOP: u32 = 4;
const RESTART: u32 = 5;
const QUIT: u32 = 6;
const STANDARD: u32 = 7;
const DETAILED: u32 = 8;
const END_CAPTURE: u32 = 9;
const EXPORT: u32 = 10;

fn diagnostic_action(action: u32) -> Option<control::Diagnostics> {
    use control::Diagnostics as Op;
    match action {
        STANDARD => Some(Op::Standard),
        DETAILED => Some(Op::Detailed),
        END_CAPTURE => Some(Op::Stop),
        EXPORT => Some(Op::Export),
        _ => None,
    }
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Launch)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn launch(port: u16) -> Result<()> {
    let (child, child_pid) = live::spawn_tray(port)?;
    let now = Instant::now();
    while now.elapsed() < Duration::from_secs(8) {
        let mut pid = 0;
        // The title is set only after the shell accepts the icon.
        unsafe {
            let h = FindWindowW(wide(CLASS).as_ptr(), wide(TITLE).as_ptr());
            if !h.is_null() {
                GetWindowThreadProcessId(h, &mut pid);
            }
        }
        if pid == child_pid {
            println!(
                "ModelRelay tray is open. Look for the M icon in the notification area or hidden icons."
            );
            return Ok(());
        }
        // SAFETY: the owned child handle remains valid through this bounded wait.
        if unsafe { WaitForSingleObject(child.as_raw_handle(), 40) } != WAIT_TIMEOUT {
            eprintln!("Tray already open or notification icon unavailable.");
            return Err(Error::Launch);
        }
    }
    Err(Error::Timeout)
}

type Snapshot = Result<Option<Status>>;
async fn inspect() -> Snapshot {
    let ids = control::runs()?;
    match ids.as_slice() {
        [] if live::interruption_pending()? => Err(Error::Blocked),
        [] => Ok(None),
        [id] => {
            let s = control::request(id, false).await?;
            if s.mode != "operator" || control::runs()? != ids {
                return Err(Error::Unverified);
            }
            Ok(Some(s))
        }
        _ => Err(Error::Busy),
    }
}
fn dialog(text: &str, flags: u32) {
    // Worker-owned modal dialogs keep the notification window pumping.
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide(TITLE).as_ptr(),
            flags | MB_SETFOREGROUND,
        );
    }
}
fn require_empty_runs() -> Result<()> {
    if control::runs()?.is_empty() {
        Ok(())
    } else {
        Err(Error::Busy)
    }
}

async fn change(action: u32, id: Option<String>, mut port: u16) -> Result<()> {
    if let Some(op) = diagnostic_action(action) {
        let id = id.ok_or(Error::Unverified)?;
        let s = inspect().await?.ok_or(Error::Unverified)?;
        if s.run_id != id || s.draining || s.diagnostics.is_empty() {
            return Err(Error::Unverified);
        }
        control::diagnostics(&id, op).await?;
        return Ok(());
    }
    if matches!(action, STOP | RESTART) {
        let id = id.ok_or(Error::Unverified)?;
        let s = inspect().await?.ok_or(Error::Unverified)?;
        if s.run_id != id || s.draining || (action == RESTART && s.blocked) {
            return Err(Error::Unverified);
        }
        if action == RESTART {
            port = s.listener.port();
        }
        control::request(&id, true).await?;
    }
    if matches!(action, START | RESTART) {
        require_empty_runs()?;
        live::run_guarded(port, false, require_empty_runs).await?;
    }
    Ok(())
}

fn describe(view: &Snapshot) -> (String, TrayIcon, String) {
    match view {
        Err(Error::Blocked) => (
            "Recovery required".into(),
            TrayIcon::Error,
            "An operator run has no receipt. Start can recover after a full backend shutdown with a pinned service and empty inventory. Preserve history and check operator-*.log if recovery fails.".into(),
        ),
        Err(e) => (
            "Unknown".into(),
            TrayIcon::Error,
            format!(
                "Cannot verify a unique operator ({e:?}). Check modelrelay status with the same executable. Simulations and multiple runs cannot be controlled."
            ),
        ),
        Ok(None) => (
            "Stopped".into(),
            TrayIcon::Stopped,
            "No relay detected. External backend and current residency unknown.".into(),
        ),
        Ok(Some(s)) => {
            let phase = control::format_phase(
                s.phase,
                s.active_profile.as_deref(),
                s.load_progress,
                s.phase_chunks,
                s.phase_elapsed_ms,
                s.active,
            );
            let (name, icon) = if s.draining {
                ("Draining".into(), TrayIcon::Pending)
            } else if s.blocked {
                ("Blocked".into(), TrayIcon::Error)
            } else if s.active > 0 || s.queued > 0 {
                let label = match &phase {
                    Some(p) => format!("Busy ({p})"),
                    None => "Busy".into(),
                };
                (label, TrayIcon::Busy)
            } else {
                ("Running".into(), TrayIcon::Running)
            };
            let activity = phase
                .map(|p| format!("\nActivity: {p}"))
                .unwrap_or_default();
            let mut details = format!(
                "Run {}\nListener http://{}\nBackend http://{} | {}\nLast verified profile {} (current residency unknown){}\nActive {} • queued {} • blocked {}{} • draining {}\nDiagnostics: {}",
                s.run_id,
                s.listener,
                s.backend,
                if s.desktop_close {
                    "Owned desktop or listener stops if idle"
                } else {
                    "External backend stays open"
                },
                s.last_verified_profile.as_deref().unwrap_or("none"),
                activity,
                s.active,
                s.queued,
                s.blocked,
                s.blocked_reason
                    .map(|r| format!(" ({r:?})"))
                    .unwrap_or_default(),
                s.draining,
                if s.diagnostics.is_empty() {
                    "unavailable"
                } else {
                    &s.diagnostics
                }
            );
            if s.blocked {
                details.push_str("\n\n");
                details.push_str(&control::format_blocked_details(
                    s.blocked_reason,
                    s.blocked_detail.as_deref(),
                ));
            }
            (name, icon, details)
        }
    }
}

// Resource IDs in application.rc and tray.rc.
#[derive(Clone, Copy)]
#[repr(u16)]
enum TrayIcon {
    Running = 1,
    Busy = 2,
    Pending = 3,
    Error = 4,
    Stopped = 5,
}

// Non-MSVC builds lack an SDK resource compiler. Scale the renderer's
// first (16px) DIB using its ICO directory entry.
#[cfg(not(target_env = "msvc"))]
fn fallback_icon(state: TrayIcon) -> HICON {
    let bytes: &[u8] = match state {
        TrayIcon::Running => include_bytes!("../resources/windows/modelrelay.ico"),
        TrayIcon::Busy => include_bytes!("../resources/windows/busy.ico"),
        TrayIcon::Pending => include_bytes!("../resources/windows/pending.ico"),
        TrayIcon::Error => include_bytes!("../resources/windows/error.ico"),
        TrayIcon::Stopped => include_bytes!("../resources/windows/stopped.ico"),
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

const TIP_PREFIX: &str = "ModelRelay — ";
const MAX_TIP_UTF16: usize = 127;

fn tooltip_for_status(label: &str, view: &Snapshot, refreshing: bool) -> String {
    let max_body = MAX_TIP_UTF16 - TIP_PREFIX.encode_utf16().count();
    let raw = match view {
        Ok(Some(s)) if refreshing => {
            if s.blocked && !s.draining {
                let detail = s
                    .blocked_detail
                    .as_deref()
                    .map(str::trim)
                    .filter(|d| !d.is_empty());
                match (s.blocked_reason, detail) {
                    (Some(r), Some(d)) => format!("Blocked: {} — {d}", r.label()),
                    (Some(r), None) => format!("Blocked: {} · {}", r.label(), s.listener),
                    (None, Some(d)) => format!("Blocked: {d}"),
                    (None, None) => format!(
                        "{label} · {} active · {} queued · {}",
                        s.active, s.queued, s.listener
                    ),
                }
            } else {
                format!(
                    "{label} · {} active · {} queued · {}",
                    s.active, s.queued, s.listener
                )
            }
        }
        _ => label.to_owned(),
    };
    control::truncate_utf16(&raw, max_body)
}

fn menu_status_lines(s: &Status) -> Vec<String> {
    let profile = s.last_verified_profile.as_deref().unwrap_or("none");
    let mut lines = vec![
        format!(
            "{}   ·   {} active   ·   {} queued",
            s.listener, s.active, s.queued
        ),
        format!("Last verified: {}", profile.replace('&', "&&")),
        format!(
            "Diagnostics: {}",
            if s.diagnostics.is_empty() {
                "unavailable".to_string()
            } else {
                s.diagnostics
                    .split_whitespace()
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace('&', "&&")
            }
        ),
    ];
    if s.blocked {
        let reason = match s.blocked_reason {
            Some(r) => format!("Blocked: {} ({r:?})", r.label()),
            None => "Blocked: reason unspecified".to_string(),
        };
        lines.push(reason.replace('&', "&&"));
        if let Some(detail) = s
            .blocked_detail
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            let concise = control::truncate_utf16(detail, 96);
            lines.push(format!("Cause: {}", concise.replace('&', "&&")));
        }
    }
    lines
}

fn notify(hwnd: HWND, op: u32, label: &str, state: TrayIcon) -> bool {
    unsafe {
        // No LR_SHARED. The shell copies this handle during add or modify.
        #[cfg(not(target_env = "msvc"))]
        let icon = fallback_icon(state);
        #[cfg(target_env = "msvc")]
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            state as usize as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        if icon.is_null() {
            return false;
        }
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: ICON,
            hIcon: icon,
            ..Default::default()
        };
        let tip = control::truncate_utf16(&format!("{TIP_PREFIX}{label}"), MAX_TIP_UTF16);
        for (slot, c) in data
            .szTip
            .iter_mut()
            .take(MAX_TIP_UTF16)
            .zip(tip.encode_utf16())
        {
            *slot = c
        }
        let mut ok = Shell_NotifyIconW(op, &data) != 0;
        if ok && op == NIM_ADD {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            ok = Shell_NotifyIconW(NIM_SETVERSION, &data) != 0;
            if !ok {
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
        DestroyIcon(icon);
        ok
    }
}

struct Tray {
    port: u16,
    view: Snapshot,
    details_window: Option<thread::JoinHandle<()>>,
    job: Option<thread::JoinHandle<Snapshot>>,
    action: u32,
    next: Instant,
    installed: bool,
}
impl Tray {
    fn summary(&self) -> (String, TrayIcon, String) {
        if self.job.is_some() && self.action != REFRESH
            || matches!(self.view, Err(Error::Cancelled))
        {
            return (
                match self.action {
                    START if matches!(self.view, Err(Error::Blocked)) => "Recovering",
                    START => "Start pending",
                    STOP => "Stop pending",
                    RESTART => "Restart pending",
                    STANDARD..=EXPORT => "Diagnostics pending",
                    _ => "Checking",
                }
                .into(),
                TrayIcon::Pending,
                "Operation in progress. Waiting for verified status.".into(),
            );
        }
        describe(&self.view)
    }
    fn paint(&mut self, h: HWND) {
        let (label, icon, _) = self.summary();
        let tip = tooltip_for_status(
            &label,
            &self.view,
            self.job.is_none() || self.action == REFRESH,
        );
        self.installed =
            (self.installed && notify(h, NIM_MODIFY, &tip, icon)) || notify(h, NIM_ADD, &tip, icon);
    }
    fn begin(&mut self, h: HWND, action: u32) {
        if self.job.is_some() {
            return;
        }
        let id = self
            .view
            .as_ref()
            .ok()
            .and_then(|v| v.as_ref())
            .map(|s| s.run_id.clone());
        let port = self.port;
        self.action = action;
        self.job = Some(thread::spawn(move || {
            let rt = crate::runtime()?;
            if let Err(e) = rt.block_on(change(action, id, port))
                && e != Error::Cancelled
            {
                let startup_detail = live::take_last_startup_detail();
                if diagnostic_action(action).is_some() {
                    dialog(
                        &format!(
                            "Diagnostics request failed ({e:?}). Refresh and check Details before retrying."
                        ),
                        MB_ICONERROR,
                    );
                } else if e == Error::DesktopClose {
                    dialog(
                        "Relay stopped. Owned desktop or listener shutdown skipped or unverified. Check the desktop and listener before restarting.",
                        MB_ICONWARNING,
                    );
                } else if let Some(detail) = startup_detail {
                    dialog(
                        &format!(
                            "Operation failed ({e:?}): {detail}\n\nCheck modelrelay status and modelrelay doctor --port {port}. Preserve run history and verify backend state before retrying."
                        ),
                        MB_ICONERROR,
                    );
                } else {
                    dialog(
                        &format!(
                            "Operation failed ({e:?}). Check modelrelay status and modelrelay doctor --port {port}. Preserve run history and verify backend state before retrying. If a desktop is pinned, check its image and launch_args. The same process must own the exclusive loopback listener, even in background mode."
                        ),
                        MB_ICONERROR,
                    );
                }
            }
            rt.block_on(inspect())
        }));
        self.paint(h)
    }
    fn tick(&mut self, h: HWND) {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            self.view = self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or(Err(Error::Launch));
            self.next = Instant::now() + Duration::from_secs(2);
            self.paint(h);
        } else if self.job.is_none() && Instant::now() >= self.next {
            self.begin(h, REFRESH)
        } else if !self.installed {
            self.paint(h)
        }
    }
    fn menu(&mut self, h: HWND, point: usize) -> bool {
        let (label, _, details) = self.summary();
        let activity = label
            .strip_prefix("Busy (")
            .and_then(|p| p.strip_suffix(')'));
        let state = if activity.is_some() { "Busy" } else { &label };
        let idle = self.job.is_none();
        let can_stop = matches!(&self.view,Ok(Some(s)) if !s.draining);
        let phase = match &self.view {
            Ok(Some(s)) if idle && can_stop => s.diagnostics.split_whitespace().next(),
            _ => None,
        };
        let can_capture = matches!(
            phase,
            Some("off" | "stopped" | "exported" | "failed" | "export_failed")
        );
        let can_restart = matches!(&self.view,Ok(Some(s)) if !s.blocked);
        // Only the synchronous return value selects a command. No WM_COMMAND handler.
        let selected = unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return true;
            }
            if let Ok(Some(s)) = &self.view
                && (idle || self.action == REFRESH)
            {
                for line in menu_status_lines(s) {
                    AppendMenuW(menu, MF_GRAYED, 0, wide(&line).as_ptr());
                }
            }
            if let Some(activity) = activity {
                AppendMenuW(
                    menu,
                    MF_GRAYED,
                    0,
                    wide(&activity.replace('&', "&&")).as_ptr(),
                );
            }
            for (id, text, enabled) in [
                (
                    DETAILS,
                    format!("&Details — {state}"),
                    self.details_window.as_ref().is_none_or(|j| j.is_finished()),
                ),
                (REFRESH, "&Refresh".into(), idle),
                (
                    START,
                    "&Start".into(),
                    idle && matches!(self.view, Ok(None) | Err(Error::Blocked)),
                ),
                (STOP, "S&top".into(), idle && can_stop),
                (RESTART, "R&estart".into(), idle && can_stop && can_restart),
                (STANDARD, "Start standard diagnostics".into(), can_capture),
                (DETAILED, "Start detailed diagnostics".into(), can_capture),
                (
                    END_CAPTURE,
                    "Stop diagnostics".into(),
                    matches!(phase, Some("recording" | "starting")),
                ),
                (
                    EXPORT,
                    "Export diagnostics".into(),
                    matches!(phase, Some("stopped" | "export_failed")),
                ),
                (
                    QUIT,
                    "&Quit tray (leave relay running)".into(),
                    idle || self.action == REFRESH,
                ),
            ] {
                if matches!(id, START | STANDARD | QUIT) {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                AppendMenuW(
                    menu,
                    if enabled { MF_STRING } else { MF_GRAYED },
                    id as usize,
                    wide(&text).as_ptr(),
                );
            }
            let mut p = POINT {
                x: point as i16 as i32,
                y: (point >> 16) as i16 as i32,
            };
            if p.x == -1 && p.y == -1 {
                GetCursorPos(&mut p);
            }
            SetForegroundWindow(h);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                h,
                null(),
            );
            DestroyMenu(menu);
            PostMessageW(h, WM_NULL, 0, 0);
            choice as u32
        };
        match selected {
            DETAILS => {
                let icon_flag =
                    if matches!(&self.view, Ok(Some(s)) if s.blocked) || self.view.is_err() {
                        MB_ICONWARNING
                    } else {
                        MB_ICONINFORMATION
                    };
                self.details_window = Some(thread::spawn(move || {
                    dialog(&format!("Status snapshot — {label}\n{details}"), icon_flag);
                }));
            }
            REFRESH | START | STOP | RESTART | STANDARD..=EXPORT => self.begin(h, selected),
            QUIT => return false,
            _ => {}
        }
        true
    }
}

static TASKBAR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == TASKBAR.load(std::sync::atomic::Ordering::Relaxed) {
            PostMessageW(h, RESTORE, 0, 0);
            return 0;
        }
        if msg == ICON {
            if matches!(l as u16 as u32, NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU) {
                PostMessageW(h, WM_APP + 3, w, 0);
            }
            return 0;
        }
        if msg == WM_CLOSE {
            PostMessageW(h, WM_APP + 4, 0, 0);
            return 0;
        }
        DefWindowProcW(h, msg, w, l)
    }
}

pub fn host(port: u16) -> Result<()> {
    live::verify_independent_host()?;
    // All window handles and shell operations stay on this thread.
    unsafe {
        let mutex = CreateMutexW(null(), 0, wide("Local\\ModelRelay.Tray").as_ptr());
        if mutex.is_null() {
            return Err(Error::Launch);
        }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let _mutex = OwnedHandle::from_raw_handle(mutex);
        if exists {
            return Err(Error::Duplicate);
        }
        let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        if taskbar == 0 {
            return Err(Error::Launch);
        }
        TASKBAR.store(taskbar, std::sync::atomic::Ordering::Relaxed);
        let class = wide(CLASS);
        let wc = WNDCLASSW {
            hInstance: GetModuleHandleW(null()),
            lpfnWndProc: Some(procedure),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::Launch);
        }
        let h = CreateWindowExW(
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
            wc.hInstance,
            null(),
        );
        if h.is_null() || SetTimer(h, 1, 150, None) == 0 {
            return Err(Error::Launch);
        }
        let mut tray = Tray {
            port,
            view: Err(Error::Cancelled),
            details_window: None,
            job: None,
            action: REFRESH,
            next: Instant::now(),
            installed: false,
        };
        tray.begin(h, REFRESH);
        if !tray.installed || SetWindowTextW(h, wide(TITLE).as_ptr()) == 0 {
            return Err(Error::Launch);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            match msg.message {
                WM_TIMER => tray.tick(h),
                RESTORE => {
                    tray.paint(h);
                }
                m if m == WM_APP + 3 => {
                    if !tray.menu(h, msg.wParam) {
                        break;
                    }
                }
                m if m == WM_APP + 4 && (tray.job.is_none() || tray.action == REFRESH) => break,
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: 1,
            ..Default::default()
        };
        Shell_NotifyIconW(NIM_DELETE, &data);
        DestroyWindow(h);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(active: usize, queued: usize, blocked: bool, draining: bool) -> Snapshot {
        Ok(Some(Status {
            run_id: "sample".into(),
            diagnostics: "off".into(),
            pid: 1,
            mode: "operator".into(),
            listener: "127.0.0.1:1236".parse().unwrap(),
            backend: "127.0.0.1:1234".parse().unwrap(),
            desktop_close: false,
            last_verified_profile: None,
            active_profile: None,
            phase: control::Phase::Idle,
            load_progress: None,
            phase_chunks: 0,
            phase_elapsed_ms: 0,
            short_residency_switches: 0,
            capacity: Default::default(),
            active,
            queued,
            blocked,
            blocked_reason: None,
            blocked_detail: None,
            draining,
        }))
    }

    #[test]
    fn diagnostics_are_separate_from_relay_controls() {
        use control::Diagnostics as Op;
        assert_eq!(diagnostic_action(END_CAPTURE), Some(Op::Stop));
        assert_eq!(diagnostic_action(STOP), None);
        assert_eq!(diagnostic_action(DETAILED), Some(Op::Detailed));
        assert_eq!(diagnostic_action(STANDARD), Some(Op::Standard));
        assert_eq!(diagnostic_action(EXPORT), Some(Op::Export));
        let mut view = state(1, 0, false, false);
        if let Ok(Some(s)) = &mut view {
            s.diagnostics = "detailed samples unavailable".into();
        }
        assert!(
            describe(&view)
                .2
                .contains("Diagnostics: detailed samples unavailable")
        );
    }
    #[test]
    fn status_and_artwork_stay_in_sync() {
        for (view, label, group) in [
            (Ok(None), "Stopped", 5),
            (Err(Error::Unverified), "Unknown", 4),
            (state(0, 0, false, false), "Running", 1),
            (state(1, 0, false, false), "Busy", 2),
            (state(0, 1, false, false), "Busy", 2),
            (state(0, 1, true, false), "Blocked", 4),
            (state(1, 0, false, true), "Draining", 3),
        ] {
            let (actual, icon, _) = describe(&view);
            assert_eq!((actual.as_str(), icon as u16), (label, group));
        }
        let mut loading = state(1, 0, false, false);
        if let Ok(Some(ref mut s)) = loading {
            s.active_profile = Some("developer".into());
            s.phase = control::Phase::Loading;
            s.load_progress = Some(64);
            s.phase_elapsed_ms = 12_300;
        }
        let (actual, icon, details) = describe(&loading);
        assert_eq!(actual, "Busy (loading developer 64% (12s))");
        assert_eq!(icon as u16, 2);
        assert!(details.contains("Activity: loading developer 64% (12s)"));

        let mut generating = state(1, 0, false, false);
        if let Ok(Some(ref mut s)) = generating {
            s.active_profile = Some("architect".into());
            s.phase = control::Phase::Generating;
            s.phase_chunks = 58;
            s.phase_elapsed_ms = 7_400;
        }
        let (actual, icon, details) = describe(&generating);
        assert_eq!(actual, "Busy (generating architect (58 chunks, 7s))");
        assert_eq!(icon as u16, 2);
        assert!(details.contains("Activity: generating architect (58 chunks, 7s)"));
    }

    #[test]
    fn blocked_state_renders_verbose_details_menu_and_bounded_tooltip() {
        let mut view = state(0, 0, true, false);
        if let Ok(Some(ref mut s)) = view {
            s.last_verified_profile = Some("architect".into());
            s.blocked_reason = Some(control::BlockReason::QuiescenceUnverified);
            s.blocked_detail = Some(
                "prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
                    .into(),
            );
        }
        let (label, icon, details) = describe(&view);
        assert_eq!((label.as_str(), icon as u16), ("Blocked", 4));
        assert!(details.contains("Blocked details:"));
        assert!(details.contains("Reason: Idle check failed (QuiescenceUnverified)"));
        assert!(details.contains(
            "Cause: prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
        ));
        assert!(details.contains("What happened:"));
        assert!(details.contains("Next step:"));

        let tip = tooltip_for_status(&label, &view, true);
        let full_tip = format!("{TIP_PREFIX}{tip}");
        assert!(full_tip.encode_utf16().count() <= MAX_TIP_UTF16);
        assert!(tip.contains("Idle check failed"));
        assert!(tip.contains("llm.prediction.repeatPenalty"));

        let Ok(Some(ref status)) = view else {
            panic!();
        };
        let lines = menu_status_lines(status);
        assert!(
            lines
                .iter()
                .any(|l| l == "Blocked: Idle check failed (QuiescenceUnverified)")
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Cause: prediction config drift"))
        );

        let mut long_view = state(0, 0, true, false);
        if let Ok(Some(ref mut s)) = long_view {
            s.blocked_reason = Some(control::BlockReason::PreparationFailedOrCancelled);
            s.blocked_detail = Some(format!("load & check: {}", "x".repeat(200)));
        }
        let long_tip = tooltip_for_status("Blocked", &long_view, true);
        assert!(format!("{TIP_PREFIX}{long_tip}").encode_utf16().count() <= MAX_TIP_UTF16);
        assert!(long_tip.ends_with("..."));
        let Ok(Some(ref long_status)) = long_view else {
            panic!();
        };
        let escaped = menu_status_lines(long_status);
        assert!(escaped.iter().any(|l| l.contains("load && check:")));
    }

    #[test]
    fn checks_and_pending_changes_use_amber_without_claiming_success() {
        let mut tray = Tray {
            port: 1236,
            view: Err(Error::Cancelled),
            details_window: None,
            job: None,
            action: REFRESH,
            next: Instant::now(),
            installed: false,
        };
        let (label, icon, _) = tray.summary();
        assert_eq!((label.as_str(), icon as u16), ("Checking", 3));

        tray.view = state(0, 0, false, false);
        tray.job = Some(thread::spawn(|| Ok(None)));
        for (action, expected, group) in [
            (START, "Start pending", 3),
            (STOP, "Stop pending", 3),
            (END_CAPTURE, "Diagnostics pending", 3),
            (RESTART, "Restart pending", 3),
            (REFRESH, "Running", 1),
        ] {
            tray.action = action;
            let (label, icon, _) = tray.summary();
            assert_eq!((label.as_str(), icon as u16), (expected, group));
        }
        tray.job.take().unwrap().join().unwrap().unwrap();
    }
}
