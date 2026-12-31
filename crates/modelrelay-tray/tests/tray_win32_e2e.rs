//! Real Win32 `Shell_NotifyIconW` + `winit` + OpenGL end-to-end tray harness.
//!
//! Runs in its own test binary because `winit` permits one `EventLoop` per process.
//! Exercises the actual `WindowsTray` Win32 message window (`ModelRelay.Tray.Window`),
//! `NOTIFYICON_VERSION_4` click sequences (`WM_LBUTTONUP`/`NIN_SELECT`,
//! `WM_RBUTTONUP`/`WM_CONTEXTMENU`, `WM_LBUTTONDBLCLK` with trailing `NIN_SELECT`),
//! real borderless popover OpenGL rendering with `glReadPixels` edge checks,
//! `TaskbarCreated`, and `WM_CLOSE`.
#![cfg(windows)]

use modelrelay_core::control::{Phase, Status};
use modelrelay_tray::{AppEvent, HarnessHook, POPOVER_BLUR_GRACE, TrayHostApp};
use modelrelay_tray_platform::{FilePicker, TrayIconState};
use modelrelay_tray_windows::WindowsTray;
use modelrelay_ui::{AppState, RelaySnapshot, UiPrefs};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        IsWindow, PostMessageW, RegisterWindowMessageW, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
        WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_USER,
    },
};
use winit::{
    event_loop::{ActiveEventLoop, EventLoop},
    platform::windows::EventLoopBuilderExtWindows,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const NIN_SELECT: usize = WM_USER as usize;

struct MockPicker;
impl FilePicker for MockPicker {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }
    fn pick_file(&self, _title: &str, _filter_name: &str, _extensions: &[&str]) -> Option<PathBuf> {
        None
    }
}

fn sample_running_status() -> Status {
    Status {
        active_preset: None,
        default_preset: None,
        available_presets: Vec::new(),
        version: modelrelay_core::version::BUILD_VERSION.into(),
        run_id: "win32-e2e-run-1".into(),
        diagnostics: "off".into(),
        pid: 4242,
        mode: "operator".into(),
        listener: "127.0.0.1:1236".parse().unwrap(),
        backend: "127.0.0.1:1234".parse().unwrap(),
        desktop_close: true,
        last_verified_profile: Some("developer".into()),
        active_profile: Some("developer".into()),
        phase: Phase::Idle,
        load_progress: None,
        phase_chunks: 0,
        phase_elapsed_ms: 0,
        short_residency_switches: 0,
        capacity: Default::default(),
        active: 0,
        queued: 0,
        blocked: false,
        blocked_reason: None,
        blocked_detail: None,
        draining: false,
    }
}

fn post_tray_v4(hwnd: HWND, event_code: usize) {
    let wparam = 1500usize | (1020usize << 16);
    let lparam = (1isize << 16) | (event_code as isize);
    // SAFETY: hwnd is owned by this process's WindowsTray thread.
    unsafe {
        let _ = PostMessageW(hwnd, WM_TRAY_ICON, wparam, lparam);
    }
}

struct RealWin32Harness {
    hwnd: usize,
    step: u8,
    step_started: Instant,
    completed: bool,
    failure: Arc<Mutex<Option<String>>>,
}

impl RealWin32Harness {
    fn new(hwnd: usize, failure: Arc<Mutex<Option<String>>>) -> Self {
        Self {
            hwnd,
            step: 0,
            step_started: Instant::now(),
            completed: false,
            failure,
        }
    }

    fn has_failed(&self) -> bool {
        self.failure.lock().unwrap().is_some()
    }

    fn fail(&mut self, msg: impl Into<String>, event_loop: &ActiveEventLoop) {
        *self.failure.lock().unwrap() = Some(msg.into());
        event_loop.exit();
    }
}

impl HarnessHook<WindowsTray, MockPicker> for RealWin32Harness {
    fn on_tick(
        &mut self,
        host: &mut TrayHostApp<WindowsTray, MockPicker>,
        event_loop: &ActiveEventLoop,
    ) {
        if self.has_failed() || self.completed {
            return;
        }
        let hwnd = self.hwnd as HWND;
        match self.step {
            // Step 0: Simulate real Windows v4 left click (WM_LBUTTONUP + NIN_SELECT back-to-back).
            0 => {
                if unsafe { IsWindow(hwnd) } == 0 {
                    self.fail("WindowsTray HWND is invalid", event_loop);
                    return;
                }
                post_tray_v4(hwnd, WM_LBUTTONUP as usize);
                post_tray_v4(hwnd, NIN_SELECT);
                self.step = 1;
                self.step_started = Instant::now();
            }
            // Step 1: Popover must open, render all 4 borders, and STAY open past POPOVER_BLUR_GRACE.
            1 => {
                if host.popover_win.is_none() {
                    if self.step_started.elapsed() > Duration::from_secs(3) {
                        self.fail(
                            "real WindowsTray LeftClick did not open popover",
                            event_loop,
                        );
                    }
                    return;
                }
                if self.step_started.elapsed() < POPOVER_BLUR_GRACE + Duration::from_millis(120) {
                    return;
                }
                if let Some(ref mut win) = host.popover_win {
                    if let Some((w, h, rgba)) = win.render_and_read_rgba(|ctx, dark| {
                        let _ = modelrelay_ui::popover::render_popover(ctx, &host.state, dark);
                    }) {
                        let row_has = |y: u32| -> bool {
                            let start = (y as usize) * (w as usize) * 4;
                            ((w as usize / 4)..(w as usize * 3 / 4)).any(|x| {
                                let i = start + x * 4;
                                rgba[i] > 15 || rgba[i + 1] > 15 || rgba[i + 2] > 15
                            })
                        };
                        let col_has = |x: u32| -> bool {
                            ((h as usize / 4)..(h as usize * 3 / 4)).any(|y| {
                                let i = (y * (w as usize) + x as usize) * 4;
                                rgba[i] > 15 || rgba[i + 1] > 15 || rgba[i + 2] > 15
                            })
                        };
                        let top_ok = (0..4.min(h)).any(row_has);
                        let bot_ok = (h.saturating_sub(4)..h).any(row_has);
                        let left_ok = (0..4.min(w)).any(col_has);
                        let right_ok = (w.saturating_sub(4)..w).any(col_has);
                        if !(top_ok && bot_ok && left_ok && right_ok) {
                            self.fail(
                                format!(
                                    "real WindowsTray popover border missing: top={top_ok} bot={bot_ok} left={left_ok} right={right_ok} ({w}x{h})"
                                ),
                                event_loop,
                            );
                            return;
                        }
                    }
                } else {
                    self.fail(
                        "popover spontaneously closed during real WindowsTray test",
                        event_loop,
                    );
                    return;
                }
                // Second click on tray icon must close popover without bouncing back open.
                post_tray_v4(hwnd, WM_LBUTTONUP as usize);
                post_tray_v4(hwnd, NIN_SELECT);
                self.step = 2;
                self.step_started = Instant::now();
            }
            // Step 2: Confirm popover closed and stayed closed for 350ms, then test RightClick.
            2 => {
                if host.popover_win.is_some() {
                    if self.step_started.elapsed() > Duration::from_secs(2) {
                        self.fail(
                            "second WindowsTray LeftClick did not close popover",
                            event_loop,
                        );
                    }
                    return;
                }
                if self.step_started.elapsed() < Duration::from_millis(350) {
                    return;
                }
                post_tray_v4(hwnd, WM_RBUTTONUP as usize);
                post_tray_v4(hwnd, WM_CONTEXTMENU as usize);
                self.step = 3;
                self.step_started = Instant::now();
            }
            // Step 3: Confirm right-click opened popover, then test DoubleClick + trailing NIN_SELECT.
            3 => {
                if host.popover_win.is_none() {
                    if self.step_started.elapsed() > Duration::from_secs(3) {
                        self.fail(
                            "real WindowsTray RightClick did not open popover",
                            event_loop,
                        );
                    }
                    return;
                }
                post_tray_v4(hwnd, WM_LBUTTONDBLCLK as usize);
                post_tray_v4(hwnd, WM_LBUTTONUP as usize);
                post_tray_v4(hwnd, NIN_SELECT);
                self.step = 4;
                self.step_started = Instant::now();
            }
            // Step 4: Main window must be open, popover must be closed (trailing NIN_SELECT suppressed).
            4 => {
                if host.main_win.is_none() {
                    if self.step_started.elapsed() > Duration::from_secs(3) {
                        self.fail(
                            "real WindowsTray DoubleClick did not open main window",
                            event_loop,
                        );
                    }
                    return;
                }
                if self.step_started.elapsed() < Duration::from_millis(150) {
                    return;
                }
                if host.popover_win.is_some() {
                    self.fail(
                        "trailing NIN_SELECT after DoubleClick reopened stray popover",
                        event_loop,
                    );
                    return;
                }
                // Test TaskbarCreated resilience + WM_CLOSE clean shutdown.
                let wide: Vec<u16> = "TaskbarCreated".encode_utf16().chain([0]).collect();
                unsafe {
                    let msg = RegisterWindowMessageW(wide.as_ptr());
                    if msg != 0 {
                        let _ = PostMessageW(hwnd, msg, 0, 0);
                    }
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                self.step = 5;
                self.step_started = Instant::now();
            }
            5 if self.step_started.elapsed() > Duration::from_secs(3) => {
                self.fail(
                    "WM_CLOSE on WindowsTray did not trigger clean quit",
                    event_loop,
                );
            }
            _ => {}
        }
    }
}

#[test]
fn automated_real_windows_tray_win32_e2e_harness() {
    let mut builder = EventLoop::<AppEvent>::with_user_event();
    builder.with_any_thread(true);
    let event_loop = builder.build().expect("build winit event loop");
    let proxy = event_loop.create_proxy();

    let wake_proxy = proxy.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake_proxy.send_event(AppEvent::Wake);
    });
    let tray = WindowsTray::start(
        TrayIconState::Running,
        "ModelRelay — Harness E2E".into(),
        wake,
    )
    .expect("start real WindowsTray");
    let hwnd = tray.hwnd_raw();

    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.snapshot = RelaySnapshot::Running(Box::new(sample_running_status()));
    state.pending = None;

    let failure = Arc::new(Mutex::new(None));
    let mut app = TrayHostApp {
        state,
        tray: Some(tray),
        worker: None,
        picker: MockPicker,
        proxy,
        _instance_guard: None,
        main_win: None,
        popover_win: None,
        last_poll: Instant::now(),
        last_icon_state: None,
        pending_focus_main: false,
        last_popover_blur_close: None,
        hook: Some(Box::new(RealWin32Harness::new(hwnd, Arc::clone(&failure)))),
    };

    event_loop.run_app(&mut app).expect("run winit event loop");

    let fail_msg = failure.lock().unwrap().clone();
    assert!(
        fail_msg.is_none(),
        "real win32 tray harness failed: {fail_msg:?}"
    );
    assert!(app.main_win.is_none());
    assert!(app.popover_win.is_none());
    assert!(
        app.state.quit_requested,
        "real win32 harness did not reach clean quit"
    );
    assert_eq!(
        unsafe { IsWindow(hwnd as HWND) },
        0,
        "WindowsTray HWND leaked after quit"
    );
}
