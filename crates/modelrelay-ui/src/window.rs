//! Main tabbed companion window skeleton (`Overview`, `Projects`, `Settings`, `Diagnostics`).
//!
//! Phase 5 provides the full `Overview` verified status & recovery surface plus tab navigation
//! shell for the Windows Event-Loop Validation Gate; Phase 6 fills out the remaining interactive
//! views (`Projects`, `Settings`, `Diagnostics`, `Initial Setup`).
use crate::{
    prefs::ThemePreference,
    state::{AppState, RelaySnapshot, Tab, UiAction},
    theme,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::control;

pub struct WindowRenderOutput {
    pub action: Option<UiAction>,
    pub theme_changed: Option<ThemePreference>,
}

pub fn render_main_window(ctx: &egui::Context, state: &AppState, dark: bool) -> WindowRenderOutput {
    let mut out = WindowRenderOutput {
        action: None,
        theme_changed: None,
    };
    let pal = theme::palette(dark);
    let summary = state.tray_summary();
    let pill_color = theme::state_color(summary.icon, dark);

    egui::TopBottomPanel::top("mr_top_bar")
        .frame(
            Frame::side_top_panel(&ctx.style())
                .inner_margin(Margin::symmetric(16, 10))
                .stroke(Stroke::new(1.0, pal.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("ModelRelay").strong().size(17.0));
                ui.add_space(10.0);
                ui.label(RichText::new("●").color(pill_color));
                ui.label(RichText::new(&summary.label).color(pill_color).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(state.pending.is_none(), egui::Button::new("Refresh"))
                        .clicked()
                    {
                        out.action = Some(UiAction::Refresh);
                    }
                    if ui
                        .add_enabled(state.can_restart(), egui::Button::new("Restart"))
                        .clicked()
                    {
                        out.action = Some(UiAction::Restart);
                    }
                    if ui
                        .add_enabled(state.can_stop(), egui::Button::new("Stop"))
                        .clicked()
                    {
                        out.action = Some(UiAction::Stop);
                    }
                    let start_lbl = if matches!(state.snapshot, RelaySnapshot::RecoveryRequired) {
                        "Recover & Start"
                    } else {
                        "Start"
                    };
                    if ui
                        .add_enabled(state.can_start(), egui::Button::new(start_lbl))
                        .clicked()
                    {
                        out.action = Some(UiAction::Start);
                    }
                });
            });
        });

    egui::SidePanel::left("mr_nav_rail")
        .resizable(false)
        .exact_width(164.0)
        .frame(
            Frame::side_top_panel(&ctx.style())
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0, pal.border)),
        )
        .show(ctx, |ui| {
            for tab in [
                Tab::Overview,
                Tab::Projects,
                Tab::Settings,
                Tab::Diagnostics,
            ] {
                let selected = state.active_tab == tab;
                let mut label = tab.label().to_owned();
                if tab == Tab::Projects
                    && let Some(chip) = state.projects_badge.summary_chip()
                {
                    label.push_str(&format!(" ({chip})"));
                }
                if ui
                    .selectable_label(selected, RichText::new(label).size(13.5))
                    .clicked()
                {
                    out.action = Some(UiAction::OpenTab(tab));
                }
                ui.add_space(4.0);
            }
            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                if ui
                    .add_enabled(
                        state.can_quit(),
                        egui::Button::new("Quit tray").min_size(egui::vec2(140.0, 26.0)),
                    )
                    .on_hover_text("Exits the tray companion and leaves any running relay active")
                    .clicked()
                {
                    out.action = Some(UiAction::QuitTray);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Closing this window hides it back to the tray.")
                        .color(pal.text_muted)
                        .size(11.0),
                );
            });
        });

    egui::CentralPanel::default()
        .frame(Frame::central_panel(&ctx.style()).inner_margin(Margin::same(18)))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match state.active_tab {
                Tab::Overview => render_overview(ctx, ui, state, &pal, &mut out.action),
                Tab::Projects => render_placeholder(
                    ui,
                    "Projects",
                    "Managed skill receipts & active-batch guard view lands in Phase 6.",
                    &pal,
                ),
                Tab::Settings => {
                    render_settings_shell(ui, state, &pal, &mut out.theme_changed);
                }
                Tab::Diagnostics => render_placeholder(
                    ui,
                    "Diagnostics",
                    "Capture controls, offline report viewer, and structured log viewer land in Phase 6.",
                    &pal,
                ),
            });
        });

    out
}

fn render_overview(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &AppState,
    pal: &theme::Palette,
    action: &mut Option<UiAction>,
) {
    ui.heading("Overview");
    ui.add_space(8.0);

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &state.snapshot {
                RelaySnapshot::Checking => {
                    ui.label("Inspecting verified relay state...");
                }
                RelaySnapshot::Unconfigured => {
                    ui.label(RichText::new("Configuration missing").strong());
                    ui.label(
                        "Place reviewed config/relay.json and config/pins.json beside ModelRelay, or complete Initial Setup in Phase 6.",
                    );
                }
                RelaySnapshot::Stopped => {
                    ui.label(RichText::new("Relay stopped").strong().size(15.0));
                    ui.label(
                        RichText::new(
                            "External backend residency is unknown until Start verifies an empty backend.",
                        )
                        .color(pal.text_muted),
                    );
                    ui.label(format!("Configured listener port: 127.0.0.1:{}", state.port));
                }
                RelaySnapshot::RecoveryRequired => {
                    ui.label(
                        RichText::new("Recovery required")
                            .color(pal.error)
                            .strong()
                            .size(15.0),
                    );
                    ui.label(
                        "An operator run has no completion receipt under runs/. Inspect logs/operator-*.jsonl (or run `modelrelay logs`), ensure the backend is idle and empty, then use Recover & Start.",
                    );
                }
                RelaySnapshot::Unknown(err) => {
                    ui.label(
                        RichText::new(format!("Status unverified ({err:?})"))
                            .color(pal.error)
                            .strong(),
                    );
                    ui.label("Verify with `modelrelay status` using the same executable.");
                }
                RelaySnapshot::Running(s) => {
                    ui.label(
                        RichText::new(format!("Run {} (PID {})", s.run_id, s.pid))
                            .strong()
                            .size(14.5),
                    );
                    ui.add_space(4.0);
                    ui.label(format!("Listener: http://{}", s.listener));
                    let remote = !s.backend.ip().is_loopback();
                    ui.label(
                        RichText::new(format!(
                            "Backend: http://{} {}",
                            s.backend,
                            if remote {
                                "[remote backend (unencrypted)]"
                            } else if s.desktop_close {
                                "[owned desktop stops if idle]"
                            } else {
                                "[external backend stays open]"
                            }
                        ))
                        .color(if remote {
                            pal.pending
                        } else {
                            ui.visuals().text_color()
                        }),
                    );
                    ui.label(format!(
                        "Last verified profile: {} (current residency unknown)",
                        s.last_verified_profile.as_deref().unwrap_or("none")
                    ));
                    ui.label(format!(
                        "Active: {}  ·  Queued: {}  ·  Draining: {}  ·  Short switches: {}",
                        s.active, s.queued, s.draining, s.short_residency_switches
                    ));
                    if let Some(p) = control::format_phase(
                        s.phase,
                        s.active_profile.as_deref(),
                        s.load_progress,
                        s.phase_chunks,
                        s.phase_elapsed_ms,
                        s.active,
                    ) {
                        ui.add_space(4.0);
                        ui.label(format!("Activity: {p}"));
                        if s.phase == control::Phase::Loading
                            && let Some(pct) = s.load_progress
                        {
                            ui.add(
                                ProgressBar::new((pct.min(100) as f32) / 100.0)
                                    .desired_height(8.0),
                            );
                        }
                    }
                    if s.blocked {
                        ui.add_space(8.0);
                        let details = control::format_blocked_details(
                            s.blocked_reason,
                            s.blocked_detail.as_deref(),
                        );
                        Frame::new()
                            .stroke(Stroke::new(1.0, pal.error))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&details).color(pal.error));
                                ui.add_space(4.0);
                                if ui.button("Copy diagnostics summary").clicked() {
                                    ctx.copy_text(details.clone());
                                }
                            });
                    }
                }
            }
        });

    if let Some(ref err) = state.last_error {
        ui.add_space(8.0);
        ui.label(RichText::new(err).color(pal.error));
    } else if let Some(ref notice) = state.last_notice {
        ui.add_space(8.0);
        ui.label(RichText::new(notice).color(pal.text_muted));
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                state.pending.is_none(),
                egui::Button::new("Run Doctor Check"),
            )
            .clicked()
        {
            *action = Some(UiAction::RunDoctor);
        }
        if let Some((ok, ref msg)) = state.doctor_result {
            ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        }
    });
}

fn render_settings_shell(
    ui: &mut Ui,
    state: &AppState,
    pal: &theme::Palette,
    theme_changed: &mut Option<ThemePreference>,
) {
    ui.heading("Settings");
    ui.add_space(8.0);
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Appearance (config/ui.json)").strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (pref, lbl) in [
                    (ThemePreference::System, "System"),
                    (ThemePreference::Dark, "Dark"),
                    (ThemePreference::Light, "Light"),
                ] {
                    if ui.selectable_label(state.prefs.theme == pref, lbl).clicked()
                        && state.prefs.theme != pref
                    {
                        *theme_changed = Some(pref);
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Full Relay/Profiles, Backend/Remote Policy, Integrations, and Plugins & Pins editors land in Phase 6.",
                )
                .color(pal.text_muted),
            );
        });
}

fn render_placeholder(ui: &mut Ui, title: &str, body: &str, pal: &theme::Palette) {
    ui.heading(title);
    ui.add_space(8.0);
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(body).color(pal.text_muted));
        });
}
