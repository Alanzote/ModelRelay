//! Automated real-OpenGL + `winit` tray companion harness.
//!
//! Exercises the exact `TrayHostApp`, `GlEguiWindow`, `render_popover`, and
//! `render_main_window` code paths in a live `winit` event loop with a deterministic
//! mock tray driver — verifying zero-window startup, popover stability across transient
//! Windows 11 tray-overflow focus wobbles, real OpenGL border rendering on all 4 sides
//! (`glReadPixels`), blur-close debounce, main companion window lifecycle across all tabs,
//! and clean shutdown.
use modelrelay_core::{
    Result,
    control::{Phase, Status},
};
use modelrelay_tray::{AppEvent, HarnessHook, POPOVER_BLUR_GRACE, TrayHostApp};
use modelrelay_tray_platform::{
    AnchorRect, FilePicker, MonitorWorkArea, PlatformTray, TrayAnchor, TrayEvent, TrayIconState,
};
use modelrelay_ui::{
    AppState, DiagnosticsSectionTab, RelaySnapshot, Tab, UiAction, UiPrefs,
    state::SettingsSectionTab,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use winit::event_loop::{ActiveEventLoop, EventLoop};

struct MockTray {
    tx: mpsc::Sender<TrayEvent>,
    rx: mpsc::Receiver<TrayEvent>,
}

impl MockTray {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }
}

impl PlatformTray for MockTray {
    fn set_state(&self, _icon: TrayIconState, _tooltip: &str) -> Result<()> {
        Ok(())
    }

    fn events(&self) -> &mpsc::Receiver<TrayEvent> {
        &self.rx
    }

    fn shutdown(self) {}
}

struct MockPicker;
impl FilePicker for MockPicker {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }
    fn pick_file(&self, _title: &str, _filter_name: &str, _extensions: &[&str]) -> Option<PathBuf> {
        None
    }
}

fn sample_anchor() -> TrayAnchor {
    TrayAnchor {
        rect: AnchorRect {
            x: 1500.0,
            y: 1020.0,
            width: 24.0,
            height: 24.0,
        },
        work_area: MonitorWorkArea {
            left: 0.0,
            top: 0.0,
            right: 1920.0,
            bottom: 1040.0,
            scale_factor: 1.0,
        },
    }
}

fn sample_running_status() -> Status {
    Status {
        active_preset: None,
        default_preset: None,
        available_presets: Vec::new(),
        version: modelrelay_core::version::BUILD_VERSION.into(),
        run_id: "harness-run-1".into(),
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

struct ScriptedHarness {
    step: u8,
    step_started: Instant,
    completed: bool,
    failure: Arc<Mutex<Option<String>>>,
}

impl ScriptedHarness {
    fn new(failure: Arc<Mutex<Option<String>>>) -> Self {
        Self {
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

impl HarnessHook<MockTray, MockPicker> for ScriptedHarness {
    fn on_tick(
        &mut self,
        host: &mut TrayHostApp<MockTray, MockPicker>,
        event_loop: &ActiveEventLoop,
    ) {
        if self.has_failed() || self.completed {
            return;
        }
        match self.step {
            // Step 0: Verify tray-first startup has ZERO windows and ZERO GL contexts.
            0 => {
                if host.main_win.is_some() || host.popover_win.is_some() {
                    self.fail("expected 0 windows on startup", event_loop);
                    return;
                }
                if let Some(ref tray) = host.tray {
                    let _ = tray.tx.send(TrayEvent::LeftClick(sample_anchor()));
                }
                let _ = host.proxy.send_event(AppEvent::Wake);
                self.step = 1;
                self.step_started = Instant::now();
            }
            // Step 1: Popover must open, be revealed, and survive a transient focus wobble inside grace.
            1 => {
                if host.popover_win.is_none() {
                    if self.step_started.elapsed() > Duration::from_secs(3) {
                        self.fail("popover did not open after LeftClick", event_loop);
                    }
                    return;
                }
                let revealed = host.popover_win.as_ref().is_some_and(|w| w.revealed);
                if !revealed {
                    return;
                }
                // Simulate Windows 11 tray overflow flyout closing 80ms after click.
                host.handle_popover_focus(true, event_loop);
                host.handle_popover_focus(false, event_loop);
                if host.popover_win.is_none() || !host.state.popover_open {
                    self.fail(
                        "popover closed prematurely on transient focus loss during grace window",
                        event_loop,
                    );
                    return;
                }
                // Verify dynamic vertical auto-sizing: Stopped -> Running + Capture + Loading
                // must grow desired_height so nothing is clipped, and keep all 4 borders painted.
                let mut stopped_h = 0.0_f32;
                let mut running_h = 0.0_f32;
                let saved_snap =
                    std::mem::replace(&mut host.state.snapshot, RelaySnapshot::Stopped);
                if let Some(ref mut win) = host.popover_win {
                    win.render(|ctx, dark| {
                        stopped_h = modelrelay_ui::popover::render_popover(ctx, &host.state, dark)
                            .desired_height;
                    });
                }
                host.state.snapshot = saved_snap;
                host.state.last_notice = Some("Relay started on 127.0.0.1:1236".into());
                if let RelaySnapshot::Running(ref mut s) = host.state.snapshot {
                    s.phase = Phase::Loading;
                    s.load_progress = Some(42);
                }
                // Verify rendered OpenGL framebuffer has non-black border pixels on ALL 4 edges!
                if let Some(ref mut win) = host.popover_win {
                    let mut out_h = 0.0_f32;
                    win.render(|ctx, dark| {
                        out_h = modelrelay_ui::popover::render_popover(ctx, &host.state, dark)
                            .desired_height;
                    });
                    running_h = out_h;
                    if running_h <= stopped_h + 20.0 {
                        self.fail(
                            format!(
                                "expected popover desired_height to grow when Running+Loading+Notice: stopped={stopped_h} running={running_h}"
                            ),
                            event_loop,
                        );
                        return;
                    }
                    let _ = win.window.request_inner_size(winit::dpi::LogicalSize::new(
                        modelrelay_ui::popover::POPOVER_WIDTH,
                        running_h,
                    ));
                    let scale = win.window.scale_factor() as f32;
                    win.resize(winit::dpi::PhysicalSize::new(
                        (modelrelay_ui::popover::POPOVER_WIDTH * scale).round() as u32,
                        (running_h * scale).round() as u32,
                    ));
                    if let Some((w, h, rgba)) = win.render_and_read_rgba(|ctx, dark| {
                        let _ = modelrelay_ui::popover::render_popover(ctx, &host.state, dark);
                    }) {
                        let row_has_border = |y: u32| -> bool {
                            let start = (y as usize) * (w as usize) * 4;
                            let mid = (w as usize / 4)..(w as usize * 3 / 4);
                            mid.into_iter().any(|x| {
                                let i = start + x * 4;
                                rgba[i] > 15 || rgba[i + 1] > 15 || rgba[i + 2] > 15
                            })
                        };
                        let col_has_border = |x: u32| -> bool {
                            let mid = (h as usize / 4)..(h as usize * 3 / 4);
                            mid.into_iter().any(|y| {
                                let i = (y * (w as usize) + x as usize) * 4;
                                rgba[i] > 15 || rgba[i + 1] > 15 || rgba[i + 2] > 15
                            })
                        };
                        let top_ok = (0..4.min(h)).any(row_has_border);
                        let bot_ok = (h.saturating_sub(4)..h).any(row_has_border);
                        let left_ok = (0..4.min(w)).any(col_has_border);
                        let right_ok = (w.saturating_sub(4)..w).any(col_has_border);
                        if !(top_ok && bot_ok && left_ok && right_ok) {
                            self.fail(
                                format!(
                                    "popover missing border edge(s): top={top_ok} bot={bot_ok} left={left_ok} right={right_ok} ({w}x{h})"
                                ),
                                event_loop,
                            );
                            return;
                        }
                    }
                }
                host.state.last_notice = None;
                let _ = running_h;
                self.step = 2;
                self.step_started = Instant::now();
            }
            // Step 2: Wait past POPOVER_BLUR_GRACE, then verify blur closes popover AND immediate click is debounced.
            2 => {
                if self.step_started.elapsed() < POPOVER_BLUR_GRACE + Duration::from_millis(60) {
                    return;
                }
                if host.popover_win.is_none() {
                    self.fail("popover unexpectedly disappeared while waiting", event_loop);
                    return;
                }
                host.handle_popover_focus(true, event_loop);
                host.handle_popover_focus(false, event_loop);
                if host.popover_win.is_some() || host.state.popover_open {
                    self.fail(
                        "popover did not close on blur after grace window",
                        event_loop,
                    );
                    return;
                }
                // Immediate LeftClick within debounce window must NOT bounce the popover back open.
                if let Some(ref tray) = host.tray {
                    let _ = tray.tx.send(TrayEvent::LeftClick(sample_anchor()));
                }
                host.drain_events();
                host.reconcile_windows(event_loop);
                if host.popover_win.is_some() || host.state.popover_open {
                    self.fail(
                        "popover bounced back open on tray click right after blur close",
                        event_loop,
                    );
                    return;
                }
                // Now open main companion window via DoubleClick.
                if let Some(ref tray) = host.tray {
                    let _ = tray.tx.send(TrayEvent::DoubleClick);
                }
                let _ = host.proxy.send_event(AppEvent::Wake);
                self.step = 3;
                self.step_started = Instant::now();
            }
            // Step 3: Verify main companion window renders all tabs, collapsed rail, and Setup Wizard, then hides cleanly.
            3 => {
                if host.main_win.is_none() {
                    if self.step_started.elapsed() > Duration::from_secs(3) {
                        self.fail(
                            "main companion window did not open on DoubleClick",
                            event_loop,
                        );
                    }
                    return;
                }
                let tabs = [
                    Tab::Overview,
                    Tab::Projects,
                    Tab::Settings,
                    Tab::Diagnostics,
                ];
                if let Some(ref mut win) = host.main_win {
                    for tab in tabs {
                        host.state.active_tab = tab;
                        for collapsed in [false, true] {
                            host.state.prefs.rail_collapsed = collapsed;
                            win.render(|ctx, dark| {
                                let _ = modelrelay_ui::window::render_main_window(
                                    ctx,
                                    &mut host.state,
                                    dark,
                                    &host.picker,
                                );
                            });
                        }
                    }
                    host.state.prefs.rail_collapsed = false;
                    host.state.active_tab = Tab::Settings;
                    for sec in [
                        SettingsSectionTab::RelayProfiles,
                        SettingsSectionTab::BackendDesktop,
                        SettingsSectionTab::Integrations,
                        SettingsSectionTab::PluginsPins,
                        SettingsSectionTab::AppUpdates,
                    ] {
                        host.state.settings.section = sec;
                        win.render(|ctx, dark| {
                            let _ = modelrelay_ui::window::render_main_window(
                                ctx,
                                &mut host.state,
                                dark,
                                &host.picker,
                            );
                        });
                    }
                    host.state.active_tab = Tab::Diagnostics;
                    for sec in [
                        DiagnosticsSectionTab::CaptureReport,
                        DiagnosticsSectionTab::OperatorLogs,
                    ] {
                        host.state.diagnostics.section = sec;
                        win.render(|ctx, dark| {
                            let _ = modelrelay_ui::window::render_main_window(
                                ctx,
                                &mut host.state,
                                dark,
                                &host.picker,
                            );
                        });
                    }
                }
                // Hide main window back to tray (simulating X click) -> 0 windows left.
                host.state.main_visible = false;
                host.reconcile_windows(event_loop);
                if host.main_win.is_some() || host.popover_win.is_some() {
                    self.fail("main window did not destroy on hide", event_loop);
                    return;
                }
                // Clean quit.
                host.dispatch_action(UiAction::QuitTray);
                host.reconcile_windows(event_loop);
                self.completed = true;
            }
            _ => {}
        }
    }
}

#[test]
fn automated_live_winit_opengl_tray_harness() {
    #[allow(unused_mut)]
    let mut builder = EventLoop::<AppEvent>::with_user_event();
    #[cfg(windows)]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    let event_loop = builder.build().expect("build winit event loop");
    let proxy = event_loop.create_proxy();

    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.snapshot = RelaySnapshot::Running(Box::new(sample_running_status()));
    state.pending = None;

    let failure = Arc::new(Mutex::new(None));
    let mut app = TrayHostApp {
        state,
        tray: Some(MockTray::new()),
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
        hook: Some(Box::new(ScriptedHarness::new(Arc::clone(&failure)))),
    };

    event_loop.run_app(&mut app).expect("run winit event loop");

    let fail_msg = failure.lock().unwrap().clone();
    assert!(fail_msg.is_none(), "tray harness failed: {fail_msg:?}");
    assert!(app.main_win.is_none());
    assert!(app.popover_win.is_none());
    assert!(app.state.quit_requested, "harness did not reach clean quit");
}
