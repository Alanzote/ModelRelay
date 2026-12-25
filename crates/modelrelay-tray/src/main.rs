//! Standalone ModelRelay `eframe` + `glow` tray & desktop companion binary.
//!
//! Runs a persistent sleeping event loop with zero continuous redraws when hidden:
//! repaints are driven exclusively by OS tray events, background worker completions,
//! and bounded status-poll timers (`2 s` visible/busy, `5 s` hidden+idle).
#![cfg_attr(windows, windows_subsystem = "windows")]

use eframe::egui;
use modelrelay_tray_platform::{
    HostLifetime, OsTheme, PlatformTray, SingleInstance, SingleInstanceOutcome, compute_popover_pos,
};
use modelrelay_tray_windows::{
    RfdFilePicker, WindowsHostLifetime, WindowsOsTheme, WindowsSingleInstance,
    WindowsSingleInstanceGuard, WindowsTray,
};
use modelrelay_ui::{
    AppState, UiPrefs, WorkerCommand, WorkerHandle,
    popover::{POPOVER_ESTIMATED_HEIGHT, POPOVER_WIDTH, render_popover},
    prefs::MIN_WINDOW_SIZE,
    theme,
    window::render_main_window,
};
use std::{
    env,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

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

fn parse_cli_port() -> Option<u16> {
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--port"
            && let Some(val) = args.next()
            && let Ok(port) = val.parse::<u16>()
        {
            return Some(port);
        }
        if let Some(val) = arg.strip_prefix("--port=")
            && let Ok(port) = val.parse::<u16>()
        {
            return Some(port);
        }
    }
    None
}

fn install_dir() -> Result<PathBuf, &'static str> {
    let exe = env::current_exe().map_err(|_| "Could not locate modelrelay-tray.exe.")?;
    exe.parent()
        .map(PathBuf::from)
        .ok_or("Could not resolve the ModelRelay installation directory.")
}

struct CompanionApp {
    state: AppState,
    tray: WindowsTray,
    worker: WorkerHandle,
    picker: RfdFilePicker,
    _instance_guard: WindowsSingleInstanceGuard,
    dark: bool,
    was_main_visible: bool,
    was_popover_open: bool,
    popover_opened_at: Option<Instant>,
    popover_saw_focus: bool,
    last_poll: Instant,
    last_icon_state: Option<(modelrelay_tray_platform::TrayIconState, String)>,
}

impl CompanionApp {
    fn sync_tray_icon(&mut self) {
        let sum = self.state.tray_summary();
        let next = (sum.icon, sum.tooltip);
        if self.last_icon_state.as_ref() != Some(&next) {
            let _ = self.tray.set_state(next.0, &next.1);
            self.last_icon_state = Some(next);
        }
    }

    fn drain_events(&mut self) {
        let tray_events: Vec<_> = self.tray.events().try_iter().collect();
        for ev in tray_events {
            let was_open = self.state.popover_open;
            let cmds = self.state.handle_tray_event(ev);
            if !was_open && self.state.popover_open {
                self.popover_opened_at = Some(Instant::now());
                self.popover_saw_focus = false;
            }
            for cmd in cmds {
                let _ = self.worker.send(cmd);
            }
        }
        let worker_events: Vec<_> = self.worker.events().try_iter().collect();
        for ev in worker_events {
            for cmd in self.state.apply_worker_event(ev) {
                let _ = self.worker.send(cmd);
            }
        }
        self.sync_tray_icon();
    }

    fn maybe_poll(&mut self) {
        let interval = Duration::from_secs(self.state.poll_interval_secs());
        if self.last_poll.elapsed() >= interval {
            self.last_poll = Instant::now();
            if self.state.pending.is_none() {
                let _ = self.worker.send(WorkerCommand::Inspect);
            }
        }
    }

    fn dispatch_action(&mut self, action: modelrelay_ui::UiAction) {
        for cmd in self.state.handle_action(action) {
            let _ = self.worker.send(cmd);
        }
        self.sync_tray_icon();
    }
}

impl eframe::App for CompanionApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();
        self.maybe_poll();

        // Handle OS close button (`X`) on the main companion window:
        // hide back to tray without stopping the relay or exiting the tray host.
        if ctx.input(|i| i.viewport().close_requested()) && !self.state.quit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.state.main_visible = false;
        }

        if self.state.quit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // Apply visibility transitions on the main companion window cleanly.
        if self.state.main_visible != self.was_main_visible {
            self.was_main_visible = self.state.main_visible;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.state.main_visible));
            if self.state.main_visible {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        // Render main companion window only when visible.
        if self.state.main_visible {
            let output = render_main_window(ctx, &mut self.state, self.dark, &self.picker);
            let mut save_prefs = false;
            if let Some(pref) = output.theme_changed {
                self.state.prefs.theme = pref;
                self.dark = theme::apply_theme(ctx, pref, self.state.os_dark);
                save_prefs = true;
            }
            if let Some(port) = output.port_changed {
                self.state.port = port;
                self.state.prefs.default_port = Some(port);
                save_prefs = true;
            }
            if save_prefs {
                let _ = self.state.prefs.save(&self.state.install_dir);
            }
            for act in output.actions {
                self.dispatch_action(act);
            }
        }

        // Render borderless always-on-top tray popover viewport when open.
        let popover_id = egui::ViewportId::from_hash_of("modelrelay_tray_popover");
        if self.state.popover_open {
            let mut builder = egui::ViewportBuilder::default()
                .with_title("ModelRelay Popover")
                .with_decorations(false)
                .with_always_on_top()
                .with_taskbar(false)
                .with_resizable(false)
                .with_inner_size([POPOVER_WIDTH, POPOVER_ESTIMATED_HEIGHT]);
            if let Some(anchor) = self.state.popover_anchor {
                let pos = compute_popover_pos(anchor, [POPOVER_WIDTH, POPOVER_ESTIMATED_HEIGHT]);
                builder = builder.with_position(pos);
            }
            let just_opened = !self.was_popover_open;
            self.was_popover_open = true;

            let mut pop_action = None;
            let mut dismiss = false;
            let opened_at = self.popover_opened_at;
            let mut saw_focus = self.popover_saw_focus;
            ctx.show_viewport_immediate(popover_id, builder, |pop_ctx, _class| {
                if just_opened {
                    pop_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let focused = pop_ctx.input(|i| i.focused);
                if focused {
                    saw_focus = true;
                }
                if pop_ctx.input(|i| i.viewport().close_requested())
                    || (saw_focus
                        && !focused
                        && opened_at.is_some_and(|t| t.elapsed() > Duration::from_millis(180)))
                {
                    dismiss = true;
                }
                if let Some(act) = render_popover(pop_ctx, &self.state, self.dark) {
                    pop_action = Some(act);
                }
            });
            self.popover_saw_focus = saw_focus;

            if let Some(act) = pop_action {
                self.dispatch_action(act);
            } else if dismiss {
                self.state.popover_open = false;
            }
            if self.state.quit_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        } else if self.was_popover_open {
            self.was_popover_open = false;
            self.popover_saw_focus = false;
            ctx.send_viewport_cmd_to(popover_id, egui::ViewportCommand::Close);
        }

        // Sleep with ZERO continuous redraws until next poll interval or event wake.
        let interval = Duration::from_secs(self.state.poll_interval_secs());
        let wait = interval.saturating_sub(self.last_poll.elapsed());
        ctx.request_repaint_after(wait.max(Duration::from_millis(250)));
    }
}

fn run() -> Result<(), String> {
    WindowsHostLifetime::verify_independent_host().map_err(|_| {
        "ModelRelay tray must run outside a transient launcher job. Open ModelRelay directly from File Explorer."
            .to_owned()
    })?;

    let (outcome, guard_opt) = WindowsSingleInstance::acquire_or_focus_existing()
        .map_err(|_| "Could not acquire the ModelRelay tray single-instance lock.".to_owned())?;
    if outcome == SingleInstanceOutcome::FocusedExisting {
        return Ok(());
    }
    let instance_guard = guard_opt.ok_or_else(|| "Single-instance guard missing.".to_owned())?;

    let dir = install_dir().map_err(str::to_owned)?;
    let prefs = UiPrefs::load(&dir);
    let cli_port = parse_cli_port();
    let os_dark = WindowsOsTheme::is_dark_mode();
    let state = AppState::new(dir.clone(), cli_port, prefs, os_dark);
    let initial_size = state.prefs.effective_window_size();
    let initial_summary = state.tray_summary();

    let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let wake_ctx = egui_ctx_slot.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if let Ok(guard) = wake_ctx.lock()
            && let Some(ctx) = guard.as_ref()
        {
            ctx.request_repaint();
        }
    });

    let tray = WindowsTray::start(initial_summary.icon, initial_summary.tooltip, wake.clone())
        .map_err(|_| "Could not create the Windows notification area icon.".to_owned())?;
    let worker = WorkerHandle::spawn(dir, wake)
        .map_err(|_| "Could not start the ModelRelay background worker.".to_owned())?;
    let _ = worker.send(WorkerCommand::Inspect);
    let _ = worker.send(WorkerCommand::RefreshProjectsBadge);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ModelRelay")
            .with_visible(false)
            .with_inner_size(initial_size)
            .with_min_inner_size(MIN_WINDOW_SIZE),
        ..Default::default()
    };

    eframe::run_native(
        "ModelRelay",
        native_options,
        Box::new(move |cc| {
            if let Ok(mut guard) = egui_ctx_slot.lock() {
                *guard = Some(cc.egui_ctx.clone());
            }
            let dark = theme::apply_theme(&cc.egui_ctx, state.prefs.theme, state.os_dark);
            Ok(Box::new(CompanionApp {
                state,
                tray,
                worker,
                picker: RfdFilePicker,
                _instance_guard: instance_guard,
                dark,
                was_main_visible: false,
                was_popover_open: false,
                popover_opened_at: None,
                popover_saw_focus: false,
                last_poll: Instant::now(),
                last_icon_state: None,
            }))
        }),
    )
    .map_err(|e| format!("Could not initialize the ModelRelay desktop UI renderer: {e}"))
}

fn main() -> ExitCode {
    if let Err(message) = run() {
        fatal_dialog(&message);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
