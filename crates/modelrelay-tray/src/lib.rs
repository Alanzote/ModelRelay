//! Reusable `winit` + `egui_glow` tray & desktop companion host for ModelRelay.
//!
//! Starts with ZERO visible windows and ZERO OpenGL contexts allocated (0% CPU,
//! 0% GPU, 0 MiB VRAM while sitting in the notification area). Windows and their
//! GL surfaces are created lazily ONLY when the user opens the borderless tray
//! popover or the main companion window, and destroyed completely on dismiss/close.
use glow::HasContext;
use glutin::{
    config::ConfigTemplateBuilder,
    context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext},
    display::{GetGlDisplay, GlDisplay},
    prelude::*,
    surface::{Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface},
};
use glutin_winit::DisplayBuilder;
use modelrelay_tray_platform::{
    FilePicker, HostLifetime, IndependentHostOutcome, OsTheme, PlatformTray, SingleInstance,
    SingleInstanceOutcome, TrayAnchor, TrayEvent, TrayIconState, compute_popover_pos,
};

#[cfg(windows)]
mod platform_backend {
    pub use modelrelay_tray_windows::{
        WindowsHostLifetime as NativeHostLifetime, WindowsOsTheme as NativeOsTheme,
        WindowsSingleInstance as NativeSingleInstance,
        WindowsSingleInstanceGuard as NativeSingleInstanceGuard, WindowsTray as NativeTray,
    };
}

#[cfg(not(windows))]
mod platform_backend {
    use modelrelay_core::{Error, Result};
    use modelrelay_tray_platform::{
        HostLifetime, OsTheme, PlatformTray, SingleInstance, SingleInstanceOutcome, TrayEvent,
        TrayIconState,
    };
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };

    pub struct NativeSingleInstanceGuard;
    pub struct NativeSingleInstance;
    impl SingleInstance for NativeSingleInstance {
        type Guard = NativeSingleInstanceGuard;
        fn acquire_or_focus_existing() -> Result<(SingleInstanceOutcome, Option<Self::Guard>)> {
            Err(Error::Unsupported)
        }
    }

    pub struct NativeHostLifetime;
    impl HostLifetime for NativeHostLifetime {
        fn verify_independent_host() -> Result<()> {
            Err(Error::Unsupported)
        }
    }

    pub struct NativeOsTheme;
    impl OsTheme for NativeOsTheme {
        fn is_dark_mode() -> bool {
            true
        }
    }

    pub struct NativeTray {
        rx: mpsc::Receiver<TrayEvent>,
    }

    impl NativeTray {
        pub fn start_with_retry(
            _initial_icon: TrayIconState,
            _initial_tooltip: String,
            _wake: Arc<dyn Fn() + Send + Sync>,
            _retry_budget: Duration,
        ) -> Result<Self> {
            Err(Error::Unsupported)
        }
    }

    impl PlatformTray for NativeTray {
        fn set_state(&self, _icon: TrayIconState, _tooltip: &str) -> Result<()> {
            Err(Error::Unsupported)
        }
        fn events(&self) -> &mpsc::Receiver<TrayEvent> {
            &self.rx
        }
        fn shutdown(self) {}
    }
}

use platform_backend::{
    NativeHostLifetime, NativeOsTheme, NativeSingleInstance, NativeSingleInstanceGuard, NativeTray,
};

/// Cross-platform native file picker backed by `rfd`.
#[derive(Default)]
struct RfdFilePicker;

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
use modelrelay_ui::{
    AppState, UiAction, UiPrefs, WorkerCommand, WorkerHandle,
    popover::{POPOVER_ESTIMATED_HEIGHT, POPOVER_WIDTH, render_popover},
    prefs::MIN_WINDOW_SIZE,
    theme,
    window::render_main_window,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    env,
    ffi::CString,
    num::NonZeroU32,
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Theme as WinitTheme, Window, WindowAttributes, WindowId, WindowLevel},
};

#[cfg(windows)]
use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};

/// Grace period after popover reveal where transient focus loss (such as the Windows 11
/// taskbar overflow flyout closing and restoring focus to the prior window) re-asserts
/// foreground instead of dismissing the popover.
pub const POPOVER_BLUR_GRACE: Duration = Duration::from_millis(500);

/// Debounce window after a blur-dismissal so clicking the tray icon to close the popover
/// does not immediately bounce it back open.
pub const POPOVER_BLUR_DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug)]
pub enum AppEvent {
    Wake,
}

#[cfg(windows)]
fn fatal_dialog(message: &str) {
    use windows_sys::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::w,
    };
    let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
    // SAFETY: Both strings are NUL-terminated and live for the duration of the dialog.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            w!("ModelRelay"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn fatal_dialog(message: &str) {
    eprintln!("ModelRelay: {message}");
}

#[cfg(windows)]
pub fn apply_windows_rounded_corners(window: &Window) {
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
        },
    };
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = win32.hwnd.get() as HWND;
        let pref = DWMWCP_ROUNDSMALL;
        let no_border = DWMWA_COLOR_NONE;
        // SAFETY: hwnd is a live top-level window owned by this process; DwmSetWindowAttribute
        // ignores unsupported attributes cleanly on older Windows 10 builds.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&pref as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            // Suppress Windows 11's automatic DWM frame border so only our theme-matched
            // single 1px egui border renders (eliminating the double-border artifact).
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                (&no_border as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(not(windows))]
pub fn apply_windows_rounded_corners(_window: &Window) {}

#[cfg(windows)]
pub fn bring_to_foreground(window: &Window, restore: bool) {
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow},
    };
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = win32.hwnd.get() as HWND;
        // SAFETY: hwnd is a valid live window owned by this process on the UI thread.
        // Only call SW_RESTORE when minimized (IsIconic) so maximized windows keep their maximized state.
        unsafe {
            if restore && IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
pub fn bring_to_foreground(window: &Window, _restore: bool) {
    window.focus_window();
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayLaunchArgs {
    pub port: Option<u16>,
    pub no_relaunch: bool,
    pub login: bool,
    pub start_relay: bool,
    pub delay_secs: u16,
}

impl TrayLaunchArgs {
    pub fn from_env() -> Self {
        Self::parse_from(env::args().skip(1))
    }

    pub fn parse_from<I, S>(iter: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut parsed = Self::default();
        let mut args = iter.into_iter();
        while let Some(raw) = args.next() {
            let arg = raw.as_ref();
            if arg == "--port"
                && let Some(val) = args.next()
                && let Ok(port) = val.as_ref().parse::<u16>()
            {
                parsed.port = Some(port);
            } else if let Some(val) = arg.strip_prefix("--port=")
                && let Ok(port) = val.parse::<u16>()
            {
                parsed.port = Some(port);
            } else if arg == "--delay"
                && let Some(val) = args.next()
                && let Ok(secs) = val.as_ref().parse::<u16>()
            {
                parsed.delay_secs = secs.min(modelrelay_ui::MAX_LOGIN_DELAY_SECS);
            } else if let Some(val) = arg.strip_prefix("--delay=")
                && let Ok(secs) = val.parse::<u16>()
            {
                parsed.delay_secs = secs.min(modelrelay_ui::MAX_LOGIN_DELAY_SECS);
            } else if arg == "--no-relaunch" {
                parsed.no_relaunch = true;
            } else if arg == "--login" {
                parsed.login = true;
            } else if arg == "--start-relay" {
                parsed.start_relay = true;
            }
        }
        parsed
    }

    pub fn to_relaunch_args(&self) -> String {
        let mut parts = Vec::new();
        if let Some(port) = self.port {
            parts.push(format!("--port {port}"));
        }
        if self.login {
            parts.push("--login".to_owned());
        }
        if self.start_relay {
            parts.push("--start-relay".to_owned());
        }
        if self.delay_secs > 0 {
            parts.push(format!("--delay {}", self.delay_secs));
        }
        parts.push("--no-relaunch".to_owned());
        parts.join(" ")
    }
}

fn install_dir() -> Result<PathBuf, &'static str> {
    let exe = env::current_exe().map_err(|_| "Could not locate the ModelRelay tray executable.")?;
    exe.parent()
        .map(PathBuf::from)
        .ok_or("Could not resolve the ModelRelay installation directory.")
}

/// Self-contained on-demand `winit` + `glutin` + `egui_glow` window surface.
/// Destroyed completely when hidden/closed so idle tray holds 0 GL surfaces / 0 VRAM.
pub struct GlEguiWindow {
    pub window: Window,
    gl: Arc<glow::Context>,
    gl_ctx: PossiblyCurrentContext,
    gl_surface: Surface<WindowSurface>,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    painter: egui_glow::Painter,
    pub revealed: bool,
    pub dark: bool,
    pub opened_at: Instant,
    pub saw_focus: bool,
    pub blur_reasserted: bool,
}

impl GlEguiWindow {
    pub fn create(
        event_loop: &ActiveEventLoop,
        attrs: WindowAttributes,
        theme_pref: modelrelay_ui::ThemePreference,
        os_dark: bool,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<Self, String> {
        let initial_dark = theme::resolve_dark_mode(theme_pref, os_dark);
        let winit_theme = if initial_dark {
            WinitTheme::Dark
        } else {
            WinitTheme::Light
        };
        let template = ConfigTemplateBuilder::new()
            .with_alpha_size(8)
            .with_depth_size(0)
            .with_stencil_size(0);
        let display_builder = DisplayBuilder::new()
            .with_preference(glutin_winit::ApiPreference::FallbackEgl)
            .with_window_attributes(Some(
                attrs.with_visible(false).with_theme(Some(winit_theme)),
            ));

        let (window_opt, gl_config) = display_builder
            .build(event_loop, template, |mut configs| {
                configs.next().expect("no OpenGL config available")
            })
            .map_err(|e| format!("failed to build GL display/window: {e}"))?;
        let window = window_opt.ok_or_else(|| "window creation returned None".to_owned())?;
        let raw_handle = window
            .window_handle()
            .map_err(|e| format!("window handle error: {e}"))?
            .as_raw();

        let gl_display = gl_config.display();
        let ctx_attrs = ContextAttributesBuilder::new().build(Some(raw_handle));
        let fallback_attrs = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(None))
            .build(Some(raw_handle));
        let not_current = unsafe {
            gl_display
                .create_context(&gl_config, &ctx_attrs)
                .or_else(|_| gl_display.create_context(&gl_config, &fallback_attrs))
        }
        .map_err(|e| format!("failed to create OpenGL context: {e}"))?;

        let size = window.inner_size();
        let width = NonZeroU32::new(size.width.max(1)).expect("non-zero");
        let height = NonZeroU32::new(size.height.max(1)).expect("non-zero");
        let surface_attrs =
            SurfaceAttributesBuilder::<WindowSurface>::new().build(raw_handle, width, height);
        let gl_surface = unsafe { gl_display.create_window_surface(&gl_config, &surface_attrs) }
            .map_err(|e| format!("failed to create OpenGL surface: {e}"))?;

        let gl_ctx = not_current
            .make_current(&gl_surface)
            .map_err(|e| format!("failed to activate OpenGL context: {e}"))?;
        let _ = gl_surface.set_swap_interval(&gl_ctx, SwapInterval::DontWait);

        let gl = Arc::new(unsafe {
            glow::Context::from_loader_function(|sym| {
                CString::new(sym)
                    .ok()
                    .map_or(std::ptr::null(), |s| gl_display.get_proc_address(&s))
            })
        });
        let painter = egui_glow::Painter::new(gl.clone(), "", None, true)
            .map_err(|e| format!("failed to initialize egui_glow painter: {e}"))?;

        let egui_ctx = egui::Context::default();
        theme::install_fonts(&egui_ctx);
        let dark = theme::apply_theme(&egui_ctx, theme_pref, os_dark);
        egui_ctx.set_request_repaint_callback(move |_info| {
            let _ = proxy.send_event(AppEvent::Wake);
        });
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            None,
            Some(painter.max_texture_side()),
        );

        Ok(Self {
            window,
            gl,
            gl_ctx,
            gl_surface,
            egui_ctx,
            egui_state,
            painter,
            revealed: false,
            dark,
            opened_at: Instant::now(),
            saw_focus: false,
            blur_reasserted: false,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 && self.gl_ctx.make_current(&self.gl_surface).is_ok() {
            self.gl_surface.resize(
                &self.gl_ctx,
                NonZeroU32::new(size.width).expect("non-zero"),
                NonZeroU32::new(size.height).expect("non-zero"),
            );
        }
    }

    pub fn apply_theme(&mut self, pref: modelrelay_ui::ThemePreference, os_dark: bool) {
        self.dark = theme::apply_theme(&self.egui_ctx, pref, os_dark);
        self.window.set_theme(Some(if self.dark {
            WinitTheme::Dark
        } else {
            WinitTheme::Light
        }));
    }

    /// Render one frame without revealing a hidden window (used to measure exact layout height
    /// before initial reveal so the popover opens cleanly at its fitted size with zero flicker).
    pub fn render_measure_hidden(&mut self, build_ui: impl FnMut(&egui::Context, bool)) {
        let _ = self.render_inner(build_ui, false, false);
    }

    /// Render one frame and read back the freshly drawn back-buffer RGBA pixels (top-down)
    /// right before `swap_buffers`, which is deterministic across all Windows WGL swapchains.
    pub fn render_and_read_rgba(
        &mut self,
        build_ui: impl FnMut(&egui::Context, bool),
    ) -> Option<(u32, u32, Vec<u8>)> {
        self.render_inner(build_ui, true, true)
    }

    pub fn render(&mut self, build_ui: impl FnMut(&egui::Context, bool)) {
        let _ = self.render_inner(build_ui, false, true);
    }

    fn render_inner(
        &mut self,
        mut build_ui: impl FnMut(&egui::Context, bool),
        capture: bool,
        allow_reveal: bool,
    ) -> Option<(u32, u32, Vec<u8>)> {
        if self.gl_ctx.make_current(&self.gl_surface).is_err() {
            return None;
        }
        let raw_input = self.egui_state.take_egui_input(&self.window);
        let dark = self.dark;
        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            build_ui(ctx, dark);
        });
        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output);
        let clipped = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        let size = self.window.inner_size();
        let dims = [size.width.max(1), size.height.max(1)];
        let bg = self
            .egui_ctx
            .style()
            .visuals
            .panel_fill
            .to_normalized_gamma_f32();
        self.painter.clear(dims, bg);
        self.painter.paint_and_update_textures(
            dims,
            full_output.pixels_per_point,
            &clipped,
            &full_output.textures_delta,
        );
        let captured = if capture && size.width > 0 && size.height > 0 {
            let w = size.width as usize;
            let h = size.height as usize;
            let mut raw = vec![0u8; w * h * 4];
            // SAFETY: GL context is current, we just rendered to GL_BACK before swap_buffers,
            // and `raw` has exact size w * h * 4 for RGBA/UNSIGNED_BYTE.
            unsafe {
                self.gl.read_buffer(glow::BACK);
                self.gl.finish();
                self.gl.read_pixels(
                    0,
                    0,
                    size.width as i32,
                    size.height as i32,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::Slice(Some(raw.as_mut_slice())),
                );
            }
            let row_bytes = w * 4;
            let mut top_down = vec![0u8; w * h * 4];
            for y in 0..h {
                let src = (h - 1 - y) * row_bytes;
                let dst = y * row_bytes;
                top_down[dst..dst + row_bytes].copy_from_slice(&raw[src..src + row_bytes]);
            }
            Some((size.width, size.height, top_down))
        } else {
            None
        };
        let _ = self.gl_surface.swap_buffers(&self.gl_ctx);

        if allow_reveal && !self.revealed {
            self.revealed = true;
            self.opened_at = Instant::now();
            self.saw_focus = false;
            self.blur_reasserted = false;
            self.window.set_visible(true);
            bring_to_foreground(&self.window, false);
            self.window.focus_window();
            self.window.request_redraw();
        } else if allow_reveal
            && full_output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|v| v.repaint_delay.is_zero())
        {
            self.window.request_redraw();
        }
        captured
    }
}

impl Drop for GlEguiWindow {
    fn drop(&mut self) {
        if self.gl_ctx.make_current(&self.gl_surface).is_ok() {
            self.painter.destroy();
        }
    }
}

/// Optional test hook invoked by automated desktop harness tests inside the live `winit` event loop.
pub trait HarnessHook<T: PlatformTray, P: FilePicker> {
    fn on_tick(&mut self, host: &mut TrayHostApp<T, P>, event_loop: &ActiveEventLoop);
}

pub struct NoopHarness;
impl<T: PlatformTray, P: FilePicker> HarnessHook<T, P> for NoopHarness {
    fn on_tick(&mut self, _host: &mut TrayHostApp<T, P>, _event_loop: &ActiveEventLoop) {}
}

pub struct TrayHostApp<T: PlatformTray, P: FilePicker> {
    pub state: AppState,
    pub tray: Option<T>,
    pub worker: Option<WorkerHandle>,
    pub picker: P,
    pub proxy: EventLoopProxy<AppEvent>,
    pub _instance_guard: Option<NativeSingleInstanceGuard>,
    pub main_win: Option<GlEguiWindow>,
    pub popover_win: Option<GlEguiWindow>,
    pub last_poll: Instant,
    pub last_icon_state: Option<(TrayIconState, String)>,
    pub pending_focus_main: bool,
    pub last_popover_blur_close: Option<Instant>,
    pub hook: Option<Box<dyn HarnessHook<T, P>>>,
}

impl<T: PlatformTray, P: FilePicker> TrayHostApp<T, P> {
    pub fn sync_tray_icon(&mut self) {
        let sum = self.state.tray_summary();
        let next = (sum.icon, sum.tooltip);
        if self.last_icon_state.as_ref() != Some(&next) {
            if let Some(ref tray) = self.tray {
                let _ = tray.set_state(next.0, &next.1);
            }
            self.last_icon_state = Some(next);
        }
    }

    pub fn send_worker(&self, cmd: WorkerCommand) {
        if let Some(ref worker) = self.worker {
            let _ = worker.send(cmd);
        }
    }

    pub fn drain_events(&mut self) {
        if let Some(ref tray) = self.tray {
            let tray_events: Vec<_> = tray.events().try_iter().collect();
            for ev in tray_events {
                // Debounce tray click right after blur-dismissal so clicking the tray icon
                // to close an open popover does not immediately bounce it back open.
                if matches!(ev, TrayEvent::LeftClick(_) | TrayEvent::RightClick(_))
                    && !self.state.popover_open
                    && self
                        .last_popover_blur_close
                        .is_some_and(|t| t.elapsed() < POPOVER_BLUR_DEBOUNCE)
                {
                    self.last_popover_blur_close = None;
                    continue;
                }
                let was_main = self.state.main_visible;
                let cmds = self.state.handle_tray_event(ev);
                if self.state.main_visible && (!was_main || self.main_win.is_some()) {
                    self.pending_focus_main = true;
                }
                for cmd in cmds {
                    self.send_worker(cmd);
                }
            }
        }
        let worker_events: Vec<_> = self
            .worker
            .as_ref()
            .map(|w| w.events().try_iter().collect())
            .unwrap_or_default();
        for ev in worker_events {
            for cmd in self.state.apply_worker_event(ev) {
                self.send_worker(cmd);
            }
        }
        self.sync_tray_icon();
    }

    pub fn dispatch_action(&mut self, action: UiAction) {
        let was_main = self.state.main_visible;
        for cmd in self.state.handle_action(action) {
            self.send_worker(cmd);
        }
        if self.state.main_visible && !was_main {
            self.pending_focus_main = true;
        }
        self.sync_tray_icon();
    }

    pub fn maybe_poll(&mut self) {
        let interval = Duration::from_secs(self.state.poll_interval_secs());
        if self.last_poll.elapsed() >= interval {
            self.last_poll = Instant::now();
            if self.state.pending.is_none() {
                self.send_worker(WorkerCommand::Inspect);
                if self.state.main_visible
                    && !self.state.setup.active
                    && self.state.active_tab == modelrelay_ui::Tab::Overview
                {
                    self.send_worker(WorkerCommand::LoadOverviewExtras);
                }
                if !self.state.updates.busy
                    && modelrelay_ui::should_run_periodic_update_check(&self.state.install_dir)
                {
                    self.state.updates.busy = true;
                    self.send_worker(WorkerCommand::CheckForUpdates { channel: None });
                }
            }
        }
    }

    pub fn handle_popover_focus(&mut self, focused: bool, event_loop: &ActiveEventLoop) {
        if let Some(ref mut win) = self.popover_win {
            if focused {
                win.saw_focus = true;
            } else if win.opened_at.elapsed() <= POPOVER_BLUR_GRACE {
                // Windows 11 system tray overflow (`^`) closes shortly after click and
                // temporarily returns focus to the previous window; re-assert foreground once.
                if !win.blur_reasserted {
                    win.blur_reasserted = true;
                    bring_to_foreground(&win.window, false);
                    win.window.focus_window();
                }
            } else if win.saw_focus || win.opened_at.elapsed() > POPOVER_BLUR_GRACE {
                self.state.popover_open = false;
                self.last_popover_blur_close = Some(Instant::now());
                self.reconcile_windows(event_loop);
            }
        }
    }

    fn default_popover_anchor(&self) -> TrayAnchor {
        self.state.popover_anchor.unwrap_or(TrayAnchor {
            rect: modelrelay_tray_platform::AnchorRect {
                x: 1600.0,
                y: 1000.0,
                width: 24.0,
                height: 24.0,
            },
            work_area: modelrelay_tray_platform::MonitorWorkArea::default(),
        })
    }

    fn apply_popover_geometry(
        win: &mut GlEguiWindow,
        anchor: TrayAnchor,
        desired_height: f32,
    ) -> bool {
        let win_scale = win.window.scale_factor() as f32;
        let current_h = if win_scale > 0.25 {
            win.window.inner_size().height as f32 / win_scale
        } else {
            POPOVER_ESTIMATED_HEIGHT
        };
        if (desired_height - current_h).abs() <= 1.5 {
            return false;
        }
        let anchor_scale =
            if anchor.work_area.scale_factor.is_finite() && anchor.work_area.scale_factor > 0.25 {
                anchor.work_area.scale_factor
            } else {
                1.0
            };
        let [px, py] = compute_popover_pos(anchor, [POPOVER_WIDTH, desired_height]);
        let phys_x = (px * anchor_scale).round() as i32;
        let phys_y = (py * anchor_scale).round() as i32;
        let _ = win
            .window
            .request_inner_size(LogicalSize::new(POPOVER_WIDTH, desired_height));
        let phys_w = (POPOVER_WIDTH * win_scale.max(0.5)).round() as u32;
        let phys_h = (desired_height * win_scale.max(0.5)).round() as u32;
        win.resize(PhysicalSize::new(phys_w, phys_h));
        win.window
            .set_outer_position(PhysicalPosition::new(phys_x, phys_y));
        true
    }

    pub fn reconcile_windows(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.quit_requested {
            self.popover_win = None;
            self.main_win = None;
            if let Some(tray) = self.tray.take() {
                tray.shutdown();
            }
            event_loop.exit();
            return;
        }

        // 1. Popover window lifecycle
        if self.state.popover_open {
            if self.popover_win.is_none() {
                let anchor = self.default_popover_anchor();
                let scale = if anchor.work_area.scale_factor.is_finite()
                    && anchor.work_area.scale_factor > 0.25
                {
                    anchor.work_area.scale_factor
                } else {
                    1.0
                };
                let [px, py] =
                    compute_popover_pos(anchor, [POPOVER_WIDTH, POPOVER_ESTIMATED_HEIGHT]);
                let phys_x = (px * scale).round() as i32;
                let phys_y = (py * scale).round() as i32;
                #[allow(unused_mut)]
                let mut attrs = WindowAttributes::default()
                    .with_title("ModelRelay Popover")
                    .with_decorations(false)
                    .with_resizable(false)
                    .with_window_level(WindowLevel::AlwaysOnTop)
                    .with_inner_size(LogicalSize::new(POPOVER_WIDTH, POPOVER_ESTIMATED_HEIGHT))
                    .with_position(PhysicalPosition::new(phys_x, phys_y));
                #[cfg(windows)]
                {
                    attrs = attrs.with_skip_taskbar(true);
                }
                match GlEguiWindow::create(
                    event_loop,
                    attrs,
                    self.state.prefs.theme,
                    self.state.os_dark,
                    self.proxy.clone(),
                ) {
                    Ok(mut win) => {
                        apply_windows_rounded_corners(&win.window);
                        // Measure natural content height while still hidden, fit height + anchor,
                        // then render and reveal cleanly on the exact fitted surface.
                        let mut measured_h = POPOVER_ESTIMATED_HEIGHT;
                        win.render_measure_hidden(|ctx, dark| {
                            let out = render_popover(ctx, &self.state, dark);
                            measured_h = out.desired_height;
                        });
                        Self::apply_popover_geometry(&mut win, anchor, measured_h);
                        let mut pop_action = None;
                        win.render(|ctx, dark| {
                            let out = render_popover(ctx, &self.state, dark);
                            pop_action = out.action;
                        });
                        self.popover_win = Some(win);
                        if let Some(act) = pop_action {
                            self.dispatch_action(act);
                        }
                    }
                    Err(_) => {
                        self.state.popover_open = false;
                    }
                }
            } else if let Some(ref win) = self.popover_win {
                win.window.request_redraw();
            }
        } else if self.popover_win.is_some() {
            self.popover_win = None;
        }

        // 2. Main companion window lifecycle
        if self.state.main_visible {
            if self.main_win.is_none() {
                let [w, h] = self.state.prefs.effective_window_size();
                #[allow(unused_mut)]
                let mut attrs = WindowAttributes::default()
                    .with_title("ModelRelay")
                    .with_inner_size(LogicalSize::new(w, h))
                    .with_min_inner_size(LogicalSize::new(MIN_WINDOW_SIZE[0], MIN_WINDOW_SIZE[1]));
                #[cfg(windows)]
                {
                    let small_icon =
                        winit::window::Icon::from_resource(1, Some(PhysicalSize::new(16, 16)))
                            .ok()
                            .or_else(|| winit::window::Icon::from_resource(1, None).ok());
                    let big_icon =
                        winit::window::Icon::from_resource(1, Some(PhysicalSize::new(32, 32)))
                            .ok()
                            .or_else(|| winit::window::Icon::from_resource(1, None).ok());
                    attrs = attrs
                        .with_window_icon(small_icon)
                        .with_taskbar_icon(big_icon);
                }
                match GlEguiWindow::create(
                    event_loop,
                    attrs,
                    self.state.prefs.theme,
                    self.state.os_dark,
                    self.proxy.clone(),
                ) {
                    Ok(mut win) => {
                        let picker = &self.picker;
                        let mut actions = Vec::new();
                        win.render(|ctx, dark| {
                            let out = render_main_window(ctx, &mut self.state, dark, picker);
                            actions = out.actions;
                        });
                        self.main_win = Some(win);
                        self.pending_focus_main = false;
                        for act in actions {
                            self.dispatch_action(act);
                        }
                    }
                    Err(_) => {
                        self.state.main_visible = false;
                    }
                }
            } else if let Some(ref win) = self.main_win {
                if self.pending_focus_main {
                    self.pending_focus_main = false;
                    if win.window.is_minimized() == Some(true) {
                        win.window.set_minimized(false);
                    }
                    bring_to_foreground(&win.window, true);
                    win.window.focus_window();
                }
                win.window.request_redraw();
            }
        } else if self.main_win.is_some() {
            self.main_win = None;
        }
    }

    fn run_hook(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(mut hook) = self.hook.take() {
            hook.on_tick(self, event_loop);
            self.hook = Some(hook);
        }
    }
}

impl<T: PlatformTray, P: FilePicker> ApplicationHandler<AppEvent> for TrayHostApp<T, P> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // Tray-first: create ZERO windows on startup.
        self.run_hook(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.drain_events();
            self.maybe_poll();
            self.reconcile_windows(event_loop);
            self.run_hook(event_loop);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: AppEvent) {
        self.drain_events();
        self.maybe_poll();
        self.reconcile_windows(event_loop);
        self.run_hook(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self
            .popover_win
            .as_ref()
            .is_some_and(|w| w.id() == window_id)
        {
            match event {
                WindowEvent::CloseRequested => {
                    self.state.popover_open = false;
                    self.reconcile_windows(event_loop);
                    return;
                }
                WindowEvent::Focused(focused) => {
                    self.handle_popover_focus(focused, event_loop);
                    return;
                }
                WindowEvent::Resized(size) => {
                    if let Some(ref mut win) = self.popover_win {
                        win.resize(size);
                    }
                }
                WindowEvent::RedrawRequested => {
                    self.drain_events();
                    let anchor = self.default_popover_anchor();
                    let mut pop_action = None;
                    let mut desired_h = None;
                    if let Some(ref mut win) = self.popover_win {
                        win.render(|ctx, dark| {
                            let out = render_popover(ctx, &self.state, dark);
                            pop_action = out.action;
                            desired_h = Some(out.desired_height);
                        });
                        if let Some(h) = desired_h
                            && Self::apply_popover_geometry(win, anchor, h)
                        {
                            win.window.request_redraw();
                        }
                    }
                    if let Some(act) = pop_action {
                        self.dispatch_action(act);
                        self.reconcile_windows(event_loop);
                    }
                    return;
                }
                other => {
                    if let Some(ref mut win) = self.popover_win {
                        let resp = win.egui_state.on_window_event(&win.window, &other);
                        if resp.repaint {
                            win.window.request_redraw();
                        }
                    }
                    return;
                }
            }
            return;
        }

        if self.main_win.as_ref().is_some_and(|w| w.id() == window_id) {
            match event {
                WindowEvent::CloseRequested => {
                    let _ = self.state.prefs.save(&self.state.install_dir);
                    self.state.main_visible = false;
                    self.reconcile_windows(event_loop);
                }
                WindowEvent::Resized(size) => {
                    if let Some(ref mut win) = self.main_win {
                        win.resize(size);
                        let scale = win.window.scale_factor() as f32;
                        if size.width > 0 && size.height > 0 && scale > 0.25 {
                            self.state.prefs.window_size =
                                Some([size.width as f32 / scale, size.height as f32 / scale]);
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    self.drain_events();
                    let mut actions = Vec::new();
                    let mut theme_changed = None;
                    let mut port_changed = None;
                    let mut rail_collapsed_changed = None;
                    if let Some(ref mut win) = self.main_win {
                        let picker = &self.picker;
                        win.render(|ctx, dark| {
                            let out = render_main_window(ctx, &mut self.state, dark, picker);
                            actions = out.actions;
                            theme_changed = out.theme_changed;
                            port_changed = out.port_changed;
                            rail_collapsed_changed = out.rail_collapsed_changed;
                        });
                    }
                    let mut save_prefs = false;
                    if let Some(pref) = theme_changed {
                        self.state.prefs.theme = pref;
                        if let Some(ref mut win) = self.main_win {
                            win.apply_theme(pref, self.state.os_dark);
                        }
                        if let Some(ref mut win) = self.popover_win {
                            win.apply_theme(pref, self.state.os_dark);
                        }
                        save_prefs = true;
                    }
                    if let Some(port) = port_changed {
                        self.state.port = port;
                        self.state.prefs.default_port = Some(port);
                        save_prefs = true;
                    }
                    if let Some(collapsed) = rail_collapsed_changed {
                        self.state.prefs.rail_collapsed = collapsed;
                        save_prefs = true;
                    }
                    if save_prefs {
                        let _ = self.state.prefs.save(&self.state.install_dir);
                    }
                    let had_actions = !actions.is_empty();
                    for act in actions {
                        self.dispatch_action(act);
                    }
                    if !actions_empty_or_changed(
                        self.state.main_visible,
                        self.state.popover_open,
                        self.state.quit_requested,
                        self.main_win.is_some(),
                        self.popover_win.is_some(),
                    ) {
                        self.reconcile_windows(event_loop);
                    } else if had_actions && let Some(ref win) = self.main_win {
                        win.window.request_redraw();
                    }
                }
                other => {
                    if let Some(ref mut win) = self.main_win {
                        let resp = win.egui_state.on_window_event(&win.window, &other);
                        if resp.repaint {
                            win.window.request_redraw();
                        }
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.quit_requested {
            self.reconcile_windows(event_loop);
            return;
        }
        if self.hook.is_some() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(25),
            ));
            return;
        }
        let interval = Duration::from_secs(self.state.poll_interval_secs());
        let next_poll = self.last_poll + interval;
        event_loop.set_control_flow(ControlFlow::WaitUntil(next_poll));
    }
}

fn actions_empty_or_changed(
    main_visible: bool,
    popover_open: bool,
    quit_requested: bool,
    has_main: bool,
    has_popover: bool,
) -> bool {
    !quit_requested && main_visible == has_main && popover_open == has_popover
}

fn run() -> Result<(), String> {
    let args = TrayLaunchArgs::from_env();
    let lifetime_err = || {
        "ModelRelay tray must run outside a transient launcher job. Open ModelRelay directly from File Explorer."
            .to_owned()
    };
    if args.no_relaunch {
        NativeHostLifetime::verify_independent_host().map_err(|_| lifetime_err())?;
    } else {
        let relaunch_args = args.to_relaunch_args();
        if NativeHostLifetime::ensure_independent_host(&relaunch_args)
            .map_err(|_| lifetime_err())?
            == IndependentHostOutcome::RelaunchedIndependent
        {
            return Ok(());
        }
    }

    let (outcome, guard_opt) = NativeSingleInstance::acquire_or_focus_existing()
        .map_err(|_| "Could not acquire the ModelRelay tray single-instance lock.".to_owned())?;
    if outcome == SingleInstanceOutcome::FocusedExisting {
        return Ok(());
    }
    let instance_guard = guard_opt.ok_or_else(|| "Single-instance guard missing.".to_owned())?;

    let dir = install_dir().map_err(str::to_owned)?;
    let prefs = UiPrefs::load(&dir);
    let os_dark = NativeOsTheme::is_dark_mode();
    let mut state = AppState::new(dir.clone(), args.port, prefs, os_dark);
    if args.login && args.start_relay {
        state = state.with_login_start(args.delay_secs);
    }
    let initial_summary = state.tray_summary();

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| format!("Could not initialize the desktop event loop: {e}"))?;
    let proxy = event_loop.create_proxy();

    let wake_proxy = proxy.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake_proxy.send_event(AppEvent::Wake);
    });

    let retry_budget = if args.login {
        Duration::from_secs(30)
    } else {
        Duration::ZERO
    };
    let tray = NativeTray::start_with_retry(
        initial_summary.icon,
        initial_summary.tooltip,
        wake.clone(),
        retry_budget,
    )
    .map_err(|_| "Could not create the system tray icon.".to_owned())?;
    let _ = modelrelay_ui::run_update_deferred_cleanup(&dir);
    let worker = WorkerHandle::spawn(dir, wake)
        .map_err(|_| "Could not start the ModelRelay background worker.".to_owned())?;
    let _ = worker.send(WorkerCommand::Inspect);
    let _ = worker.send(WorkerCommand::RefreshProjectsBadge);
    let _ = worker.send(WorkerCommand::LoadUpdateStatus);

    let mut app = TrayHostApp {
        state,
        tray: Some(tray),
        worker: Some(worker),
        picker: RfdFilePicker,
        proxy,
        _instance_guard: Some(instance_guard),
        main_win: None,
        popover_win: None,
        last_poll: Instant::now(),
        last_icon_state: None,
        pending_focus_main: false,
        last_popover_blur_close: None,
        hook: None,
    };

    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("ModelRelay desktop event loop exited with error: {e}"))
}

pub fn run_main() -> ExitCode {
    if let Err(message) = run() {
        fatal_dialog(&message);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_launch_args_parse_and_preserve_relaunch_flags() {
        let parsed = TrayLaunchArgs::parse_from([
            "--login",
            "--start-relay",
            "--port",
            "1238",
            "--delay=15",
        ]);
        assert_eq!(
            parsed,
            TrayLaunchArgs {
                port: Some(1238),
                no_relaunch: false,
                login: true,
                start_relay: true,
                delay_secs: 15,
            }
        );
        assert_eq!(
            parsed.to_relaunch_args(),
            "--port 1238 --login --start-relay --delay 15 --no-relaunch"
        );

        let clamped = TrayLaunchArgs::parse_from(["--login", "--delay", "999", "--no-relaunch"]);
        assert_eq!(clamped.delay_secs, modelrelay_ui::MAX_LOGIN_DELAY_SECS);
        assert!(clamped.no_relaunch);
        assert!(!clamped.start_relay);
    }
}
